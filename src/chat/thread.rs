//! A message's thread (MessageList's thread sheet, lib/threads.ts): the thread as it is now, each message a
//! MessagePreview in a card with its Reply, over the thread's own message box, which replies to the root (mentioning
//! its author) or to the message picked.
use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder, px,
};

use crate::chat::markdown::Names;
use crate::chat::model::GatewayMessage;
use crate::i18n::{t, tv};
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{radius, theme};
use crate::ui::{self, focus::FocusStop, message_box::MessageBox};

/// The thread's box's padding round its field (pt-2 pb-3 px-4), whose bottom reaches the dialog's edge inside its
/// border: a press there goes into the box's text (desktop#803).
const FOOT_ROOM: gpui::Edges<gpui::Pixels> = gpui::Edges { top: px(8.), right: px(16.), bottom: px(11.), left: px(16.) };

pub struct ThreadView {
    pub room: String,
    pub root: GatewayMessage,
    pub loading: bool,
    pub error: Option<String>,
    pub loaded: Vec<GatewayMessage>,
    pub input: Entity<MessageBox>,
    /// The message of the thread picked to reply to, and its @; else the root, mentioning its author.
    pub reply_to: Option<(String, bool)>,
}

/// threadNow: the thread's messages as loaded, each as the list has it now, and the replies to any of them the list
/// has since, oldest first. A notice is no reply: a pin notice references the message it pins, and stays in the chat
/// (desktop#722), as the API's thread leaves it out.
pub fn thread_now(loaded: &[GatewayMessage], list: &[GatewayMessage]) -> Vec<GatewayMessage> {
    if loaded.is_empty() {
        return vec![];
    }
    let mut shown: Vec<GatewayMessage> = loaded.iter().map(|m| list.iter().find(|x| x.id == m.id).cloned().unwrap_or_else(|| m.clone())).collect();
    loop {
        let mut grew = false;
        for m in list {
            let to = m.referenced_message.as_ref().and_then(|r| r.message_id.clone());
            if let Some(to) = to {
                if shown.iter().any(|s| s.id == to) && !shown.iter().any(|s| s.id == m.id) && !m.is_notice() {
                    shown.push(m.clone());
                    grew = true;
                }
            }
        }
        if !grew {
            break;
        }
    }
    shown.sort_by(|a, b| crate::i18n::parse_rfc3339(&a.created_at).cmp(&crate::i18n::parse_rfc3339(&b.created_at)).then(a.id.cmp(&b.id)));
    shown
}

impl AppView {
    /// openThreadModal: the sheet, then the thread from the API.
    pub(crate) fn open_thread(&mut self, room: &str, root: GatewayMessage, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.thread_box(room, &root.id, window, cx);
        let names = crate::chat::view::chip_names(room, &store(cx).read(cx).state);
        input.update(cx, |i, cx| i.set_names(names, cx));
        gpui::Focusable::focus_handle(input.read(cx), cx).focus(window);
        self.message_menu = None;
        self.thread = Some(ThreadView { room: room.to_string(), root: root.clone(), loading: true, error: None, loaded: vec![], input, reply_to: None });
        cx.notify();
        let (room, id) = (room.to_string(), root.id.clone());
        let path = format!("{}/messages/{id}/thread", crate::store::store(cx).read(cx).chat_base(&room));
        cx.spawn(async move |this, cx| {
            let got = cx.background_spawn(async move { crate::api::request("GET", &path, None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(t) = this.thread.as_mut().filter(|t| t.root.id == id) else { return };
                t.loading = false;
                match got.and_then(|v| Ok(serde_json::from_value::<Vec<GatewayMessage>>(v)?)) {
                    Ok(list) => t.loaded = list,
                    Err(e) => t.error = Some(crate::api::api_error(&e, &crate::i18n::t("chat_thread_load_failed"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// sendThreadReply: the thread's draft (its text and files) as a reply to the message picked, or to the root
    /// mentioning its author.
    pub(crate) fn send_in_thread(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.thread.as_ref().map(|t| t.root.id.clone()) else { return };
        self.send_from_box(&format!("thread:{root}"), cx);
    }

    /// A message of the thread replied to from it (onThreadReply): the reply bar names it, with its @, and the thread's
    /// box takes the keyboard.
    fn reply_in_thread(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.thread.as_mut() {
            t.reply_to = Some((id.to_string(), true));
            gpui::Focusable::focus_handle(t.input.read(cx), cx).focus(window);
        }
        cx.notify();
    }

    pub(crate) fn thread_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tv_ = self.thread.as_ref()?;
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let space = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == tv_.room)).cloned();
        let list = st.room_messages.get(&tv_.room).map(|l| l.messages.clone()).unwrap_or_default();
        let shown = thread_now(&tv_.loaded, &list);
        let names = Names {
            users: space.as_ref().map(|s| crate::chat::members::space_members(s, &st).into_iter().map(|m| (m.user_id, m.name)).collect()).unwrap_or_default(),
            rooms: st.spaces.iter().flat_map(|sp| crate::permissions::mentionable_rooms(sp).into_iter().map(|r| (r.id.clone(), r.name.clone())).collect::<Vec<_>>()).collect(),
            emojis: crate::chat::emoji_data::custom_emojis(&st).into_iter().map(|e| (e.id, e.name)).collect(),
            colors: Default::default(),
            hits: vec![],
            on_click: Some(crate::chat::view::text_clicks(space.as_ref().map(|s| s.id.clone()), cx.entity().downgrade())),
            on_menu: Some(crate::chat::context_menus::part_menu(cx.entity().downgrade(), crate::chat::context_menus::PartsOf { space: space.as_ref().map(|s| s.id.clone()), mention_room: None, conversation: st.conversations.iter().find(|c| c.id == tv_.room).map(|c| c.id.clone()) })),
            inert_mentions: false,
            duvet: true,
        };
        let entity = cx.entity().downgrade();
        let seen = crate::chat::embeds::Seen::of(self);
        let (root_author, _, _) = crate::chat::view::author_of(&tv_.root, space.as_ref());
        let mut body = div().id("thread-list").min_h_0().flex_1().max_h(px(520.)).overflow_y_scroll().py(px(4.));
        if tv_.loading {
            body = body.child(div().py(px(32.)).flex().justify_center().child(ui::spinner("thread-spin", 24., th.c.line, th.c.ink2)));
        } else if let Some(e) = &tv_.error {
            body = body.child(div().text_size(px(14.)).text_color(th.c.danger).child(e.clone()));
        } else if shown.is_empty() {
            body = body.child(div().text_size(px(14.)).text_color(th.c.ink2).child(t("chat_thread_empty")));
        } else {
            let mut col = div().flex().flex_col().gap(px(8.));
            let space_id = space.as_ref().map(|s| s.id.clone()).unwrap_or_default();
            for m in &shown {
                let group = SharedString::from(format!("thr-{}", m.id));
                let can_reply = crate::chat::context_menus::replied_in_thread(m);
                let (author, _, _) = crate::chat::view::author_of(m, space.as_ref());
                let id = m.id.clone();
                // A message's menu (#445): Reply, as its button, Jump to message, Copy message link and Copy text; its
                // text's parts have their own.
                let menu = {
                    use crate::chat::context_menus::{Item, message_in, message_link_url};
                    let link = message_in(&space_id, &tv_.room, &m.id);
                    let (id, text) = (m.id.clone(), m.text());
                    crate::chat::context_menus::on_right_click(entity.clone(), move |_, _, _| {
                        let (id, jump) = (id.clone(), link.clone());
                        let mut items = vec![];
                        if can_reply {
                            items.push(Item::new("reply", t("chat_reply"), move |this, window, cx| this.reply_in_thread(&id, window, cx)));
                        }
                        items.push(Item::new("message-square-share", t("chat_jump_to_message"), move |this, _, cx| this.jump_to_link(&jump, cx)));
                        items.push(Item::copy("link", t("chat_copy_link"), message_link_url(&link)));
                        if !text.is_empty() {
                            items.push(Item::copy("copy", t("chat_copy_text"), text.clone()));
                        }
                        vec![items]
                    })
                };
                col = col.child(
                    div()
                        .id(group.clone())
                        .group(group.clone())
                        .relative()
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(radius::CARD)
                        .bg(th.c.card)
                        .shadow(th.shadow.raised.clone())
                        .on_mouse_down(gpui::MouseButton::Right, menu)
                        .child(crate::chat::pins::preview(m, space.as_ref(), &tv_.room, &names, self.expanded_previews.contains(&m.id), &seen, &entity, &th, cx))
                        .when(can_reply, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .top(px(6.))
                                    .right(px(6.))
                                    .child(
                                        ui::icon_button(SharedString::from(format!("thr-reply-{id}")), "reply", ui::Size::Sm, false, false, {
                                            let e = entity.clone();
                                            let id = id.clone();
                                            move |_, window, cx| {
                                                let _ = e.update(cx, |this, cx| this.reply_in_thread(&id, window, cx));
                                            }
                                        }, cx)
                                        .tooltip(ui::tooltip::tip(tv("chat_thread_reply_to", &[("name", author.clone().into())]), None))
                                        // opacity-0 until the card is hovered or the button has the focus (group-hover,
                                        // focus-visible, group-focus-within): unseen, Tab still reaches it.
                                        .opacity(0.)
                                        .group_hover(group.clone(), |s| s.opacity(1.))
                                        .focus(|s| s.opacity(1.)),
                                    ),
                            )
                        }),
                );
            }
            body = body.child(col);
        }
        // The thread's own box, which replies in it, and the reply bar of a message picked.
        let picked = tv_.reply_to.as_ref().and_then(|(id, mention)| shown.iter().find(|m| &m.id == id).map(|m| (m.clone(), *mention)));
        // threadComposer: under a line across the dialog (border-t), 8 px over the box and 12 px under it (pt-2 pb-3).
        // Only once the thread is loaded, as the box shows only then. Its padding round the field is the field's room,
        // as the chat's bar's is (desktop#803): a press there goes into the box's text. It reaches the dialog's edge,
        // so the room under the box is its own.
        let ready = !tv_.loading && tv_.error.is_none();
        let foot_at = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::default()));
        let (noted, foot_input) = (foot_at.clone(), tv_.input.clone());
        let mut foot = div().flex().flex_col().when(ready, |d| {
            d.relative()
                .mx(px(-16.))
                .mt(px(5.))
                .mb(px(-15.))
                .px(FOOT_ROOM.left)
                .pt(FOOT_ROOM.top)
                .pb(FOOT_ROOM.bottom)
                .border_t_1()
                .border_color(th.c.line)
                .child(gpui::canvas(move |b, _, _| noted.set(b), |_, _, _, _| {}).absolute().inset_0())
                .on_mouse_down(gpui::MouseButton::Left, move |e, window, cx| {
                    if crate::chat::composer::on_padding(e.position, foot_at.get(), FOOT_ROOM) {
                        crate::chat::composer::take_press(&foot_input, e.position, window, cx);
                    }
                })
        });
        if let Some((m, mention)) = picked {
            let (name, _, _) = crate::chat::view::author_of(&m, space.as_ref());
            // Its menu (#445): the message it replies to, its @ while the reply may mention its author, Cancel reply.
            let menu = crate::chat::context_menus::reply_menu(
                entity.clone(),
                crate::chat::context_menus::BoxOf::Thread,
                crate::chat::context_menus::message_in(space.as_ref().map(|s| s.id.as_str()).unwrap_or(""), &tv_.room, &m.id),
                name.clone(),
                crate::chat::context_menus::can_mention(&m, st.me()),
            );
            let line = crate::chat::context_menus::reply_line(&m, st.me(), &name);
            let at = crate::chat::context_menus::reply_toggle(&m, st.me(), mention);
            foot = foot.child(
                div()
                    .on_mouse_down(gpui::MouseButton::Right, menu)
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(6.))
                    .pb(px(8.))
                    .text_size(px(12.5))
                    .text_color(th.c.ink2)
                    .child(ui::lucide("reply", 14., th.c.ink2))
                    .child(div().flex_none().child(crate::settings::recipes::rich_text(&line, FontWeight::SEMIBOLD, Some(th.c.ink))))
                    .child(div().min_w_0().flex_1().font_family(crate::theme::faces::CONTENT).child(crate::chat::markdown::render_line(m.content.as_deref().unwrap_or(""), &names.read_only(), 12.5, th.c.ink2, crate::chat::markdown::Tone::Page, &th, 0)))
                    .children(at.map(|mention| {
                        div()
                            .id("thr-mention")
                            .h(px(26.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .rounded(px(8.))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .when(mention, |d| d.bg(th.c.accent_tint).text_color(th.c.accent_text))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some((_, m)) = this.thread.as_mut().and_then(|t| t.reply_to.as_mut()) {
                                    *m = !*m;
                                }
                                cx.notify();
                            }))
                            .child(ui::lucide("at-sign", 13., if mention { th.c.accent_text } else { th.c.ink2 }))
                            .child(t(if mention { "chat_reply_mention_on" } else { "chat_reply_mention_off" }))
                            .focus_stop(px(8.), None)
                    }))
                    .child(ui::icon_button("thr-reply-cancel", "x", ui::Size::Sm, false, false, {
                        let e = entity.clone();
                        move |_, _, cx| {
                            let _ = e.update(cx, |this, cx| {
                                if let Some(t) = this.thread.as_mut() {
                                    t.reply_to = None;
                                }
                                cx.notify();
                            });
                        }
                    }, cx)),
            );
        }
        if !tv_.loading && tv_.error.is_none() {
            // The chat's box with the thread's draft: its suggestions, files and error over it.
            let key = format!("thread:{}", tv_.root.id);
            let (suggest, files) = self.room_views.get(&key).map(|v| (v.suggest.clone(), v.files.clone())).unwrap_or_default();
            let picker_open = self.picker.as_ref().is_some_and(|p| p.target == crate::chat::picker::Target::Box(key.clone()));
            let input = tv_.input.clone();
            let suggest_menu = suggest.as_ref().and_then(|s| crate::chat::composer::menu(s, &key, &cx.entity().downgrade(), &th, cx));
            foot = foot
                .children(crate::chat::composer::files_tray(&key, &files, &th, cx))
                .children(self.box_error.get(&key).cloned().map(|e| div().px(px(2.)).pb(px(8.)).text_size(px(12.5)).text_color(th.c.danger).child(e)))
                .child(div().relative().children(suggest_menu).child(crate::chat::composer::field(&input, &key, !files.is_empty(), picker_open, true, &th, cx)));
        }
        let close = {
            let e = entity.clone();
            move |_: &mut Window, cx: &mut gpui::App| {
                let _ = e.update(cx, |this, cx| {
                    this.thread = None;
                    cx.notify();
                });
            }
        };
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts {
                    title: t("chat_thread_title").into(),
                    description: Some(tv("chat_thread_from", &[("name", root_author.into())]).into()),
                    body: vec![body.into_any_element(), foot.into_any_element()],
                    foot: vec![],
                    width: 672.,
                    lead: None,
                    close_outside: true,
                },
                close,
                window,
                cx,
            )
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: &str, at: &str, reply: Option<&str>) -> GatewayMessage {
        GatewayMessage { id: id.into(), created_at: at.into(), referenced_message: reply.map(|r| crate::chat::model::ReferencedMessage { message_id: Some(r.into()), ..Default::default() }), ..Default::default() }
    }

    #[test]
    fn the_thread_takes_the_lists_replies() {
        let loaded = vec![msg("a", "2026-11-29T10:00:00Z", None), msg("b", "2026-11-29T10:01:00Z", Some("a"))];
        let list = vec![msg("b", "2026-11-29T10:01:00Z", Some("a")), msg("c", "2026-11-29T10:02:00Z", Some("b")), msg("d", "2026-11-29T10:03:00Z", None)];
        let shown: Vec<String> = thread_now(&loaded, &list).into_iter().map(|m| m.id).collect();
        assert_eq!(shown, vec!["a", "b", "c"]);
    }

    #[test]
    fn the_lists_notices_are_no_replies() {
        use crate::chat::model::kind;
        let loaded = vec![msg("a", "2026-11-29T10:00:00Z", None), msg("b", "2026-11-29T10:01:00Z", Some("a"))];
        let mut list = loaded.clone();
        for (i, k) in [kind::PIN_NOTICE, kind::CALL, kind::HISTORY_SHARE].into_iter().enumerate() {
            let mut notice = msg(&format!("n{i}"), "2026-11-29T10:02:00Z", Some(if i == 0 { "a" } else { "b" }));
            notice.kind = k;
            list.push(notice);
        }
        let shown: Vec<String> = thread_now(&loaded, &list).into_iter().map(|m| m.id).collect();
        assert_eq!(shown, vec!["a", "b"]);
    }

    #[test]
    fn a_notice_at_the_threads_root_stays() {
        use crate::chat::model::kind;
        let mut root = msg("a", "2026-11-29T10:00:00Z", None);
        root.kind = kind::CALL;
        let loaded = vec![root.clone(), msg("b", "2026-11-29T10:01:00Z", Some("a"))];
        let shown: Vec<String> = thread_now(&loaded, &loaded).into_iter().map(|m| m.id).collect();
        assert_eq!(shown, vec!["a", "b"]);
    }

    // desktop#803: the thread's box's padding round its field is the field's room, as the chat's bar's is: a press there
    // goes into the box's text. Its foot reaches the dialog's edge inside its border (the card's 15 px padding), its
    // own 11 px under the box, so the box stays 4 px past the card's content, where it was.
    #[test]
    fn a_press_on_the_threads_box_padding_goes_into_its_text() {
        assert_eq!(FOOT_ROOM, gpui::Edges { top: px(8.), right: px(16.), bottom: px(11.), left: px(16.) });
        let thread = include_str!("thread.rs").replace("\r\n", "\n");
        let view = &thread[thread.find("pub(crate) fn thread_view(").unwrap()..thread.find("#[cfg(test)]").unwrap()];
        assert!(view.contains(".mx(px(-16.))\n                .mt(px(5.))\n                .mb(px(-15.))\n                .px(FOOT_ROOM.left)\n                .pt(FOOT_ROOM.top)\n                .pb(FOOT_ROOM.bottom)"));
        assert!(view.contains(".child(gpui::canvas(move |b, _, _| noted.set(b), |_, _, _, _| {}).absolute().inset_0())\n                .on_mouse_down(gpui::MouseButton::Left, move |e, window, cx| {\n                    if crate::chat::composer::on_padding(e.position, foot_at.get(), FOOT_ROOM) {\n                        crate::chat::composer::take_press(&foot_input, e.position, window, cx);"));
    }
}
