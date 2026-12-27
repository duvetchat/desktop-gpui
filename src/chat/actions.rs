//! What a message's row offers (MessageList's hoverBar and messageItems): three quick reactions, Add reaction, Reply,
//! Edit for the user's own and More, whose menu has five quick reactions, Reply, Copy text, Copy link, Edit, Pin or
//! Unpin and Delete; InlineMessageEditor (Enter saves, Escape discards, a formatting key writes Markdown, Ctrl+Z goes
//! back through its own history); and ConfirmDialog before a deletion.
use gpui::{
    AnyElement, App, Bounds, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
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
    /// Where its panel opens: a right-click's at the pointer; the More button's under it, its start under the button's
    /// for one's own message and its end for anyone else's (align start or end, 6 px below), above it where there's no
    /// room below.
    pub anchor: ui::floating::Anchor,
    /// The author's submenu (a MemberMenu under their name), while it's open.
    pub author: Option<crate::chat::member_menu::MemberMenuState>,
    /// The list it was opened from, and the button of the row's bar when that was More (#316): what Esc gives the focus
    /// back to, as bits-ui's menu gives it to its trigger.
    pub from: Option<(gpui::EntityId, Option<usize>)>,
    /// Its row of reactions, ranked as it opens and kept while it's open (#332).
    pub reactions: Option<Vec<String>>,
}

/// The message being edited, in its box.
pub struct Editing {
    pub room: String,
    pub id: String,
    pub input: Entity<crate::ui::message_box::MessageBox>,
    /// What its saves hold of it: one waiting, the words the last one was refused with, whether the chat keeps it.
    pub hold: EditHold,
    /// What the box suggests for the text before its caret, listed under it.
    pub suggest: Option<crate::chat::composer::Suggest>,
}

/// A save's hold on its edit (lib/edit-box.svelte.ts's EditBox, #326): one save at a time, the box taking nothing more
/// until its answer; and from its first save on, the chat keeps the edit, through a refusal or the person's no, until a
/// change is taken or the person closes it.
#[derive(Debug, Default, PartialEq)]
pub struct EditHold {
    /// A save waits for its answer: the person's yes asked first, then the engine's word.
    pub saving: bool,
    /// The words the last save was refused with, said at the message.
    pub refused: Option<String>,
    /// The chat keeps the edit from its first save (keptIn): leaving the chat doesn't end it.
    pub kept: bool,
}

/// What a save's answer said (Saved): the change taken, refused with its words, or the person's no to what was asked
/// first.
#[derive(Debug, PartialEq)]
pub enum Said {
    Taken,
    Refused(String),
    No,
}

impl EditHold {
    /// save: whether a save goes, which none does while another waits; the chat keeps the edit from then on.
    pub fn save(&mut self) -> bool {
        if self.saving {
            return false;
        }
        self.saving = true;
        self.kept = true;
        true
    }

    /// The save's answer: whether it ends the edit, which only a change taken does. A refusal says why, the person's no
    /// says nothing, and either lets the box take typing again.
    pub fn answer(&mut self, said: Said) -> bool {
        self.saving = false;
        match said {
            Said::Taken => true,
            Said::Refused(words) => {
                self.refused = Some(words);
                false
            }
            Said::No => {
                self.refused = None;
                false
            }
        }
    }
}

/// editMessage's refusal: the chat's open edit (its message, and whether its save waits) gives way to the edit of `to`,
/// or to none, unless its save waits and `to` is another message.
pub fn gives_way(open: Option<(&str, bool)>, to: Option<&str>) -> bool {
    open.is_none_or(|(id, saving)| !saving || to == Some(id))
}

/// editRefusal: what an edit the engine didn't make says at its message, the view's words when its group differs. The
/// engine's refusal comes as its words (unsent_words), which name the members' change with these same ones.
fn edit_refusal(words: String) -> String {
    if words == t("e2e_members_changed") { words } else { t("e2e_edit_failed") }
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
    /// What follows the person's no: the dialog closed without its action, or put away for another question.
    pub no: Option<ConfirmNo>,
}

pub type ConfirmThen = std::rc::Rc<dyn Fn(&mut AppView, bool, &mut Context<AppView>)>;
pub type ConfirmNo = Box<dyn FnOnce(&mut AppView, &mut Context<AppView>)>;

/// editable: the user's own message with text, which isn't a voice note, a sticker, a deferred answer or components, nor
/// a forward, which stays as its original was (#375).
pub fn editable(m: &GatewayMessage, mine: bool) -> bool {
    mine && !m.content.as_deref().unwrap_or("").trim().is_empty()
        && m.kind != crate::chat::model::kind::VOICE
        && !m.is_sticker()
        && m.forwarded_from.is_none()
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
/// with the bubble's, with the time of a bubble that isn't its group's last; a notice's inside its box's right edge, its
/// middle level with the box's (#333).
#[derive(Clone)]
pub enum BarPlace {
    Flat,
    Beside { mine: bool, time: Option<String> },
    Notice,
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
/// default menu first). A message being sent has none; one that failed has Retry, Copy text and Dismiss, a bot's
/// ephemeral one Dismiss, and a notice what its row offers (#445).
pub fn row_menu(room: &str, space: &str, m: &GatewayMessage, failed: bool, from: Option<gpui::EntityId>, view: &WeakEntity<AppView>) -> Option<impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static> {
    if m.is_pending() && !failed {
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
            this.message_menu = Some(MessageMenu { room, space, message, at, anchor: ui::floating::Anchor::pointer(at), author: None, from: from.map(|r| (r, None)), reactions: None });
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
    /// The message to other chats (#375).
    Forward,
    Edit,
    More,
    /// A notice's one button, for whoever may delete it (#333).
    Delete,
}

/// The bar's buttons in their order, which Tab follows (#316): its quick reactions (`quick`, in the order the bar took as
/// it showed), Add reaction, Reply, Forward where it can go to other chats, Edit for the user's own text, and More.
pub fn bar_buttons(m: &GatewayMessage, mine: bool, quick: &[String]) -> Vec<BarButton> {
    let mut buttons: Vec<BarButton> = quick.iter().cloned().map(BarButton::React).collect();
    buttons.extend([BarButton::Add, BarButton::Reply]);
    if crate::chat::forward::can_forward(m) {
        buttons.push(BarButton::Forward);
    }
    if editable(m, mine) {
        buttons.push(BarButton::Edit);
    }
    buttons.push(BarButton::More);
    buttons
}

/// quickReactions(QUICK_REACTIONS, recentEmoji()): a bar's quick reactions, the recent emoji first, as a bar that shows
/// now ranks them (#332).
pub fn bar_reactions() -> Vec<String> {
    quick_reactions(&QUICK_REACTIONS, &recent_emoji())
}

/// The More menu under its button: its start under the button's for one's own message, its end under the button's for
/// anyone else's, 6 px below, or above it where there's no room below. `from` is the list and the button's place in the
/// bar, which Esc gives the focus back to.
pub fn more_menu(room: &str, space: &str, m: &GatewayMessage, mine: bool, button: Bounds<Pixels>, from: Option<(gpui::EntityId, usize)>) -> MessageMenu {
    let (at, align) = if mine { (button.bottom_left(), ui::floating::Align::Start) } else { (button.bottom_right(), ui::floating::Align::End) };
    let anchor = ui::floating::Anchor::new(button, ui::floating::Side::Bottom, align, px(6.));
    MessageMenu { room: room.to_string(), space: space.to_string(), message: m.clone(), at: at + gpui::point(px(0.), px(6.)), anchor, author: None, from: from.map(|(r, i)| (r, Some(i))), reactions: None }
}

/// moreMenuFor (#368): the message whose More menu is open in the list drawn in `region`, which its bar's More shows
/// picked: the menu More opened, by the pointer or the keys, and the one the keys open on the row, under More (rowKeys
/// sets moreMenuFor too); not a right-click's, nor the one the menu key opens on another button of the bar, which go by
/// the list's context menu. More menus alone are opened from a place in the bar.
pub fn more_menu_for(menu: Option<&MessageMenu>, region: gpui::EntityId) -> Option<&str> {
    menu.filter(|mm| matches!(mm.from, Some((r, Some(_))) if r == region)).map(|mm| mm.message.id.as_str())
}

/// The bar's own probe (#369), behind its buttons: the pointer on the bar is on its row wherever the bar hangs, as the
/// source's bar is its row's child. A flat row's bar hangs 16 px over the row above, which takes nothing of the pointer
/// there (BlockMouseExceptScroll: its hover, presses and tooltips; the list still scrolls); below them its own row's probe
/// says it, and the row keeps its hover fill and its presses. A bubble's bar and a notice's lie over their own row.
fn bar_probe(place: &BarPlace, focus: Option<&crate::chat::view::RowFocus>, id: &str) -> Option<gpui::Canvas<gpui::Hitbox>> {
    use crate::chat::view::hover_probe;
    // The bar's whole box, its border too: an absolute child is placed inside the border (#800).
    Some(match place {
        BarPlace::Flat => hover_probe(focus, id, gpui::HitboxBehavior::BlockMouseExceptScroll)?.inset(px(-1.)).h(px(16.)),
        _ => hover_probe(focus, id, gpui::HitboxBehavior::Normal)?.inset(px(-1.)),
    })
}

/// The hover bar, with its buttons as its row has them (`buttons`: its quick reactions in the order they took as it
/// showed, #332; a notice's Delete, #333). Its row's place in its list (`focus`, #316) is where what a button opens gives
/// the focus back; on the list's tab stop the bar says where its buttons were drawn, for the keys, and rings the one the
/// keyboard is on.
#[allow(clippy::too_many_arguments)]
pub fn hover_bar(room: &str, space: &str, m: &GatewayMessage, mine: bool, buttons: &[BarButton], place: BarPlace, focus: Option<&crate::chat::view::RowFocus>, view: &WeakEntity<AppView>, th: &Theme, cx: &mut App) -> AnyElement {
    let mut bar = div().absolute();
    bar = match &place {
        BarPlace::Flat => bar.top(px(-16.)).right(px(14.)),
        BarPlace::Beside { mine: true, .. } => bar.top(gpui::relative(0.5)).mt(px(-17.)).right(gpui::relative(1.)).mr(px(8.)).flex_row_reverse(),
        BarPlace::Beside { mine: false, .. } => bar.top(gpui::relative(0.5)).mt(px(-17.)).left(gpui::relative(1.)).ml(px(8.)),
        // top-1/2 right-1 -translate-y-1/2: the 32 px card of one button, 4 px in from the box's right edge.
        BarPlace::Notice => bar.top(gpui::relative(0.5)).mt(px(-16.)).right(px(4.)),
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
        // FLOATING_CARD (#808), its edge a border inside its box and its padding 1 px less (#800).
        .p(px(2.))
        .rounded(px(12.))
        .bg(th.c.card)
        .shadow(th.shadow.float.clone())
        .border_1()
        .border_color(th.c.line)
        .children(bar_probe(&place, focus, &m.id));
    // Where each button was drawn: the stop's into its list's record, any other bar's its own, for More's menu.
    let keys = focus.filter(|f| f.stop);
    let drawn = keys.map(|k| k.drawn.clone()).unwrap_or_default();
    let ring_on = keys.filter(|k| k.keyed).and_then(|k| k.on);
    let region = focus.map(|f| f.region);
    // active={moreMenuFor === message.id} (#368): More picked while the menu it opened is open.
    let more_open = focus.is_some_and(|f| f.more);
    for (i, button) in buttons.iter().cloned().enumerate() {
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
            // No stops of their own: the list walks its bar with its own keys, and the focus stays on the list (#316).
            BarButton::Add => ui::icon_button(SharedString::from(format!("react-add-{}", m.id)), "smile-plus", Size::Sm, false, false, move |ev, window, cx| press(at(ev), window, cx), cx)
                .skip(true)
                .tooltip(ui::tooltip::tip(t("chat_reaction_add"), None))
                .into_any_element(),
            BarButton::Reply => ui::icon_button(SharedString::from(format!("reply-{}", m.id)), "reply", Size::Sm, false, false, move |ev, window, cx| press(at(ev), window, cx), cx)
                .skip(true)
                .tooltip(ui::tooltip::tip(t("chat_reply"), None))
                .into_any_element(),
            BarButton::Forward => ui::icon_button(SharedString::from(format!("forward-{}", m.id)), "forward", Size::Sm, false, false, move |ev, window, cx| press(at(ev), window, cx), cx)
                .skip(true)
                .tooltip(ui::tooltip::tip(t("chat_forward"), None))
                .into_any_element(),
            BarButton::Edit => ui::icon_button(SharedString::from(format!("edit-{}", m.id)), "pencil", Size::Sm, false, false, move |ev, window, cx| press(at(ev), window, cx), cx)
                .skip(true)
                .tooltip(ui::tooltip::tip(t("chat_edit_message"), None))
                .into_any_element(),
            BarButton::More => {
                let drawn = drawn.clone();
                ui::icon_button(SharedString::from(format!("more-{}", m.id)), "ellipsis", Size::Sm, more_open, false, |_, _, _| {}, cx)
                    .skip(true)
                    .tooltip(ui::tooltip::tip(t("chat_message_more"), None))
                    .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        let button = drawn.borrow().bar.get(i).copied().unwrap_or_default();
                        press(button, window, cx);
                    })
                    .into_any_element()
            }
            BarButton::Delete => {
                // The bar's icon button with hover:text-duvet-danger: its glyph the danger's under the pointer.
                let (hover, ink, danger) = (th.c.hover, th.c.ink2, th.c.danger);
                ui::lit(div().id(SharedString::from(format!("delete-{}", m.id))))
                    .size(px(26.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .text_color(ink)
                    .cursor_pointer()
                    .lit_hover(move |s| s.bg(hover).text_color(danger))
                    .on_click(move |ev, window, cx| press(at(ev), window, cx))
                    .tooltip(ui::tooltip::tip(t("chat_delete_message"), None))
                    .child(ui::lit_lucide("trash-2", 14., ink, danger))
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
    // Its accent line is a border around its box, which is 1 px bigger on each side and pulled back by as much (-m-px),
    // with its corners 1 px rounder and its fill inside the border: the line and what's inside lie where they were with
    // the line a ring outside the box (#800). GPUI has no calc() for its 100% and 2 px: a wrapper takes the place's
    // width, 760 at most, and the box, a block in it, is that and 2 px more. The wrapper is stretched across the column,
    // not 100% wide, which taffy would measure at the column's width before its max-width (#437).
    let editor = div()
        .relative()
        .m(px(-1.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .p(px(8.))
        .rounded(px(17.))
        .border_1()
        .border_color(crate::theme::mix_alpha(th.c.accent, 0.35))
        .child(ui::padding_fill(th.c.card, px(16.)))
        .shadow(th.shadow.raised.clone())
        .child(div().min_h(px(56.)).px(px(4.)).py(px(4.)).font_family(faces::CONTENT).text_size(px(16.)).line_height(relative(1.45)).text_color(th.c.ink).child(e.input.clone()))
        .children(e.hold.refused.clone().map(|r| div().px(px(4.)).text_size(px(12.)).text_color(th.c.danger).child(r)))
        .children(suggestions)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(div().min_w_0().flex_1().truncate().px(px(4.)).text_size(px(11.)).text_color(th.c.ink2).child(if e.hold.saving { t("chat_edit_saving") } else { t("chat_edit_keys") }))
                .child(ui::icon_button("edit-discard", "x", Size::Sm, false, e.hold.saving, move |_, _, cx| {
                    let _ = v2.update(cx, |this, cx| {
                        this.close_edit(&discard_room, cx);
                    });
                }, cx).tooltip(ui::tooltip::tip(t("chat_edit_discard"), None)))
                .child(
                    ui::button("edit-save", t("chat_edit_save"), Variant::Primary, Size::Sm, e.hold.saving, cx)
                        .flex_row_reverse()
                        .child(ui::lucide("check", 14., th.c.on_accent))
                        .on_click(move |_, _, cx| {
                            let _ = v3.update(cx, |this, cx| this.save_edit(&save_room, cx));
                        }),
                ),
        );
    div()
        .map(|mut d| {
            d.style().align_self = Some(gpui::AlignItems::Stretch);
            d
        })
        .max_w(px(760.))
        .child(editor)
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
            BarButton::Forward => self.open_forward(room, space, m, cx),
            BarButton::Edit => self.start_edit(room, m, window, cx),
            BarButton::More => {
                self.message_menu = Some(more_menu(room, space, m, mine, at, from));
                cx.notify();
            }
            // As the menu's Delete: it asks first.
            BarButton::Delete => self.ask_delete(room, &m.id, cx),
        }
    }

    /// onReply: the box replies to the message, mentioning its author, and takes the focus. The box holds one thing at a
    /// time: the edit open in the chat ends first, unless its save waits (handleReply, #327).
    pub(crate) fn start_reply(&mut self, room: &str, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.close_edit(room, cx);
        if let Some(v) = self.room_views.get_mut(room) {
            v.reply = Some((id.to_string(), true));
            gpui::Focusable::focus_handle(v.input.read(cx), cx).focus(window);
        }
        self.message_menu = None;
        cx.notify();
    }

    /// startEdit: the message's text in the editor, its caret at the end. The message edited already keeps its box, and
    /// an edit whose save waits keeps its place until its answer (editMessage, #326).
    pub(crate) fn start_edit(&mut self, room: &str, m: &GatewayMessage, window: &mut Window, cx: &mut Context<Self>) {
        use crate::ui::message_box::{MenuKey, MessageBox, MessageBoxEvent};
        if self.editing.get(room).is_some_and(|e| e.id == m.id) || !self.edit_gives_way(room, Some(m.id.as_str())) {
            self.message_menu = None;
            cx.notify();
            return;
        }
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
            // Escape discards the edit, but not while its save waits; with its suggestions open, it closes them first.
            MessageBoxEvent::Escape => {
                this.close_edit(&chat, cx);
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
        self.editing.insert(room.to_string(), Editing { room: room.to_string(), id: m.id.clone(), input, hold: EditHold::default(), suggest: None });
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

    /// saveEdit: the chat's edit goes when its text changed; an unchanged or emptied one closes the editor. A save
    /// waiting for its answer takes no second one (#326).
    pub(crate) fn save_edit(&mut self, chat: &str, cx: &mut Context<Self>) {
        let Some(e) = self.editing.get_mut(chat) else { return };
        if !e.hold.save() {
            return;
        }
        let text = e.input.read(cx).text().trim().to_string();
        let (room, id) = (e.room.clone(), e.id.clone());
        let before = store(cx).read(cx).state.room_messages.get(&room).and_then(|l| l.messages.iter().find(|m| m.id == id)).and_then(|m| m.content.clone()).unwrap_or_default();
        if text.is_empty() || text == before.trim() {
            self.editing.remove(&room);
            cx.notify();
            return;
        }
        // A conversation's edit: this device's database shows it at once and the engine sends it, after the person's yes
        // where a verified contact's key changed. Until its answer the box holds (#326): its text read-only, Save and
        // Discard off, nothing but the answer closing it. A no or a refusal keeps the edit box and what was typed in it,
        // the refusal's words under it.
        if store(cx).read(cx).is_conversation(&room) {
            e.suggest = None;
            let input = e.input.clone();
            input.update(cx, |i, _| {
                i.read_only = true;
                i.menu_open = false;
            });
            let (conv, message, edited, held) = (room.clone(), id.clone(), room.clone(), input.clone());
            let no: ConfirmNo = Box::new(move |this, cx| this.edit_answered(&edited, &held, Said::No, cx));
            let (edited, held) = (room.clone(), input);
            return self.ask_before_send(&room, Box::new(move |_, cx| {
                cx.spawn(async move |this, cx| {
                    let res = cx.background_spawn(async move { crate::e2e::app::change_message(&conv, &message, Some(text)) }).await;
                    let _ = this.update(cx, |this, cx| {
                        let said = match res {
                            Ok(()) => Said::Taken,
                            Err(words) => Said::Refused(edit_refusal(words)),
                        };
                        this.edit_answered(&edited, &held, said, cx);
                    });
                })
                .detach();
            }), Some(no), cx);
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

    /// Whether the chat's open edit gives way to the edit of `to` (none: no edit), as editMessage asks (#326).
    pub(crate) fn edit_gives_way(&self, room: &str, to: Option<&str>) -> bool {
        gives_way(self.editing.get(room).map(|e| (e.id.as_str(), e.hold.saving)), to)
    }

    /// cancelEdit: the chat's open edit ends, unless its save waits for its answer (#326). Whether it could.
    pub(crate) fn close_edit(&mut self, room: &str, cx: &mut Context<Self>) -> bool {
        if !self.edit_gives_way(room, None) {
            return false;
        }
        if self.editing.remove(room).is_some() {
            cx.notify();
        }
        true
    }

    /// A save's answer, to its own edit alone (by its box), whichever edit its chat has open by now (#326): a change
    /// taken ends it; a refusal or the person's no keeps it with what was typed, its box taking typing again.
    fn edit_answered(&mut self, room: &str, input: &Entity<crate::ui::message_box::MessageBox>, said: Said, cx: &mut Context<Self>) {
        let Some(e) = self.editing.get_mut(room).filter(|e| e.input == *input) else { return };
        if e.hold.answer(said) {
            self.editing.remove(room);
        } else {
            e.input.update(cx, |i, _| i.read_only = false);
        }
        cx.notify();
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
        let (room, space, at, anchor) = (menu_state.room.clone(), menu_state.space.clone(), menu_state.at, menu_state.anchor);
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
        } else if m.is_ephemeral() {
            // A bot's message to this user alone: nothing of the room's applies to it, only its note's Dismiss.
            let (r, id) = (room.clone(), m.id.clone());
            items.push(menu::menu_item("msg-dismiss", Some("x"), t("chat_ephemeral_dismiss"), None, false, false, cx.listener(move |this, _, _, cx| {
                this.message_menu = None;
                let (r, id) = (r.clone(), id.clone());
                store(cx).update(cx, |s, cx| s.dismiss_ephemeral(&r, &id, cx));
                cx.notify();
            }), cx));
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
            // Its row of reactions, ranked as the menu opens and kept while it's open (#332).
            let reactions = self.message_menu.as_mut().map(|mm| mm.reactions.get_or_insert_with(|| quick_reactions(&MENU_REACTIONS, &recent_emoji())).clone()).unwrap_or_default();
            let mut row = div().mb(px(6.)).pb(px(6.)).px(px(2.)).pt(px(2.)).flex().items_center().gap(px(2.)).border_b_1().border_color(th.c.line);
            // Each a menu's item (DropdownMenu.Item), the keys' as the others' are, highlighted with the hover's fill.
            let hover = th.c.hover;
            for emoji in reactions {
                let (r, msg, e) = (room.clone(), m.clone(), emoji.clone());
                let react = div()
                    .id(SharedString::from(format!("menu-react-{emoji}")))
                    .size(px(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(10.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        quick_react(&r, &msg, &e, cx);
                        this.message_menu = None;
                        cx.notify();
                    }))
                    .child(crate::ui::twemoji::emoji_element(&emoji, 20.));
                row = row.child(menu::entry(react, "", hover));
            }
            let (r, id) = (room.clone(), m.id.clone());
            let more = div()
                .id("msg-more-reactions")
                .ml_auto()
                .size(px(36.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(10.))
                .cursor_pointer()
                .tooltip(ui::tooltip::tip(t("chat_reactions_more"), None))
                .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, window, cx| {
                    this.message_menu = None;
                    let at = ev.position();
                    this.open_picker(crate::chat::picker::Target::Reaction { room: r.clone(), message: id.clone(), from: None }, crate::chat::picker::Tab::Emoji, gpui::point(at.x + px(18.), at.y - px(18.)), window, cx);
                }))
                .child(ui::lucide("smile-plus", 18., th.c.ink2));
            row = row.child(menu::entry(more, "", hover));
            items.push(row.into_any_element());
            let (r, id) = (room.clone(), m.id.clone());
            items.push(menu::menu_item("msg-reply", Some("reply"), t("chat_reply"), None, false, false, cx.listener(move |this, _, window, cx| this.start_reply(&r, &id, window, cx)), cx));
            if crate::chat::forward::can_forward(&m) {
                let (r, s, msg) = (room.clone(), space.clone(), m.clone());
                items.push(menu::menu_item("msg-forward", Some("forward"), t("chat_forward"), None, false, false, cx.listener(move |this, _, _, cx| this.open_forward(&r, &s, &msg, cx)), cx));
            }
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
                let panel = if open { self.member_items(crate::chat::member_menu::Holder::Author, window, cx) } else { vec![] };
                let author = m.author();
                let member_id = sp.as_ref().and_then(|s| s.members.iter().find(|x| x.user_id == author)).map(|x| x.id.clone());
                let person = crate::chat::member_menu::person_of(&author, member_id.as_deref(), &name, is_bot, sp.as_ref());
                let (sid, rid, view, closing) = (space.clone(), room.clone(), view.clone(), view.clone());
                items.push(menu::sub_trigger("msg-author", Some("user"), name, open, panel, move |_, cx| {
                    let (person, sid, rid) = (person.clone(), sid.clone(), rid.clone());
                    let _ = view.update(cx, |this, cx| {
                        if let Some(menu) = this.message_menu.as_mut().filter(|m| m.author.is_none()) {
                            menu.author = Some(crate::chat::member_menu::MemberMenuState::new(person, Some(sid), Some(rid), at, true));
                            cx.notify();
                        }
                    });
                }, move |_, cx| {
                    let _ = closing.update(cx, |this, cx| {
                        if let Some(menu) = this.message_menu.as_mut().filter(|m| m.author.is_some()) {
                            menu.author = None;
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
            menu::menu_panel(anchor, items, move |_, cx| {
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

    /// confirmAction: asks, then runs `run` on the confirm button. A question still waiting for its answer, put away for
    /// this one, is answered no.
    pub(crate) fn confirm_action(&mut self, message: String, button: String, busy_label: String, run: ConfirmRun, cx: &mut Context<Self>) {
        self.dismiss_confirm(cx);
        self.confirm = Some(Confirm { message, button, busy_label, run, title: None, busy: false, error: None, then: None, no: None });
        cx.notify();
    }

    /// The dialog goes without its action (Cancel, its ×, a press outside it, another question), and its no follows; not
    /// while its action runs.
    fn dismiss_confirm(&mut self, cx: &mut Context<Self>) {
        if self.confirm.as_ref().is_some_and(|c| !c.busy) {
            if let Some(no) = self.confirm.take().and_then(|c| c.no) {
                no(self, cx);
            }
            cx.notify();
        }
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
        let cancel = ui::button("confirm-cancel", t("dialog_cancel"), Variant::Quiet, Size::Md, busy, cx).on_click(cx.listener(|this, _, _, cx| this.dismiss_confirm(cx)));
        let go = ui::button("confirm-go", if busy { c.busy_label.clone() } else { c.button.clone() }, Variant::Danger, Size::Md, busy, cx).min_w(px(80.)).on_click(cx.listener(|this, _, _, cx| this.run_confirmed(cx)));
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::dialog(
                ui::sheet::SheetParts { title: c.title.clone().unwrap_or_else(|| t("dialog_confirm_title")).into(), description: None, body, foot: vec![div().flex_1().into_any_element(), cancel.into_any_element(), go.into_any_element()], width: 400., lead: None, close_outside: true },
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| this.dismiss_confirm(cx));
                },
                window,
                cx,
            )
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{BarButton, EditHold, Said, bar_buttons, edit_refusal, editable, gives_way};
    use crate::chat::model::GatewayMessage;
    use crate::i18n::t;

    // The file as committed: a Windows checkout has CRLF.
    fn source(s: &str) -> String {
        s.replace("\r\n", "\n")
    }

    // #375: Forward, in the hover bar and in the message's menu, on what can_forward takes alone; and the API refuses the
    // edit of a forward, whose words are another's, so neither its row nor the keyboard's edit offers one.
    #[test]
    fn forward_goes_after_reply_and_a_forward_isnt_edited() {
        let words = GatewayMessage { id: "m".into(), content: Some("hello".into()), ..Default::default() };
        let after_reply = |m: &GatewayMessage| {
            let bar = bar_buttons(m, true, &[]);
            let reply = bar.iter().position(|b| matches!(b, BarButton::Reply)).unwrap();
            matches!(bar[reply + 1], BarButton::Forward)
        };
        assert!(after_reply(&words));
        assert!(!after_reply(&GatewayMessage { flags: Some(crate::chat::model::flags::IS_COMPONENTS_V2), ..words.clone() }));
        assert!(editable(&words, true));
        assert!(!editable(&GatewayMessage { forwarded_from: Some(Default::default()), ..words }, true));
        let actions = source(include_str!("actions.rs"));
        let code = &actions[..actions.find("mod tests {").unwrap()];
        let menu = &code[code.find("\"msg-reply\"").unwrap()..code.find("\"msg-thread\"").unwrap()];
        assert!(menu.contains("if crate::chat::forward::can_forward(&m) {") && menu.contains("\"msg-forward\", Some(\"forward\"), t(\"chat_forward\")"));
        assert_eq!(code.matches("self.open_forward(room, space, m, cx)").count() + code.matches("this.open_forward(&r, &s, &msg, cx)").count(), 2);
        assert!(source(include_str!("../shell/keyboard.rs")).contains("(Command::Edit, Some((m, true))) if m.forwarded_from.is_none() => self.start_edit("));
    }

    // #326, EditBox.save: one save at a time, and the chat keeps the edit from the first; a change taken ends it, a
    // refusal keeps it with its words, which stay while the next save waits, and the person's no keeps it as it was.
    #[test]
    fn a_save_holds_its_edit_until_its_answer() {
        let mut hold = EditHold::default();
        assert!(hold.save());
        assert_eq!(hold, EditHold { saving: true, refused: None, kept: true });
        assert!(!hold.save(), "a second save while the first waits");
        assert!(!hold.answer(Said::Refused("refused".into())));
        assert_eq!(hold, EditHold { saving: false, refused: Some("refused".into()), kept: true });
        assert!(hold.save());
        assert_eq!(hold.refused.as_deref(), Some("refused"));
        assert!(!hold.answer(Said::No));
        assert_eq!(hold, EditHold { saving: false, refused: None, kept: true });
        assert!(hold.save());
        assert!(hold.answer(Said::Taken));
    }

    // editMessage: the chat's open edit gives way to another edit, or to none, unless its save waits; while it waits,
    // only an edit of its own message (which keeps its box) passes.
    #[test]
    fn an_edit_whose_save_waits_gives_way_to_nothing_else() {
        assert!(gives_way(None, Some("m2")));
        assert!(gives_way(None, None));
        assert!(gives_way(Some(("m1", false)), Some("m2")));
        assert!(gives_way(Some(("m1", false)), None));
        assert!(gives_way(Some(("m1", true)), Some("m1")));
        assert!(!gives_way(Some(("m1", true)), Some("m2")));
        assert!(!gives_way(Some(("m1", true)), None));
    }

    // editRefusal: the members' change in its own words, any other refusal as the edit not saved.
    #[test]
    fn a_refused_edit_says_why_at_its_message() {
        assert_eq!(edit_refusal(t("e2e_members_changed")), t("e2e_members_changed"));
        assert_eq!(edit_refusal(t("e2e_not_ready")), t("e2e_edit_failed"));
        assert_eq!(edit_refusal("Couldn't reach the server".into()), t("e2e_edit_failed"));
    }

    // #326: while a save waits, its box takes nothing (read-only, no caret), Save and Discard are off and «Saving…»
    // shows; Esc, Discard, another edit and Ctrl+Shift+↓ past the newest go through what refuses then; and its answer,
    // or the person's no to what was asked first, reaches its own edit alone, a refusal staying under the box.
    #[test]
    fn a_waiting_save_holds_its_box_and_only_its_answer_closes_it() {
        let actions = source(include_str!("actions.rs"));
        let code = &actions[..actions.find("mod tests {").unwrap()];
        assert!(code.contains(".child(if e.hold.saving { t(\"chat_edit_saving\") } else { t(\"chat_edit_keys\") }))"));
        assert!(code.contains("ui::icon_button(\"edit-discard\", \"x\", Size::Sm, false, e.hold.saving,"));
        assert!(code.contains("ui::button(\"edit-save\", t(\"chat_edit_save\"), Variant::Primary, Size::Sm, e.hold.saving, cx)"));
        assert!(code.contains(".children(e.hold.refused.clone().map("));
        assert!(code.contains("this.close_edit(&discard_room, cx);") && code.contains("MessageBoxEvent::Escape => {\n                this.close_edit(&chat, cx);"));
        assert!(code.contains("if self.editing.get(room).is_some_and(|e| e.id == m.id) || !self.edit_gives_way(room, Some(m.id.as_str())) {"));
        let save = &code[code.find("pub(crate) fn save_edit(").unwrap()..code.find("pub(crate) fn edit_gives_way(").unwrap()];
        assert!(save.find("if !e.hold.save() {").unwrap() < save.find("let text = ").unwrap());
        assert!(save.contains("i.read_only = true;") && save.contains("}), Some(no), cx);"));
        assert!(save.contains("this.edit_answered(&edited, &held, Said::No, cx)") && save.contains("Err(words) => Said::Refused(edit_refusal(words)),"));
        assert!(!save.contains("this.toast("), "a refusal shows at its message");
        assert!(code.contains("let Some(e) = self.editing.get_mut(room).filter(|e| e.input == *input) else { return };"));
        assert!(code.contains("e.input.update(cx, |i, _| i.read_only = false);"));
        // A question put away without its yes is a no: Cancel, its ×, a press outside it or another question.
        assert_eq!(code.matches("this.dismiss_confirm(cx)").count(), 2);
        assert!(code.find("self.dismiss_confirm(cx);").unwrap() < code.find("self.confirm = Some(Confirm {").unwrap());
        assert!(source(include_str!("conversation.rs")).contains("c.then = Some(then);\n                    c.no = no;"));
        let shortcuts = source(include_str!("shortcuts.rs"));
        assert!(shortcuts.contains("Go::Back => {\n                    if self.close_edit(room, cx) {"));
        assert!(shortcuts.contains("if !self.edit_gives_way(room, Some(m.id.as_str())) {\n            return;\n        }"));
        let boxes = source(include_str!("../ui/message_box.rs"));
        let guard = "if self.read_only {\n            return;\n        }";
        for f in ["fn backspace(", "fn delete(", "fn backspace_word(", "fn delete_word(", "fn apply_format(", "fn undo_step(", "fn redo_step(", "fn replace_text_in_range(", "fn replace_and_mark_text_in_range("] {
            let at = boxes.find(f).unwrap_or_else(|| panic!("{f}"));
            assert!(boxes[at..].split_once("\n    }\n").unwrap().0.contains(guard), "{f}");
        }
        assert!(boxes.contains("if focus_handle.is_focused(window) && !read_only {"));
    }

    // #327, handleReply and mention: the chat's box holds one thing at a time, so a reply picked (the bar's Reply, the
    // menu's, keyboard navigation's r) and a member menu's Mention end the chat's open edit first, through cancelEdit,
    // which keeps one whose save waits; Ctrl+↑'s reply step leaves the edit alone.
    #[test]
    fn a_reply_or_a_mention_ends_the_chats_edit_first() {
        let actions = source(include_str!("actions.rs"));
        let code = &actions[..actions.find("mod tests {").unwrap()];
        let reply = &code[code.find("pub(crate) fn start_reply(").unwrap()..];
        assert!(reply.starts_with("pub(crate) fn start_reply(&mut self, room: &str, id: &str, window: &mut Window, cx: &mut Context<Self>) {\n        self.close_edit(room, cx);\n"));
        assert!(code.contains("BarButton::Reply => self.start_reply(room, &m.id, window, cx),"));
        assert!(code.contains("cx.listener(move |this, _, window, cx| this.start_reply(&r, &id, window, cx))"));
        assert!(source(include_str!("../shell/keyboard.rs")).contains("(Command::Reply, Some((m, _))) => self.start_reply(&chat, &m.id, window, cx),"));
        let menus = source(include_str!("member_menu.rs"));
        let mention = &menus[menus.find("fn mention_in_room(").unwrap()..];
        assert!(mention.starts_with("fn mention_in_room(&mut self, room: &str, user: &str, window: &mut Window, cx: &mut Context<Self>) {\n        self.close_edit(room, cx);\n"));
        let shortcuts = source(include_str!("shortcuts.rs"));
        let step = &shortcuts[shortcuts.find("pub(crate) fn chat_step(").unwrap()..shortcuts.find("pub(crate) fn edit_last(").unwrap()];
        let reply_step = &step[step.find("let targets: Vec<String>").unwrap()..];
        assert!(!reply_step.contains("close_edit") && !reply_step.contains("self.editing"));
    }
}
