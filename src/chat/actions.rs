//! What a message's row offers (MessageList's hoverBar and messageItems): three quick reactions, Add reaction, Reply,
//! Edit for the user's own and More, whose menu has five quick reactions, Reply, Copy text, Copy link, Edit, Pin or
//! Unpin and Delete; InlineMessageEditor (Enter saves, Escape discards); and ConfirmDialog before a deletion.
use gpui::{
    AnyElement, App, Context, Corner, Entity, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Pixels, Point, SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window, div, prelude::*, px, relative,
};

use crate::chat::model::GatewayMessage;
use crate::chat::recent_emoji::{emoji_used, quick_reactions, recent_emoji};
use crate::i18n::{t, tv};
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{Theme, faces, theme};
use crate::ui::{self, Size, Variant, menu, text_input::{InputEvent, TextInput}};

pub const QUICK_REACTIONS: [&str; 3] = ["😂", "❤️", "👍"];
pub const MENU_REACTIONS: [&str; 5] = ["😀", "🙂", "🤭", "👍", "❤️"];
const DUVET_DOMAIN: &str = "https://duvet.chat";

/// A message's More menu, where it was asked for.
pub struct MessageMenu {
    pub room: String,
    pub space: String,
    pub message: GatewayMessage,
    pub at: Point<Pixels>,
}

/// The message being edited, in its box.
pub struct Editing {
    pub room: String,
    pub id: String,
    pub input: Entity<TextInput>,
    pub saving: bool,
}

/// ConfirmDialog's question: the message being deleted.
pub struct Confirm {
    pub room: String,
    pub id: String,
    pub busy: bool,
    pub error: Option<String>,
}

/// editable: the user's own message with text, which isn't a voice note, a sticker, a deferred answer or components.
pub fn editable(m: &GatewayMessage, mine: bool) -> bool {
    mine && !m.content.as_deref().unwrap_or("").trim().is_empty()
        && m.kind != crate::chat::model::kind::VOICE
        && m.sticker_attachment_id.is_none()
        && m.flags.unwrap_or(0) & (crate::chat::model::flags::LOADING | crate::chat::model::flags::IS_COMPONENTS_V2) == 0
}

fn reacted_with(m: &GatewayMessage, me: &str, emoji: &str) -> bool {
    m.reactions.as_ref().is_some_and(|rs| rs.iter().any(|r| r.emoji_name == emoji && r.users.iter().any(|u| u == me)))
}

/// quickReact: counts the use when it adds the reaction, then toggles it.
pub fn quick_react(room: &str, m: &GatewayMessage, emoji: &str, cx: &mut App) {
    let me = store(cx).read(cx).state.me().map(str::to_string).unwrap_or_default();
    let mine = reacted_with(m, &me, emoji);
    if !mine {
        emoji_used(emoji);
    }
    let target = crate::chat::view::encode(emoji);
    let path = format!("/api/rooms/{room}/messages/{}/reactions/{target}", m.id);
    cx.background_spawn(async move {
        let res = crate::api::request(if mine { "DELETE" } else { "PUT" }, &path, None, crate::api::ANSWER_MS);
        if let Err(e) = res {
            log::warn!("[reactions] {e}");
        }
    })
    .detach();
}

/// toggleReaction from a picker: a custom emoji (`<:id:>`) by its ID, any other by itself.
pub fn react(room: &str, m: &GatewayMessage, code: &str, cx: &mut App) {
    let me = store(cx).read(cx).state.me().map(str::to_string).unwrap_or_default();
    let custom = code.strip_prefix("<:").and_then(|r| r.strip_suffix(":>")).map(str::to_string);
    let key = custom.clone().unwrap_or_else(|| code.to_string());
    let mine = m.reactions.as_ref().is_some_and(|rs| rs.iter().any(|r| r.key() == key && r.users.iter().any(|u| *u == me)));
    let target = match &custom {
        Some(id) => id.clone(),
        None => crate::chat::view::encode(code),
    };
    let path = format!("/api/rooms/{room}/messages/{}/reactions/{target}", m.id);
    cx.background_spawn(async move {
        if let Err(e) = crate::api::request(if mine { "DELETE" } else { "PUT" }, &path, None, crate::api::ANSWER_MS) {
            log::warn!("[reactions] {e}");
        }
    })
    .detach();
}

/// The hover bar, over a flat row's top right corner.
pub fn hover_bar(room: &str, space: &str, m: &GatewayMessage, mine: bool, view: &WeakEntity<AppView>, th: &Theme, cx: &mut App) -> AnyElement {
    let mut bar = div()
        .absolute()
        .top(px(-16.))
        .right(px(14.))
        .flex()
        .items_center()
        .gap(px(1.))
        .p(px(3.))
        .rounded(px(12.))
        .bg(th.c.glass_strong)
        .shadow(th.shadow.float.clone())
        .child(ui::ring(1., th.c.glass_edge, px(12.)).top_0().left_0().right_0().bottom_0());
    for emoji in quick_reactions(&QUICK_REACTIONS, &recent_emoji()) {
        let (room, msg, e) = (room.to_string(), m.clone(), emoji.clone());
        let hover = th.c.hover;
        bar = bar.child(
            div()
                .id(SharedString::from(format!("quick-{}-{emoji}", m.id)))
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .tooltip(ui::tooltip::tip(tv("chat_react_with", &[("emoji", emoji.clone().into())]), None))
                .on_click(move |_, _, cx| quick_react(&room, &msg, &e, cx))
                .child(div().font_family(faces::EMOJI).text_size(px(15.)).child(emoji)),
        );
    }
    bar = bar.child(div().mx(px(3.)).h(px(18.)).w(px(1.)).bg(th.c.line));
    let reply = (view.clone(), room.to_string(), m.id.clone());
    let add = (view.clone(), room.to_string(), m.id.clone());
    bar = bar.child(
        ui::icon_button(SharedString::from(format!("react-add-{}", m.id)), "smile-plus", Size::Sm, false, false, move |ev, window, cx| {
            let (view, room, id) = add.clone();
            let at = ev.position();
            let _ = view.update(cx, |this, cx| this.open_picker(crate::chat::picker::Target::Reaction { room, message: id }, crate::chat::picker::Tab::Emoji, gpui::point(at.x + px(14.), at.y - px(20.)), window, cx));
        }, cx)
        .tooltip(ui::tooltip::tip(t("chat_reaction_add"), None)),
    );
    bar = bar.child(
        ui::icon_button(SharedString::from(format!("reply-{}", m.id)), "reply", Size::Sm, false, false, move |_, window, cx| {
            let (view, room, id) = reply.clone();
            let _ = view.update(cx, |this, cx| this.start_reply(&room, &id, window, cx));
        }, cx)
        .tooltip(ui::tooltip::tip(t("chat_reply"), None)),
    );
    if editable(m, mine) {
        let edit = (view.clone(), room.to_string(), m.clone());
        bar = bar.child(
            ui::icon_button(SharedString::from(format!("edit-{}", m.id)), "pencil", Size::Sm, false, false, move |_, window, cx| {
                let (view, room, msg) = edit.clone();
                let _ = view.update(cx, |this, cx| this.start_edit(&room, &msg, window, cx));
            }, cx)
            .tooltip(ui::tooltip::tip(t("chat_edit_message"), None)),
        );
    }
    let more = (view.clone(), room.to_string(), space.to_string(), m.clone());
    bar = bar.child(
        ui::icon_button(SharedString::from(format!("more-{}", m.id)), "ellipsis", Size::Sm, false, false, |_, _, _| {}, cx)
            .tooltip(ui::tooltip::tip(t("chat_message_more"), None))
            .on_mouse_down(gpui::MouseButton::Left, move |ev, _, cx| {
                cx.stop_propagation();
                let (view, room, space, msg) = more.clone();
                let _ = view.update(cx, |this, cx| {
                    this.message_menu = Some(MessageMenu { room, space, message: msg, at: ev.position });
                    cx.notify();
                });
            }),
    );
    bar.into_any_element()
}

/// The inline editor in the message's place: its box on the card, the keys' hint, Discard and Save.
pub fn editor(e: &Editing, view: &WeakEntity<AppView>, th: &Theme, cx: &mut App) -> AnyElement {
    let (v1, v2, v3) = (view.clone(), view.clone(), view.clone());
    div()
        .relative()
        .w_full()
        .max_w(px(760.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .p(px(8.))
        .rounded(px(16.))
        .bg(th.c.card)
        .shadow(th.shadow.raised.clone())
        .child(ui::ring(1., crate::theme::mix_alpha(th.c.accent, 0.35), px(16.)).top_0().left_0().right_0().bottom_0())
        .on_key_down(move |ev: &KeyDownEvent, _, cx| {
            if ev.keystroke.key == "escape" {
                let _ = v1.update(cx, |this, cx| {
                    this.editing = None;
                    cx.notify();
                });
                cx.stop_propagation();
            }
        })
        .child(div().min_h(px(56.)).px(px(4.)).py(px(4.)).font_family(faces::CONTENT).text_size(px(16.)).line_height(relative(1.45)).text_color(th.c.ink).child(e.input.clone()))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(div().min_w_0().flex_1().truncate().px(px(4.)).text_size(px(11.)).text_color(th.c.ink2).child(if e.saving { t("chat_edit_saving") } else { t("chat_edit_keys") }))
                .child(ui::icon_button("edit-discard", "x", Size::Sm, false, e.saving, move |_, _, cx| {
                    let _ = v2.update(cx, |this, cx| {
                        this.editing = None;
                        cx.notify();
                    });
                }, cx).tooltip(ui::tooltip::tip(t("chat_edit_discard"), None)))
                .child(
                    ui::button("edit-save", t("chat_edit_save"), Variant::Primary, Size::Sm, e.saving, cx)
                        .flex_row_reverse()
                        .child(ui::lucide("check", 14., th.c.on_accent))
                        .on_click(move |_, _, cx| {
                            let _ = v3.update(cx, |this, cx| this.save_edit(cx));
                        }),
                ),
        )
        .into_any_element()
}

impl AppView {
    /// onReply: the box replies to the message, mentioning its author, and takes the focus.
    pub(crate) fn start_reply(&mut self, room: &str, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(v) = self.room_views.get_mut(room) {
            v.reply = Some((id.to_string(), true));
            gpui::Focusable::focus_handle(v.input.read(cx), cx).focus(window);
        }
        self.message_menu = None;
        cx.notify();
    }

    /// startEdit: the message's text in the editor, its caret at the end.
    pub(crate) fn start_edit(&mut self, room: &str, m: &GatewayMessage, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| TextInput::new(cx, t("chat_edit_placeholder")));
        input.update(cx, |i, cx| i.set_text(m.content.clone().unwrap_or_default(), cx));
        cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| {
            if let InputEvent::Submitted = ev {
                this.save_edit(cx);
            }
        })
        .detach();
        gpui::Focusable::focus_handle(input.read(cx), cx).focus(window);
        self.editing = Some(Editing { room: room.to_string(), id: m.id.clone(), input, saving: false });
        self.message_menu = None;
        cx.notify();
    }

    /// onSaveEdit: the text changed goes; an unchanged or emptied one closes the editor.
    pub(crate) fn save_edit(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.editing.as_mut() else { return };
        let text = e.input.read(cx).text().trim().to_string();
        let (room, id) = (e.room.clone(), e.id.clone());
        let before = store(cx).read(cx).state.room_messages.get(&room).and_then(|l| l.messages.iter().find(|m| m.id == id)).and_then(|m| m.content.clone()).unwrap_or_default();
        if text.is_empty() || text == before.trim() {
            self.editing = None;
            cx.notify();
            return;
        }
        e.saving = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let path = format!("/api/rooms/{room}/messages/{id}");
            let body = serde_json::json!({ "content": text });
            let res = cx.background_spawn(async move { crate::api::request("PATCH", &path, Some(&body), crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(err) = res {
                    log::warn!("[edit] {}", crate::api::api_error(&err, "edit failed"));
                }
                this.editing = None;
                cx.notify();
            });
        })
        .detach();
    }

    fn copy_text(&mut self, m: &GatewayMessage, cx: &mut Context<Self>) {
        if let Some(text) = m.content.clone().filter(|c| !c.is_empty()) {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
        self.message_menu = None;
        cx.notify();
    }

    fn copy_link(&mut self, space: &str, room: &str, m: &GatewayMessage, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(format!("{DUVET_DOMAIN}/channels/{space}/{room}/{}", m.id)));
        self.message_menu = None;
        cx.notify();
    }

    fn toggle_pin(&mut self, room: &str, m: &GatewayMessage, cx: &mut Context<Self>) {
        let pin = m.pinned_at.is_none();
        let path = format!("/api/rooms/{room}/pins/{}", m.id);
        self.message_menu = None;
        cx.notify();
        cx.background_spawn(async move {
            if let Err(e) = crate::api::request(if pin { "PUT" } else { "DELETE" }, &path, None, crate::api::ANSWER_MS) {
                log::warn!("{}", crate::api::api_error(&e, &t(if pin { "chat_pin_failed" } else { "chat_unpin_failed" })));
            }
        })
        .detach();
    }

    /// The message's More menu, at the root of the window.
    pub(crate) fn message_menu_view(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu_state = self.message_menu.as_ref()?;
        let th = theme(cx).clone();
        let m = menu_state.message.clone();
        let (room, space, at) = (menu_state.room.clone(), menu_state.space.clone(), menu_state.at);
        let st = store(cx).read(cx).state.clone();
        let me = st.me().map(str::to_string).unwrap_or_default();
        let mine = m.author() == me;
        let mut items: Vec<AnyElement> = vec![];
        if m.is_notice() {
            let (r, id) = (room.clone(), m.id.clone());
            items.push(menu::menu_item("msg-delete", Some("trash-2"), t("chat_delete_message"), None, true, false, cx.listener(move |this, _, _, cx| this.ask_delete(&r, &id, cx)), cx));
        } else {
            let mut row = div().mb(px(6.)).pb(px(6.)).px(px(2.)).pt(px(2.)).flex().items_center().gap(px(2.)).border_b_1().border_color(th.c.line);
            for emoji in quick_reactions(&MENU_REACTIONS, &recent_emoji()) {
                let (r, msg, e) = (room.clone(), m.clone(), emoji.clone());
                let hover = th.c.hover;
                row = row.child(
                    div()
                        .id(SharedString::from(format!("menu-react-{emoji}")))
                        .size(px(36.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(10.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            quick_react(&r, &msg, &e, cx);
                            this.message_menu = None;
                            cx.notify();
                        }))
                        .child(div().font_family(faces::EMOJI).text_size(px(16.)).child(emoji)),
                );
            }
            let (r, id) = (room.clone(), m.id.clone());
            let hover = th.c.hover;
            row = row.child(
                div()
                    .id("msg-more-reactions")
                    .ml_auto()
                    .size(px(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(10.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .tooltip(ui::tooltip::tip(t("chat_reactions_more"), None))
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, window, cx| {
                        this.message_menu = None;
                        let at = ev.position();
                        this.open_picker(crate::chat::picker::Target::Reaction { room: r.clone(), message: id.clone() }, crate::chat::picker::Tab::Emoji, gpui::point(at.x + px(18.), at.y - px(18.)), window, cx);
                    }))
                    .child(ui::lucide("smile-plus", 18., th.c.ink2)),
            );
            items.push(row.into_any_element());
            let (r, id) = (room.clone(), m.id.clone());
            items.push(menu::menu_item("msg-reply", Some("reply"), t("chat_reply"), None, false, false, cx.listener(move |this, _, window, cx| this.start_reply(&r, &id, window, cx)), cx));
            let (r, msg) = (room.clone(), m.clone());
            items.push(menu::menu_item("msg-thread", Some("messages-square"), t("chat_thread_view"), None, false, false, cx.listener(move |this, _, window, cx| this.open_thread(&r, msg.clone(), window, cx)), cx));
            if m.content.as_deref().is_some_and(|c| !c.is_empty()) {
                let msg = m.clone();
                items.push(menu::menu_item("msg-copy", Some("copy"), t("chat_copy_text"), None, false, false, cx.listener(move |this, _, _, cx| this.copy_text(&msg, cx)), cx));
            }
            let (s, r, msg) = (space.clone(), room.clone(), m.clone());
            items.push(menu::menu_item("msg-link", Some("link"), t("chat_copy_link"), None, false, false, cx.listener(move |this, _, _, cx| this.copy_link(&s, &r, &msg, cx)), cx));
            if m.reactions.as_ref().is_some_and(|r| !r.is_empty()) {
                items.push(menu::menu_item("msg-reactions", Some("users"), t("chat_reactions"), None, false, false, |_, _, _| {}, cx));
            }
            if editable(&m, mine) {
                let (r, msg) = (room.clone(), m.clone());
                items.push(menu::menu_item("msg-edit", Some("pencil"), t("chat_edit_message"), None, false, false, cx.listener(move |this, _, window, cx| this.start_edit(&r, &msg, window, cx)), cx));
            }
            let sp = st.space(&space).cloned();
            let can = |f: u32| {
                sp.as_ref().is_some_and(|s| s.rooms.iter().find(|x| x.id == room).is_some_and(|rm| crate::permissions::has_permission(s, rm, f)))
            };
            if can(crate::permissions::flag::PIN_MESSAGES) {
                let (r, msg) = (room.clone(), m.clone());
                let pinned = m.pinned_at.is_some();
                items.push(menu::menu_item("msg-pin", Some(if pinned { "pin-off" } else { "pin" }), if pinned { t("chat_unpin") } else { t("chat_pin") }, None, false, false, cx.listener(move |this, _, _, cx| this.toggle_pin(&r, &msg, cx)), cx));
            }
            if mine || can(crate::permissions::flag::MANAGE_MESSAGES) {
                items.push(menu::menu_separator(cx));
                let (r, id) = (room.clone(), m.id.clone());
                items.push(menu::menu_item("msg-delete", Some("trash-2"), t("chat_delete_message"), None, true, false, cx.listener(move |this, _, _, cx| this.ask_delete(&r, &id, cx)), cx));
            }
        }
        let view = cx.entity().downgrade();
        Some(
            menu::menu_panel(at + gpui::point(px(0.), px(14.)), Corner::TopRight, items, move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.message_menu = None;
                    cx.notify();
                });
            }, cx)
            .into_any_element(),
        )
    }

    fn ask_delete(&mut self, room: &str, id: &str, cx: &mut Context<Self>) {
        self.message_menu = None;
        self.confirm = Some(Confirm { room: room.to_string(), id: id.to_string(), busy: false, error: None });
        cx.notify();
    }

    fn run_delete(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.confirm.as_mut() else { return };
        c.busy = true;
        c.error = None;
        let (room, id) = (c.room.clone(), c.id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let path = format!("/api/rooms/{room}/messages/{id}");
            let res = cx.background_spawn(async move { crate::api::request("DELETE", &path, None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(_) => this.confirm = None,
                    Err(e) => {
                        if let Some(c) = this.confirm.as_mut() {
                            c.busy = false;
                            c.error = Some(crate::api::api_error(&e, "delete failed"));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// ConfirmDialog: "Confirm", the question, Cancel and the danger's button, which can't be dismissed while it runs.
    pub(crate) fn confirm_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.confirm.as_ref()?;
        let th = theme(cx).clone();
        let busy = c.busy;
        let mut body = vec![div().font_family(faces::CONTENT).text_size(px(13.5)).line_height(relative(1.4)).text_color(th.c.ink).child(t("chat_delete_confirm")).into_any_element()];
        if let Some(err) = c.error.clone() {
            body.push(div().text_size(px(13.)).text_color(th.c.danger).child(err).into_any_element());
        }
        let cancel = ui::button("confirm-cancel", t("dialog_cancel"), Variant::Quiet, Size::Md, busy, cx).on_click(cx.listener(|this, _, _, cx| {
            if this.confirm.as_ref().is_some_and(|c| !c.busy) {
                this.confirm = None;
                cx.notify();
            }
        }));
        let go = ui::button("confirm-go", if busy { t("chat_delete_busy") } else { t("chat_delete_confirm_button") }, Variant::Danger, Size::Md, busy, cx).min_w(px(80.)).on_click(cx.listener(|this, _, _, cx| this.run_delete(cx)));
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts { title: t("dialog_confirm_title").into(), description: None, body, foot: vec![div().flex_1().into_any_element(), cancel.into_any_element(), go.into_any_element()], width: 400. },
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if this.confirm.as_ref().is_some_and(|c| !c.busy) {
                            this.confirm = None;
                            cx.notify();
                        }
                    });
                },
                window,
                cx,
            )
            .into_any_element(),
        )
    }
}
