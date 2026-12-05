//! What a message's row offers (MessageList's hoverBar and messageItems): three quick reactions, Add reaction, Reply,
//! Edit for the user's own and More, whose menu has five quick reactions, Reply, Copy text, Copy link, Edit, Pin or
//! Unpin and Delete; InlineMessageEditor (Enter saves, Escape discards, a formatting key writes Markdown, Ctrl+Z goes
//! back through its own history); and ConfirmDialog before a deletion.
use gpui::{
    AnyElement, App, Bounds, Context, Corner, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Pixels, Point, SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window, div, prelude::*, px, relative,
};

use crate::chat::model::GatewayMessage;
use crate::chat::recent_emoji::{emoji_used, quick_reactions, recent_emoji};
use crate::i18n::{t, tv};
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{Theme, faces, radius, theme};
use crate::ui::{self, Size, Variant, menu};

pub const QUICK_REACTIONS: [&str; 3] = ["😂", "❤️", "👍"];
pub const MENU_REACTIONS: [&str; 5] = ["😀", "🙂", "🤭", "👍", "❤️"];

/// A message's More menu, where it was asked for.
pub struct MessageMenu {
    pub room: String,
    pub space: String,
    pub message: GatewayMessage,
    pub at: Point<Pixels>,
    /// Which of its corners sits at `at`: a right-click's top left at the pointer; the More button's under its start
    /// for one's own message and under its end for anyone else's (align start or end, 6 px below).
    pub corner: Corner,
    /// The author's submenu (a MemberMenu under their name), while it's open.
    pub author: Option<crate::chat::member_menu::MemberMenuState>,
    /// The list it was opened from, and the button of the row's bar when that was More (#316): what Esc gives the focus
    /// back to, as bits-ui's menu gives it to its trigger.
    pub from: Option<(gpui::EntityId, Option<usize>)>,
}

/// The message being edited, in its box.
pub struct Editing {
    pub room: String,
    pub id: String,
    pub input: Entity<crate::ui::message_box::MessageBox>,
    pub saving: bool,
    /// Why the API refused the edit, under the box.
    pub refused: Option<String>,
    /// What the box suggests for the text before its caret, listed under it.
    pub suggest: Option<crate::chat::composer::Suggest>,
}

/// What a confirmed action does, off the UI thread: Ok closes the dialog (with a toast to show, when it says one), Err
/// keeps it open with the error under the question.
pub type ConfirmRun = std::sync::Arc<dyn Fn() -> Result<Option<(String, crate::ui::toast::Kind)>, String> + Send + Sync>;

/// stores/confirm.svelte.ts's confirmAction: the question, its button, the button's label while the action runs.
pub struct Confirm {
    pub message: String,
    pub button: String,
    pub busy_label: String,
    pub run: ConfirmRun,
    /// The dialog's title: Confirm unless the action has its own (Delete room).
    pub title: Option<String>,
    pub busy: bool,
    pub error: Option<String>,
    /// What follows on the main thread once the action ran, whether it worked: what its answers change in the view.
    pub then: Option<ConfirmThen>,
}

pub type ConfirmThen = std::rc::Rc<dyn Fn(&mut AppView, bool, &mut Context<AppView>)>;

/// editable: the user's own message with text, which isn't a voice note, a sticker, a deferred answer or components.
pub fn editable(m: &GatewayMessage, mine: bool) -> bool {
    mine && !m.content.as_deref().unwrap_or("").trim().is_empty()
        && m.kind != crate::chat::model::kind::VOICE
        && !m.is_sticker()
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
    crate::chat::view::toggle_reaction(room, &m.id, emoji, None, mine, cx);
}

/// toggleReaction from a picker: a custom emoji (`<:id:>`) by its ID and name, any other by itself.
pub fn react(room: &str, m: &GatewayMessage, code: &str, cx: &mut App) {
    let st = &store(cx).read(cx).state;
    let me = st.me().map(str::to_string).unwrap_or_default();
    let custom = code.strip_prefix("<:").and_then(|r| r.strip_suffix(":>")).map(str::to_string);
    let name = match &custom {
        Some(id) => crate::chat::emoji_data::custom_emojis(st).into_iter().find(|e| &e.id == id).map(|e| e.name).unwrap_or_default(),
        None => code.to_string(),
    };
    let key = custom.clone().unwrap_or_else(|| code.to_string());
    let mine = m.reactions.as_ref().is_some_and(|rs| rs.iter().any(|r| r.key() == key && r.users.iter().any(|u| *u == me)));
    crate::chat::view::toggle_reaction(room, &m.id, &name, custom.as_deref(), mine, cx);
}

/// Where the hover bar sits: over a flat row's top right corner, or beside a bubble (left of one's own), its middle level
/// with the bubble's, with the time of a bubble that isn't its group's last.
#[derive(Clone)]
pub enum BarPlace {
    Flat,
    Beside { mine: bool, time: Option<String> },
}

/// canDeleteNotices: a room's Manage Messages; in a conversation, a group's owner, or either member of a DM.
pub fn can_delete_notices(room: &str, space: &str, st: &crate::store::state::State) -> bool {
    match st.conversations.iter().find(|c| c.id == room) {
        Some(c) => c.kind != 2 || st.me() == Some(c.owner_id.as_str()),
        None => st.space(space).and_then(|sp| sp.rooms.iter().find(|r| r.id == room).map(|r| crate::permissions::has_permission(sp, r, crate::permissions::flag::MANAGE_MESSAGES))).unwrap_or(false),
    }
}

/// noticeMenuOf: what a notice's row offers (lib/context-menus.ts): a pin's message and the pins, a call's call button
/// as the call history's, and Delete for whoever may.
pub fn notice_menu_of(room: &str, space: &str, m: &GatewayMessage, st: &crate::store::state::State) -> Option<crate::chat::context_menus::NoticeMenu> {
    let call_back = st.conversations.iter().any(|c| c.id == room).then(|| crate::chat::calls::call_back_action(room, &st.conversations_with_calls, &st.own_calls_ringing, st.active_call.as_ref())).flatten();
    crate::chat::context_menus::notice_menu(m, can_delete_notices(room, space, st), call_back)
}

/// pickMenu: a right-click on a message opens its menu at the pointer (a link's, a picture's or a video's takes the
/// default menu first). A message being sent has none; one that failed has Retry, Copy text and Dismiss, and a notice
/// what its row offers (#445). The port shows no bot's ephemeral message.
pub fn row_menu(room: &str, space: &str, m: &GatewayMessage, failed: bool, from: Option<gpui::EntityId>, view: &WeakEntity<AppView>) -> Option<impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static> {
    if (m.is_pending() && !failed) || m.is_ephemeral() {
        return None;
    }
    let (view, room, space, msg) = (view.clone(), room.to_string(), space.to_string(), m.clone());
    Some(move |ev: &gpui::MouseDownEvent, _: &mut Window, cx: &mut App| {
        if msg.is_notice() && notice_menu_of(&room, &space, &msg, &store(cx).read(cx).state).is_none() {
            return;
        }
        cx.stop_propagation();
        let (room, space, message, at) = (room.clone(), space.clone(), msg.clone(), ev.position);
        let _ = view.update(cx, |this, cx| {
            this.context_menu = None;
            this.member_menu = None;
            this.default_menu = None;
            this.sidebar_menu = None;
            this.message_menu = Some(MessageMenu { room, space, message, at, corner: Corner::TopLeft, author: None, from: from.map(|r| (r, None)) });
            cx.notify();
        });
    })
}

/// Whether a message's row has the bar: none on a notice, a message still sending (or that failed) or one only the user
/// sees.
pub fn has_bar(m: &GatewayMessage) -> bool {
    !m.is_notice() && !m.is_pending() && !m.is_ephemeral()
}

/// A button of the hover bar.
#[derive(Clone, Debug, PartialEq)]
pub enum BarButton {
    React(String),
    Add,
    Reply,
    Edit,
    More,
}

/// The bar's buttons in their order, which Tab follows (#316): the quick reactions, Add reaction, Reply, Edit for the
/// user's own text, and More.
pub fn bar_buttons(m: &GatewayMessage, mine: bool) -> Vec<BarButton> {
    let mut buttons: Vec<BarButton> = quick_reactions(&QUICK_REACTIONS, &recent_emoji()).into_iter().map(BarButton::React).collect();
    buttons.extend([BarButton::Add, BarButton::Reply]);
    if editable(m, mine) {
        buttons.push(BarButton::Edit);
    }
    buttons.push(BarButton::More);
    buttons
}

/// The More menu under its button: its start under the button's for one's own message, its end under the button's for
/// anyone else's, 6 px below. `from` is the list and the button's place in the bar, which Esc gives the focus back to.
pub fn more_menu(room: &str, space: &str, m: &GatewayMessage, mine: bool, button: Bounds<Pixels>, from: Option<(gpui::EntityId, usize)>) -> MessageMenu {
    let (at, corner) = if mine { (button.bottom_left(), Corner::TopLeft) } else { (button.bottom_right(), Corner::TopRight) };
    MessageMenu { room: room.to_string(), space: space.to_string(), message: m.clone(), at: at + gpui::point(px(0.), px(6.)), corner, author: None, from: from.map(|(r, i)| (r, Some(i))) }
}

/// The hover bar. Its row's place in its list (`focus`, #316) is where what a button opens gives the focus back; on the
/// list's tab stop the bar says where its buttons were drawn, for the keys, and rings the one the keyboard is on.
#[allow(clippy::too_many_arguments)]
pub fn hover_bar(room: &str, space: &str, m: &GatewayMessage, mine: bool, place: BarPlace, focus: Option<&crate::chat::view::RowFocus>, view: &WeakEntity<AppView>, th: &Theme, cx: &mut App) -> AnyElement {
    let mut bar = div().absolute();
    bar = match &place {
        BarPlace::Flat => bar.top(px(-16.)).right(px(14.)),
        BarPlace::Beside { mine: true, .. } => bar.top(gpui::relative(0.5)).mt(px(-17.)).right(gpui::relative(1.)).mr(px(8.)).flex_row_reverse(),
        BarPlace::Beside { mine: false, .. } => bar.top(gpui::relative(0.5)).mt(px(-17.)).left(gpui::relative(1.)).ml(px(8.)),
    };
    if let BarPlace::Beside { time: Some(time), .. } = &place {
        bar = bar
            .child(div().px(px(6.)).text_size(px(11.)).line_height(px(11.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(time.clone()))
            .child(div().mx(px(3.)).h(px(18.)).w(px(1.)).bg(th.c.line));
    }
    let mut bar = bar
        .flex()
        .items_center()
        .gap(px(1.))
        .p(px(3.))
        .rounded(px(12.))
        .bg(th.c.glass_strong)
        .shadow(th.shadow.float.clone())
        .child(ui::ring(1., th.c.glass_edge, px(12.)).top_0().left_0().right_0().bottom_0());
    // Where each button was drawn: the stop's into its list's record, any other bar's its own, for More's menu.
    let keys = focus.filter(|f| f.stop);
    let drawn = keys.map(|k| k.drawn.clone()).unwrap_or_default();
    let ring_on = keys.filter(|k| k.keyed).and_then(|k| k.on);
    let region = focus.map(|f| f.region);
    for (i, button) in bar_buttons(m, mine).into_iter().enumerate() {
        let press = {
            let (view, room, space, msg, button, from) = (view.clone(), room.to_string(), space.to_string(), m.clone(), button.clone(), region.map(|r| (r, i)));
            move |at: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
                let _ = view.update(cx, |this, cx| this.press_bar(&button, at, &room, &space, &msg, mine, from, window, cx));
            }
        };
        let at = |ev: &gpui::ClickEvent| Bounds::new(ev.position(), gpui::Size::default());
        let el = match &button {
            BarButton::React(emoji) => {
                let hover = th.c.hover;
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
                    .on_click(move |ev, window, cx| press(at(ev), window, cx))
                    .child(crate::ui::twemoji::emoji_element(emoji, 18.))
                    .into_any_element()
            }
            BarButton::Add => ui::icon_button(SharedString::from(format!("react-add-{}", m.id)), "smile-plus", Size::Sm, false, false, move |ev, window, cx| press(at(ev), window, cx), cx)
                .tooltip(ui::tooltip::tip(t("chat_reaction_add"), None))
                .into_any_element(),
            BarButton::Reply => ui::icon_button(SharedString::from(format!("reply-{}", m.id)), "reply", Size::Sm, false, false, move |ev, window, cx| press(at(ev), window, cx), cx)
                .tooltip(ui::tooltip::tip(t("chat_reply"), None))
                .into_any_element(),
            BarButton::Edit => ui::icon_button(SharedString::from(format!("edit-{}", m.id)), "pencil", Size::Sm, false, false, move |ev, window, cx| press(at(ev), window, cx), cx)
                .tooltip(ui::tooltip::tip(t("chat_edit_message"), None))
                .into_any_element(),
            BarButton::More => {
                let drawn = drawn.clone();
                ui::icon_button(SharedString::from(format!("more-{}", m.id)), "ellipsis", Size::Sm, false, false, |_, _, _| {}, cx)
                    .tooltip(ui::tooltip::tip(t("chat_message_more"), None))
                    .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        let button = drawn.borrow().bar.get(i).copied().unwrap_or_default();
                        press(button, window, cx);
                    })
                    .into_any_element()
            }
        };
        if button == BarButton::Add {
            bar = bar.child(div().mx(px(3.)).h(px(18.)).w(px(1.)).bg(th.c.line));
        }
        let (drawn, id) = (drawn.clone(), m.id.clone());
        bar = bar.child(
            div()
                .relative()
                .child(
                    gpui::canvas(
                        move |at, _, _| {
                            let mut d = drawn.borrow_mut();
                            d.bar_of = id;
                            if d.bar.len() <= i {
                                d.bar.resize(i + 1, Bounds::default());
                            }
                            d.bar[i] = at;
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
                .child(el)
                .when(ring_on == Some(i), |d| d.child(ui::focus_ring(px(8.), th.c.accent))),
        );
    }
    bar.into_any_element()
}

/// The inline editor in the message's place: its box on the card, the keys' hint, Discard and Save.
pub fn editor(e: &Editing, view: &WeakEntity<AppView>, th: &Theme, cx: &App) -> AnyElement {
    let (v2, v3) = (view.clone(), view.clone());
    let (discard_room, save_room) = (e.room.clone(), e.room.clone());
    // The edit's suggestions, under its box (InlineMessageEditor's list), each pick in place of its query.
    let suggestions = e.suggest.as_ref().filter(|s| !s.items.is_empty()).map(|s| {
        let mut list = div().id("edit-suggest").max_h(px(224.)).overflow_y_scroll().p(px(6.)).rounded(radius::PANEL).bg(th.c.bg).border_1().border_color(th.c.line);
        for (i, item) in s.items.iter().enumerate() {
            let lit = i == s.selected;
            let (v, room) = (view.clone(), e.room.clone());
            let mut row = div()
                .id(SharedString::from(format!("edit-sug-{i}")))
                .min_h(px(32.))
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .py(px(6.))
                .rounded(radius::TILE)
                .cursor_pointer()
                .when(lit, |d| d.bg(th.c.accent_tint))
                .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    let _ = v.update(cx, |this, cx| this.pick_edit_suggestion(&room, Some(i), cx));
                });
            row = match item {
                crate::chat::composer::Item::Member { name, username, avatar: a, .. } => row
                    .child(crate::ui::avatar::avatar(SharedString::from(format!("edit-av-{name}")), a.clone(), name, 22.))
                    .child(div().min_w_0().flex_1().truncate().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(name.clone()))
                    .when(username != name, |d| d.child(div().flex_none().text_size(px(12.)).text_color(th.c.ink2).child(format!("@{username}")))),
                crate::chat::composer::Item::Room { name, .. } => row
                    .child(div().flex_none().text_size(px(13.)).text_color(th.c.ink2).child("#"))
                    .child(div().min_w_0().flex_1().truncate().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(name.clone())),
                crate::chat::composer::Item::Emoji { text, name, attachment } => row
                    .child(match attachment {
                        Some(att) => crate::ui::picture::picture(format!("{}/attachments/{att}", crate::common::host_url()), 20., 20., gpui::ObjectFit::Contain).size(px(20.)).into_any_element(),
                        None => crate::ui::twemoji::emoji_element(&text, 20.),
                    })
                    .child(div().min_w_0().flex_1().truncate().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(name.clone())),
            };
            list = list.child(row);
        }
        list
    });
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
        .child(div().min_h(px(56.)).px(px(4.)).py(px(4.)).font_family(faces::CONTENT).text_size(px(16.)).line_height(relative(1.45)).text_color(th.c.ink).child(e.input.clone()))
        .children(e.refused.clone().map(|r| div().px(px(4.)).text_size(px(12.)).text_color(th.c.danger).child(r)))
        .children(suggestions)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(div().min_w_0().flex_1().truncate().px(px(4.)).text_size(px(11.)).text_color(th.c.ink2).child(if e.saving { t("chat_edit_saving") } else { t("chat_edit_keys") }))
                .child(ui::icon_button("edit-discard", "x", Size::Sm, false, e.saving, move |_, _, cx| {
                    let _ = v2.update(cx, |this, cx| {
                        this.editing.remove(&discard_room);
                        cx.notify();
                    });
                }, cx).tooltip(ui::tooltip::tip(t("chat_edit_discard"), None)))
                .child(
                    ui::button("edit-save", t("chat_edit_save"), Variant::Primary, Size::Sm, e.saving, cx)
                        .flex_row_reverse()
                        .child(ui::lucide("check", 14., th.c.on_accent))
                        .on_click(move |_, _, cx| {
                            let _ = v3.update(cx, |this, cx| this.save_edit(&save_room, cx));
                        }),
                ),
        )
        .into_any_element()
}

impl AppView {
    /// A press on a button of the bar, by the pointer or the keys (#316): `at` is the pointer's place, or the button's
    /// bounds for the keys; `from` is the list and the button's place in the bar, which what it opens gives the focus back
    /// to as it closes.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn press_bar(&mut self, button: &BarButton, at: Bounds<Pixels>, room: &str, space: &str, m: &GatewayMessage, mine: bool, from: Option<(gpui::EntityId, usize)>, window: &mut Window, cx: &mut Context<Self>) {
        match button {
            BarButton::React(emoji) => quick_react(room, m, emoji, cx),
            BarButton::Add => {
                let at = at.center();
                self.open_picker(crate::chat::picker::Target::Reaction { room: room.to_string(), message: m.id.clone(), from }, crate::chat::picker::Tab::Emoji, gpui::point(at.x + px(14.), at.y - px(20.)), window, cx);
            }
            BarButton::Reply => self.start_reply(room, &m.id, window, cx),
            BarButton::Edit => self.start_edit(room, m, window, cx),
            BarButton::More => {
                self.message_menu = Some(more_menu(room, space, m, mine, at, from));
                cx.notify();
            }
        }
    }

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
        use crate::ui::message_box::{MenuKey, MessageBox, MessageBoxEvent};
        // Its formatting keys write Markdown, as the message box's do (#731).
        let input = cx.new(|cx| {
            let mut b = MessageBox::new(cx, t("chat_edit_placeholder"));
            b.formatting = true;
            b
        });
        let names = crate::chat::view::chip_names(room, &store(cx).read(cx).state);
        input.update(cx, |i, cx| {
            i.set_names(names, cx);
            i.set_text(m.content.clone().unwrap_or_default(), cx);
            // What Ctrl+Z goes back through, from the text the box opens with, its caret at the end (#731).
            i.keep_own_history();
        });
        // Its keys act on its own chat's edit, whatever edits other chats have open (#325).
        let chat = room.to_string();
        cx.subscribe_in(&input, window, move |this, input, ev: &MessageBoxEvent, _, cx| match ev {
            MessageBoxEvent::Submitted => this.save_edit(&chat, cx),
            // Escape discards the edit; with its suggestions open, it closes them first.
            MessageBoxEvent::Escape => {
                this.editing.remove(&chat);
                cx.notify();
            }
            // Typing looks for suggestions at the caret; a formatting key, a suggestion picked, an undo or a redo closes
            // them (#731).
            MessageBoxEvent::Changed if input.read(cx).typed_last() => this.refresh_edit_suggestion(&chat, cx),
            MessageBoxEvent::Changed => {
                if let Some(e) = this.editing.get_mut(&chat) {
                    e.suggest = None;
                    e.input.update(cx, |i, _| i.menu_open = false);
                }
                cx.notify();
            }
            MessageBoxEvent::MenuKey(key) => match key {
                MenuKey::Up | MenuKey::Down => {
                    if let Some(s) = this.editing.get_mut(&chat).and_then(|e| e.suggest.as_mut()) {
                        let n = s.items.len().max(1);
                        s.selected = if *key == MenuKey::Up { (s.selected + n - 1) % n } else { (s.selected + 1) % n };
                        cx.notify();
                    }
                }
                MenuKey::Pick => this.pick_edit_suggestion(&chat, None, cx),
                MenuKey::Close => {
                    if let Some(e) = this.editing.get_mut(&chat) {
                        e.suggest = None;
                        e.input.update(cx, |i, _| i.menu_open = false);
                    }
                    cx.notify();
                }
            },
            _ => {}
        })
        .detach();
        gpui::Focusable::focus_handle(input.read(cx), cx).focus(window);
        self.editing.insert(room.to_string(), Editing { room: room.to_string(), id: m.id.clone(), input, saving: false, refused: None, suggest: None });
        self.message_menu = None;
        cx.notify();
    }

    fn refresh_edit_suggestion(&mut self, chat: &str, cx: &mut Context<Self>) {
        let Some(e) = self.editing.get(chat) else { return };
        let before = e.input.read(cx).before_caret().to_string();
        let st = &store(cx).read(cx).state;
        let space = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == e.room)).cloned();
        let (members, rooms) = match space.as_ref() {
            Some(sp) => (crate::chat::members::space_members(sp, st), crate::permissions::mentionable_rooms(sp).into_iter().map(|r| (r.id.clone(), r.name.clone(), r.kind == 2)).collect::<Vec<_>>()),
            None => (vec![], vec![]),
        };
        let emojis = crate::chat::emoji_data::custom_emojis(st);
        let next = crate::chat::composer::compute(&before, &members, &rooms, &emojis, space.as_ref().map(|s| s.id.as_str()));
        let open = next.as_ref().is_some_and(|s| !s.items.is_empty());
        let e = self.editing.get_mut(chat).expect("read above");
        e.suggest = next;
        e.input.update(cx, |i, _| i.menu_open = open);
        cx.notify();
    }

    fn pick_edit_suggestion(&mut self, chat: &str, index: Option<usize>, cx: &mut Context<Self>) {
        let Some(e) = self.editing.get_mut(chat) else { return };
        let Some(s) = e.suggest.take() else { return };
        let Some(item) = s.items.get(index.unwrap_or(s.selected)).cloned() else { return };
        if let crate::chat::composer::Item::Emoji { text, .. } = &item {
            crate::chat::recent_emoji::emoji_used(text);
        }
        let input = e.input.clone();
        let caret = input.read(cx).caret();
        input.update(cx, |i, cx| {
            i.menu_open = false;
            i.replace_range(s.start..caret, &crate::chat::composer::insertion(&item), cx);
        });
        cx.notify();
    }

    /// saveEdit: the chat's edit goes when its text changed; an unchanged or emptied one closes the editor.
    pub(crate) fn save_edit(&mut self, chat: &str, cx: &mut Context<Self>) {
        let Some(e) = self.editing.get(chat) else { return };
        let text = e.input.read(cx).text().trim().to_string();
        let (room, id) = (e.room.clone(), e.id.clone());
        let before = store(cx).read(cx).state.room_messages.get(&room).and_then(|l| l.messages.iter().find(|m| m.id == id)).and_then(|m| m.content.clone()).unwrap_or_default();
        if text.is_empty() || text == before.trim() {
            self.editing.remove(&room);
            cx.notify();
            return;
        }
        // A conversation's edit: this device's database shows it at once and the engine sends it, after the person's yes
        // where a verified contact's key changed; a no or a refusal keeps the edit box and what was typed in it.
        if store(cx).read(cx).is_conversation(&room) {
            let (conv, message, edited) = (room.clone(), id.clone(), room.clone());
            return self.ask_before_send(&room, Box::new(move |_, cx| {
                cx.spawn(async move |this, cx| {
                    let res = cx.background_spawn(async move { crate::e2e::app::change_message(&conv, &message, Some(text)) }).await;
                    let _ = this.update(cx, |this, cx| {
                        match res {
                            Ok(()) => {
                                this.editing.remove(&edited);
                            }
                            Err(words) => this.toast(words, crate::ui::toast::Kind::Error, cx),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }), cx);
        }
        // A room's edit goes and the box closes at once (updateMessage, not awaited); its MESSAGE_UPDATE brings it.
        self.editing.remove(&room);
        cx.notify();
        cx.background_spawn(async move {
            let path = format!("/api/rooms/{room}/messages/{id}");
            let body = serde_json::json!({ "content": text });
            if let Err(err) = crate::api::request("PATCH", &path, Some(&body), crate::api::ANSWER_MS) {
                log::warn!("[edit] {}", crate::api::api_error(&err, "edit failed"));
            }
        })
        .detach();
    }

    /// copyText: the message's whole text, as it is written: its content, or its text displays' when components are
    /// all of it (messageText).
    pub(crate) fn copy_text(&mut self, m: &GatewayMessage, cx: &mut Context<Self>) {
        let text = m.text();
        if !text.is_empty() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
        self.message_menu = None;
        cx.notify();
    }

    /// copyLink: the message's link, a room's in its Space or a conversation's (duvetLinkUrl of messageIn).
    fn copy_link(&mut self, space: &str, room: &str, m: &GatewayMessage, cx: &mut Context<Self>) {
        let link = crate::chat::context_menus::message_in(space, room, &m.id);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(crate::chat::context_menus::message_link_url(&link)));
        self.message_menu = None;
        cx.notify();
    }

    fn toggle_pin(&mut self, room: &str, m: &GatewayMessage, cx: &mut Context<Self>) {
        let pin = m.pinned_at.is_none();
        let path = format!("{}/pins/{}", store(cx).read(cx).chat_base(room), m.id);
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
    pub(crate) fn message_menu_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu_state = self.message_menu.as_ref()?;
        let th = theme(cx).clone();
        let m = menu_state.message.clone();
        let (room, space, at, corner) = (menu_state.room.clone(), menu_state.space.clone(), menu_state.at, menu_state.corner);
        let author_open = menu_state.author.is_some();
        let st = store(cx).read(cx).state.clone();
        let me = st.me().map(str::to_string).unwrap_or_default();
        let mine = m.author() == me;
        let mut items: Vec<AnyElement> = vec![];
        if m.is_notice() {
            // What its row offers: a pin's message and the pins, a call's Call or Join, and Delete for whoever may.
            let Some(notice) = notice_menu_of(&room, &space, &m, &st) else {
                self.message_menu = None;
                return None;
            };
            if notice.jump {
                let (r, target) = (room.clone(), m.referenced_message.as_ref().and_then(|x| x.message_id.clone()).unwrap_or_default());
                items.push(menu::menu_item("msg-jump", Some("message-square-share"), t("chat_jump_to_message"), None, false, false, cx.listener(move |this, _, _, cx| {
                    this.message_menu = None;
                    let (r, target) = (r.clone(), target.clone());
                    store(cx).update(cx, |s, cx| s.jump_to(&r, &target, cx));
                    cx.notify();
                }), cx));
            }
            if notice.pins {
                let r = room.clone();
                items.push(menu::menu_item("msg-pins", Some("pin"), t("chat_pins_title"), None, false, false, cx.listener(move |this, _, _, cx| {
                    this.message_menu = None;
                    this.open_pins(&r, gpui::point(at.x + px(180.), at.y), cx);
                }), cx));
            }
            if let Some(call) = notice.call {
                let r = room.clone();
                items.push(menu::menu_item("msg-call", Some("phone"), t(if call == crate::chat::calls::CallBack::Join { "call_history_join_tip" } else { "call_history_call_tip" }), None, false, false, cx.listener(move |this, _, _, cx| {
                    this.message_menu = None;
                    this.call_back(&r, cx);
                    cx.notify();
                }), cx));
            }
            if notice.delete {
                if !items.is_empty() {
                    items.push(menu::menu_separator(cx));
                }
                let (r, id) = (room.clone(), m.id.clone());
                items.push(menu::menu_item("msg-delete", Some("trash-2"), t("chat_delete_message"), None, true, false, cx.listener(move |this, _, _, cx| this.ask_delete(&r, &id, cx)), cx));
            }
        } else if m.is_pending() {
            // One that didn't send: its bar's Retry and Dismiss, with Copy text. The port's rows carry no unsent note
            // (whose Dismiss alone takes them on), so Retry is always there, as their bar has it.
            let (r, id, view) = (room.clone(), m.id.clone(), cx.entity().downgrade());
            items.push(menu::menu_item("msg-retry", Some("rotate-ccw"), t("chat_message_retry"), None, false, false, cx.listener(move |this, _, _, cx| {
                this.message_menu = None;
                crate::chat::view::retry_message(&r, &id, &view, cx);
                cx.notify();
            }), cx));
            if !m.text().is_empty() {
                let msg = m.clone();
                items.push(menu::menu_item("msg-copy", Some("copy"), t("chat_copy_text"), None, false, false, cx.listener(move |this, _, _, cx| this.copy_text(&msg, cx)), cx));
            }
            let (r, id) = (room.clone(), m.id.clone());
            items.push(menu::menu_item("msg-dismiss", Some("x"), t("chat_message_dismiss"), None, false, false, cx.listener(move |this, _, _, cx| {
                this.message_menu = None;
                let (r, id) = (r.clone(), id.clone());
                store(cx).update(cx, |s, cx| s.dismiss_failed(&r, &id, cx));
                cx.notify();
            }), cx));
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
                        .child(crate::ui::twemoji::emoji_element(&emoji, 20.)),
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
                        this.open_picker(crate::chat::picker::Target::Reaction { room: r.clone(), message: id.clone(), from: None }, crate::chat::picker::Tab::Emoji, gpui::point(at.x + px(18.), at.y - px(18.)), window, cx);
                    }))
                    .child(ui::lucide("smile-plus", 18., th.c.ink2)),
            );
            items.push(row.into_any_element());
            let (r, id) = (room.clone(), m.id.clone());
            items.push(menu::menu_item("msg-reply", Some("reply"), t("chat_reply"), None, false, false, cx.listener(move |this, _, window, cx| this.start_reply(&r, &id, window, cx)), cx));
            let (r, msg) = (room.clone(), m.clone());
            items.push(menu::menu_item("msg-thread", Some("messages-square"), t("chat_thread_view"), None, false, false, cx.listener(move |this, _, window, cx| this.open_thread(&r, msg.clone(), window, cx)), cx));
            if !m.text().is_empty() {
                let msg = m.clone();
                items.push(menu::menu_item("msg-copy", Some("copy"), t("chat_copy_text"), None, false, false, cx.listener(move |this, _, _, cx| this.copy_text(&msg, cx)), cx));
            }
            let (s, r, msg) = (space.clone(), room.clone(), m.clone());
            items.push(menu::menu_item("msg-link", Some("link"), t("chat_copy_link"), None, false, false, cx.listener(move |this, _, _, cx| this.copy_link(&s, &r, &msg, cx)), cx));
            if m.reactions.as_ref().is_some_and(|r| !r.is_empty()) {
                let (r, id) = (room.clone(), m.id.clone());
                items.push(menu::menu_item("msg-reactions", Some("users"), t("chat_reactions"), None, false, false, cx.listener(move |this, _, _, cx| this.show_reactors(&r, &id, None, true, cx)), cx));
            }
            if editable(&m, mine) {
                let (r, msg) = (room.clone(), m.clone());
                items.push(menu::menu_item("msg-edit", Some("pencil"), t("chat_edit_message"), None, false, false, cx.listener(move |this, _, window, cx| this.start_edit(&r, &msg, window, cx)), cx));
            }
            let sp = st.space(&space).cloned();
            let can = |f: u32| {
                sp.as_ref().is_some_and(|s| s.rooms.iter().find(|x| x.id == room).is_some_and(|rm| crate::permissions::has_permission(s, rm, f)))
            };
            // canPin: in a conversation every member; in a room, Pin Messages.
            let in_conversation = st.conversations.iter().any(|c| c.id == room);
            if in_conversation || can(crate::permissions::flag::PIN_MESSAGES) {
                let (r, msg) = (room.clone(), m.clone());
                let pinned = m.pinned_at.is_some();
                items.push(menu::menu_item("msg-pin", Some(if pinned { "pin-off" } else { "pin" }), if pinned { t("chat_unpin") } else { t("chat_pin") }, None, false, false, cx.listener(move |this, _, _, cx| this.toggle_pin(&r, &msg, cx)), cx));
            }
            // Hovering any other item closes the author's submenu.
            let view = cx.entity().downgrade();
            items = items
                .into_iter()
                .enumerate()
                .map(|(i, item)| {
                    let view = view.clone();
                    div()
                        .id(SharedString::from(format!("msg-item-{i}")))
                        .w_full()
                        .on_hover(move |on, _, cx| {
                            if *on {
                                let _ = view.update(cx, |this, cx| {
                                    if let Some(menu) = this.message_menu.as_mut().filter(|m| m.author.is_some()) {
                                        menu.author = None;
                                        cx.notify();
                                    }
                                });
                            }
                        })
                        .child(item)
                        .into_any_element()
                })
                .collect();
            // The author's menu (MemberMenu) under their name; a webhook has none.
            if m.webhook_id.is_none() {
                let (name, _, is_bot) = crate::chat::view::author_of(&m, sp.as_ref());
                let open = author_open;
                let left = f32::from(at.x) + 232. > f32::from(window.viewport_size().width);
                let panel = if open { self.member_items(crate::chat::member_menu::Holder::Author, left, window, cx) } else { vec![] };
                let author = m.author();
                let member_id = sp.as_ref().and_then(|s| s.members.iter().find(|x| x.user_id == author)).map(|x| x.id.clone());
                let person = crate::chat::member_menu::person_of(&author, member_id.as_deref(), &name, is_bot, sp.as_ref());
                let (sid, rid, view) = (space.clone(), room.clone(), view.clone());
                items.push(menu::sub_trigger("msg-author", Some("user"), name, open, left, panel, move |_, cx| {
                    let (person, sid, rid) = (person.clone(), sid.clone(), rid.clone());
                    let _ = view.update(cx, |this, cx| {
                        if let Some(menu) = this.message_menu.as_mut().filter(|m| m.author.is_none()) {
                            menu.author = Some(crate::chat::member_menu::MemberMenuState::new(person, Some(sid), Some(rid), at, true));
                            cx.notify();
                        }
                    });
                }, cx));
            }
            if mine || can(crate::permissions::flag::MANAGE_MESSAGES) {
                items.push(menu::menu_separator(cx));
                let (r, id) = (room.clone(), m.id.clone());
                items.push(menu::menu_item("msg-delete", Some("trash-2"), t("chat_delete_message"), None, true, false, cx.listener(move |this, _, _, cx| this.ask_delete(&r, &id, cx)), cx));
            }
        }
        let view = cx.entity().downgrade();
        Some(
            menu::menu_panel(at, corner, items, move |_, cx| {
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
        let path = format!("/api/rooms/{room}/messages/{id}");
        // A conversation's message goes by the engine's tombstone; a notice of the server's (a pin's, a call's) by its
        // route, which takes no tombstone.
        let st = store(cx).read(cx);
        let encrypted = st.is_conversation(room) && st.state.room_messages.get(room).and_then(|l| l.messages.iter().find(|m| m.id == id)).is_some_and(|m| m.seq.is_some());
        let conv_path = format!("/api/users/@me/conversations/{room}/messages/{id}");
        let conversation = st.is_conversation(room);
        let (conv, message) = (room.to_string(), id.to_string());
        let run: ConfirmRun = std::sync::Arc::new(move || {
            if encrypted {
                return crate::e2e::app::change_message(&conv, &message, None).map(|_| None);
            }
            let path = if conversation { &conv_path } else { &path };
            crate::api::request("DELETE", path, None, crate::api::ANSWER_MS).map(|_| None).map_err(|e| crate::api::api_error(&e, &t("dialog_error_fallback")))
        });
        self.confirm_action(t("chat_delete_confirm"), t("chat_delete_confirm_button"), t("chat_delete_busy"), run, cx);
    }

    /// confirmAction: asks, then runs `run` on the confirm button.
    pub(crate) fn confirm_action(&mut self, message: String, button: String, busy_label: String, run: ConfirmRun, cx: &mut Context<Self>) {
        self.confirm = Some(Confirm { message, button, busy_label, run, title: None, busy: false, error: None, then: None });
        cx.notify();
    }

    fn run_confirmed(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.confirm.as_mut() else { return };
        if c.busy {
            return;
        }
        c.busy = true;
        c.error = None;
        let run = c.run.clone();
        let then = c.then.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { run() }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(then) = then {
                    then(this, res.is_ok(), cx);
                }
                match res {
                    Ok(note) => {
                        this.confirm = None;
                        if let Some((message, kind)) = note {
                            this.toast(message, kind, cx);
                        }
                    }
                    Err(e) => {
                        if let Some(c) = this.confirm.as_mut() {
                            c.busy = false;
                            c.error = Some(e);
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
        let mut body = vec![div().font_family(faces::CONTENT).text_size(px(13.5)).line_height(relative(1.4)).text_color(th.c.ink).child(c.message.clone()).into_any_element()];
        if let Some(err) = c.error.clone() {
            body.push(div().text_size(px(13.)).text_color(th.c.danger).child(err).into_any_element());
        }
        let cancel = ui::button("confirm-cancel", t("dialog_cancel"), Variant::Quiet, Size::Md, busy, cx).on_click(cx.listener(|this, _, _, cx| {
            if this.confirm.as_ref().is_some_and(|c| !c.busy) {
                this.confirm = None;
                cx.notify();
            }
        }));
        let go = ui::button("confirm-go", if busy { c.busy_label.clone() } else { c.button.clone() }, Variant::Danger, Size::Md, busy, cx).min_w(px(80.)).on_click(cx.listener(|this, _, _, cx| this.run_confirmed(cx)));
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts { title: c.title.clone().unwrap_or_else(|| t("dialog_confirm_title")).into(), description: None, body, foot: vec![div().flex_1().into_any_element(), cancel.into_any_element(), go.into_any_element()], width: 400., lead: None, close_outside: true },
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
