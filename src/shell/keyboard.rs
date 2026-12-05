//! lib/keyboard.ts, keyboard.svelte.ts and KeyboardLayer.svelte: the app's keyboard. Shortcuts with a modifier work
//! wherever the keys are, but over a dialog or a menu, whose keys they stay: ⌘ on macOS or Ctrl elsewhere with 1 to 9
//! for the focused pane's tabs; Alt with ↓ or ↑ for its next or previous tab, and Alt+Shift+↓ for the next chat with
//! unread messages; ⌘/ or Ctrl+/ for the sheet of shortcuts, which Esc closes before the key does anything else. With
//! keyboard navigation on (Settings, Appearance), single keys move around once Esc left the message box, unless a field
//! has the keys or a dialog is open: a cursor over the focused pane's messages, which r and e reply to and edit, the
//! chats, and jump marks on the spaces column's rows and the messages in view. Any other key goes on, as before.
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Canvas, Context, Div, FontWeight, Hitbox, HitboxBehavior, InteractiveElement, IntoElement, KeyContext,
    Keystroke, Modifiers, ParentElement, Pixels, Point, Size, StatefulInteractiveElement, Styled, Subscription, Window, canvas,
    deferred, div, point, prelude::FluentBuilder, px,
};

use crate::auth::mascot::mascot;
use crate::auth_form::Mood;
use crate::chat::model::{GatewayMessage, flags, kind};
use crate::i18n::{Piece, rich, t};
use crate::permissions::shown_rooms;
use crate::shell::AppView;
use crate::shell::pane::{self, OpenHow};
use crate::shell::{conversation_quiet, room_quiet};
use crate::store::state::State;
use crate::store::store;
use crate::theme::{Theme, faces, radius, theme};
use crate::ui::{self, focus::FocusStop};
use crate::ui::toast::Kind;

/// KeyboardLayer's state, and keyboard.svelte.ts's: whether the sheet of shortcuts shows (`help`); the message the
/// cursor is on, in the focused pane, none while the user types; when a chat navigation opened last, which then leaves
/// the user navigating rather than in its message box (keepNavigating); the jump marks shown, what's typed of one, and
/// whether they're gathered from the frame drawn next; and the window's keys it hears first.
#[derive(Default)]
pub(crate) struct Keyboard {
    pub(crate) help: bool,
    pub(crate) cursor: Option<String>,
    opened: Option<Instant>,
    marks: Option<Vec<Mark>>,
    typed: String,
    gathering: bool,
    _hearing: Option<Subscription>,
}

impl Keyboard {
    /// The layer, hearing the window's keys while it lives (hear_keys).
    pub(crate) fn hearing(keys: Subscription) -> Self {
        Self { _hearing: Some(keys), ..Default::default() }
    }

    /// keepNavigating: a chat navigation opened shows without taking the keys to its message box, for 600 ms (long
    /// enough for it to show; one that was showing already leaves it set, so it's dropped either way).
    pub(crate) fn keeps_navigating(&self) -> bool {
        self.opened.is_some_and(|at| at.elapsed() < KEEP_NAVIGATING)
    }
}

const KEEP_NAVIGATING: Duration = Duration::from_millis(600);

/// A jump mark: its letters, where it shows, and where it goes.
#[derive(Clone)]
struct Mark {
    label: String,
    at: Point<Pixels>,
    to: Target,
}

/// Where a jump mark goes: a message of the focused pane's chat, which the cursor goes to; or a row of the spaces
/// column, which does what a click on it does (el.click()).
#[derive(Clone)]
enum Target {
    Message(String),
    Row(Rc<dyn Fn(&mut AppView, &mut Window, &mut Context<AppView>)>),
}

/// KeyCommand: what a key asks of the layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Command {
    /// The cursor to the next (1) or previous (-1) message.
    Message(i32),
    Newest,
    /// The focused pane's next (1) or previous (-1) tab, going round.
    Chat(i32),
    /// The focused pane's tab by its place, -1 the last.
    Tab(i32),
    Unread,
    Reply,
    Edit,
    Write,
    Marks,
    Help,
    Clear,
}

/// e.key, as the page reads a keystroke: a named key by its name, any other by the character it types (J with Shift, ?
/// with Shift and /), else by GPUI's name for it.
pub(crate) fn page_key(ks: &Keystroke) -> String {
    let named = match ks.key.as_str() {
        "enter" => "Enter",
        "escape" => "Escape",
        "up" => "ArrowUp",
        "down" => "ArrowDown",
        "left" => "ArrowLeft",
        "right" => "ArrowRight",
        "space" => " ",
        _ => return ks.key_char.clone().filter(|c| c.chars().count() == 1).unwrap_or_else(|| ks.key.clone()),
    };
    named.to_string()
}

/// tabOf: a digit key's tab, 1 the first open chat and 9 the last, as browsers have it.
fn tab_of(key: &str) -> Option<Command> {
    let digit = key.parse::<i32>().ok().filter(|d| (1..=9).contains(d) && key.len() == 1)?;
    Some(Command::Tab(if digit == 9 { -1 } else { digit - 1 }))
}

/// navigationCommand: a single key while navigating: j and k (or ↓ and ↑) for the next and previous message, G for the
/// newest, J and K for the next and previous chat, 1 to 9 for an open chat, u for the next unread one, r to reply, e to
/// edit, i or Enter to write, f for the jump marks, ? for the shortcuts, Esc to stop. None with ⌘, Ctrl or Alt held.
pub(crate) fn navigation_command(key: &str, m: &Modifiers) -> Option<Command> {
    if m.platform || m.control || m.alt {
        return None;
    }
    Some(match key {
        "j" | "ArrowDown" => Command::Message(1),
        "k" | "ArrowUp" => Command::Message(-1),
        "G" => Command::Newest,
        "J" => Command::Chat(1),
        "K" => Command::Chat(-1),
        "u" => Command::Unread,
        "r" => Command::Reply,
        "e" => Command::Edit,
        "i" | "Enter" => Command::Write,
        "f" => Command::Marks,
        "?" => Command::Help,
        "Escape" => Command::Clear,
        _ => return tab_of(key),
    })
}

/// Enter, Space and the arrows belong to a focused control (controlKeys).
const CONTROL_KEYS: [&str; 6] = ["Enter", " ", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"];

/// run's "message": the place in a chat's `count` messages the cursor goes to from `at`, `step` on, kept within the
/// list; the newest when the cursor isn't on one of them; none in a chat without messages.
pub(crate) fn cursor_step(count: usize, at: Option<usize>, step: i32) -> Option<usize> {
    let last = count.checked_sub(1)?;
    Some(match at {
        None => last,
        Some(at) => (at as i64 + i64::from(step)).clamp(0, last as i64) as usize,
    })
}

/// The jump marks' letters, the home row first.
const MARK_KEYS: &str = "asdfghjklqwertyuiopzxcvbnm";

/// markLabels: the labels of `count` jump marks: one letter each while they fit, else two, all the same length so no
/// label starts another.
pub(crate) fn mark_labels(count: usize) -> Vec<String> {
    let keys: Vec<char> = MARK_KEYS.chars().collect();
    if count <= keys.len() {
        return keys[..count].iter().map(char::to_string).collect();
    }
    keys.iter().flat_map(|a| keys.iter().map(move |b| format!("{a}{b}"))).take(count).collect()
}

/// inView: where a row's mark goes, 6 px in from its left at its middle, kept on the window; none for a row the window
/// doesn't show, or whose place there what clips it (a scrolling list, the window) or what's drawn over it (a dialog, a
/// menu, a popover) hides: the place 4 px past the mark's corner has to be the row's, in `clip`, and the row's in what
/// the window shows there (`shows`, as elementFromPoint finds the row or something in it there).
pub(crate) fn mark_place(r: Bounds<Pixels>, window: Size<Pixels>, clip: Bounds<Pixels>, shows: impl Fn(Point<Pixels>) -> bool) -> Option<Point<Pixels>> {
    let zero = px(0.);
    if r.size.width <= zero || r.size.height <= zero || r.bottom() < zero || r.top() > window.height || r.right() < zero || r.left() > window.width {
        return None;
    }
    let x = (r.left() + px(6.)).max(zero).min(window.width - px(1.));
    let y = (r.top() + r.size.height / 2.).max(zero).min(window.height - px(1.));
    let probe = point(x + px(4.), y);
    (r.contains(&probe) && clip.contains(&probe) && shows(probe)).then_some(point(x, y))
}

/// The focused chat's check of what keyboard navigation asks of a message (chatRequest): r and e act only on text a
/// person wrote, not on an ephemeral message, a notice, a voice note, a sticker, a v2 message or one still loading.
pub(crate) fn takes_keys(m: &GatewayMessage) -> bool {
    !m.is_ephemeral()
        && !m.is_notice()
        && !m.content.as_deref().unwrap_or("").trim().is_empty()
        && m.kind != kind::VOICE
        && !m.is_sticker()
        && m.flags.unwrap_or(0) & (flags::IS_COMPONENTS_V2 | flags::LOADING) == 0
}

/// What the frame lays out for the keyboard: the focused pane's chat's messages its list drew last, each with its box
/// (`drawn`), which the cursor scrolls by; and, while the jump marks are gathered, each place a mark can go, a row of
/// the spaces column or a message (`spots`).
#[derive(Default)]
struct LaidOut {
    drawn: Vec<(String, Bounds<Pixels>)>,
    spots: Option<Vec<(Point<Pixels>, Target)>>,
}

thread_local! {
    static LAID_OUT: RefCell<LaidOut> = RefCell::default();
}

/// A row of the spaces column a jump mark can go to ([data-jump]), its place noted as the frame draws it: the box of the
/// row it's in. `click` is what a click on the row does, which the mark does.
pub(crate) fn jump_spot(click: impl Fn(&mut AppView, &mut Window, &mut Context<AppView>) + 'static) -> Canvas<Option<Hitbox>> {
    spot(Target::Row(Rc::new(click)))
}

/// A message of the focused pane's chat ([data-message-id]): its box, the row's unless the caller places it otherwise,
/// and its jump mark's place.
pub(crate) fn message_spot(id: &str) -> Canvas<Option<Hitbox>> {
    spot(Target::Message(id.to_string()))
}

/// While the marks gather, the row's box is a hitbox of its own, behind whatever is drawn over the row; its mark's place
/// is found as the frame paints, once those are all laid out (#343).
fn spot(to: Target) -> Canvas<Option<Hitbox>> {
    let message = match &to {
        Target::Message(id) => Some(id.clone()),
        Target::Row(_) => None,
    };
    canvas(
        move |bounds, window, _| {
            let gathering = LAID_OUT.with(|l| {
                let mut l = l.borrow_mut();
                // A list that lays its items out again in a frame (an autoscroll) draws a row twice: its last place counts.
                if let Some(id) = message {
                    l.drawn.retain(|(at, _)| *at != id);
                    l.drawn.push((id, bounds));
                }
                l.spots.is_some()
            });
            gathering.then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal))
        },
        move |bounds, hitbox, window, _| {
            let Some(hitbox) = hitbox else { return };
            let at = mark_place(bounds, window.viewport_size(), window.content_mask().bounds, |probe| hitbox.id.is_hovered_at(probe, window));
            LAID_OUT.with(|l| {
                let mut l = l.borrow_mut();
                let Some(spots) = l.spots.as_mut() else { return };
                if let Target::Message(id) = &to {
                    spots.retain(|(_, t)| !matches!(t, Target::Message(m) if m == id));
                }
                if let Some(at) = at {
                    spots.push((at, to));
                }
            })
        },
    )
    .absolute()
    .inset_0()
}

/// The focused pane's chat draws its list again: the messages it lays out are noted anew.
pub(crate) fn chat_drawn_anew() {
    LAID_OUT.with(|l| l.borrow_mut().drawn.clear());
}

/// Where the focused pane's chat's list drew the message `id` last, if it drew it.
pub(crate) fn drawn_at(id: &str) -> Option<Bounds<Pixels>> {
    LAID_OUT.with(|l| l.borrow().drawn.iter().find(|(at, _)| at == id).map(|(_, b)| *b))
}

/// KeyboardLayer listens before the chats do (the window's keydown, in its capture phase): this window's keys come to
/// layer_key before any binding or listener hears them, and those it takes go no further. Other windows' keys (the
/// pop-outs') aren't its.
pub(crate) fn hear_keys(window: &mut Window, cx: &mut Context<AppView>) -> Subscription {
    let view = cx.entity().downgrade();
    let main = window.window_handle();
    cx.intercept_keystrokes(move |ev, window, cx| {
        if window.window_handle() == main {
            let _ = view.update(cx, |this, cx| this.layer_key(&ev.keystroke, &ev.context_stack, window, cx));
        }
    })
}

/// A line of the shortcuts sheet: what it does, its single keys while navigating (`nav`), and the shortcut with a
/// modifier that always works (`always`), when there's one (KeyboardLayer's Action).
#[derive(Debug, PartialEq)]
pub(crate) struct SheetLine {
    pub(crate) what: String,
    pub(crate) nav: Option<Vec<String>>,
    pub(crate) always: Option<Vec<String>>,
}

/// The sheet's groups, by place (KeyboardLayer's groups). The modifiers are words elsewhere (German writes Strg) and
/// macOS's symbols there; the single keys are keys.
pub(crate) fn sheet_groups(mac: bool) -> [(String, Vec<SheetLine>); 2] {
    let (m, alt, shift) = if mac { ("⌘".to_string(), "⌥".to_string(), "⇧".to_string()) } else { (t("keys_ctrl"), t("keys_alt"), t("keys_shift")) };
    let (m, alt, shift, esc) = (m.as_str(), alt.as_str(), shift.as_str(), t("keys_esc"));
    let keys = |k: &[&str]| Some(k.iter().map(|k| k.to_string()).collect::<Vec<_>>());
    let line = |what: &str, nav: Option<Vec<String>>, always: Option<Vec<String>>| SheetLine { what: t(what), nav, always };
    [
        (
            t("keys_go_to"),
            vec![
                line("keys_anything", None, keys(&[m, "K"])),
                line("keys_open_chat", keys(&["1–9"]), keys(&[m, "1–9"])),
                line("keys_chat_step", keys(&["J", "K"]), keys(&[alt, "↓", "↑"])),
                line("keys_next_unread", keys(&["u"]), keys(&[alt, shift, "↓"])),
                line("keys_mark", keys(&["f"]), None),
            ],
        ),
        (
            t("keys_messages"),
            vec![
                line("keys_leave_box", keys(&[esc.as_str()]), None),
                line("keys_message_step", keys(&["j", "k"]), None),
                line("keys_newest", keys(&["G"]), None),
                line("keys_reply", keys(&["r"]), None),
                line("keys_edit", keys(&["e"]), None),
                line("keys_write", keys(&["i"]), None),
            ],
        ),
    ]
}

/// The keycaps snippet: a set of keys, faded while they don't work yet (keyboard navigation off).
fn keycaps(keys: &[String], dim: bool, th: &Theme) -> Div {
    div().flex().items_center().gap(px(4.)).when(dim, |d| d.opacity(0.4)).children(keys.iter().map(|k| {
        div()
            .h(px(24.))
            .min_w(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .px(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_b_3()
            .border_color(th.c.line)
            .bg(th.c.card)
            .shadow(th.shadow.raised.clone())
            .text_size(px(12.))
            .line_height(px(12.))
            .font_weight(FontWeight::BOLD)
            .text_color(th.c.ink)
            .child(k.clone())
    }))
}

/// Rich with the sheet's two tags: a sentence's words (its own, keys_either's "or") between the single keys and the
/// shortcut. A flex row drops the spaces around them, as the page's does.
fn with_keys(key: &str, single: Option<Div>, shortcut: Option<Div>) -> Vec<AnyElement> {
    let (mut single, mut shortcut) = (single, shortcut);
    rich(&t(key))
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Tag(name, _) if name == "single" => single.take().map(IntoElement::into_any_element),
            Piece::Tag(name, _) if name == "shortcut" => shortcut.take().map(IntoElement::into_any_element),
            Piece::Tag(_, words) | Piece::Plain(words) => Some(words.trim().to_string()).filter(|w| !w.is_empty()).map(|w| div().child(w).into_any_element()),
        })
        .collect()
}

/// tabAt: the tab a digit picks, by its place; -1 the last.
pub(crate) fn tab_at<T>(tabs: &[T], index: i32) -> Option<&T> {
    if index < 0 { tabs.last() } else { tabs.get(index as usize) }
}

/// tabDigit: the digit that, with ⌘ or Ctrl, picks the tab at `index` of `count` open ones, as the keys read it: 1 to 8
/// for the first eight, 9 for the last one after them. None for a tab between the eighth and the last, which no digit
/// picks.
pub(crate) fn tab_digit(index: usize, count: usize) -> Option<usize> {
    if index >= count {
        return None;
    }
    if index < 8 {
        return Some(index + 1);
    }
    (index == count - 1).then_some(9)
}

/// nextUnread: the place in `order` of the first chat with unread messages after the one shown, going round; none when
/// the only ones are the one shown.
pub(crate) fn next_unread(order: &[&str], unread: &HashSet<String>, shown: Option<&str>) -> Option<usize> {
    let n = order.len() as isize;
    let start = shown.and_then(|s| order.iter().position(|id| *id == s)).map_or(-1, |at| at as isize);
    (1..=n).map(|i| ((start + i + n) % n) as usize).find(|&at| Some(order[at]) != shown && unread.contains(order[at]))
}

/// The page's unreadOrder and unreadChats: every conversation, then each Space's rooms, as the store has them, each
/// room with its Space; and those of them with unread messages, but the quiet ones (shownUnreadConversations,
/// shownUnreadRooms).
fn chats_and_unread(st: &State) -> (Vec<(String, Option<String>)>, HashSet<String>) {
    let levels = &st.notification_levels;
    let mut chats: Vec<(String, Option<String>)> = st.conversations.iter().map(|c| (c.id.clone(), None)).collect();
    let mut unread: HashSet<String> = st.unread_conversations.iter().filter(|c| !conversation_quiet(levels, c)).cloned().collect();
    for space in &st.spaces {
        for room in shown_rooms(space) {
            chats.push((room.id.clone(), Some(space.id.clone())));
            if st.unread_rooms.contains(&room.id) && !room_quiet(levels, &space.id, space.default_notifications, &room.id) {
                unread.insert(room.id.clone());
            }
        }
    }
    (chats, unread)
}

/// TabBar's keysOf (#420): the key a tab shows in its trailing slot, on macOS alone; elsewhere the tabs show none.
pub(crate) fn tab_keys(index: usize, count: usize, mac: bool) -> Option<String> {
    tab_digit(index, count).filter(|_| mac).map(|d| format!("⌘{d}"))
}

/// isTyping: the keys are a field's, a text field's or a message box's (an edit's too), by the focused element's contexts.
fn typing(context: &[KeyContext]) -> bool {
    context.iter().any(|c| c.contains("TextInput") || c.contains("MessageBox"))
}

impl AppView {
    /// The sheet of shortcuts shows or hides (run's "help").
    pub(crate) fn toggle_help(&mut self, cx: &mut Context<Self>) {
        self.keyboard.help = !self.keyboard.help;
        cx.notify();
    }

    /// KeyboardLayer's onKeydown, before anything else hears the key. With the jump marks shown, every key is theirs.
    /// With the shortcuts shown, Esc closes them and goes no further, the message box's own Esc (a reply's, its menu's)
    /// and a dialog's included. The single keys of navigation act only with it on, while no field has the keys
    /// (isTyping: a text field, a message box) and no dialog or menu is open; Enter, Space and the arrows stay a focused
    /// control's. A key the layer takes goes no further; any other goes on as before.
    fn layer_key(&mut self, ks: &Keystroke, context: &[KeyContext], window: &mut Window, cx: &mut Context<Self>) {
        let key = page_key(ks);
        if self.keyboard.marks.is_some() {
            cx.stop_propagation();
            self.pick_mark(&key, window, cx);
            return;
        }
        if self.keyboard.help && ks.key == "escape" {
            cx.stop_propagation();
            self.toggle_help(cx);
            return;
        }
        // A message's menu takes no keys of its own: Esc closes it here, before anything that waits for menus hears the
        // key, and the focus goes back to what opened it (#316).
        if ks.key == "escape" && self.message_menu.is_some() {
            cx.stop_propagation();
            self.close_message_menu(window, cx);
            return;
        }
        // Tab and Shift+Tab move the focus nowhere while a dialog or a menu is open, as before the window had tab stops
        // (#338): a Tab there would leave it for the stops behind. Noted before anything hears the key; step 4 keeps
        // the focus inside them instead.
        crate::ui::focus::hold(self.dialog_or_menu_open(cx));
        if !self.layout.keyboard_navigation || typing(context) || self.dialog_or_menu_open(cx) {
            return;
        }
        let on_control = window.focused(cx).is_some_and(|f| f != self.focus);
        if CONTROL_KEYS.contains(&key.as_str()) && on_control {
            return;
        }
        let Some(command) = navigation_command(&key, &ks.modifiers) else { return };
        if command == Command::Clear && self.keyboard.cursor.is_none() {
            return;
        }
        cx.stop_propagation();
        self.run_command(command, true, window, cx);
    }

    /// run: a chat opened by a shortcut leaves the user writing in it, as a click does; by navigation, navigating.
    pub(crate) fn run_command(&mut self, command: Command, navigating: bool, window: &mut Window, cx: &mut Context<Self>) {
        let chat = self.shown_chat();
        let tabs: Vec<String> = pane::find_leaf(&self.root, &self.focused).map(|l| l.tabs.iter().map(|t| t.channel_id.clone()).collect()).unwrap_or_default();
        match command {
            Command::Message(step) => {
                let Some(chat) = chat else { return };
                let ids = self.focused_list().map(|l| l.drawn_ids()).unwrap_or_default();
                let at = self.keyboard.cursor.as_ref().and_then(|c| ids.iter().position(|id| id == c));
                if let Some(next) = cursor_step(ids.len(), at, step) {
                    self.place_cursor(&chat, &ids[next], cx);
                }
            }
            Command::Newest => {
                if let Some((chat, newest)) = chat.and_then(|c| Some((c, self.focused_list()?.drawn_ids().pop()?))) {
                    self.place_cursor(&chat, &newest, cx);
                }
            }
            Command::Chat(step) => {
                if let Some(next) = pane::stepped_tab(&tabs, self.active_channel().as_deref(), step) {
                    self.opening(navigating);
                    self.activate_tab(&next, cx);
                }
            }
            Command::Tab(index) => {
                if let Some(tab) = tab_at(&tabs, index).cloned() {
                    self.opening(navigating);
                    self.activate_tab(&tab, cx);
                }
            }
            Command::Unread => self.open_next_unread(navigating, cx),
            // requestChat: the focused pane's chat replies to the message under the cursor, or edits it, the user's own.
            Command::Reply | Command::Edit => {
                let Some(chat) = chat else { return };
                let Some(id) = self.keyboard.cursor.take() else { return };
                let asked = self.focused_list().and_then(|l| l.drawn(&id)).filter(|(m, _)| takes_keys(m)).map(|(m, mine)| (m.clone(), mine));
                match (command, asked) {
                    (Command::Reply, Some((m, _))) => self.start_reply(&chat, &m.id, window, cx),
                    (Command::Edit, Some((m, true))) => self.start_edit(&chat, &m, window, cx),
                    _ => {}
                }
                cx.notify();
            }
            // Back to its message box.
            Command::Write => {
                let Some(input) = chat.and_then(|c| self.room_views.get(&c)).map(|v| v.input.clone()) else { return };
                window.focus(&gpui::Focusable::focus_handle(input.read(cx), cx));
                self.keyboard.cursor = None;
                cx.notify();
            }
            Command::Marks => self.show_marks(cx),
            Command::Help => self.toggle_help(cx),
            Command::Clear => {
                self.keyboard.cursor = None;
                cx.notify();
            }
        }
    }

    /// shownPane's chat: the focused pane's chat while it's on screen (the Friends view hides the panes), with its list.
    fn shown_chat(&self) -> Option<String> {
        self.active_channel().filter(|_| self.focused_list().is_some())
    }

    /// A chat opens from the keys: the cursor goes, and from navigation the chat that shows leaves the user navigating
    /// (openNavigating).
    fn opening(&mut self, navigating: bool) {
        self.keyboard.cursor = None;
        if navigating {
            self.keyboard.opened = Some(Instant::now());
        }
    }

    /// placeCursor: the cursor on a message of the focused pane's chat, scrolled into view in that pane's list.
    fn place_cursor(&mut self, chat: &str, id: &str, cx: &mut Context<Self>) {
        if let Some(l) = self.focused_list().filter(|l| l.chat == chat) {
            l.reveal(id);
        }
        self.keyboard.cursor = Some(id.to_string());
        cx.notify();
    }

    /// leaveMessageBox: Esc in the message box (handleEscape, with no reply to drop) leaves it for navigation, the
    /// cursor on the newest message of the focused pane's chat. The box blurs: the window's own focus has the keys.
    pub(crate) fn leave_message_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        if let Some((chat, newest)) = self.shown_chat().and_then(|c| Some((c, self.focused_list()?.drawn_ids().pop()?))) {
            self.place_cursor(&chat, &newest, cx);
        }
    }

    /// Each frame: writing anywhere ends navigation, the cursor gone (onFocusIn: a text field, a message box, has the
    /// keys); and the jump marks asked for gather from this frame, once it's laid out.
    pub(crate) fn keyboard_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.keyboard.cursor.is_some() && typing(&window.context_stack()) {
            self.keyboard.cursor = None;
        }
        if std::mem::take(&mut self.keyboard.gathering) {
            let view = cx.entity().downgrade();
            window.on_next_frame(move |_, cx| {
                let _ = view.update(cx, |this, cx| this.marks_from_spots(cx));
            });
        }
    }

    /// showMarks: the marks gather from the next frame, which every part of the window draws anew.
    fn show_marks(&mut self, cx: &mut Context<Self>) {
        LAID_OUT.with(|l| l.borrow_mut().spots = Some(vec![]));
        self.keyboard.gathering = true;
        cx.notify();
    }

    /// The rows of the spaces column first, as the column has them, then the focused pane's messages from the top, each
    /// with its label; none at all when nothing showed one.
    fn marks_from_spots(&mut self, cx: &mut Context<Self>) {
        let spots = LAID_OUT.with(|l| l.borrow_mut().spots.take()).unwrap_or_default();
        let (rows, mut messages): (Vec<_>, Vec<_>) = spots.into_iter().partition(|(_, to)| matches!(to, Target::Row(_)));
        messages.sort_by_key(|(at, _)| at.y);
        let shown: Vec<_> = rows.into_iter().chain(messages).collect();
        if shown.is_empty() {
            return;
        }
        let labels = mark_labels(shown.len());
        self.keyboard.marks = Some(shown.into_iter().zip(labels).map(|((at, to), label)| Mark { label, at, to }).collect());
        self.keyboard.typed.clear();
        cx.notify();
    }

    /// pickMark: a letter adds to what's typed; a mark it completes goes there, a message under the cursor, a row as a
    /// click on it (openNavigating); any other key, or letters no mark starts with, close the marks.
    fn pick_mark(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let letter = key.chars().count() == 1 && key.chars().all(|c| c.is_ascii_alphabetic());
        if !letter {
            self.keyboard.marks = None;
            return;
        }
        self.keyboard.typed.push_str(&key.to_ascii_lowercase());
        let typed = self.keyboard.typed.clone();
        let Some(marks) = self.keyboard.marks.as_ref() else { return };
        if let Some(found) = marks.iter().find(|m| m.label == typed).cloned() {
            self.keyboard.marks = None;
            match found.to {
                Target::Message(id) => {
                    if let Some(chat) = self.shown_chat() {
                        self.place_cursor(&chat, &id, cx);
                    }
                }
                Target::Row(click) => {
                    self.opening(true);
                    click(self, window, cx);
                }
            }
        } else if !marks.iter().any(|m| m.label.starts_with(&typed)) {
            self.keyboard.marks = None;
        }
    }

    /// The jump marks: the accent's chip with its letters at each place (font-mono, -translate-y-1/2), those the typed
    /// letters no longer lead to hidden; over the chats and the sheet of shortcuts, under the dialogs (z-[400]).
    pub(crate) fn marks_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let marks = self.keyboard.marks.as_ref()?;
        let th = theme(cx).clone();
        let typed = self.keyboard.typed.as_str();
        let chips = marks.iter().map(|m| {
            div()
                .absolute()
                .left(m.at.x)
                .top(m.at.y - px(10.))
                .px(px(6.))
                .py(px(2.))
                .rounded(px(6.))
                .bg(th.c.accent)
                .shadow_md()
                .font_family(faces::MONO)
                .text_size(px(12.))
                .line_height(px(16.))
                .font_weight(FontWeight::BOLD)
                .text_color(th.c.on_accent)
                .when(!typed.is_empty() && !m.label.starts_with(typed), |d| d.opacity(0.))
                .child(m.label.clone())
        });
        Some(deferred(div().absolute().top_0().left_0().size_full().children(chips)).with_priority(400).into_any_element())
    }

    /// The sheet of shortcuts: at the top, over the oldest messages (the cursor starts at the newest, at the bottom),
    /// the mascot peeking over its edge; its two groups side by side from 640 px, one above the other under it; the
    /// single keys faded while keyboard navigation is off, which its note says.
    pub(crate) fn help_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.keyboard.help {
            return None;
        }
        let th = theme(cx).clone();
        let vp = window.viewport_size();
        let nav_on = self.layout.keyboard_navigation;
        let mac = cfg!(target_os = "macos");
        let m = if mac { "⌘".to_string() } else { t("keys_ctrl") };
        let groups = sheet_groups(mac).into_iter().map(|(title, lines)| {
            let rows = lines.into_iter().map(|line| {
                let single = line.nav.map(|k| keycaps(&k, !nav_on, &th));
                let shortcut = line.always.map(|k| keycaps(&k, false, &th));
                let keys = if single.is_some() && shortcut.is_some() { with_keys("keys_either", single, shortcut) } else { single.or(shortcut).into_iter().map(IntoElement::into_any_element).collect() };
                div()
                    .min_h(px(36.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(4.))
                    .child(div().min_w_0().flex_1().text_size(px(13.)).text_color(th.c.ink).child(line.what))
                    .child(div().flex().flex_none().items_center().gap(px(6.)).text_size(px(11.)).text_color(th.c.ink2).children(keys))
            });
            // The sunk well, its inset shadow drawn as a darker top edge (shadow-duvet-press).
            let edge = crate::theme::mix_alpha(gpui::black(), if th.mode == crate::theme::Mode::Light { 0.08 } else { 0.35 });
            div()
                .flex_1()
                .min_w_0()
                .p(px(12.))
                .rounded(px(14.))
                .bg(th.c.sunk)
                .border_t_1()
                .border_color(edge)
                .child(div().mb(px(8.)).px(px(4.)).text_size(px(13.)).font_weight(FontWeight::BOLD).text_color(th.c.ink2).child(title))
                .child(div().flex().flex_col().children(rows))
        });
        let wide = vp.width >= px(640.);
        let (bg, ink) = (th.c.bg, th.c.ink);
        let close = ui::lit(div().id("keys-sheet-close"))
            .size(px(32.))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .cursor_pointer()
            .lit_hover(move |s| s.bg(bg).text_color(ink))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_help(cx)))
            .child(ui::lit_lucide("x", 16., th.c.ink2, th.c.ink))
            // A button with the app's default ring, rounded-lg.
            .focus_stop(px(8.), None);
        let card = div()
            .id("keys-sheet")
            .occlude()
            .relative()
            .w(px(760.).min(vp.width - px(32.)))
            .px(px(20.))
            .pt(px(20.))
            .pb(px(16.))
            .rounded(radius::CARD)
            .bg(th.c.card)
            .shadow(th.shadow.float.clone())
            .text_color(th.c.ink)
            .font_family(faces::SANS)
            .child(div().absolute().top(px(-44.)).left(px(28.)).child(mascot(Mood::Awake, 0.4, th.mode, px(64.))))
            .child(
                div()
                    .mb(px(16.))
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(div().text_size(px(16.)).line_height(px(24.)).font_weight(FontWeight::BOLD).child(t("keys_sheet_title")))
                            .child(div().mt(px(2.)).text_size(px(13.)).text_color(th.c.ink2).child(t(if nav_on { "keys_sheet_note_on" } else { "keys_sheet_note_off" }))),
                    )
                    .child(close),
            )
            .child(div().flex().gap(px(12.)).when(!wide, |d| d.flex_col()).children(groups))
            .child(
                div()
                    .mt(px(12.))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(th.c.ink2)
                    .children(with_keys("keys_sheet_again", Some(keycaps(&["?".to_string()], !nav_on, &th)), Some(keycaps(&[m, "/".to_string()], false, &th)))),
            );
        // Over the chats and their popovers' place, under the dialogs (z-[350]); it comes with fade-in and goes with its
        // `out:fade` (#400).
        let card = crate::motion::surface(crate::motion::Surface::Fade, "keys-sheet-shown", card);
        Some(deferred(div().absolute().top(px(96.)).left_0().w(vp.width).flex().justify_center().child(card)).with_priority(350).into_any_element())
    }

    /// run's "unread": the next chat with unread messages after the one shown, opened as its row opens it (openChat); with
    /// none, a note says so for 2 s.
    fn open_next_unread(&mut self, navigating: bool, cx: &mut Context<Self>) {
        let (chats, unread) = chats_and_unread(&store(cx).read(cx).state);
        let order: Vec<&str> = chats.iter().map(|(id, _)| id.as_str()).collect();
        let next = next_unread(&order, &unread, self.active_channel().as_deref()).map(|at| chats[at].clone());
        if next.is_some() {
            self.opening(navigating);
        }
        match next {
            Some((id, None)) => self.open_conversation(&id, OpenHow::Here, cx),
            Some((id, Some(space))) => self.open_room(&space, &id, OpenHow::Here, cx),
            None => self.toast_with(t("shell_nothing_unread"), Kind::Info, Duration::from_millis(2000), None, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minus_one_is_the_last_tab_and_a_tab_past_the_end_is_none() {
        assert_eq!(tab_at(&["a", "b", "c"], -1), Some(&"c"));
        assert_eq!(tab_at(&["a", "b", "c"], 0), Some(&"a"));
        assert_eq!(tab_at(&["a", "b"], 4), None);
        assert_eq!(tab_at::<&str>(&[], -1), None);
    }

    #[test]
    fn the_first_eight_tabs_have_1_to_8_the_last_one_after_them_9_and_those_between_none() {
        let digits = |count: usize| (0..count).map(|i| tab_digit(i, count)).collect::<Vec<_>>();
        assert_eq!(digits(1), [Some(1)]);
        assert_eq!(digits(8), (1..=8).map(Some).collect::<Vec<_>>());
        assert_eq!(digits(9), (1..=9).map(Some).collect::<Vec<_>>());
        let mut twelve: Vec<_> = (1..=8).map(Some).collect();
        twelve.extend([None, None, None, Some(9)]);
        assert_eq!(digits(12), twelve);
        // A place with no tab has none.
        assert_eq!((tab_digit(0, 0), tab_digit(3, 3)), (None, None));
    }

    // A tab's digit is one that picks it: the binding's index, through tabAt, lands on that tab.
    #[test]
    fn a_tabs_digit_is_one_that_picks_it() {
        let index_of = |digit: usize| if digit == 9 { -1 } else { digit as i32 - 1 };
        for count in [1, 3, 8, 9, 12] {
            let tabs: Vec<usize> = (0..count).collect();
            for at in 0..count {
                if let Some(digit) = tab_digit(at, count) {
                    assert_eq!(tab_at(&tabs, index_of(digit)), Some(&at), "{at} of {count}");
                }
            }
        }
    }

    #[test]
    fn the_next_unread_chat_is_the_first_after_the_one_shown_going_round() {
        let order = ["a", "b", "c", "d"];
        let set = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<HashSet<_>>();
        assert_eq!(next_unread(&order, &set(&["a", "d"]), Some("b")), Some(3));
        assert_eq!(next_unread(&order, &set(&["a"]), Some("c")), Some(0));
        assert_eq!(next_unread(&order, &set(&["c"]), None), Some(2));
        // A chat shown that isn't in the order starts from the top.
        assert_eq!(next_unread(&order, &set(&["b"]), Some("x")), Some(1));
    }

    #[test]
    fn nothing_is_next_when_only_the_chat_shown_is_unread_or_none_is() {
        let order = ["a", "b", "c", "d"];
        assert_eq!(next_unread(&order, &HashSet::from(["b".to_string()]), Some("b")), None);
        assert_eq!(next_unread(&order, &HashSet::new(), Some("b")), None);
        assert_eq!(next_unread(&[], &HashSet::from(["b".to_string()]), None), None);
    }

    // The chats in the column's order, the conversations first, then each Space's rooms; the quiet ones aren't unread.
    #[test]
    fn the_chats_go_conversations_first_then_each_spaces_rooms_and_quiet_ones_arent_unread() {
        use crate::model::{Conversation, GatewayMember, GatewayRoom, Space};
        let mut st = State::default();
        st.conversations = ["c1", "c2"].map(|id| Conversation { id: id.into(), ..Default::default() }).to_vec();
        let room = |id: &str| GatewayRoom { id: id.into(), ..Default::default() };
        let me = Some(GatewayMember { user_id: "me".into(), ..Default::default() });
        st.spaces = vec![Space { id: "s".into(), owner_id: "me".into(), member: me, rooms: vec![room("r1"), room("r2")], ..Default::default() }];
        st.unread_rooms = HashSet::from(["r1".to_string(), "r2".to_string()]);
        st.unread_conversations = HashSet::from(["c2".to_string()]);
        st.notification_levels.insert("r1".into(), 2);
        let (chats, unread) = chats_and_unread(&st);
        let ids: Vec<&str> = chats.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["c1", "c2", "r1", "r2"]);
        assert_eq!((chats[0].1.as_deref(), chats[3].1.as_deref()), (None, Some("s")));
        assert_eq!(unread, HashSet::from(["c2".to_string(), "r2".to_string()]));
    }

    // KeyboardLayer's groups: Go to's five lines and Messages' six, each with its single keys and its shortcut; macOS's
    // modifiers as symbols, the other systems' as their words.
    #[test]
    fn the_sheet_lists_each_action_with_its_single_keys_and_its_shortcut() {
        let keys = |k: &[&str]| Some(k.iter().map(|k| k.to_string()).collect::<Vec<_>>());
        let [(go, to), (messages, lines)] = sheet_groups(true);
        assert_eq!((go, messages), (t("keys_go_to"), t("keys_messages")));
        assert_eq!(to, [
            SheetLine { what: t("keys_anything"), nav: None, always: keys(&["⌘", "K"]) },
            SheetLine { what: t("keys_open_chat"), nav: keys(&["1–9"]), always: keys(&["⌘", "1–9"]) },
            SheetLine { what: t("keys_chat_step"), nav: keys(&["J", "K"]), always: keys(&["⌥", "↓", "↑"]) },
            SheetLine { what: t("keys_next_unread"), nav: keys(&["u"]), always: keys(&["⌥", "⇧", "↓"]) },
            SheetLine { what: t("keys_mark"), nav: keys(&["f"]), always: None },
        ]);
        let single: Vec<_> = lines.iter().map(|l| (l.what.clone(), l.nav.clone(), l.always.is_none())).collect();
        let esc = t("keys_esc");
        let want = [("keys_leave_box", vec![esc.as_str()]), ("keys_message_step", vec!["j", "k"]), ("keys_newest", vec!["G"]), ("keys_reply", vec!["r"]), ("keys_edit", vec!["e"]), ("keys_write", vec!["i"])];
        assert_eq!(single, want.iter().map(|(what, k)| (t(what), keys(k), true)).collect::<Vec<_>>());
        let [(_, to), _] = sheet_groups(false);
        let (ctrl, alt, shift) = (t("keys_ctrl"), t("keys_alt"), t("keys_shift"));
        assert_eq!((to[0].always.clone(), to[2].always.clone()), (keys(&[ctrl.as_str(), "K"]), keys(&[alt.as_str(), "↓", "↑"])));
        assert_eq!(to[3].always, keys(&[alt.as_str(), shift.as_str(), "↓"]));
    }

    // with_keys puts the keys in their tags' places: every language's two sentences hold both, in its own order.
    #[test]
    fn every_languages_sentences_hold_both_sets_of_keys() {
        let words = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/messages");
        let mut files = 0;
        for file in std::fs::read_dir(words).unwrap() {
            let path = file.unwrap().path();
            if path.file_name().is_some_and(|n| n == "descriptions.json") {
                continue;
            }
            let text: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            for key in ["keys_either", "keys_sheet_again"] {
                let mut tags: Vec<String> = rich(text[key].as_str().unwrap()).into_iter().filter_map(|p| if let Piece::Tag(name, _) = p { Some(name) } else { None }).collect();
                tags.sort();
                assert_eq!(tags, ["shortcut", "single"], "{key} in {path:?}");
            }
            files += 1;
        }
        assert!(files >= 17);
    }

    // On macOS each tab shows its ⌘ digit; elsewhere, and on a tab no digit picks, none.
    #[test]
    fn macos_tabs_show_their_cmd_digit_and_the_others_none() {
        assert_eq!(tab_keys(0, 3, true).as_deref(), Some("⌘1"));
        assert_eq!(tab_keys(11, 12, true).as_deref(), Some("⌘9"));
        assert_eq!(tab_keys(9, 12, true), None);
        assert_eq!(tab_keys(0, 3, false), None);
    }

    // e.key as the page reads a keystroke (#314): a named key by its name, any other by the character it types, so Shift
    // with j is J and with / is ?, else by GPUI's name for it.
    #[test]
    fn a_key_reads_as_the_page_reads_it() {
        let ks = |key: &str, typed: Option<&str>| Keystroke { key: key.into(), key_char: typed.map(str::to_string), ..Default::default() };
        // macOS gives Enter a character, the other systems none.
        assert_eq!([page_key(&ks("enter", Some("\n"))), page_key(&ks("enter", None))], ["Enter", "Enter"]);
        assert_eq!([page_key(&ks("escape", None)), page_key(&ks("down", None)), page_key(&ks("up", None)), page_key(&ks("space", Some(" ")))], ["Escape", "ArrowDown", "ArrowUp", " "]);
        assert_eq!([page_key(&ks("j", Some("J"))), page_key(&ks("/", Some("?"))), page_key(&ks("?", Some("?")))], ["J", "?", "?"]);
        assert_eq!([page_key(&ks("a", None)), page_key(&ks("f5", None))], ["a", "f5"]);
    }

    // navigationCommand (#314): letters move between messages and chats and act on the message; with ⌘, Ctrl or Alt, or
    // a key that isn't one of these, it's none, and the key goes on to typing.
    #[test]
    fn letters_move_between_messages_and_chats_and_act_on_the_message() {
        let none = Modifiers::default();
        let shift = Modifiers { shift: true, ..Default::default() };
        let command = |key: &str, typed: Option<&str>, modifiers: Modifiers| {
            let ks = Keystroke { modifiers, key: key.into(), key_char: typed.map(str::to_string) };
            navigation_command(&page_key(&ks), &ks.modifiers)
        };
        assert_eq!(command("j", Some("j"), none), Some(Command::Message(1)));
        assert_eq!(command("down", None, none), Some(Command::Message(1)));
        assert_eq!(command("k", Some("k"), none), Some(Command::Message(-1)));
        assert_eq!(command("up", None, none), Some(Command::Message(-1)));
        assert_eq!(command("g", Some("G"), shift), Some(Command::Newest));
        assert_eq!(command("j", Some("J"), shift), Some(Command::Chat(1)));
        assert_eq!(command("k", Some("K"), shift), Some(Command::Chat(-1)));
        assert_eq!(command("u", Some("u"), none), Some(Command::Unread));
        assert_eq!(command("r", Some("r"), none), Some(Command::Reply));
        assert_eq!(command("e", Some("e"), none), Some(Command::Edit));
        assert_eq!(command("i", Some("i"), none), Some(Command::Write));
        assert_eq!(command("enter", None, none), Some(Command::Write));
        assert_eq!(command("f", Some("f"), none), Some(Command::Marks));
        assert_eq!(command("/", Some("?"), shift), Some(Command::Help));
        assert_eq!(command("escape", None, none), Some(Command::Clear));
        assert_eq!(command("3", Some("3"), none), Some(Command::Tab(2)));
        assert_eq!(command("9", Some("9"), none), Some(Command::Tab(-1)));
        for modifiers in [Modifiers { control: true, ..Default::default() }, Modifiers { alt: true, ..Default::default() }, Modifiers { platform: true, ..Default::default() }] {
            assert_eq!(command("j", Some("j"), modifiers), None);
        }
        assert_eq!(command("x", Some("x"), none), None);
        assert_eq!(command("0", Some("0"), none), None);
        assert_eq!(command("space", Some(" "), none), None);
    }

    // run's "message": with the cursor on no message it goes to the newest, and it stays within the chat's messages.
    #[test]
    fn the_cursor_starts_at_the_newest_and_stays_within_the_list() {
        assert_eq!((cursor_step(3, None, 1), cursor_step(3, None, -1)), (Some(2), Some(2)));
        assert_eq!((cursor_step(3, Some(1), -1), cursor_step(3, Some(1), 1)), (Some(0), Some(2)));
        assert_eq!((cursor_step(3, Some(0), -1), cursor_step(3, Some(2), 1)), (Some(0), Some(2)));
        assert_eq!(cursor_step(0, None, 1), None);
    }

    // markLabels: one letter each while they fit, from the home row; past the alphabet two each, none starting another.
    #[test]
    fn marks_have_one_letter_each_while_they_fit_and_two_past_the_alphabet() {
        assert_eq!(mark_labels(3), ["a", "s", "d"]);
        assert!(mark_labels(0).is_empty());
        assert_eq!(mark_labels(26).last().map(String::as_str), Some("m"));
        let labels = mark_labels(30);
        assert_eq!(labels.len(), 30);
        assert_eq!(labels.iter().collect::<HashSet<_>>().len(), 30);
        assert!(labels.iter().all(|l| l.len() == 2));
        assert!(labels.iter().all(|a| labels.iter().filter(|b| b.starts_with(a.as_str())).count() == 1));
        assert_eq!((labels[0].as_str(), labels[26].as_str()), ("aa", "sa"));
    }

    // inView: a mark 6 px into its row at its middle, kept on the window; none for a row off the window or with no size,
    // nor for one whose place what holds it clips (a list scrolled past it).
    #[test]
    fn a_mark_goes_6_px_into_its_row_at_its_middle_where_the_row_shows() {
        let b = |x: f32, y: f32, w: f32, h: f32| Bounds::new(point(px(x), px(y)), gpui::size(px(w), px(h)));
        let window = gpui::size(px(1440.), px(900.));
        let all = b(0., 0., 1440., 900.);
        assert_eq!(mark_place(b(8., 100., 272., 36.), window, all, |_| true), Some(point(px(14.), px(118.))));
        assert_eq!(mark_place(b(8., 950., 272., 36.), window, all, |_| true), None);
        assert_eq!(mark_place(b(8., 100., 0., 36.), window, all, |_| true), None);
        let list = b(300., 100., 800., 600.);
        assert_eq!(mark_place(b(300., 90., 800., 30.), window, list, |_| true), Some(point(px(306.), px(105.))));
        assert_eq!(mark_place(b(300., 70., 800., 30.), window, list, |_| true), None);
        // A row past the window's left edge has its mark at the window's edge, where the row still is.
        assert_eq!(mark_place(b(-100., 100., 300., 36.), window, all, |_| true), Some(point(px(0.), px(118.))));
    }

    // inView's elementFromPoint (#343): a row whose place 4 px past its mark's corner is under something drawn over it (a
    // dialog, a menu, a popover), as the row's hitbox says there, takes no mark; one it covers elsewhere keeps its mark.
    #[test]
    fn a_row_under_whats_drawn_over_it_takes_no_mark() {
        let b = |x: f32, y: f32, w: f32, h: f32| Bounds::new(point(px(x), px(y)), gpui::size(px(w), px(h)));
        let window = gpui::size(px(1440.), px(900.));
        let all = b(0., 0., 1440., 900.);
        // A menu over the column's two top rows, its left edge 2 px right of their marks.
        let menu = b(16., 90., 240., 80.);
        let shows = |probe: Point<Pixels>| !menu.contains(&probe);
        assert_eq!(mark_place(b(8., 100., 272., 36.), window, all, shows), None);
        assert_eq!(mark_place(b(8., 136., 272., 36.), window, all, shows), None);
        assert_eq!(mark_place(b(8., 172., 272., 36.), window, all, shows), Some(point(px(14.), px(190.))));
        let popover = b(40., 0., 200., 900.);
        assert_eq!(mark_place(b(8., 100., 272., 36.), window, all, |probe| !popover.contains(&probe)), Some(point(px(14.), px(118.))));
    }

    // The chat's request (chatRequest): r and e act only on text a person wrote.
    #[test]
    fn reply_and_edit_take_text_a_person_wrote_alone() {
        let text = GatewayMessage { id: "m".into(), content: Some("hi".into()), ..Default::default() };
        assert!(takes_keys(&text));
        let not = [
            GatewayMessage { content: Some("  ".into()), ..text.clone() },
            GatewayMessage { content: None, ..text.clone() },
            GatewayMessage { flags: Some(flags::EPHEMERAL), ..text.clone() },
            GatewayMessage { flags: Some(flags::LOADING), ..text.clone() },
            GatewayMessage { flags: Some(flags::IS_COMPONENTS_V2), ..text.clone() },
            GatewayMessage { kind: kind::VOICE, ..text.clone() },
            GatewayMessage { kind: kind::PIN_NOTICE, ..text.clone() },
            GatewayMessage { default_sticker_id: Some("ghost/wave".into()), ..text.clone() },
        ];
        for m in not {
            assert!(!takes_keys(&m), "{m:?}");
        }
    }

    // KeyboardLayer (#314): the jump marks take every key while they show, before Esc closes the sheet; the single keys
    // act with keyboard navigation on, while no field has the keys and no dialog or menu is open, and Enter, Space and the
    // arrows stay a focused control's; Esc goes on when there's no cursor to drop.
    #[test]
    fn the_layer_hears_the_single_keys_only_while_navigating() {
        let src = include_str!("keyboard.rs").replace("\r\n", "\n");
        let code = &src[..src.find("#[cfg(test)]").unwrap()];
        let layer = &code[code.find("fn layer_key(").unwrap()..code.find("/// run: a chat opened").unwrap()];
        let marks = layer.find("if self.keyboard.marks.is_some() {\n            cx.stop_propagation();\n            self.pick_mark(&key, window, cx);").unwrap();
        let help = layer.find("if self.keyboard.help && ks.key == \"escape\" {").unwrap();
        let gate = layer.find("if !self.layout.keyboard_navigation || typing(context) || self.dialog_or_menu_open(cx) {\n            return;").unwrap();
        let control = layer.find("if CONTROL_KEYS.contains(&key.as_str()) && on_control {\n            return;").unwrap();
        let clear = layer.find("if command == Command::Clear && self.keyboard.cursor.is_none() {\n            return;").unwrap();
        assert!(marks < help && help < gate && gate < control && control < clear);
        assert!(layer.contains("let on_control = window.focused(cx).is_some_and(|f| f != self.focus);"));
        assert!(layer.contains("cx.stop_propagation();\n        self.run_command(command, true, window, cx);"));
        assert!(code.contains("context.iter().any(|c| c.contains(\"TextInput\") || c.contains(\"MessageBox\"))"));
        // A chat opened by navigation leaves the user navigating, 600 ms; one opened by a shortcut, writing.
        assert!(code.contains("const KEEP_NAVIGATING: Duration = Duration::from_millis(600);"));
        assert_eq!(code.matches("self.opening(navigating);").count(), 3);
        // The marks show over the chats and the sheet, under the dialogs (z-[400]).
        assert!(code.contains("deferred(div().absolute().top_0().left_0().size_full().children(chips)).with_priority(400)"));
        assert!(code.contains(".top(m.at.y - px(10.))") && code.contains(".font_family(faces::MONO)") && code.contains(".bg(th.c.accent)\n                .shadow_md()"));
    }

    // Leaving the message box (handleEscape, leaveMessageBox): Esc drops the reply being written, else with keyboard
    // navigation on leaves the box, the cursor on the newest message; a chat navigation opens doesn't take the keys to
    // its box (keepNavigating); writing anywhere drops the cursor (onFocusIn).
    #[test]
    fn esc_leaves_the_box_for_the_messages_and_a_chat_navigation_opens_keeps_the_keys() {
        let view = include_str!("../chat/view.rs").replace("\r\n", "\n");
        assert!(view.contains("if this.room_views.get_mut(&key_id).is_some_and(|v| v.reply.take().is_some()) {\n                        cx.notify();\n                    } else if this.layout.keyboard_navigation {\n                        this.leave_message_box(window, cx);"));
        assert!(view.contains("if !self.keyboard.keeps_navigating() {\n                let handle = gpui::Focusable::focus_handle(input.read(cx), cx);\n                window.focus(&handle);"));
        // Each row of the focused pane's chat notes its place, and the cursor's has its ring and, but a notice's, its hint.
        assert!(view.contains("cursor: self.keyboard.cursor.as_deref() == Some(m.id.as_str()),\n                    focused,"));
        assert_eq!(view.matches(".children(keyboard_marks(row, Some(12.), th))").count(), 3, "the call, history and pin notices");
        assert!(view.contains(".child(body)\n        .children(keyboard_marks(row, Some(0.), th))\n        .children(cursor_hint(row, 12., th));"));
        assert!(view.contains(".child(line)\n        .children(keyboard_marks(row, None, th))\n        .children(cursor_hint(row, 40., th));"));
        let src = include_str!("keyboard.rs").replace("\r\n", "\n");
        let code = &src[..src.find("#[cfg(test)]").unwrap()];
        assert!(code.contains("pub(crate) fn leave_message_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {\n        window.focus(&self.focus);"));
        assert!(code.contains("if self.keyboard.cursor.is_some() && typing(&window.context_stack()) {\n            self.keyboard.cursor = None;"));
        let shell = include_str!("mod.rs").replace("\r\n", "\n");
        assert!(shell.contains("self.keyboard_frame(window, cx);"));
    }

    // The jump marks' rows ([data-jump]): the spaces column's Friends, Call history, chats and their More, Spaces and the
    // quiet ones, rooms; the Now section's calls, voice rooms and online friends with their More. A mark does what a
    // click on its row does (el.click(): no modifier, so a chat opens in the focused pane).
    #[test]
    fn the_columns_rows_take_jump_marks() {
        let spot = "crate::shell::keyboard::jump_spot(";
        let sidebar = include_str!("sidebar.rs").replace("\r\n", "\n");
        for (id, click) in [
            ("\"friends-row\"", "jump_spot(|this, _, cx| this.show_friends_view(cx))"),
            ("\"call-history-row\"", "jump_spot(|this, _, cx| this.toggle_calls(cx))"),
            ("\"conv-{}\"", "move |this, _, cx| this.open_conversation(&id, OpenHow::Here, cx)"),
            ("\"more-chats\"", "this.chats_expanded = !this.chats_expanded;\n                        cx.notify();"),
            ("\"quiet-spaces\"", "this.space_tree.quiet_open = !open;\n                                this.save_tree(cx);"),
            ("\"space-{}\"", "move |this, _, cx| this.toggle_space(&id, cx)"),
            ("\"room-{}\"", "if can_join {\n                        this.open_room(&space, &room, OpenHow::Here, cx);"),
        ] {
            let at = sidebar.find(&format!(".id({id}")).or_else(|| sidebar.find(&format!("format!({id}"))).unwrap_or_else(|| panic!("{id}"));
            let row = &sidebar[at..];
            let head = &row[..row.find(".h(px(").unwrap()];
            assert!(head.contains(spot) && head.contains(click), "{id}");
        }
        assert_eq!(sidebar.matches(spot).count(), 7);
        let now = include_str!("now.rs").replace("\r\n", "\n");
        for (id, click) in [
            ("now-call-{id}", "move |this, _, cx| this.open_conversation(&open, OpenHow::Here, cx)"),
            ("now-room-{room_id}", "move |this, _, cx| this.open_room(&space, &room, OpenHow::Here, cx)"),
            ("now-friend-{uid}", "move |this, _, cx| this.open_friend_dm(&uid, OpenHow::Here, cx)"),
        ] {
            let row = &now[now.find(&format!(".id(SharedString::from(format!(\"{id}\")))")).unwrap()..];
            let head = row.lines().take(7).collect::<Vec<_>>().join("\n");
            assert!(head.contains(spot) && head.contains(click), "{id}");
        }
        assert!(now.contains(".id(\"now-more-friends\")\n                            .relative()\n                            .child(crate::shell::keyboard::jump_spot(|this, _, cx| this.show_friends_view(cx)))"));
        assert_eq!(now.matches(spot).count(), 4);
    }
}
