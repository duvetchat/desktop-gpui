//! Chat.svelte and MessageList.svelte for a room: the list, newest at the bottom and kept there as messages come, its
//! flat rows (the avatar's 52 px gutter, then the author's line on a group's first row, and the message), the day's
//! separator, the "new messages" line, notices, sends still going or failed, reactions; the chat's start above its
//! oldest message; and the message box under it. A room is acked as its list reaches its newest message.
use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Entity, FontWeight, InteractiveElement, IntoElement, ListAlignment, ListState,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window, div, list, prelude::*, px,
    relative,
};

use crate::motion::Moving;
use crate::chat::groups::{GroupShape, day_label, group_shapes, head_time, short_clock_time};
use crate::chat::markdown::Tone;
use crate::chat::message_window::{Heading, WINDOW_MARGIN, WINDOW_REST_MS, key_heading, window_ends, window_rows};
use crate::chat::model::{GatewayMessage, MessageReaction, kind};
use crate::common::avatar_url;
use crate::i18n::{t, tv};
use crate::model::Space;
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{Theme, faces, theme};
use crate::ui::{self, LitHover, avatar::avatar, focus::FocusStop, message_box::{MenuKey, MessageBox, MessageBoxEvent}};

/// One chat's message box as the view keeps it, which every pane on the chat shares: its draft, its reply, its
/// suggestions and its command, as the source's drafts are the chat's. Each pane's list of the chat is its own
/// (PaneList).
pub struct RoomView {
    pub input: Entity<MessageBox>,
    /// The message the box replies to, and whether the reply mentions its author (the reply bar's @).
    pub reply: Option<(String, bool)>,
    /// What the box suggests for the text before its caret.
    pub suggest: Option<crate::chat::composer::Suggest>,
    /// The files the next message takes (the draft's files).
    pub files: Vec<crate::store::messages::DraftFile>,
    /// The room's Space, the "/" menu and the box in command mode.
    pub space: String,
    pub command_menu: Option<crate::chat::command_mode::CommandMenu>,
    pub command: Option<crate::chat::command_mode::CommandMode>,
    /// A thread's box (threadDraft, `thread:<root id>`): its room and its root. Its draft is the thread's own.
    pub thread: Option<(String, String)>,
    /// The file dialog is open for it: its files come into this box (attach_files).
    pub picking: bool,
    /// Where Chat's Ctrl+↑ and Ctrl+↓ are in the messages they reply to (replyMessageIndex), and Ctrl+Shift+↑ and ↓ in
    /// the user's own they edit (editMessageIndex), counted from the newest: none before a step, once the reply or the
    /// edit goes, and when no pane shows the chat (chat::shortcuts).
    pub(crate) reply_step: Option<usize>,
    pub(crate) edit_step: Option<usize>,
    /// Its box's next change is a key typed outside it (focusAndInsert), which looks for no suggestions.
    pub(crate) quiet_change: bool,
}

/// A pane's list of the chat it shows, for the visit (#334): as each PaneView mounts a MessageList of its own, two panes
/// on one chat scroll, place and mark it apart: its GPUI list, what it held at the last frame (to splice what changed) and
/// its jump; its "new messages" line is the pane's read state's (reads.rs), which places the visit at it.
pub struct PaneList {
    /// The chat it lists.
    pub(crate) chat: String,
    list: ListState,
    first: Option<String>,
    last: Option<String>,
    /// What its items were at the last frame, none before the first.
    shape: Option<Shape>,
    /// The jump the list last scrolled to.
    scrolled_to: Option<String>,
    /// The message whose edit a step opened, brought into view as the list next draws.
    pub(crate) reveal_edit: Option<String>,
    /// Its rows as the list drew them last: what the steps and keyboard navigation go through.
    rows: Rc<Vec<Row>>,
    /// The window (#865): the way its reader goes, from the wheel and the keys (set first as the visit is placed, and
    /// again as its list goes to its line, `headed`); what the list was as it last moved or changed, since when, and
    /// whether its window was tried since, as it keeps only its window once that stood WINDOW_REST_MS; and whether a
    /// timer to draw it again then is out.
    heading: Heading,
    pub(crate) headed: bool,
    rest: Option<(Rest, std::time::Instant, bool)>,
    rest_timer: bool,
    /// A page landed and the rows behind its reader are still to go (#871), on a frame that laid the page out.
    landed: bool,
    /// The «new messages» count at its most, by the read position the line goes after: the window takes away messages
    /// after the line that are still new, and the count holds until the line moves (#865).
    unread_peak: (Option<String>, usize),
    /// Arrow Up's edit on a list that didn't reach the present, waiting for its newest page (#865).
    edit_when_present: bool,
}

impl PaneList {
    fn new(chat: &str) -> Self {
        let list = ListState::new(0, ListAlignment::Bottom, px(800.));
        Self {
            chat: chat.to_string(),
            list,
            first: None,
            last: None,
            shape: None,
            scrolled_to: None,
            reveal_edit: None,
            rows: Rc::default(),
            heading: Heading::Up,
            headed: false,
            rest: None,
            rest_timer: false,
            landed: false,
            unread_peak: (None, 0),
            edit_when_present: false,
        }
    }

    /// tryEditLastMessage on a list that doesn't reach the present (#865): it goes to its end, as the jump to the newest
    /// message takes it, and the edit opens once its newest page is in.
    pub(crate) fn edit_once_present(&mut self) {
        self.edit_when_present = true;
        scroll_list(&self.list, ListScroll::End(true));
    }

    /// The messages its list drew last, oldest first, as the chat shows them: a conversation's with the text this
    /// device holds.
    pub(crate) fn shown(&self) -> impl DoubleEndedIterator<Item = &GatewayMessage> {
        self.rows.iter().map(|r| &r.message)
    }

    /// messagesIn: the chat's messages from the top of its list to the bottom, as it drew them last.
    pub(crate) fn drawn_ids(&self) -> Vec<String> {
        self.rows.iter().map(|r| r.message.id.clone()).collect()
    }

    /// The message `id` as the list drew it, and whether it's the user's own.
    pub(crate) fn drawn(&self, id: &str) -> Option<(&GatewayMessage, bool)> {
        self.rows.iter().find(|r| r.message.id == id).map(|r| (&r.message, r.mine))
    }

    /// placeCursor's scrollIntoView({block: "nearest"}): the list scrolls to show the row of `id` whole, with its hint's
    /// room under it (bring), unless it shows them so already, which leaves a list following its newest messages as it
    /// is.
    pub(crate) fn reveal(&self, id: &str) {
        let Some(i) = self.rows.iter().position(|r| r.message.id == id) else { return };
        let ix = ABOVE + i;
        let below = ix > self.list.logical_scroll_top().item_ix;
        match bring(crate::shell::keyboard::drawn_at(id), self.list.viewport_bounds(), below) {
            Bring::Stay => {}
            Bring::ToRow(then) => {
                self.list.scroll_to_reveal_item(ix);
                // At the list's top the row has its hint's room under it.
                let top = self.list.logical_scroll_top();
                if top.item_ix != ix || top.offset_in_item > px(0.) {
                    self.list.scroll_by(then);
                }
            }
            Bring::Down(by) => self.list.scroll_by(by),
        }
    }
}

/// How far the cursor's hint reaches under its row (-bottom-3).
const HINT_BELOW: f32 = 12.;

/// How placeCursor moves a list to bring the cursor's row into view with the room its hint takes under it (#344): a row
/// only just in view at the list's bottom would have its hint cut there, by the list's clip. A row without a hint (a
/// notice, a message being sent) gets the room too.
#[derive(Debug, PartialEq)]
enum Bring {
    /// The row shows whole, its hint's room under it.
    Stay,
    /// The list scrolls to the row (scroll_to_reveal_item: a row above what shows to the list's top, one below to its
    /// bottom, or to its top past rows not measured yet), then down by this much more from its bottom.
    ToRow(gpui::Pixels),
    /// The list scrolls down by this much: the row's bottom comes up to the hint's room over the list's bottom, its top
    /// no higher than the list's.
    Down(gpui::Pixels),
}

/// `drawn`: where the list drew the row last, if it did; `viewport`: the list's bounds; `below`: whether the row comes
/// after the first one the list shows, so that a row it didn't draw is under what shows. A row whose top shows comes up
/// by what the list cuts of it and of its room, its top no higher than the list's; one above goes to the list's top,
/// its hint under it; one below what shows to the list's bottom, then up by the room.
fn bring(drawn: Option<gpui::Bounds<gpui::Pixels>>, viewport: gpui::Bounds<gpui::Pixels>, below: bool) -> Bring {
    match drawn {
        None => Bring::ToRow(if below { px(HINT_BELOW) } else { px(0.) }),
        Some(row) if row.top() < viewport.top() => Bring::ToRow(px(0.)),
        Some(row) => {
            let by = (row.bottom() + px(HINT_BELOW) - viewport.bottom()).min(row.top() - viewport.top());
            if by > px(0.) { Bring::Down(by) } else { Bring::Stay }
        }
    }
}

/// The list `pane` draws `chat` in (#334): the one it has while its visit goes on, else a new visit's.
pub(crate) fn pane_list<'a>(lists: &'a mut std::collections::HashMap<String, PaneList>, pane: &str, chat: &str) -> &'a mut PaneList {
    let list = lists.entry(pane.to_string()).or_insert_with(|| PaneList::new(chat));
    if list.chat != chat {
        *list = PaneList::new(chat);
    }
    list
}

/// As a frame starts: a pane's list ends its visit with its pane, and as the pane shows another chat or none (`shown`:
/// each pane and the chat it shows). Under the Friends view the panes keep theirs, as the source keeps their chats.
pub(crate) fn keep_visits<'a>(lists: &mut std::collections::HashMap<String, PaneList>, shown: impl IntoIterator<Item = (&'a str, Option<&'a str>)>) {
    let shown: std::collections::HashMap<&str, Option<&str>> = shown.into_iter().collect();
    lists.retain(|pane, list| shown.get(pane.as_str()).copied().flatten() == Some(list.chat.as_str()));
}

/// What a row needs, read once a frame.
#[derive(Clone)]
struct Row {
    message: GatewayMessage,
    shape: GroupShape,
    divider: Option<usize>,
    author: String,
    avatar: Option<String>,
    mine: bool,
    failed: bool,
    is_bot: bool,
    hovered: bool,
    /// MessageList's highlighted message: the one the box replies to, while the reply lasts, else the one a jump went
    /// to, for 3 s.
    highlighted: bool,
    /// Whether the author is a member the Space has loaded (a click on them opens their profile), and their name's colour.
    member: bool,
    color: Option<gpui::Hsla>,
    /// The author's custom status (its text, its emoji), whose emoji goes after their name (#845): author_status.
    status: (Option<String>, Option<String>),
    /// The editor's box when this message is being edited, and whether it's saving.
    editing: Option<Entity<crate::ui::message_box::MessageBox>>,
    /// A mention of the user (its text names them, or it replies to them with the @ on): whether it's the oldest of a
    /// run of them that meet, and whether it's alone.
    mention: Option<(bool, bool)>,
    /// Bubbles, not flat rows (Settings → Appearance).
    bubbles: bool,
    /// Where its fade up into its place is, eased, while it runs: a message that just came (RowFades).
    fade: Option<f32>,
    /// Keyboard navigation's cursor is on it.
    cursor: bool,
    /// It's in the focused pane's chat, on screen: the cursor and the jump marks go by its place.
    focused: bool,
    /// What it does with the keyboard's focus (#316).
    focus: Option<RowFocus>,
    /// Its hover bar's buttons while it shows (barShown, #331): its quick reactions in the order they took as it showed,
    /// kept while it does (#332); a notice's Delete (#333).
    bar: Option<Vec<crate::chat::actions::BarButton>>,
}

/// How long a row's fade up runs (app.css's message-in, #781).
const FADE_MS: u128 = 180;
/// How far below its place a row fading up starts.
const FADE_RISE: f32 = 4.;

/// rowFades (lib/arrivals.ts, #781): the rows of one message list that fade up as it draws them, each once: those of
/// messages that just came (State::just_came), new to the list since it last drew. Nothing fades as the list opens on a
/// chat, nor before its first page is in, nor while it shows a jump's pages, where what comes below is a page of
/// history: it draws what it has at once. A row drawn already doesn't fade again, not as its list draws it again (an
/// edit, a reaction) nor as it comes back a moment later (a jump's pages left it out, the present's brought it back).
/// Each list follows its own rows: a chat shown in two panes fades a message in both.
#[derive(Default)]
pub struct RowFades {
    chat: Option<String>,
    /// Whether the list drew this chat with its first page in (MessageList's placeVisit).
    placed: bool,
    drawn: std::collections::HashSet<String>,
    /// The rows it faded, while they still count as just come: after that, `came` holds them back by itself.
    faded: std::collections::HashSet<String>,
    /// The rows fading, and since when (ms since the epoch).
    fading: std::collections::HashMap<String, u128>,
}

impl RowFades {
    /// As the list draws `ids`, its chat's rows: the chat they are of, whether its first page is in (`loaded`), and
    /// whether it is at the chat's newest messages rather than on a jump's pages (`present`). The rows that start to
    /// fade.
    pub fn step(&mut self, chat: &str, ids: &[&str], loaded: bool, present: bool, now: u128, came: impl Fn(&str) -> bool) -> Vec<String> {
        if self.chat.as_deref() != Some(chat) {
            *self = RowFades { chat: Some(chat.to_string()), ..RowFades::default() };
        }
        self.faded.retain(|id| came(id.as_str()));
        self.fading.retain(|_, at| now.saturating_sub(*at) < FADE_MS);
        let fresh: Vec<String> = if self.placed && present {
            ids.iter().filter(|id| !self.drawn.contains(**id) && !self.faded.contains(**id) && came(**id)).map(|id| id.to_string()).collect()
        } else {
            vec![]
        };
        for id in &fresh {
            self.faded.insert(id.clone());
            self.fading.insert(id.clone(), now);
        }
        self.drawn = ids.iter().map(|id| id.to_string()).collect();
        self.placed |= loaded;
        fresh
    }

    /// Where a row's fade is at `now`, eased (about message-in's cubic-bezier(0.2, 0.9, 0.3, 1)): none once it's over.
    pub fn progress(&self, id: &str, now: u128) -> Option<f32> {
        let at = self.fading.get(id)?;
        let t = now.saturating_sub(*at) as f32 / FADE_MS as f32;
        (t < 1.).then(|| gpui::ease_out_quint()(t))
    }

    /// Whether a row of it still fades, for the next frame to go on with it.
    pub fn running(&self, now: u128) -> bool {
        self.fading.values().any(|at| now.saturating_sub(*at) < FADE_MS)
    }
}

/// Where a list's rows and its tab stop's bar were drawn last, in the window (#316): what the keys scroll by and open
/// the menus at.
#[derive(Default)]
pub struct Drawn {
    /// Each message row drawn: its message's ID and its bounds.
    rows: Vec<(String, gpui::Bounds<gpui::Pixels>)>,
    /// The message whose bar the stop drew, and its buttons' bounds, in their order.
    pub bar_of: String,
    pub bar: Vec<gpui::Bounds<gpui::Pixels>>,
    /// What its rows draw over the rows after them (OverRows, #344), each with the clip it was laid out in: handed over
    /// as the list paints its rows, for paint_over_rows to paint once it painted them all. room_chat's take of the last
    /// frame's Drawn drops whatever a frame left, as an element lasts its frame alone.
    above: Vec<(AnyElement, gpui::ContentMask<gpui::Pixels>)>,
    /// Each part of a row that takes the pointer as this frame paints it (hover_probe: a row's box, its bar), with its
    /// hitbox, in the order they're painted, the front-most last: what read_hover says the row under the pointer from,
    /// once the list painted them all (#336, #369).
    probes: Vec<(String, gpui::HitboxId)>,
}

impl Drawn {
    /// A row as it's laid out: a list that lays its items out again in a frame (an autoscroll) draws a row twice, and its
    /// last place counts, as the jump marks' do (keyboard.rs's spot).
    fn place(&mut self, id: String, at: gpui::Bounds<gpui::Pixels>) {
        self.rows.retain(|(x, _)| *x != id);
        self.rows.push((id, at));
    }
}

/// What a row does with the keyboard's focus (#316): its list's part of the window, whose stop a press on the row moves
/// to it; where its list's rows were drawn; and, on the stop, whether the keyboard put the focus there (its ring and its
/// bar, :focus-visible) and on which button of its bar. `more`: its message's More menu is open from this list
/// (moreMenuFor, #368), which its bar's More shows picked and Esc gives the focus back to.
#[derive(Clone)]
pub struct RowFocus {
    pub region: gpui::EntityId,
    pub drawn: Rc<RefCell<Drawn>>,
    pub stop: bool,
    pub keyed: bool,
    pub on: Option<usize>,
    pub more: bool,
}

/// A list's keyboard focus (MessageList's lastFocusedId and focusedMessageId, #316), each pane's list its own.
pub struct ListFocus {
    /// The chat the list shows: another starts again from its newest message.
    chat: Option<String>,
    handle: gpui::FocusHandle,
    /// The message focused last.
    last: Option<String>,
    /// Whether the keyboard put the focus there: a press's focus shows no ring and no bar.
    keyboard: bool,
    /// Whether the press that put the focus there was on the message's text (MESSAGE_BODY, its own tabindex of -1,
    /// #337), whose keys are its own until the keyboard moves the focus: a press anywhere else in the list puts it on the
    /// message's row.
    text: bool,
    /// A press on a message's text, noted by the text's own handler for the list's handler of the same press (on_press).
    pressed_text: bool,
    /// The button of the stop's bar that has the focus.
    bar_at: Option<usize>,
    /// A menu the keys opened before its row, or its bar, was drawn: the message, the bar's button it was opened on, and
    /// the frames left to wait for them.
    menu_soon: Option<(String, Option<usize>, u8)>,
    drawn: Rc<RefCell<Drawn>>,
    /// The quick reactions of each bar showing, by its message, in the order it took as it showed (#332).
    bars: std::collections::HashMap<String, Vec<String>>,
}

impl ListFocus {
    fn new(handle: gpui::FocusHandle) -> Self {
        ListFocus { chat: None, handle, last: None, keyboard: true, text: false, pressed_text: false, bar_at: None, menu_soon: None, drawn: Rc::default(), bars: Default::default() }
    }
}

/// How many frames a menu the keys opened waits for its row to be scrolled in and its bar drawn.
const MENU_FRAMES: u8 = 4;

/// What a key does while a message has the focus (lib/message-focus.ts' RowKey).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKey {
    Older,
    Newer,
    Oldest,
    Newest,
    Menu,
}

/// rowKey: ↑ and ↓ to the older and newer message, Home and End to the oldest and newest, Enter or the menu key to its
/// menu, and Shift+F10, the menu key where a keyboard has none. Any other key, or one with a modifier, does nothing.
pub fn row_key(k: &gpui::Keystroke) -> Option<RowKey> {
    let m = &k.modifiers;
    if k.key == "f10" && m.shift && !m.alt && !m.control && !m.platform {
        return Some(RowKey::Menu);
    }
    if m.shift || m.alt || m.control || m.platform {
        return None;
    }
    match k.key.as_str() {
        "up" => Some(RowKey::Older),
        "down" => Some(RowKey::Newer),
        "home" => Some(RowKey::Oldest),
        "end" => Some(RowKey::Newest),
        "enter" | "menu" => Some(RowKey::Menu),
        _ => None,
    }
}

/// What a key does where a press put the list's focus on a message's text (#337).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextKey {
    Edit,
    Nothing,
    List,
}

/// MESSAGE_BODY's onkeydown, and rowKeys leaving alone what isn't the row's: Enter, whatever is held with it as its
/// `e.key` is, edits one's own message that can be edited and does nothing else there; ↑ ↓ Home End don't move between
/// messages from its text; any other key (Tab, the menu key, Shift+F10) is the list's, as from the message's row.
fn text_key(k: &gpui::Keystroke, editable: bool) -> TextKey {
    if k.key == "enter" {
        return if editable { TextKey::Edit } else { TextKey::Nothing };
    }
    match row_key(k) {
        Some(RowKey::Older | RowKey::Newer | RowKey::Oldest | RowKey::Newest) => TextKey::Nothing,
        _ => TextKey::List,
    }
}

/// rowToward: the message the focus goes to from `from`, in a list given newest first; none where there is none that way.
pub fn row_toward<'a>(ids: &[&'a str], from: &str, key: RowKey) -> Option<&'a str> {
    let at = ids.iter().position(|id| *id == from)?;
    let to = match key {
        RowKey::Older => at + 1,
        RowKey::Newer => at.checked_sub(1)?,
        RowKey::Oldest => ids.len() - 1,
        RowKey::Newest => 0,
        RowKey::Menu => return None,
    };
    if to == at { None } else { ids.get(to).copied() }
}

/// tabStop: the list's one tab stop, the message focused last while it's still there, else the newest.
pub fn tab_stop<'a>(ids: &[&'a str], last: Option<&str>) -> Option<&'a str> {
    last.and_then(|last| ids.iter().copied().find(|id| *id == last)).or_else(|| ids.first().copied())
}

/// Where Tab takes the focus in a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TabTo {
    Message,
    Button(usize),
    Out,
}

/// Tab from the stop (`on` none) or from a button of its bar, which has `n` buttons (none while it shows no bar): into
/// the bar and along it, then out of the list; Shift+Tab back along it to the message, and from the message on to the
/// window's own Shift+Tab, which takes the focus to the stop before the list (#338).
fn tab_to(on: Option<usize>, n: usize, back: bool) -> Option<TabTo> {
    match (on, back) {
        (None, false) if n > 0 => Some(TabTo::Button(0)),
        (None, false) => Some(TabTo::Out),
        (None, true) => None,
        (Some(0), true) => Some(TabTo::Message),
        (Some(i), true) => Some(TabTo::Button(i - 1)),
        (Some(i), false) if i + 1 < n => Some(TabTo::Button(i + 1)),
        (Some(_), false) => Some(TabTo::Out),
    }
}

/// focus()'s scroll into view: the list's item `ix`, drawn last at `at` (none when it wasn't), wholly in view at the
/// nearer edge; the newest by following the list's end again.
fn reveal(list: &ListState, ix: usize, at: Option<gpui::Bounds<gpui::Pixels>>, newest: bool) {
    if newest {
        list.scroll_to(gpui::ListOffset { item_ix: list.item_count(), offset_in_item: px(0.) });
        return;
    }
    let view = list.viewport_bounds();
    if !at.is_some_and(|b| b.top() >= view.top() && b.bottom() <= view.bottom()) {
        // Above the first item in view it goes to the top, below it to the bottom. A list that follows its end has every
        // message above its bottom, so one not wholly in view is cut at the top.
        list.scroll_to_reveal_item(ix);
    }
}

/// What a key scrolls a list by where rowKeys leaves the key to the browser, which scrolls the list's scroller (#340).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListScroll {
    /// ↑ (false) or ↓ (true): a line.
    Line(bool),
    /// PgUp (false) or PgDn (true): a page.
    Page(bool),
    /// Home (false) or End (true): to the list's start or its end.
    End(bool),
}

/// The keys rowKeys leaves to the browser, which scrolls the list by them: PgUp and PgDn anywhere in it, and ↑ ↓ Home
/// End where they aren't the row's (`arrows`: on a button of its bar, or on its text, MESSAGE_BODY's own). None with a
/// modifier, nor for Space, which Chat puts in the box.
fn scroll_key(k: &gpui::Keystroke, arrows: bool) -> Option<ListScroll> {
    let m = &k.modifiers;
    if m.shift || m.alt || m.control || m.platform {
        return None;
    }
    match k.key.as_str() {
        "pageup" => Some(ListScroll::Page(false)),
        "pagedown" => Some(ListScroll::Page(true)),
        "up" if arrows => Some(ListScroll::Line(false)),
        "down" if arrows => Some(ListScroll::Line(true)),
        "home" if arrows => Some(ListScroll::End(false)),
        "end" if arrows => Some(ListScroll::End(true)),
        _ => None,
    }
}

/// Chromium's scroll by a line, for the arrows (ScrollableArea::LineStep's kPixelsPerLineStep).
const LINE_STEP: f32 = 40.;
/// Chromium's scroll by a page, for PgUp and PgDn: seven eighths of what shows (ScrollableArea::PageStep's
/// kMinFractionToStepWhenPaging), an eighth of it kept in sight.
const PAGE_STEP: f32 = 0.875;

/// Where a key's scroll takes a list whose top is `now` px down its content, `height` px of which show and `max` px of
/// which are past what shows: within its ends. None for Home and End, which go by the list's items.
fn scrolled_to(s: ListScroll, now: gpui::Pixels, height: gpui::Pixels, max: gpui::Pixels) -> Option<gpui::Pixels> {
    let to = match s {
        ListScroll::Line(down) => now + if down { px(LINE_STEP) } else { -px(LINE_STEP) },
        ListScroll::Page(down) => now + if down { height * PAGE_STEP } else { -(height * PAGE_STEP) },
        ListScroll::End(_) => return None,
    };
    Some(to.min(max).max(px(0.)))
}

/// A key's scroll, made as the wheel's is (set_offset_from_scrollbar keeps the list within its ends, and following its
/// end again once it's there), from where the list shows now: its end while it follows it, its logical top past its
/// last item then. It stops where the rows aren't measured yet, so Home and End name the item they go to.
fn scroll_list(list: &ListState, s: ListScroll) {
    let max = list.max_offset_for_scrollbar().height;
    let now = (-list.scroll_px_offset_for_scrollbar().y).min(max);
    match scrolled_to(s, now, list.viewport_bounds().size.height, max) {
        Some(to) => list.set_offset_from_scrollbar(gpui::point(px(0.), -to)),
        None => list.scroll_to(gpui::ListOffset { item_ix: if s == ListScroll::End(true) { list.item_count() } else { 0 }, offset_in_item: px(0.) }),
    }
}

/// The items a list shows by the heights it measured, from the one at its top to the last whose top is above its
/// bottom, once a scroll is in: its scroll handler gets the range from before the scroll, and doesn't hear the keys'.
fn in_view(list: &ListState) -> std::ops::Range<usize> {
    let top = list.logical_scroll_top().item_ix;
    let bottom = list.viewport_bounds().bottom();
    let mut end = top;
    while end < list.item_count() && list.bounds_for_item(end).is_some_and(|b| b.top() < bottom) {
        end += 1;
    }
    top..end
}

/// handleScroll's pages: the older page once the list shows an item within 2 of its start, the newer one once it shows
/// one within 2 of its end, of its `count` items (the rows above and under its messages, and the room under its newest
/// message, among them).
fn pages_for(in_view: &std::ops::Range<usize>, count: usize, has_more: bool, more_below: bool) -> (bool, bool) {
    (has_more && in_view.start <= 2, more_below && in_view.end + 2 >= count)
}

/// The pages a chat's list asks for as it shows now (pages_for).
fn ask_pages(list: &ListState, room: &str, has_more: bool, more_below: bool, cx: &mut App) {
    let (older, newer) = pages_for(&in_view(list), list.item_count(), has_more, more_below);
    if older {
        store(cx).update(cx, |s, cx| s.load_older(room, cx));
    }
    if newer {
        store(cx).update(cx, |s, cx| s.load_newer(room, cx));
    }
}

/// The list's items above its messages (#452): one, MessageList's top sentinel while there are older messages, else the
/// chat's start, else nothing (its first page failed). A message's item is its row's index past it.
const ABOVE: usize = 1;

/// What a chat's list holds: its rows, then on a jump's pages the row that says newer messages are below (`below`), then
/// the room it leaves over the composer bar.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    rows: usize,
    below: usize,
}

impl Shape {
    fn count(self) -> usize {
        ABOVE + self.rows + self.below + 1
    }
}

/// The list's items brought from what it held at the last frame (`was`) to what it holds now, keeping the reader's
/// place: `first_kept` and `last_kept` say whether its oldest message, and its newest one not being sent, stayed.
/// - An older page goes in under the row above the messages. A reader on that row (its spinner) gets the page's newest
///   message in its place, as the browser, which never anchors on the source's sentinel, keeps the message under it.
/// - Messages that came, or a newer page, go in under the last message. A reader at the bottom of a jump's pages stays
///   where they are, the page under what they see: the source's bottom sentinel isn't the browser's anchor either.
/// - Anything else (a jump's pages, a list cut back) lays the list out anew.
fn splice_list(list: &ListState, was: Option<Shape>, now: Shape, first_kept: bool, last_kept: bool) {
    let Some(was) = was else {
        list.reset(now.count());
        return;
    };
    if !first_kept && last_kept && now.rows > was.rows {
        let came = now.rows - was.rows;
        let top = list.logical_scroll_top();
        list.splice(ABOVE..ABOVE, came);
        if top.item_ix < ABOVE {
            list.scroll_to(gpui::ListOffset { item_ix: ABOVE + came - 1, offset_in_item: top.offset_in_item });
        }
    } else if first_kept && now.rows > was.rows {
        if was.below > 0 && list.logical_scroll_top().item_ix >= list.item_count() {
            hold_place(list);
        }
        list.splice(ABOVE + was.rows..ABOVE + was.rows, now.rows - was.rows);
    } else if !(first_kept && last_kept && now.rows == was.rows) {
        list.reset(now.count());
        return;
    }
    if now.below != was.below {
        list.splice(ABOVE + now.rows..ABOVE + now.rows + was.below, now.below);
    }
}

/// A list that follows its end (GPUI's bottom-aligned list without a scroll top of its own) held where it shows: its
/// scroll top set to the item at its top, a viewport above its end, so what goes in under it doesn't move it.
fn hold_place(list: &ListState) {
    list.scroll_by(-list.viewport_bounds().size.height);
}

/// The window's cut (#865) of a chat's list as it shows now: the rows in view, `ahead` more the way its reader goes and
/// the few past them the other way (chat::message_window), with the rows that must stay (a video playing, the one the
/// list's keyboard focus is on, `focus`); the others go from the chat's list (Store::cut_room) after the frame.
#[allow(clippy::too_many_arguments)]
fn cut_to_window(list: &ListState, rows: &[Row], heading: Heading, at_bottom: bool, focus: Option<&str>, ahead: usize, chat: &str, cx: &mut App) {
    let shown = in_view(list);
    if shown.end <= ABOVE || shown.start >= ABOVE + rows.len() {
        return;
    }
    let first = shown.start.max(ABOVE) - ABOVE;
    let last = shown.end.min(ABOVE + rows.len()) - ABOVE - 1;
    let playing = crate::media::player::playing();
    let stays = |i: usize| rows.get(i).is_some_and(|r| focus == Some(r.message.id.as_str()) || plays_video(&r.message, &playing));
    let Some(kept) = window_rows(rows.len(), first, last, heading, at_bottom, stays, ahead) else { return };
    let ids: Vec<&str> = rows.iter().map(|r| r.message.id.as_str()).collect();
    let listed = |id: &str| rows.iter().any(|r| r.message.id == id && !r.message.is_pending() && !r.message.is_ephemeral());
    let Some((from, to)) = window_ends(&ids, kept, listed) else { return };
    let chat = chat.to_string();
    cx.defer(move |cx| store(cx).update(cx, |s, cx| s.cut_room(&chat, from.as_deref(), to.as_deref(), cx)));
}

/// What a list's rest goes by (restSoon's triggers, #865): where it shows, its items and their ends, a page on its way,
/// an edit or a thread open, whether its visit is placed and whether it's the only list of its chat on screen.
#[derive(Clone, Debug, PartialEq)]
struct Rest {
    top: (usize, f32),
    shape: Option<Shape>,
    first: Option<String>,
    last: Option<String>,
    loading: bool,
    editing: bool,
    thread: bool,
    placed: bool,
    alone: bool,
}

/// MessageList's isAtBottom: within 50 px of its end, where the window keeps all of the list's bottom (#865).
const AT_BOTTOM: f32 = 50.;

/// The runs of rows `was` had that `now` doesn't, as (start, length) in `was`, when `now` is `was` with rows taken out
/// and none added or moved (a window's cut, a deletion); none otherwise.
fn removed_runs(was: &[&str], now: &[&str]) -> Option<Vec<(usize, usize)>> {
    if now.len() >= was.len() {
        return None;
    }
    let (mut runs, mut i, mut j) = (vec![], 0, 0);
    while i < was.len() {
        if now.get(j) == Some(&was[i]) {
            i += 1;
            j += 1;
            continue;
        }
        let start = i;
        while i < was.len() && now.get(j) != Some(&was[i]) {
            i += 1;
        }
        runs.push((start, i - start));
    }
    (j == now.len()).then_some(runs)
}

/// Rows taken out of a list (`runs`, in what it held: a window's cut, a deletion): each run leaves its items, the last
/// first, and the reader's place stays, as GPUI moves its top for what goes above it; then the row under the messages
/// comes or goes.
fn splice_out(list: &ListState, was: Shape, now: Shape, runs: &[(usize, usize)]) {
    for &(start, len) in runs.iter().rev() {
        list.splice(ABOVE + start..ABOVE + start + len, 0);
    }
    if now.below != was.below {
        list.splice(ABOVE + now.rows..ABOVE + now.rows + was.below, now.below);
    }
}

/// mustStay's player (#865): whether a message's row plays a video, one of its files' (`file-<attachment>`) or of its
/// embeds and components (`embed-<message>-…`, `media-<message>-…`), by the keys their players go by.
fn plays_video(m: &GatewayMessage, playing: &[String]) -> bool {
    playing.iter().any(|k| {
        let of_message = |prefix: &str| k.strip_prefix(prefix).and_then(|rest| rest.strip_prefix(m.id.as_str())).is_some_and(|tail| tail.starts_with('-'));
        of_message("embed-") || of_message("media-") || k.strip_prefix("file-").is_some_and(|id| m.attachments.iter().flatten().any(|a| a.id == id))
    })
}

/// MessageList's top sentinel (#452): above the oldest message while there are older ones, 16 px over and under the
/// LoaderCircle that turns while they load (`py-4`, `size-5 animate-spin text-duvet-ink2`).
fn top_sentinel(loading: bool, th: &Theme) -> AnyElement {
    div().w_full().flex().justify_center().py(px(16.)).when(loading, |d| d.child(ui::loader_circle("older-messages", 20., th.c.ink2))).into_any_element()
}

/// MessageList's bottom sentinel (#452): under the newest message of a jump's pages, 44 px whether it turns or not
/// (`h-11`): the LoaderCircle while the page below loads, else «Newer messages below» (`text-xs text-duvet-ink2`).
fn bottom_sentinel(loading: bool, th: &Theme) -> AnyElement {
    let inside = if loading {
        ui::loader_circle("newer-messages", 20., th.c.ink2).into_any_element()
    } else {
        div().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(t("chat_list_newer_below")).into_any_element()
    };
    div().w_full().h(px(44.)).flex_none().flex().flex_col().items_center().justify_center().child(inside).into_any_element()
}

/// Whether the row of `id` is MessageList's highlighted message as Chat hands it (`replyTo?.id ?? highlightedMessageId`):
/// while the box replies to a message, that message's row alone, else the one a jump went to (`jumped`).
fn lit_row(reply: Option<&str>, jumped: bool, id: &str) -> bool {
    reply.map_or(jumped, |r| r == id)
}

/// Whether the message the box replies to has just come to be lit, which the list then scrolls to: a reply to another
/// message than the one the list drew lit last, so each new reply target goes to the list's middle once.
fn newly_replied(was_lit: Option<&str>, reply: Option<&str>) -> bool {
    reply.is_some() && reply != was_lit
}

/// PaneView's activeMessages: the ephemeral messages bots sent this user in the room show among its messages, though no
/// history has them, each in its time's place (UUIDv7 IDs order by time), above the sends still going, which the source
/// sorts last.
fn with_ephemeral(messages: &mut Vec<GatewayMessage>, ephemeral: &[GatewayMessage]) {
    for e in ephemeral {
        let at = messages.iter().position(|m| m.is_pending() || m.id > e.id).unwrap_or(messages.len());
        messages.insert(at, e.clone());
    }
}

/// newestConfirmedId: what the room is acked at, its newest message the API took: not one still being sent, nor an
/// ephemeral one, which isn't the room's and which its read state isn't about.
pub(crate) fn newest_confirmed<'a>(messages: impl DoubleEndedIterator<Item = &'a GatewayMessage>) -> Option<String> {
    messages.rev().find(|m| !m.is_pending() && !m.is_ephemeral()).map(|m| m.id.clone())
}

/// scrollIntoView({ block: "center" }) of the list's item `ix`: its middle at the list's, as far as the list's ends let it
/// go (a list put past its newest messages follows them again). GPUI's list scrolls to an item's top alone, so the item
/// goes to the top, then the list scrolls back by half its height less the item's, over the rows it measured as it drew
/// round the item. An item it didn't draw last (`on_screen`), whose neighbours it may not have measured, comes in at the
/// nearer edge instead, as focus() brings a row in.
fn scroll_to_middle(list: &ListState, ix: usize, on_screen: bool, newest: bool) {
    if !on_screen {
        reveal(list, ix, None, newest);
        return;
    }
    list.scroll_to(gpui::ListOffset { item_ix: ix, offset_in_item: px(0.) });
    // A list laid out anew this frame knows none of its heights: the item stays at the top.
    if let Some(b) = list.bounds_for_item(ix) {
        list.scroll_by((b.size.height - list.viewport_bounds().size.height) / 2.);
    }
}

/// The menu the keys open on a row (rowKeys' menu), where it was drawn last: the More menu under its bar's More button;
/// on a button of the bar (`on`), or on a row with no bar, the message's own menu at that button's or that row's bottom
/// left, where the system's menu key puts it. None while what it needs isn't drawn. Esc gives the focus back to the More
/// button, or to the row (`region`, its list).
fn key_menu(row: &Row, room: &str, space: &str, on: Option<usize>, drawn: &Drawn, view: gpui::Size<gpui::Pixels>, region: gpui::EntityId) -> Option<crate::chat::actions::MessageMenu> {
    let m = &row.message;
    let menu = |at| crate::chat::actions::MessageMenu { room: room.to_string(), space: space.to_string(), message: m.clone(), at, anchor: crate::ui::floating::Anchor::pointer(at), author: None, from: Some((region, None)), reactions: None };
    let bar: &[gpui::Bounds<gpui::Pixels>] = if drawn.bar_of == m.id { &drawn.bar } else { &[] };
    match on {
        Some(i) => bar.get(i).map(|b| menu(crate::chat::default_menu::key_menu_point(*b, view))),
        None if crate::chat::actions::has_bar(m) => bar.last().map(|b| crate::chat::actions::more_menu(room, space, m, row.mine, *b, Some((region, bar.len() - 1)))),
        None => drawn.rows.iter().find(|(id, _)| *id == m.id).map(|(_, b)| menu(crate::chat::default_menu::key_menu_point(*b, view))),
    }
}

/// The ring round the list's stop while the keyboard has the focus on it (:focus-visible), `inset` in from the row's
/// sides to where the source's box is, which has corners of `radius`.
fn stop_ring(row: &Row, radius: f32, inset: f32, th: &Theme) -> Option<gpui::Div> {
    row.focus.as_ref().filter(|f| f.keyed && f.on.is_none()).map(|_| ui::focus_ring(px(radius), th.c.accent).left(px(inset - 4.)).right(px(inset - 4.)))
}

/// mentionRuns: each message's mention of the user, and its place in a run of them (the oldest, alone). A day or the
/// unread divider between two ends the run.
fn mention_runs(messages: &[GatewayMessage], shapes: &[GroupShape], unread_from: Option<usize>, me: Option<&str>) -> Vec<Option<(bool, bool)>> {
    let mentioned: Vec<bool> = messages
        .iter()
        .map(|m| {
            let Some(me) = me else { return false };
            m.author() != me
                && (m.content.as_deref().unwrap_or("").contains(&format!("<@{me}>"))
                    || m.referenced_message.as_ref().is_some_and(|r| r.author_id.as_deref() == Some(me) && r.mention_author == Some(true)))
        })
        .collect();
    // Whether message i joins the one before it (older).
    let joins = |i: usize| i > 0 && i < mentioned.len() && unread_from != Some(i) && !shapes[i].new_day;
    (0..mentioned.len())
        .map(|i| {
            if !mentioned[i] {
                return None;
            }
            let older = joins(i) && mentioned[i - 1];
            let newer = joins(i + 1) && mentioned[i + 1];
            Some((!older, !older && !newer))
        })
        .collect()
}

/// PRISM_WASH (lib/prism.ts): the wash behind a flat row that mentions the user, alone or in a run of them (#780). It is
/// one gradient from left to right, from the mention's violet at the row's left edge, by its border, to nothing at its
/// right. That violet is Prism's tint (prism_gem), not the border's: the names on the row are written in the border's,
/// which as a fill would hide them.
fn mention_wash(th: &Theme) -> gpui::Background {
    gpui::linear_gradient(90., gpui::linear_color_stop(th.c.prism_gem, 0.), gpui::linear_color_stop(crate::theme::mix_alpha(th.c.prism_gem, 0.), 1.))
}

/// authorStatus (#845): the custom status whose emoji goes after an author's name, its text and its emoji: the chat's
/// member's, which USER_UPDATE keeps current, else (one who left, or whose page isn't here) the one their message
/// brought, which USER_UPDATE follows too. A webhook, which has no author ID and no user, has none.
pub(crate) fn author_status(m: &GatewayMessage, members: &[crate::chat::members::Member]) -> (Option<String>, Option<String>) {
    match members.iter().find(|x| Some(x.user_id.as_str()) == m.author_id.as_deref()) {
        Some(x) => (x.status_text.clone(), x.status_emoji.clone()),
        None => m.user.as_ref().map(|u| (u.status_text.clone(), u.status_emoji.clone())).unwrap_or_default(),
    }
}

/// authorLabel: a member's alias in the Space, else the user's alias or username, else a webhook's own name.
pub(crate) fn author_of(m: &GatewayMessage, space: Option<&Space>) -> (String, Option<String>, bool) {
    if let Some(w) = m.webhook_author.as_ref() {
        let name = w.get("username").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let av = w.get("avatar").and_then(|v| v.as_str()).and_then(|a| avatar_url(Some(a)));
        return (name, av, true);
    }
    let id = m.author();
    if let Some(sp) = space {
        if let Some(u) = sp.users.iter().find(|u| u.id == id) {
            let member = sp.members.iter().find(|x| x.user_id == id);
            let name = member.and_then(|x| x.alias.clone()).or_else(|| u.alias.clone()).unwrap_or_else(|| u.username.clone());
            return (name, avatar_url(u.avatar.as_deref()), u.is_bot);
        }
    }
    match &m.user {
        Some(u) => (u.alias.clone().unwrap_or_else(|| u.username.clone()), avatar_url(u.avatar.as_deref()), u.is_bot),
        None => (t("call_unknown_person"), None, false),
    }
}

impl AppView {
    /// The focused pane's list of its chat while the panes show (the Friends view hides them): what keyboard
    /// navigation goes by.
    pub(crate) fn focused_list(&self) -> Option<&PaneList> {
        let chat = self.active_channel()?;
        self.pane_lists.get(&self.focused).filter(|l| l.chat == chat)
    }

    /// The list the steps in `chat` go by: the focused pane's while it shows the chat, else another pane's that does.
    /// Every pane on a chat lists its same messages, each in its own place (#334).
    pub(crate) fn list_of(&mut self, chat: &str) -> Option<&mut PaneList> {
        if self.pane_lists.get(&self.focused).is_some_and(|l| l.chat == chat) {
            return self.pane_lists.get_mut(&self.focused);
        }
        self.pane_lists.values_mut().find(|l| l.chat == chat)
    }

    /// restSoon and rest (#865): a list keeps only its window once it stood still WINDOW_REST_MS: what its reader sees,
    /// WINDOW_MARGIN more the way they were going, and the few past it the other way (chat::message_window). The rest
    /// goes from the chat's list (Store::cut_room), to load again with the loading rows as the reader comes back to it.
    /// A move or a change starts the rest over, and a timer draws the list again once it could have stood. Not while a
    /// page is on its way, an edit or a thread is open, before the visit is placed, nor while another pane shows the
    /// chat. A row whose video plays, and the one the list's keyboard focus is on (`focus`), stay with the rows between
    /// them and the window. A reader who scrolls on never rests (#871): as a page lands, the rows behind them go on the
    /// next frame that laid it out (in_view goes by the last layout), all those ahead, the page among them, staying
    /// until the rest.
    #[allow(clippy::too_many_arguments)]
    fn rest_list(&mut self, pane: &str, chat: &str, rows: &[Row], loading: bool, editing: bool, focus: Option<&str>, cx: &mut Context<Self>) {
        let thread = self.thread.is_some();
        let placed = self.pane_reads.get(pane).is_some_and(|r| r.placed_on(chat));
        let alone = self.pane_lists.values().filter(|l| l.chat == chat).count() == 1;
        let Some(v) = self.pane_lists.get_mut(pane) else { return };
        let following = v.list.logical_scroll_top().item_ix >= v.list.item_count();
        let at_bottom = following || from_bottom(&v.list) <= px(AT_BOTTOM);
        // Placed at its bottom, the reader can only go up; at its line, a jump or a place kept, they read on down. That
        // frame hasn't laid the list out, and from_bottom says 0 px without its heights (#484).
        if placed && !v.headed {
            v.headed = true;
            v.heading = if following { Heading::Up } else { Heading::Down };
        }
        let top = v.list.logical_scroll_top();
        let state = Rest { top: (top.item_ix, f32::from(top.offset_in_item)), shape: v.shape, first: v.first.clone(), last: v.last.clone(), loading, editing, thread, placed, alone };
        let (was_loading, drawn) = v.rest.as_ref().map_or((false, false), |(was, _, _)| (was.loading, was.shape == state.shape));
        if was_loading && !loading {
            v.landed = true;
            // A frame to cut on, rest or not: the page is laid out by then.
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        } else if v.landed && drawn && !loading {
            v.landed = false;
            if !editing && !thread && placed && alone && !rows.is_empty() {
                cut_to_window(&v.list, rows, v.heading, at_bottom, focus, usize::MAX, chat, cx);
            }
        }
        let now = std::time::Instant::now();
        let kept = v.rest.as_ref().filter(|(was, _, _)| *was == state).map(|(_, at, tried)| (*at, *tried));
        let since = match kept {
            Some((_, true)) => return,
            Some((at, false)) => at,
            None => {
                v.rest = Some((state, now, false));
                now
            }
        };
        let wait = std::time::Duration::from_millis(WINDOW_REST_MS);
        let stood = now.duration_since(since);
        if stood < wait {
            if !v.rest_timer {
                v.rest_timer = true;
                let pane = pane.to_string();
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait - stood).await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(v) = this.pane_lists.get_mut(&pane) {
                            v.rest_timer = false;
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            return;
        }
        if let Some((_, _, tried)) = v.rest.as_mut() {
            *tried = true;
        }
        if loading || editing || thread || !placed || !alone || rows.is_empty() {
            return;
        }
        cut_to_window(&v.list, rows, v.heading, at_bottom, focus, WINDOW_MARGIN, chat, cx);
    }

    fn room_view(&mut self, room: &str, window: &mut Window, cx: &mut Context<Self>) -> &mut RoomView {
        if !self.room_views.contains_key(room) {
            self.make_box(room, room, None, window, cx);
        }
        self.room_views.get_mut(room).expect("just made")
    }

    /// The chats no pane shows any more let go of their box, as the source unmounts a chat's ChatInput when the chat
    /// goes (`{#key channelId}`); their lists went with each pane's visit (keep_visits). A box holding a draft stays (its
    /// text, files or reply), as the draft is the box's own here, and so does one the file dialog is open for; a
    /// thread's box stays while its thread is open, or while it holds a draft, which lasts while the app runs as the
    /// source's threadDraft does. A command being filled in is no draft, and ends with the chat it started in (#328). A
    /// chat shown again gets a new box.
    pub(crate) fn let_go_of_boxes(&mut self, held: &std::collections::HashSet<String>, cx: &App) {
        let open_thread = self.thread.as_ref().map(|t| format!("thread:{}", t.root.id));
        self.room_views.retain(|key, v| {
            let draft = !v.input.read(cx).text().is_empty() || !v.files.is_empty() || v.reply.is_some() || v.picking;
            box_stays(key, held, open_thread.as_deref(), draft)
        });
        // shownChat's effect: a chat left forgets where its steps were and its command.
        for (_, v) in self.room_views.iter_mut().filter(|(key, _)| !held.contains(*key)) {
            v.reply_step = None;
            v.edit_step = None;
            v.command = None;
        }
        // And its edit, but one the chat keeps from its first save (#325, #326).
        self.editing.retain(|chat, e| edit_stays(chat, held, e.hold.kept));
    }

    /// The room a box sends to: a thread's box its thread's room, a room's box its own.
    pub(crate) fn box_room(&self, key: &str) -> String {
        self.room_views.get(key).and_then(|v| v.thread.as_ref().map(|(room, _)| room.clone())).unwrap_or_else(|| key.to_string())
    }

    /// A thread's box (Chat's threadComposer): the chat's box with a draft of its own (`thread:<root id>`), kept while
    /// its thread is open, and while it holds a draft for as long as the app runs, as the thread's draft is.
    pub(crate) fn thread_box(&mut self, room: &str, root: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<MessageBox> {
        let key = format!("thread:{root}");
        if !self.room_views.contains_key(&key) {
            self.make_box(&key, room, Some(root.to_string()), window, cx);
        }
        self.room_views[&key].input.clone()
    }

    /// A box, keyed by its room or its thread: its events go to the draft of that key, and its typing notices and
    /// messages to the room.
    fn make_box(&mut self, key: &str, room: &str, thread: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        {
            let st = &store(cx).read(cx).state;
            let name = st.spaces.iter().flat_map(|s| s.rooms.iter()).find(|r| r.id == room).map(|r| r.name.clone()).unwrap_or_default();
            let space_id = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == room)).map(|s| s.id.clone()).unwrap_or_default();
            let conversation = st.conversations.iter().find(|c| c.id == room).map(|c| crate::shell::pane::conversation_title(c, st.me()));
            let placeholder = match (&thread, conversation) {
                (Some(_), _) => t("chat_thread_placeholder"),
                (None, Some(title)) => tv("people_conversation_placeholder", &[("name", title.into())]),
                (None, None) => tv("chat_input_placeholder_room", &[("room", name.into())]),
            };
            // Its formatting keys write Markdown (#731).
            let input = cx.new(|cx| {
                let mut b = MessageBox::new(cx, placeholder);
                b.formatting = true;
                b
            });
            let room_id = room.to_string();
            let key_id = key.to_string();
            let in_thread = thread.is_some();
            cx.subscribe_in(&input, window, move |this, input, ev: &MessageBoxEvent, window, cx| match ev {
                MessageBoxEvent::Changed => {
                    // notifyTyping: the user's own row of the members list shows it, and the others are told at most every
                    // 3 s in each chat (lib/typing.ts' noticeDue).
                    if !input.read(cx).text().is_empty() {
                        this.note_own_typing(&room_id, false, cx);
                        let due = this.sent_notices.get(&room_id).is_none_or(|at| at.elapsed() >= std::time::Duration::from_millis(3000));
                        if due {
                            this.sent_notices.insert(room_id.clone(), std::time::Instant::now());
                            let path = format!("{}/typing", store(cx).read(cx).chat_base(&room_id));
                            cx.background_spawn(async move {
                                let _ = crate::api::request("POST", &path, None, crate::api::ANSWER_MS);
                            })
                            .detach();
                        }
                    }
                    // A key typed outside the box looks for no suggestions (focusAndInsert); its next key in the box does.
                    if !this.room_views.get_mut(&key_id).is_some_and(|v| std::mem::take(&mut v.quiet_change)) {
                        this.refresh_suggestion(&key_id, cx);
                    }
                }
                MessageBoxEvent::Submitted => this.send_from_box(&key_id, cx),
                // handlePaste: a paste's pictures join the draft's files, after those it has.
                MessageBoxEvent::Pasted(files) => {
                    if let Some(v) = this.room_views.get_mut(&key_id) {
                        v.files.extend(files.iter().cloned());
                        cx.notify();
                    }
                }
                MessageBoxEvent::MenuKey(key) if this.room_views.get(&key_id).is_some_and(|v| v.command_menu.is_some()) => match key {
                    MenuKey::Up | MenuKey::Down => {
                        let n = this.command_count(&key_id).max(1);
                        if let Some(m) = this.room_views.get_mut(&key_id).and_then(|v| v.command_menu.as_mut()) {
                            m.selected = if *key == MenuKey::Up { (m.selected + n - 1) % n } else { (m.selected + 1) % n };
                            cx.notify();
                        }
                    }
                    MenuKey::Pick => this.pick_command(&key_id, None, window, cx),
                    MenuKey::Close => {
                        if let Some(v) = this.room_views.get_mut(&key_id) {
                            v.command_menu = None;
                            v.input.update(cx, |i, _| i.menu_open = false);
                        }
                        cx.notify();
                    }
                },
                MessageBoxEvent::MenuKey(key) => match key {
                    MenuKey::Up | MenuKey::Down => {
                        if let Some(s) = this.room_views.get_mut(&key_id).and_then(|v| v.suggest.as_mut()) {
                            let n = s.items.len().max(1);
                            s.selected = if *key == MenuKey::Up { (s.selected + n - 1) % n } else { (s.selected + 1) % n };
                            cx.notify();
                        }
                    }
                    MenuKey::Pick => this.pick_suggestion(&key_id, None, cx),
                    MenuKey::Close => this.close_suggestion(&key_id, cx),
                },
                // A thread's box edits nothing with Arrow Up.
                MessageBoxEvent::EditLast if in_thread => {}
                MessageBoxEvent::EditLast => this.edit_last(&room_id, window, cx),
                // Escape closes the thread; the reply bar's × goes back to the root.
                MessageBoxEvent::Escape if in_thread => {
                    this.thread = None;
                    cx.notify();
                }
                // handleEscape: the reply being written goes; with nothing to drop, keyboard navigation leaves the box for
                // the messages.
                MessageBoxEvent::Escape => {
                    if this.room_views.get_mut(&key_id).is_some_and(|v| v.reply.take().is_some()) {
                        cx.notify();
                    } else if this.layout.keyboard_navigation {
                        this.leave_message_box(window, cx);
                    }
                }
                MessageBoxEvent::Focused | MessageBoxEvent::Blurred => {}
            })
            .detach();
            let thread = thread.map(|root| (room.to_string(), root));
            self.room_views.insert(key.to_string(), RoomView { input, reply: None, suggest: None, files: vec![], space: space_id, command_menu: None, command: None, thread, picking: false, reply_step: None, edit_step: None, quiet_change: false });
        }
    }

    /// The chat of a text room, in its pane.
    /// A room's chat (a Space's room), or a conversation's (`space` none): the same list and box, a conversation's
    /// messages drawn from what this device holds of them (heldText). The list is the pane's own (`pane`, #334); the box
    /// is the chat's.
    pub(crate) fn room_chat(&mut self, pane: &str, space: Option<Space>, room_id: &str, room_name: &str, focused: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        store(cx).update(cx, |s, cx| s.load_room(room_id, cx));
        let st = store(cx).read(cx).state.clone();
        let failed_nonces = store(cx).read(cx).failed_nonces.clone();
        let me = st.me().map(str::to_string);
        let no_list = crate::store::state::RoomList::default();
        let room_list = st.room_messages.get(room_id).unwrap_or(&no_list);
        let conversation = if space.is_none() { st.conversations.iter().find(|c| c.id == room_id).cloned() } else { None };
        let members: Vec<crate::chat::members::Member> = match (&space, &conversation) {
            (Some(sp), _) => crate::chat::members::space_members(sp, &st),
            (None, Some(c)) => crate::chat::members::conversation_members(c, &st),
            _ => vec![],
        };
        let mut messages: Vec<GatewayMessage> = room_list.messages.clone();
        with_ephemeral(&mut messages, st.ephemeral.get(room_id).map(Vec::as_slice).unwrap_or_default());
        // Ruling 15: rows from before the user joined that this device doesn't hold go, and the notice at the chat's
        // start says why; the oldest numbered row loaded is where the pages go on from while the device holds older.
        let oldest_seq = room_list.messages.iter().filter_map(|m| m.seq).min().map(|s| s as i64);
        let before_joining = conversation.as_ref().is_some_and(|conv| crate::chat::conversation::with_held_text(conv, &mut messages, me.as_deref()));
        // The «new messages» line sits above the oldest message newer than the read position it goes after, which the
        // pane works out from the chat's read state as it comes and goes (reads.rs).
        let line = self.line_before_rows(pane, room_id, &messages, st.room_messages.get(room_id), &st);
        let unread_from = line.as_deref().and_then(|after| crate::chat::reads::unread_from(&messages, after));
        let shapes = group_shapes(&messages, unread_from);
        let colors: std::collections::HashMap<String, Option<gpui::Hsla>> = members.iter().map(|m| (m.user_id.clone(), crate::chat::members::name_color(m))).collect();
        let unread_count = unread_from.map(|i| messages.len() - i).unwrap_or(0);
        // The count holds the most it reached until the line moves (#865): the window takes away messages after the line
        // that are still new, as the reader rests away from them.
        let unread_count = {
            let peak = &mut pane_list(&mut self.pane_lists, pane, room_id).unread_peak;
            if peak.0 != line {
                *peak = (line.clone(), 0);
            }
            peak.1 = peak.1.max(unread_count);
            peak.1
        };
        let runs = mention_runs(&messages, &shapes, unread_from, me.as_deref());
        let bubbles = crate::settings::app_media::message_layout() == "bubbles";
        // The part of the window the list is drawn in: each pane's list keeps its own hover, focus and fades (#334).
        let region = window.current_view();
        let hovered_here = self.hover_in(region).map(str::to_string);
        // The rows take the messages over: one copy of the list a frame, not three.
        let mut rows: Vec<Row> = messages
            .into_iter()
            .enumerate()
            .map(|(i, m)| {
                let (author, avatar, is_bot) = author_of(&m, space.as_ref());
                Row {
                    shape: shapes[i],
                    divider: (unread_from == Some(i) && unread_count > 0).then_some(unread_count),
                    author,
                    avatar,
                    mine: me.as_deref() == Some(m.author().as_str()),
                    failed: m.is_pending() && failed_nonces.contains(&m.id),
                    is_bot,
                    hovered: hovered_here.as_deref() == Some(m.id.as_str()),
                    highlighted: room_list.highlighted.as_deref() == Some(m.id.as_str()),
                    editing: self.editing.get(room_id).filter(|e| e.id == m.id).map(|e| e.input.clone()),
                    member: m.webhook_id.is_none() && colors.contains_key(&m.author()),
                    color: if m.webhook_id.is_none() { colors.get(&m.author()).copied().flatten() } else { None },
                    status: author_status(&m, &members),
                    mention: runs[i],
                    bubbles,
                    fade: None,
                    cursor: self.keyboard.cursor.as_deref() == Some(m.id.as_str()),
                    focused,
                    focus: None,
                    bar: None,
                    message: m,
                }
            })
            .collect();
        // Chat hands MessageList `replyTo?.id ?? highlightedMessageId` (#321): the message the box replies to is lit for
        // as long as the reply lasts, over the one a jump went to.
        let replying = self.room_views.get(room_id).and_then(|v| v.reply.as_ref()).map(|(id, _)| id.clone());
        for row in rows.iter_mut() {
            row.highlighted = lit_row(replying.as_deref(), row.highlighted, &row.message.id);
        }
        // The fade of what comes (#781): this list's rows of messages that just came, new to it, fade up into their place
        // as it draws them, each pane's list its own (the region it's drawn in), and the frames go on while one does.
        // With motion reduced (#399) nothing fades: what comes is simply there.
        let now = crate::common::now_ms();
        let reduced = crate::motion::reduced();
        let fades = self.row_fades.entry(window.current_view()).or_default();
        let ids: Vec<&str> = rows.iter().map(|r| r.message.id.as_str()).collect();
        fades.step(room_id, &ids, !room_list.loading, !room_list.has_more_below && !room_list.loading_below, now, |id| !reduced && st.just_came(id, now));
        for row in rows.iter_mut() {
            row.fade = fades.progress(&row.message.id, now);
        }
        if fades.running(now) {
            window.request_animation_frame();
        }
        // MessageList's clock, on every 30 s: the list draws again then, so what it says of when (an edit's "5 minutes
        // ago") keeps up while nothing else draws it.
        if !self.list_clock {
            self.list_clock = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(30)).await;
                let _ = this.update(cx, |this, cx| {
                    this.list_clock = false;
                    cx.notify();
                });
            })
            .detach();
        }
        // The list's one tab stop (lib/message-focus.ts, #316): the message focused last, else the newest. The keys move
        // the focus between messages, and the one the keyboard put it on shows its ring and its bar, which Tab enters; a
        // press's focus shows neither. Each pane's list keeps its own, as its fades.
        let dialog = self.dialog_open(cx);
        let menu_open = self.dialog_or_menu_open(cx);
        let space_key = space.as_ref().map(|s| s.id.clone()).unwrap_or_default();
        let viewport = window.viewport_size();
        let lf = self.list_focus.entry(region).or_insert_with(|| ListFocus::new(cx.focus_handle()));
        if lf.chat.as_deref() != Some(room_id) {
            // The pane shows another chat: the rows went with the old one, and a focus the list held falls to the window,
            // as the source's falls to body, so the new chat shows no ring nor bar and its keys aren't the list's.
            if lf.handle.is_focused(window) {
                window.focus(&self.focus);
            }
            *lf = ListFocus { chat: Some(room_id.to_string()), ..ListFocus::new(lf.handle.clone()) };
        }
        let held = lf.handle.is_focused(window);
        if !held {
            lf.keyboard = true;
            lf.text = false;
            lf.bar_at = None;
        }
        // A press's note on its text lasts that press alone.
        lf.pressed_text = false;
        // What the last frame drew: this one draws it again.
        let drawn = std::mem::take(&mut *lf.drawn.borrow_mut());
        let stop = {
            let ids: Vec<&str> = rows.iter().rev().map(|r| r.message.id.as_str()).collect();
            tab_stop(&ids, lf.last.as_deref()).map(str::to_string)
        };
        // focusRow's lastFocusedId, on any focus: the message the list holds the focus on, however it came there (Tab, its
        // bar, the arrows, a press), is the one it keeps, so a newer message that comes doesn't take the stop.
        if held {
            lf.last.clone_from(&stop);
        }
        let mut key_menu_now = None;
        if let Some((id, on, frames)) = lf.menu_soon.take() {
            match rows.iter().find(|r| r.message.id == id).and_then(|r| key_menu(r, room_id, &space_key, on, &drawn, viewport, region)) {
                Some(menu) => key_menu_now = Some(menu),
                None if frames > 0 => {
                    lf.menu_soon = Some((id, on, frames - 1));
                    window.request_animation_frame();
                }
                None => {}
            }
        }
        let keyed = held && lf.keyboard;
        // barShown (#331): the pointer on the row, its message's menu or reaction picker open, or the keyboard's focus on
        // it; each bar with its quick reactions ranked as it shows, kept while it does (#332).
        let menu_on = self.message_menu.as_ref().map(|mm| mm.message.id.as_str());
        let picker = self.picker.as_ref().map(|p| &p.target);
        let shown: Vec<&str> = rows
            .iter()
            .filter(|r| {
                let id = r.message.id.as_str();
                bar_shown(r, keyed && stop.as_deref() == Some(id), menu_on == Some(id) || picker.is_some_and(|t| reacting_to(t, id)))
            })
            .map(|r| r.message.id.as_str())
            .collect();
        keep_bars(&mut lf.bars, &shown, crate::chat::actions::bar_reactions);
        let deletes_notices = crate::chat::actions::can_delete_notices(room_id, &space_key, &st);
        let more_on = crate::chat::actions::more_menu_for(self.message_menu.as_ref(), region);
        for row in rows.iter_mut() {
            let on_stop = stop.as_deref() == Some(row.message.id.as_str());
            row.bar = row_bar(row, lf.bars.get(&row.message.id), on_stop && keyed, deletes_notices);
            if on_stop {
                let n = row.bar.as_ref().map_or(0, Vec::len);
                lf.bar_at = lf.bar_at.filter(|_| n > 0).map(|i| i.min(n - 1));
            }
            row.focus = Some(RowFocus { region, drawn: lf.drawn.clone(), stop: on_stop, keyed: on_stop && keyed, on: if on_stop { lf.bar_at } else { None }, more: more_on == Some(row.message.id.as_str()) });
        }
        let handle = lf.handle.clone().tab_stop(!dialog && !rows.is_empty());
        // What its rows draw over the rows after them, painted after the list (#344).
        let over_rows = lf.drawn.clone();
        // The row under the pointer as this frame lays the rows out, read once the list painted them (#336).
        let hover = read_hover(lf.drawn.clone(), region, hovered_here, cx.entity().downgrade());
        // The app's view drew the menus of this frame already: the menu shows in the next.
        if let Some(menu) = key_menu_now.filter(|_| !menu_open) {
            self.message_menu = Some(menu);
            window.request_animation_frame();
        }
        let has_more = room_list.has_more && (!before_joining || crate::chat::conversation::pages_past_joining(cx.entity().downgrade(), room_id, oldest_seq, cx));
        let more_below = room_list.has_more_below;
        let loading = room_list.loading;
        let loading_below = room_list.loading_below;
        let failed = room_list.failed;
        // The chat's start shows above its oldest message once there's nothing older.
        let with_intro = !has_more && !failed;
        // Under the messages, on a jump's pages, the row that says newer ones are below; then the list's last item, the
        // 14 px it leaves over the composer bar: who's typing shows in the bar, under the box's field (#769), so it needs
        // no room here.
        let shape = Shape { rows: rows.len(), below: usize::from(more_below) };
        let editing_here = self.editing.contains_key(room_id);
        let view = self.room_view(room_id, window, cx);
        // Chat's effects on replyTo and editing: with no reply, or no edit here, the steps start over.
        if view.reply.is_none() {
            view.reply_step = None;
        }
        if !editing_here {
            view.edit_step = None;
        }
        let input = view.input.clone();
        let reply = view.reply.clone();
        let suggest = view.suggest.clone();
        let draft_files = view.files.clone();
        // The box and its draft are the chat's, which every pane on it shares; the list is this pane's own (#334).
        let view = pane_list(&mut self.pane_lists, pane, room_id);
        let first = rows.first().map(|r| r.message.id.clone());
        let last = rows.iter().rev().find(|r| !r.message.is_pending()).map(|r| r.message.id.clone());
        if view.shape != Some(shape) || view.first != first || view.last != last {
            // Rows that went (a window's cut, a deletion) leave their items where they were, the reader's place kept
            // (#865); anything else is spliced as what came, or laid out anew.
            let was_ids: Vec<&str> = view.rows.iter().map(|r| r.message.id.as_str()).collect();
            let now_ids: Vec<&str> = rows.iter().map(|r| r.message.id.as_str()).collect();
            match (view.shape, removed_runs(&was_ids, &now_ids)) {
                (Some(was), Some(runs)) => splice_out(&view.list, was, shape, &runs),
                _ => splice_list(&view.list, view.shape, shape, view.first == first, view.last == last),
            }
            // Drawn again once the list has measured what came, which what reads its heights goes by: the jump to the
            // newest message, with a page that went in under the reader.
            window.request_animation_frame();
            view.shape = Some(shape);
            view.first = first;
            view.last = last;
        }
        // scrollIntoView of a jump's message, once per jump.
        if let Some(h) = room_list.highlighted.clone() {
            if view.scrolled_to.as_deref() != Some(h.as_str()) {
                if let Some(i) = rows.iter().position(|r| r.message.id == h) {
                    view.list.scroll_to_reveal_item(ABOVE + i);
                    view.scrolled_to = Some(h);
                }
            }
        }
        // MessageList's scrollIntoView({ block: "center" }) as its highlighted message changes (#321): each message the
        // box comes to reply to, however it was picked, goes to the list's middle. The rows the list drew last say which
        // one was lit then.
        let was_lit = view.rows.iter().find(|r| r.highlighted).map(|r| r.message.id.clone());
        if newly_replied(was_lit.as_deref(), replying.as_deref()) {
            if let Some(i) = rows.iter().position(|r| Some(r.message.id.as_str()) == replying.as_deref()) {
                let on_screen = drawn.rows.iter().any(|(id, _)| Some(id.as_str()) == replying.as_deref());
                scroll_to_middle(&view.list, ABOVE + i, on_screen, i + 1 == rows.len());
            }
        }
        // The edit a step opened, as its box takes the focus (InlineMessageEditor's focus() scrolls it into view).
        if let Some(i) = view.reveal_edit.take().and_then(|id| rows.iter().position(|r| r.message.id == id)) {
            view.list.scroll_to_reveal_item(ABOVE + i);
        }
        let list_state = view.list.clone();
        let has_files = !draft_files.is_empty();
        let picker_open = self.picker.as_ref().is_some_and(|p| p.target == crate::chat::picker::Target::Box(room_id.to_string()));
        // The names a message's mentions show: the Space's members, every room the user can view, every custom emoji.
        let md_names = Rc::new(crate::chat::markdown::Names {
            users: members.iter().map(|m| (m.user_id.clone(), m.name.clone())).collect(),
            rooms: st.spaces.iter().flat_map(|sp| crate::permissions::mentionable_rooms(sp).into_iter().map(|r| (r.id.clone(), r.name.clone())).collect::<Vec<_>>()).collect(),
            emojis: crate::chat::emoji_data::custom_emojis(&st).into_iter().map(|e| (e.id, e.name)).collect(),
            // mentionStyles (#364): a mention of a member takes their name's colour, as their name above their messages.
            colors: members.iter().filter_map(|m| Some((m.user_id.clone(), crate::chat::members::name_color(m)?))).collect(),
            hits: vec![],
            on_click: Some(text_clicks(space.as_ref().map(|s| s.id.clone()), cx.entity().downgrade())),
            // Its parts' menus (#445): a member's Mention in this chat's own box.
            on_menu: Some(crate::chat::context_menus::part_menu(cx.entity().downgrade(), crate::chat::context_menus::PartsOf { space: space.as_ref().map(|s| s.id.clone()), mention_room: Some(room_id.to_string()), conversation: conversation.as_ref().map(|c| c.id.clone()) })),
            inert_mentions: false,
            duvet: true,
        });
        // The chips' names: the Space's members, the rooms the user can view, every custom emoji (buildHtml's lookups).
        let names = crate::ui::message_box::ChipNames {
            users: md_names.users.clone(),
            rooms: md_names.rooms.clone(),
            emojis: md_names.emojis.clone(),
            unknown_room: t("chat_room_unknown"),
        };
        // The reply bar's line reads the message's names as its quote does, while a reply is on its way (desktop#819).
        let reply_names = reply.is_some().then(|| md_names.read_only());
        // The box's placeholder follows the chat's name: a room or a group renamed.
        let placeholder = match &conversation {
            Some(c) => tv("people_conversation_placeholder", &[("name", crate::shell::pane::conversation_title(c, st.me()).into())]),
            None => tv("chat_input_placeholder_room", &[("room", room_name.to_string().into())]),
        };
        input.update(cx, |i, cx| {
            i.set_names(names, cx);
            i.set_placeholder(placeholder);
        });
        let entity = cx.entity().downgrade();
        let room = room_id.to_string();
        let newest = newest_confirmed(rows.iter().map(|r| &r.message));
        {
            let (room, entity, pane) = (room.clone(), entity.clone(), pane.to_string());
            list_state.set_scroll_handler(move |_, _, cx| {
                // The pages for the items in view once the scroll is in (#452), as the source reads its sentinels after
                // the browser scrolled: GPUI hands its handler the items in view before the scroll, so a list brought to
                // its top in one scroll asked at the next, and holds the list while it runs.
                let (room, entity, pane) = (room.clone(), entity.clone(), pane.clone());
                cx.defer(move |cx| {
                    let _ = entity.update(cx, |this, cx| {
                        if let Some(list) = this.pane_lists.get(&pane).map(|v| v.list.clone()) {
                            ask_pages(&list, &room, has_more, more_below, cx);
                        }
                    });
                });
            });
        }
        // A bottom-aligned list that nobody scrolled up follows its end (its logical top is past its last item): its
        // reader is at its bottom.
        let following = list_state.logical_scroll_top().item_ix >= list_state.item_count();
        // On screen, a list is cut back to its newest page once its reader is at its bottom with more than
        // LIST_ON_SCREEN_MAX messages in it, from a long read up there or from what came since (#326): every frame drew
        // from all of them. After the update that brought the message, as the source cuts it after a tick.
        if following && !more_below && room_list.messages.len() > crate::store::messages::LIST_ON_SCREEN_MAX {
            let room = room.clone();
            cx.defer(move |cx| store(cx).update(cx, |s, cx| s.trim_room(&room, crate::store::messages::LIST_ON_SCREEN_MAX, cx)));
        }
        // The visit placed at its line, and the chat read at its bottom while the panes show and the window is focused: the
        // line goes to the top with the message it goes after (else the line's own row), unless a jump places the visit.
        let target = line.as_deref().and_then(|after| rows.iter().position(|r| r.message.id == after).or(unread_from)).map(|i| ABOVE + i);
        self.read_after_rows(pane, room_id, newest.as_deref(), st.room_messages.get(room_id), &list_state, target, room_list.highlighted.is_some(), window, cx);
        let rows = Rc::new(rows);
        // What the steps and keyboard navigation go by: the rows as drawn, and in the focused pane where the list lays
        // them out.
        if let Some(v) = self.pane_lists.get_mut(pane) {
            v.rows = rows.clone();
        }
        // The window (#865), and Arrow Up's edit once the list reached the present: a newest page that failed drops it.
        // The keyboard's focus keeps its row in the window, a press's keeps none (#876): one press near the bottom kept
        // every row between the stop and the reader.
        let focus_row = if keyed { stop.as_deref() } else { None };
        self.rest_list(pane, room_id, &rows, loading || loading_below, editing_here, focus_row, cx);
        // A list kept at its line (#492) goes there with each frame, and its layout takes it back down while all under the
        // line fits: nothing that comes, nor a row that grows, takes the line out of view. After the rest, which goes by
        // what the list shows.
        if let Some(ix) = target.filter(|_| self.pane_reads.get(pane).is_some_and(|r| r.at_line)) {
            list_state.scroll_to(gpui::ListOffset { item_ix: ix, offset_in_item: px(0.) });
        }
        if let Some(v) = self.pane_lists.get_mut(pane).filter(|v| v.edit_when_present) {
            if failed {
                v.edit_when_present = false;
            } else if !loading && !more_below {
                v.edit_when_present = false;
                let room = room_id.to_string();
                cx.defer_in(window, move |this, window, cx| this.edit_last(&room, window, cx));
            }
        }
        if focused {
            crate::shell::keyboard::chat_drawn_anew();
        }
        let seen = Rc::new(crate::chat::embeds::Seen::of(self));
        let space_name = space.as_ref().map(|s| s.name.clone()).unwrap_or_default();
        let space_id = space.as_ref().map(|s| s.id.clone()).unwrap_or_default();
        let room_name_s = room_name.to_string();
        let intro_th = th.clone();
        // Invite people, at the start of a room the user can make invites to.
        let can_invite = space.as_ref().is_some_and(|sp| sp.rooms.iter().find(|r| r.id == room_id).is_some_and(|r| crate::permissions::has_permission(sp, r, crate::permissions::flag::CREATE_INVITES)));
        let conversation_intro = conversation.as_ref().map(|c| crate::chat::conversation::intro(c, &st, before_joining));
        let intro_view = cx.entity().downgrade();
        let intro_invite = can_invite.then(|| (cx.entity().downgrade(), space_id.clone(), room_id.to_string(), room_name.to_string()));
        // The list's keys while it has the focus itself (rowKeys), and a press in it, whose focus shows no ring.
        let list_keys = ListKeys { rows: rows.clone(), room: room.clone(), space: space_id.clone(), list: list_state.clone(), has_more, more_below, pane: pane.to_string() };
        let on_key = {
            let (entity, handle) = (entity.clone(), handle.clone());
            move |ev: &gpui::KeyDownEvent, window: &mut Window, cx: &mut App| {
                if handle.is_focused(window) && entity.update(cx, |this, cx| this.list_key(region, &ev.keystroke, &list_keys, window, cx)).unwrap_or(false) {
                    cx.stop_propagation();
                }
            }
        };
        let on_press = {
            let entity = entity.clone();
            move |_: &gpui::MouseDownEvent, _: &mut Window, cx: &mut App| {
                let _ = entity.update(cx, |this, cx| {
                    let Some(lf) = this.list_focus.get_mut(&region) else { return };
                    // A press on a message's text, which the text's handler noted before this one, puts the focus on the
                    // text (#337); one anywhere else in the list, on the row.
                    let text = std::mem::take(&mut lf.pressed_text);
                    if lf.keyboard || lf.bar_at.is_some() || lf.text != text {
                        lf.keyboard = false;
                        lf.text = text;
                        lf.bar_at = None;
                        cx.notify();
                    }
                });
            }
        };
        // The way the wheel takes the reader, for the list's window (#865): up toward older messages, or down.
        let on_wheel = {
            let (entity, pane) = (entity.clone(), pane.to_string());
            move |ev: &gpui::ScrollWheelEvent, _: &mut Window, cx: &mut App| {
                let y = ev.delta.pixel_delta(px(20.)).y;
                if y != px(0.) {
                    let _ = entity.update(cx, |this, _| {
                        if let Some(v) = this.pane_lists.get_mut(&pane) {
                            v.heading = if y > px(0.) { Heading::Up } else { Heading::Down };
                        }
                    });
                }
            }
        };
        let all_rows = rows.clone();
        let list_el = list(list_state.clone(), move |ix, _window, cx| {
            let th = theme(cx).clone();
            if ix < ABOVE {
                if has_more {
                    return top_sentinel(loading, &th);
                }
                if !with_intro {
                    return div().into_any_element();
                }
                if let Some(intro) = &conversation_intro {
                    return crate::chat::conversation::conversation_intro(intro, intro_view.clone(), &intro_th, cx);
                }
                return chat_intro(&room_name_s, &space_name, intro_invite.clone(), &intro_th).into_any_element();
            }
            let i = ix - ABOVE;
            match all_rows.get(i) {
                Some(row) => message_row(row, &room, &space_id, &md_names, &seen, &entity, &th, cx),
                None if more_below && i == all_rows.len() => bottom_sentinel(loading_below, &th),
                None => div().h(px(14.)).into_any_element(),
            }
        })
        .flex_1()
        .size_full();
        let body: AnyElement = if failed && rows.is_empty() {
            let room = room_id.to_string();
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .child(div().text_size(px(14.)).text_color(th.c.ink2).child(t("chat_list_load_failed")))
                .child(ui::button("retry-first-page", t("chat_list_retry"), ui::Variant::Secondary, ui::Size::Sm, false, cx).on_click(move |_, _, cx| {
                    let room = room.clone();
                    store(cx).update(cx, |s, cx| s.load_room(&room, cx));
                }))
                .into_any_element()
        } else if loading && rows.is_empty() {
            skeleton(&th).into_any_element()
        } else {
            // MessageList's jump to the newest message, once the list is JUMP_BUTTON_FROM px or more above its bottom or on
            // a jump's pages, with how many are new. Drawn after the rows and what they draw over the rows after them (a
            // row's bar), so it's above them (#443).
            let jump = (!rows.is_empty() && (more_below || (!following && from_bottom(&list_state) >= px(JUMP_BUTTON_FROM)))).then(|| {
                let (list, room, entity) = (list_state.clone(), room_id.to_string(), cx.entity().downgrade());
                jump_button(unread_count, &th).on_click(move |_, _, cx| {
                    // From a jump's pages, the list goes to the present first.
                    store(cx).update(cx, |s, cx| s.to_present(&room, cx));
                    scroll_list(&list, ListScroll::End(true));
                    let _ = entity.update(cx, |_, cx| cx.notify());
                })
            });
            div().flex_1().min_h_0().flex().flex_col().track_focus(&handle).on_key_down(on_key).on_any_mouse_down(on_press).child(list_el).child(paint_over_rows(over_rows)).child(hover).children(jump).on_scroll_wheel(on_wheel).into_any_element()
        };
        let reply_bar = reply.and_then(|(id, mention)| {
            let row = &rows.iter().find(|r| r.message.id == id)?.message;
            let (name, _, _) = author_of(row, space.as_ref());
            // Its menu (#445): the message it replies to, its @ while the reply may mention its author, Cancel reply.
            let link = crate::chat::context_menus::message_in(space.as_ref().map(|s| s.id.as_str()).unwrap_or(""), room_id, &row.id);
            let mentions = crate::chat::context_menus::can_mention(row, st.me());
            let menu = crate::chat::context_menus::reply_menu(cx.entity().downgrade(), crate::chat::context_menus::BoxOf::Chat(room_id.to_string()), link, name.clone(), mentions);
            let at = crate::chat::context_menus::reply_toggle(row, st.me(), mention);
            let line = crate::chat::context_menus::reply_line(row, st.me(), &name);
            Some(reply_bar(room_id, &line, row.content.as_deref().unwrap_or(""), reply_names.as_ref()?, at, menu, &th, cx))
        });
        // The box takes the focus as its room comes on screen (takeFocus), unless keyboard navigation opened the room
        // and goes on (keepNavigating).
        if focused && self.focused_room.as_deref() != Some(room_id) {
            self.focused_room = Some(room_id.to_string());
            if !self.keyboard.keeps_navigating() {
                let handle = gpui::Focusable::focus_handle(input.read(cx), cx);
                window.focus(&handle);
            }
        }
        // Who's typing here now, the user aside, each for 5 s after their notice; the next to end redraws.
        let now = crate::common::now_ms();
        let typers: Vec<crate::store::state::Typer> = st.typing.get(room_id).map(|l| l.iter().filter(|t| now - t.at < crate::store::state::TYPING_TIMEOUT_MS).cloned().collect()).unwrap_or_default();
        if let Some(next) = typers.iter().map(|t| t.at + crate::store::state::TYPING_TIMEOUT_MS).min() {
            let wait = std::time::Duration::from_millis((next.saturating_sub(now)) as u64 + 20);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        let key_notices = conversation.as_ref().map(|c| self.key_change_notices(c, cx)).unwrap_or_default();
        let state_bar = conversation.as_ref().and_then(|c| self.conversation_state_bar(c, cx));
        let offers = conversation.as_ref().map(|c| self.shared_offers(c, cx)).unwrap_or_default();
        let suggest_menu = suggest.as_ref().and_then(|s| crate::chat::composer::menu(s, room_id, &cx.entity().downgrade(), &th, cx));
        let command_menu = self.command_menu_view(room_id, &th, cx);
        let command_row = self.command_row(room_id, window, cx).or_else(|| self.recording_row(room_id, &th, cx));
        // The field has no edge of its own (desktop#803), so the bar's padding round it and the strip under it show as
        // the field's room: a press there goes into the box's text, as one on the field's own room does, while the
        // field is there (no command's row or recording in its place). The bar's bounds, as it's drawn, say where.
        let field_shown = command_row.is_none();
        let bar_at = Rc::new(std::cell::Cell::new(gpui::Bounds::default()));
        let (noted, bar_input) = (bar_at.clone(), input.clone());
        let key_room = room_id.to_string();
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            // Ctrl+↑ and Ctrl+↓, with Shift to edit, are the chat's the focus is in (takesChatShortcut): its box, its
            // edit, its messages; the focused pane's while the focus is in no chat (window_chat_key).
            .on_key_down(cx.listener(move |this, ev: &gpui::KeyDownEvent, window, cx| {
                if let Some(step) = crate::chat::shortcuts::step_key(&ev.keystroke) {
                    if !this.dialog_or_menu_open(cx) {
                        cx.stop_propagation();
                        this.chat_step(&key_room, step, window, cx);
                    }
                }
            }))
            .child(body)
            .child(
                div()
                    .relative()
                    // Under a line across the chat (border-t border-duvet-line), which tells the box from the messages (#440).
                    .border_t_1()
                    .border_color(th.c.line)
                    .flex_none()
                    .px(px(28.))
                    .child(gpui::canvas(move |b, _, _| noted.set(b), |_, _, _, _| {}).absolute().inset_0())
                    .when(field_shown, |d| {
                        d.on_mouse_down(gpui::MouseButton::Left, move |e, window, cx| {
                            if crate::chat::composer::on_padding(e.position, bar_at.get(), BAR_ROOM) {
                                crate::chat::composer::take_press(&bar_input, e.position, window, cx);
                            }
                        })
                    })
                    .children(key_notices)
                    .children(state_bar)
                    .children(offers)
                    .children(reply_bar)
                    .children(crate::chat::composer::files_tray(room_id, &draft_files, &th, cx))
                    .children(self.box_error.get(room_id).cloned().map(|e| div().px(px(2.)).pb(px(8.)).text_size(px(12.5)).text_color(th.c.danger).child(e)))
                    // The box's place, whose top the menus over the box go by.
                    .child(div().relative().flex().flex_col().children(suggest_menu).children(command_menu).map(|d| match command_row {
                        Some(row) => d.child(row),
                        None => d.child(crate::chat::composer::field(&input, room_id, has_files, picker_open, false, &th, cx)),
                    }))
                    // Its last row: who's typing, the room under the field, which has no padding of its own (#769).
                    .child(typing_line(&typers, &th)),
            )
            .into_any_element()
    }
}

/// A conversation's call notice (callNotice) in the notices' box (#370): its phone, red alone for a call the reader
/// missed; its sentence in the second ink, the caller's name in the first at 500 (noticeName); and when it rang.
fn call_notice_row(row: &Row, room: &str, th: &Theme, cx: &mut App) -> gpui::Div {
    let m = &row.message;
    let st = &store(cx).read(cx).state;
    let me = st.me();
    let joined = st.conversations.iter().find(|c| c.id == room).and_then(|c| c.members.iter().find(|x| Some(x.user_id.as_str()) == me)).map(|x| x.id.clone());
    let notice: Option<crate::chat::calls::Notice> = serde_json::to_value(m).ok().and_then(|v| serde_json::from_value(v).ok());
    let (line, missed) = notice.as_ref().and_then(|n| crate::chat::calls::call_notice(n, me, joined.as_deref())).unwrap_or_default();
    notice_shell(row, th)
        .child(ui::lucide(if missed { "phone-missed" } else { "phone" }, 14., if missed { th.c.danger } else { th.c.ink2 }))
        .child(div().min_w_0().text_center().child(crate::settings::recipes::rich_text(&line, FontWeight::MEDIUM, Some(th.c.ink))))
        .child(div().ml(px(4.)).text_size(px(11.)).opacity(0.75).child(crate::chat::groups::clock_time(&crate::chat::model::sent_at(m))))
        .children(keyboard_marks(row, Some(12.), th))
}

/// What keyboard navigation draws on a message's row: its place, while it's the focused pane's chat's (the cursor and
/// the jump marks go by it); and the cursor's ring while the cursor is on it (outline-2 in the accent), inside the row's
/// box (-outline-offset-2) with its corners (`radius`), or 2 px out from a bubble's (outline-offset-2, None), whose row
/// is the list's width inside its 28 px. Its hint goes on rows that aren't still being sent, not on a notice's.
fn keyboard_marks(row: &Row, radius: Option<f32>, th: &Theme) -> Vec<AnyElement> {
    let mut marks = vec![];
    if row.focused {
        let spot = crate::shell::keyboard::message_spot(&row.message.id);
        marks.push(if radius.is_some() { spot.into_any_element() } else { spot.left(px(28.)).right(px(28.)).into_any_element() });
    }
    if row.cursor {
        let ring = div().absolute().border_2().border_color(th.c.accent);
        marks.push(match radius {
            Some(r) => ring.inset_0().rounded(px(r)),
            None => ring.top(px(-4.)).bottom(px(-4.)).left(px(24.)).right(px(24.)).rounded(px(20.)),
        }.into_any_element());
    }
    marks
}

/// cursorHint: what the keys do here while the cursor is on this message, in a chip on the floating card over the
/// row's bottom right (`right` from the row's edge: a bubble's row is the list's width inside its 28 px): r to reply,
/// and e to edit the user's own; none on a message still being sent or an ephemeral one, which the keys don't act on.
fn cursor_hint(row: &Row, right: f32, th: &Theme) -> Option<AnyElement> {
    if !row.cursor || row.message.is_pending() || row.message.is_ephemeral() {
        return None;
    }
    let (ink, key_font) = (th.c.ink, faces::MONO);
    let sentence = |key: &str, letter: &str| {
        div().flex().items_baseline().children(crate::i18n::rich(&tv(key, &[("key", letter.to_string().into())])).into_iter().map(move |piece| match piece {
            crate::i18n::Piece::Tag(_, k) => div().font_family(key_font).font_weight(FontWeight::BOLD).text_color(ink).child(k),
            crate::i18n::Piece::Plain(s) => div().child(s.replace(' ', "\u{a0}")),
        }))
    };
    let hint = div()
        .absolute()
        .right(px(right))
        .bottom(px(-HINT_BELOW))
        .flex()
        .items_center()
        .gap(px(8.))
        // FLOATING_CARD (#808), its edge a border inside its box and its padding 1 px less (#800).
        .px(px(7.))
        .py(px(1.))
        .rounded(px(8.))
        .bg(th.c.card)
        .border_1()
        .border_color(th.c.line)
        .shadow(th.shadow.float.clone())
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(th.c.ink2)
        .child(sentence("chat_cursor_reply", "r"))
        .when(row.mine, |d| d.child(sentence("chat_cursor_edit", "e")))
        .into_any_element();
    // Over the rows after its own, as z-10 lifts the source's (#344): its list paints it once it painted them all.
    Some(match &row.focus {
        Some(f) => OverRows { child: Some(hint), drawn: f.drawn.clone() }.into_any_element(),
        None => hint,
    })
}

/// What a row draws over the rows after it (#344). GPUI paints in the tree's order, with no z-index, so the next row
/// would paint over it: laid out and prepainted in its place in the row, it isn't painted there, but handed to its
/// list's Drawn with the clip it was laid out in, for paint_over_rows. Not a deferred draw, which nothing clips to the
/// list and which would paint over the popovers the window draws over the chat (the pins, the picker).
struct OverRows {
    child: Option<AnyElement>,
    drawn: Rc<RefCell<Drawn>>,
}

impl IntoElement for OverRows {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for OverRows {
    type RequestLayoutState = ();
    type PrepaintState = Option<gpui::ContentMask<gpui::Pixels>>;

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (gpui::LayoutId, ()) {
        (self.child.as_mut().expect("laid out once, before its paint").request_layout(window, cx), ())
    }

    fn prepaint(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, _: gpui::Bounds<gpui::Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Self::PrepaintState {
        self.child.as_mut()?.prepaint(window, cx);
        Some(window.content_mask())
    }

    fn paint(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, _: gpui::Bounds<gpui::Pixels>, _: &mut (), mask: &mut Self::PrepaintState, _: &mut Window, _: &mut App) {
        if let (Some(child), Some(mask)) = (self.child.take(), mask.take()) {
            self.drawn.borrow_mut().above.push((child, mask));
        }
    }
}

/// What the list's rows handed over to be drawn over the rows after them (OverRows), each in its clip, once the list
/// painted every row: the list's next sibling paints right after it, before anything the window draws over the chat.
fn paint_over_rows(drawn: Rc<RefCell<Drawn>>) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |_, _, window, cx| {
            let above = std::mem::take(&mut drawn.borrow_mut().above);
            for (mut element, mask) in above {
                window.with_content_mask(Some(mask), |window| element.paint(window, cx));
            }
        },
    )
    .absolute()
}

/// hoverRow (#336, #369): a part of the row `id` that takes the pointer, its box or its bar, as a hitbox of its own
/// (`behavior`), which notes itself in its list's record as the frame paints (Drawn::probes), for read_hover to say from
/// them all which row is under the pointer, as the browser's mouseover says it from the element the pointer is on,
/// however the rows moved under a pointer at rest.
pub(crate) fn hover_probe(focus: Option<&RowFocus>, id: &str, behavior: gpui::HitboxBehavior) -> Option<gpui::Canvas<gpui::Hitbox>> {
    let (drawn, id) = (focus?.drawn.clone(), id.to_string());
    let probe = gpui::canvas(move |bounds, window, _| window.insert_hitbox(bounds, behavior), move |_, hitbox, _, _| drawn.borrow_mut().probes.push((id, hitbox.id)));
    Some(probe.absolute().inset_0())
}

/// The row under the pointer (#336, #369), from its list's parts that take the pointer (`probes`, in the order the frame
/// painted them, the front-most last) and whether the pointer is on each (`on`): the front-most such part's row, as a
/// bar is its row's where it hangs over another; none while the pointer is on no part.
fn row_under<H: Copy>(probes: &[(String, H)], on: impl Fn(H) -> bool) -> Option<String> {
    probes.iter().rev().find(|(_, h)| on(*h)).map(|(id, _)| id.clone())
}

/// hoverRow as the frame lays the rows out (#336, #369): once the list painted its rows and their bars, the hover bar goes
/// to the row under the pointer, or away when the pointer is on none, a row the frame didn't draw included, as the hover
/// fill follows the frame. Nothing painted draws again in the frame that paints it: the move waits for the next one,
/// which draws the list again, finds the row it drew the bar on under the pointer, and moves nothing more. As the
/// pointer moves over what the frame drew, the same reading says at once where it went, whatever the list's hover was.
fn read_hover(drawn: Rc<RefCell<Drawn>>, region: gpui::EntityId, drawn_with: Option<String>, view: WeakEntity<AppView>) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |_, _, window, cx| {
            let probes = std::mem::take(&mut drawn.borrow_mut().probes);
            // As on_hover has it, nothing is hovered during a drag.
            let under = row_under(&probes, |h| h.is_hovered(window) && !cx.has_active_drag());
            if under != drawn_with {
                let (view, under) = (view.clone(), under.clone());
                window.on_next_frame(move |_, cx| {
                    let _ = view.update(cx, |this, cx| this.hover_found(region, drawn_with.as_deref(), under.as_deref(), cx));
                });
            }
            let mut seen = under;
            window.on_mouse_event(move |_: &gpui::MouseMoveEvent, phase, window, cx| {
                if phase != gpui::DispatchPhase::Bubble {
                    return;
                }
                let now = row_under(&probes, |h| h.is_hovered(window) && !cx.has_active_drag());
                if now == seen {
                    return;
                }
                seen = now.clone();
                let _ = view.update(cx, |this, cx| {
                    let was = this.hover_in(region).map(str::to_string);
                    this.hover_found(region, was.as_deref(), now.as_deref(), cx);
                });
            });
        },
    )
    .absolute()
}

/// Where a list's hover bar goes (#336), from the row it's on (`was`) and the row under the pointer (`under`): to that
/// row, or away when the pointer is on none, unless a message's menu holds it (`held`), as it holds it where the pointer
/// leaves a row. None when it stays.
fn next_hover(was: Option<&str>, under: Option<&str>, held: bool) -> Option<Option<String>> {
    match under {
        _ if under == was => None,
        Some(row) => Some(Some(row.to_string())),
        None if held => None,
        None => Some(None),
    }
}

/// barShown's reactingMessageId (#331): whether a picker open for `target` is the message `id`'s reaction picker, which
/// keeps the message's bar as its menu does, wherever the pointer and the focus go: onto the picker, drawn apart.
fn reacting_to(target: &crate::chat::picker::Target, id: &str) -> bool {
    matches!(target, crate::chat::picker::Target::Reaction { message, .. } if message == id)
}

/// barShown: a row shows its hover bar while the pointer is on it, while its message's menu or reaction picker is open
/// (`layer`, #331), or while the keyboard has the focus on it (`keyed`); never one with no bar, nor while it's edited.
fn bar_shown(row: &Row, keyed: bool, layer: bool) -> bool {
    (row.hovered || layer || keyed) && crate::chat::actions::has_bar(&row.message) && row.editing.is_none()
}

/// A list's bars' quick reactions (#332), by message: each ranked (`rank`) as its bar shows and kept while it does, as the
/// source's bar ranks them as it mounts, so a use doesn't move them under the pointer, nor the button the keyboard is on.
/// A bar that hides lets its order go. `shown` are the messages whose bar shows now.
fn keep_bars(kept: &mut std::collections::HashMap<String, Vec<String>>, shown: &[&str], rank: impl Fn() -> Vec<String>) {
    kept.retain(|id, _| shown.contains(&id.as_str()));
    for id in shown {
        kept.entry(id.to_string()).or_insert_with(&rank);
    }
}

/// A row's bar while it shows: a message's buttons, with its quick reactions in the order its bar keeps (`kept`, #332),
/// or a notice's Delete while the pointer or the keyboard's focus (`keyed`) is on it, for whoever may delete the notices
/// here (`deletes`, canDeleteNotices, #333), as the source's notice row shows its deleteButton.
fn row_bar(row: &Row, kept: Option<&Vec<String>>, keyed: bool, deletes: bool) -> Option<Vec<crate::chat::actions::BarButton>> {
    if row.message.is_notice() {
        return (deletes && (row.hovered || keyed)).then(|| vec![crate::chat::actions::BarButton::Delete]);
    }
    kept.map(|quick| crate::chat::actions::bar_buttons(&row.message, row.mine, quick))
}

impl AppView {
    /// The row of the list drawn in `region` that has the hover bar (#336).
    fn hover_in(&self, region: gpui::EntityId) -> Option<&str> {
        self.hovered_message.as_ref().filter(|(r, _)| *r == region).map(|(_, id)| id.as_str())
    }

    /// The pointer is on the row `under` of the list drawn in `region`, or on none of its rows, as a move of the pointer
    /// or a frame found while the list's hover was `was`: the bar moves there, unless the hover changed since (#336).
    fn hover_found(&mut self, region: gpui::EntityId, was: Option<&str>, under: Option<&str>, cx: &mut Context<Self>) {
        if self.hover_in(region) != was {
            return;
        }
        if let Some(next) = next_hover(was, under, self.message_menu.is_some()) {
            self.hovered_message = next.map(|id| (region, id));
            cx.notify();
        }
    }
}

/// GhostMark: the Duvet ghost, small, its eyes open.
fn ghost_mark(size: f32, th: &Theme) -> AnyElement {
    let light = th.mode == crate::theme::Mode::Light;
    let body = crate::auth::mascot::GHOST_BODY;
    let (shadow, side, face) = if light { ("#d3dfff", "#dcd6ff", "#ffffff") } else { ("#1c1d28", "#c9cbe0", "#f7f6f3") };
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="20 20 64 72"><defs><clipPath id="g"><path d="{body}"/></clipPath></defs><path d="{body}" fill="{shadow}" transform="translate(3.5 4)"/><path d="{body}" fill="{side}"/><g clip-path="url(#g)"><path d="{body}" fill="{face}" transform="translate(-3.2 -2.6)"/></g><ellipse cx="42" cy="50" rx="4.4" ry="6" fill="#7a6ad8"/><ellipse cx="59" cy="50" rx="4.4" ry="6" fill="#7a6ad8"/></svg>"##,
        w = size * 64. / 72. * 2.,
        h = size * 2.
    );
    crate::ui::svg_image::svg_image(&svg).w(px(size * 64. / 72.)).h(px(size)).into_any_element()
}

/// TYPING_STRIP: the height of the strip that says who's typing under the message box, whether or not anyone does: the
/// room under the box's field, as much as the sidebar's foot keeps under the profile row, so the two stay level.
pub(crate) const TYPING_STRIP: f32 = 20.;

/// The composer bar's room round the field, from which a press goes into the box's text (desktop#803): its padding
/// beside the field (it has none over it) and the strip under it, its last row.
const BAR_ROOM: gpui::Edges<gpui::Pixels> = gpui::Edges { top: px(0.), right: px(28.), bottom: px(TYPING_STRIP), left: px(28.) };

/// TypingIndicator: the strip under the message box (#769), the composer bar's last row and as wide as the box. It has
/// no surface of its own: the bar's ground, with the ghost, its violet dots and who's typing on it while someone types,
/// and nothing while nobody does. Its TYPING_STRIP px are kept either way, so neither the box nor the list moves as it
/// fills and empties.
fn typing_line(typers: &[crate::store::state::Typer], th: &Theme) -> AnyElement {
    let strip = div().h(px(TYPING_STRIP)).flex_none().flex().items_center().gap(px(6.)).px(px(6.)).text_size(px(12.)).text_color(th.c.ink2);
    if typers.is_empty() {
        return strip.into_any_element();
    }
    let sentence = crate::shell::typing::typing_sentence(typers).unwrap_or_default();
    // The dots while someone types; recording alone, the sentence says it.
    let typing = typers.iter().any(|t| !t.recording);
    let ink = th.c.chosen_ink;
    let dot = move |i: usize| {
        div().size(px(6.)).rounded_full().bg(ink).moving_or(
            SharedString::from(format!("ghost-dot-{i}")),
            gpui::Animation::new(std::time::Duration::from_millis(1200)).repeat(),
            move |d, t| {
                // ghost-dot: at its brightest a quarter of the loop in, each dot a third of the loop after the one before.
                let phase = (t + 1.0 - i as f32 / 3.) % 1.0;
                let o = if phase < 0.25 { 0.35 + 0.65 * phase / 0.25 } else if phase < 0.5 { 1. - 0.65 * (phase - 0.25) / 0.25 } else { 0.35 };
                d.opacity(o)
            },
            // At rest, the dots' own opacities: full, 60% and 35%.
            move |d| d.opacity([1., 0.6, 0.35][i.min(2)]),
        )
    };
    strip
        .child(ghost_mark(16., th))
        .when(typing, |d| d.child(div().mr(px(2.)).flex().items_center().gap(px(4.)).child(dot(0)).child(dot(1)).child(dot(2))))
        .child(div().min_w_0().truncate().child(sentence))
        .into_any_element()
}

/// ChatIntro: the chat's start, centred: its face, its name, its line; and Invite people (shell_invite_people) where the
/// user may make invites to the room (Create Invites), which opens the invite dialog.
fn chat_intro(room: &str, space: &str, invite: Option<(WeakEntity<AppView>, String, String, String)>, th: &Theme) -> impl IntoElement {
    let invite_button = invite.map(|(view, space_id, room_id, name)| {
        let (ink2, ink) = (th.c.ink2, th.c.ink);
        div()
            .id("intro-invite")
            .mt(px(12.))
            .h(px(32.))
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(12.))
            .rounded(px(12.))
            .bg(th.c.card)
            .shadow(th.shadow.raised.clone())
            .text_size(px(13.))
            .font_weight(FontWeight::BOLD)
            .text_color(ink2)
            .cursor_pointer()
            .lit_hover(move |s| s.text_color(ink))
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |this, cx| this.open_invite(&space_id, &room_id, &name, cx));
            })
            .child(ui::lit_lucide("user-plus", 16., ink2, ink))
            .child(t("shell_invite_people"))
            .focus_stop(px(12.), None)
    });
    div()
        .w_full()
        .mt(px(24.))
        .mb(px(18.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.))
        .px(px(16.))
        .child(div().size(px(56.)).flex().items_center().justify_center().rounded(px(16.)).bg(th.c.card).shadow(th.shadow.raised.clone()).child(ui::lucide("hash", 28., th.c.ink2)))
        .child(div().mt(px(6.)).font_family(faces::SERIF).text_size(px(22.)).line_height(relative(1.15)).text_color(th.c.ink).child(format!("#{room}")))
        .child(div().text_size(px(12.5)).text_color(th.c.ink2).child(tv("shell_room_start_in_space", &[("room", room.into()), ("space", space.into())])))
        .children(invite_button)
}

/// The list's loading skeleton: six rows of grey bars.
fn skeleton(th: &Theme) -> impl IntoElement {
    let mut d = div().flex_1().flex().flex_col().justify_end().px(px(28.)).pb(px(16.)).gap(px(18.));
    for i in 0..6 {
        let w = [180., 260., 120., 300., 200., 140.][i];
        d = d.child(
            div()
                .flex()
                .gap(px(14.))
                .child(div().size(px(36.)).flex_none().rounded_full().bg(crate::theme::mix_alpha(th.c.ink, 0.1)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(div().h(px(12.)).w(px(110.)).rounded_full().bg(crate::theme::mix_alpha(th.c.ink, 0.1)))
                        .child(div().h(px(12.)).w(px(w)).rounded_full().bg(crate::theme::mix_alpha(th.c.ink, 0.07))),
                ),
        );
    }
    d
}

fn message_row(row: &Row, room: &str, space_id: &str, names: &crate::chat::markdown::Names, seen: &crate::chat::embeds::Seen, entity: &WeakEntity<AppView>, th: &Theme, cx: &mut App) -> AnyElement {
    let inner = message_row_inner(row, room, space_id, names, seen, entity, th, cx);
    // Where the row was drawn, for its list's keys, and a press on it, which makes it the list's tab stop (#316).
    let mut wrap = div().w_full().relative();
    if let Some(f) = &row.focus {
        let (drawn, id, region, view) = (f.drawn.clone(), row.message.id.clone(), f.region, entity.clone());
        let pressed = id.clone();
        wrap = wrap.child(gpui::canvas(move |at, _, _| drawn.borrow_mut().place(id, at), |_, _, _, _| {}).absolute().size_full()).on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
            let _ = view.update(cx, |this, cx| {
                if let Some(lf) = this.list_focus.get_mut(&region).filter(|lf| lf.last.as_deref() != Some(pressed.as_str())) {
                    lf.last = Some(pressed.clone());
                    cx.notify();
                }
            });
        });
    }
    let inner = wrap.when_some(crate::chat::actions::row_menu(room, space_id, &row.message, row.failed, row.focus.as_ref().map(|f| f.region), entity), |d, on_menu| d.on_mouse_down(gpui::MouseButton::Right, on_menu)).child(inner).into_any_element();
    // A message that comes fades up into its place (#781), its day's label with it; the unread line over it doesn't.
    let inner = match row.fade {
        Some(f) => div().w_full().relative().top(px(FADE_RISE * (1. - f))).opacity(f).child(inner).into_any_element(),
        None => inner,
    };
    match row.divider {
        Some(n) => div().w_full().flex().flex_col().child(unread_divider(n, th)).child(inner).into_any_element(),
        None => inner,
    }
}

/// JUMP_BUTTON_FROM: how far above its bottom a list shows the jump to the newest message.
const JUMP_BUTTON_FROM: f32 = 320.;

/// How far above its bottom a list shows, in px: 0 at its end.
fn from_bottom(list: &ListState) -> gpui::Pixels {
    let max = list.max_offset_for_scrollbar().height;
    max - (-list.scroll_px_offset_for_scrollbar().y).min(max)
}

/// The jump to the newest message: a round 40 px floating card (FLOATING_CARD) at the list's bottom right, 12 px over
/// the message box and the chat's padding plus 2 px from its side, with an arrow down and, while messages are new, their
/// count in the accent's badge (countBadgeClass) on its corner.
fn jump_button(count: usize, th: &Theme) -> ui::focus::Stop<gpui::Stateful<gpui::Div>> {
    div()
        .id("jump-newest")
        .absolute()
        .right(px(30.))
        .bottom(px(12.))
        .size(px(40.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(th.c.card)
        .border_1()
        .border_color(th.c.line)
        .shadow(th.shadow.float.clone())
        .cursor_pointer()
        .occlude()
        .tooltip(ui::tooltip::tip(t("chat_jump_newest"), None))
        .child(ui::lucide("arrow-down", 16., th.c.ink))
        .when(count > 0, |d| d.child(div().absolute().top(px(-5.)).right(px(-5.)).child(crate::shell::sidebar::chip(crate::i18n::format_number(count as u64), th.c.accent, th.c.on_accent))))
        .focus_stop(px(20.), None)
}

/// The "new messages" line over the first unread message.
fn unread_divider(n: usize, th: &Theme) -> impl IntoElement {
    div()
        .mt(px(16.))
        .mb(px(8.))
        .px(px(28.))
        .flex()
        .items_center()
        .gap(px(12.))
        .text_size(px(11.5))
        .line_height(relative(1.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(th.c.ink)
        .child(div().h(px(1.)).flex_1().bg(th.c.line))
        .child(tv("chat_unread_divider", &[("count", n.into())]))
        .child(div().h(px(1.)).flex_1().bg(th.c.line))
}

/// MessageList's author target: a right-click on an author's picture or name opens their member menu, whose Profile
/// opens beside them. A webhook's has none, nor the message's under it: its picture (`picture`, for the avatar's target)
/// has the default menu's items, as any picture.
fn author_menu(row: &Row, room: &str, space_id: &str, picture: bool, entity: &WeakEntity<AppView>) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
    let m = &row.message;
    let (e, user, space, room, name, bot, webhook) = (entity.clone(), m.author(), space_id.to_string(), room.to_string(), row.author.clone(), row.is_bot, m.webhook_id.is_some());
    let avatar = picture.then(|| row.avatar.clone()).flatten();
    move |ev, window, cx| {
        cx.stop_propagation();
        if webhook {
            if let Some(src) = &avatar {
                crate::chat::default_menu::media_menu(e.clone(), false, src.clone())(ev, window, cx);
            }
            return;
        }
        let at = ev.position;
        let _ = e.update(cx, |this, cx| {
            let st = crate::store::store(cx).read(cx).state.clone();
            let sp = st.space(&space);
            let member_id = sp.and_then(|s| s.members.iter().find(|x| x.user_id == user)).map(|x| x.id.clone());
            let person = crate::chat::member_menu::person_of(&user, member_id.as_deref(), &name, bot, sp);
            let state = crate::chat::member_menu::MemberMenuState::new(person, Some(space.clone()), Some(room.clone()), gpui::point(at.x + px(20.), at.y - px(20.)), true);
            this.open_member_menu(state, at, cx);
        });
    }
}

/// The ring of a notice the keyboard has the focus on, round the box the source's notice is: its list's width, inside
/// the list's padding (20 px over flat rows, 28 over bubbles), its corners 12 px.
fn notice_ring(row: &Row, th: &Theme) -> Option<gpui::Div> {
    stop_ring(row, 12., if row.bubbles { 28. } else { 20. }, th)
}

/// A notice's line, centred between the rows (a pin's, a shared history's).
fn notice_shell(row: &Row, th: &Theme) -> gpui::Div {
    div()
        .relative()
        .children(notice_ring(row, th))
        .my(px(12.))
        .px(px(40.))
        .py(px(4.))
        .rounded(px(12.))
        .when(row.highlighted, |d| d.bg(th.c.accent_tint))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .text_size(px(12.5))
        .line_height(relative(1.3))
        .text_color(th.c.ink2)
}

/// A notice's line as a row of its list (#333): the source's box over it, inside the list's padding as its ring has it
/// (20 px over flat rows, 28 over bubbles), which says whether the pointer is on the row (#336) and holds its bar at its
/// right while it shows, its Delete, whose own probe holds the row where it hangs past the box (#369).
fn notice_row(notice: gpui::Div, row: &Row, room: &str, space_id: &str, entity: &WeakEntity<AppView>, th: &Theme, cx: &mut App) -> gpui::Div {
    let inset = if row.bubbles { 28. } else { 20. };
    let bar = row.bar.as_ref().map(|buttons| crate::chat::actions::hover_bar(room, space_id, &row.message, row.mine, buttons, crate::chat::actions::BarPlace::Notice, row.focus.as_ref(), entity, th, cx));
    let probe = hover_probe(row.focus.as_ref(), &row.message.id, gpui::HitboxBehavior::Normal);
    notice.child(div().absolute().top_0().bottom_0().left(px(inset)).right(px(inset)).children(probe).children(bar))
}

fn message_row_inner(row: &Row, room: &str, space_id: &str, names: &crate::chat::markdown::Names, seen: &crate::chat::embeds::Seen, entity: &WeakEntity<AppView>, th: &Theme, cx: &mut App) -> AnyElement {
    let m = &row.message;
    let mut col = div().w_full().flex().flex_col();
    if row.shape.new_day {
        col = col.child(
            div()
                .mt(px(18.))
                .mb(px(8.))
                .px(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .text_size(px(11.5))
                .line_height(relative(1.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.c.ink2)
                .when(!row.bubbles, |d| d.child(div().h(px(1.)).flex_1().bg(th.c.line)))
                .child(day_label(&m.created_at))
                .when(!row.bubbles, |d| d.child(div().h(px(1.)).flex_1().bg(th.c.line))),
        );
    }
    if m.kind == crate::chat::calls::MESSAGE_TYPE_CALL {
        return col.child(notice_row(call_notice_row(row, room, th, cx), row, room, space_id, entity, th, cx)).into_any_element();
    }
    // A shared history's notice: who shared how far back with whom, "you" for the person reading (sharedLine).
    if let (kind::HISTORY_SHARE, Some(share)) = (m.kind, m.history_share.as_ref()) {
        let to = share.get("to_user_id").and_then(|v| v.as_str()).unwrap_or_default();
        let range = share.get("range").and_then(|v| v.as_str()).unwrap_or_default().to_string();
        let me = store(cx).read(cx).state.me().map(str::to_string);
        let line = if me.as_deref() == Some(to) {
            tv("e2e_shared_with_you", &[("a", row.author.clone().into()), ("range", range.into())])
        } else {
            let b = names.users.get(to).cloned().unwrap_or_else(|| to.chars().take(8).collect());
            tv("e2e_shared", &[("a", row.author.clone().into()), ("range", range.into()), ("b", b.into())])
        };
        let notice = notice_shell(row, th).child(ui::lucide("history", 14., th.c.ink2)).child(div().min_w_0().text_center().child(line)).child(div().ml(px(4.)).text_size(px(11.)).opacity(0.75).child(crate::chat::groups::clock_time(&m.created_at))).children(keyboard_marks(row, Some(12.), th));
        return col.child(notice_row(notice, row, room, space_id, entity, th, cx)).into_any_element();
    }
    if m.is_notice() && m.kind != kind::HISTORY_SHARE {
        let place = if m.conversation_id.is_some() { "chat" } else { "room" };
        let line = match m.kind {
            kind::PIN_NOTICE => tv("chat_pin_notice", &[("name", row.author.clone().into()), ("place", place.into())]),
            _ => String::new(),
        };
        // Its name, the pinned message (a jump to it) and the pins list (it opens), each a piece of the line.
        let mut pieces = div().flex().flex_wrap().justify_center().items_baseline();
        for p in crate::i18n::rich(&line) {
            pieces = match p {
                crate::i18n::Piece::Plain(s) => pieces.child(s.replace(' ', "\u{a0}")),
                crate::i18n::Piece::Tag(tag, s) if tag == "message" => {
                    let target = m.referenced_message.as_ref().and_then(|r| r.message_id.clone());
                    let r = room.to_string();
                    pieces.child(
                        div()
                            .id(SharedString::from(format!("pinned-{}", m.id)))
                            .text_color(th.c.ink)
                            .font_weight(FontWeight::MEDIUM)
                            .cursor_pointer()
                            .lit_hover(|st| st.underline())
                            .on_click(move |_, _, cx| {
                                if let Some(id) = target.clone() {
                                    let r = r.clone();
                                    store(cx).update(cx, |s, cx| s.jump_to(&r, &id, cx));
                                }
                            })
                            .child(s.replace(' ', "\u{a0}")),
                    )
                }
                crate::i18n::Piece::Tag(tag, s) if tag == "pins" => {
                    let (r, e) = (room.to_string(), entity.clone());
                    pieces.child(
                        div()
                            .id(SharedString::from(format!("pinslink-{}", m.id)))
                            .text_color(th.c.accent_text)
                            .font_weight(FontWeight::MEDIUM)
                            .cursor_pointer()
                            .lit_hover(|st| st.underline())
                            .on_click(move |ev, _, cx| {
                                let at = ev.position();
                                let _ = e.update(cx, |this, cx| this.open_pins(&r, gpui::point(at.x + px(180.), at.y), cx));
                            })
                            .child(s.replace(' ', "\u{a0}")),
                    )
                }
                crate::i18n::Piece::Tag(_, s) => pieces.child(div().text_color(th.c.ink).font_weight(FontWeight::MEDIUM).child(s.replace(' ', "\u{a0}"))),
            };
        }
        let notice = notice_shell(row, th)
            .child(ui::lucide("pin", 14., th.c.ink2))
            .child(pieces)
            .child(div().ml(px(4.)).text_size(px(11.)).opacity(0.75).child(crate::chat::groups::clock_time(&m.created_at)))
            .children(keyboard_marks(row, Some(12.), th));
        return col.child(notice_row(notice, row, room, space_id, entity, th, cx)).into_any_element();
    }
    if row.bubbles {
        return col.child(bubble_row(row, room, space_id, names, seen, entity, th, cx)).into_any_element();
    }
    let pending = m.is_pending() && !row.failed;
    let hover_bg = th.c.hover_soft;
    let group = SharedString::from(format!("row-{}", m.id));
    let gutter: AnyElement = if row.shape.first {
        let (e, user, space) = (entity.clone(), m.author(), space_id.to_string());
        div()
            .id(SharedString::from(format!("msg-avb-{}", m.id)))
            .rounded_full()
            .when(row.member, |d| {
                d.cursor_pointer().on_click(move |ev, _, cx| {
                    let at = ev.position();
                    let _ = e.update(cx, |this, cx| this.open_profile(&user, Some(space.clone()), gpui::point(at.x + px(20.), at.y - px(20.)), true, cx));
                })
            })
            .on_mouse_down(gpui::MouseButton::Right, author_menu(row, room, space_id, true, entity))
            .child(avatar(SharedString::from(format!("msg-av-{}", m.id)), row.avatar.clone(), &row.author, 36.))
            .into_any_element()
    } else {
        div()
            .pt(px(5.))
            .text_size(px(10.5))
            .line_height(relative(1.))
            .text_color(th.c.ink2)
            .invisible()
            .group_hover(group.clone(), |s| s.visible())
            .child(short_clock_time(&m.created_at))
            .into_any_element()
    };
    let mut body = div().min_w_0().flex_1().flex().flex_col().items_start().gap(px(4.));
    if let Some(r) = &m.referenced_message {
        body = body.child(with_reference_menu(reference_line(r, names, flat_tone(row), th), m, space_id, room, entity, cx));
    } else if let Some(used) = &m.interaction_metadata {
        body = body.child(with_reference_menu(interaction_line(used, &row.author, room, th), m, space_id, room, entity, cx));
    } else if let Some(from) = &m.forwarded_from {
        body = body.child(with_reference_menu(forwarded_line(from, th, cx), m, space_id, room, entity, cx));
    }
    if row.shape.first {
        body = body.child(
            div()
                .max_w_full()
                .flex()
                .items_baseline()
                .gap(px(8.))
                .text_size(px(14.))
                .line_height(relative(1.2))
                .font_weight(FontWeight::SEMIBOLD)
                .child({
                    // At least its 16.8 px line, in whole pixels: taffy can round the box down to 16 px, where its clip
                    // cut the underline GPUI draws at the line's foot. A long name ends in «…» before the time.
                    let name = ui::ellipsis(row.author.clone()).id(SharedString::from(format!("msg-name-{}", m.id))).min_w_0().min_h(px(17.)).text_color(row.color.unwrap_or(th.c.ink)).on_mouse_down(gpui::MouseButton::Right, author_menu(row, room, space_id, false, entity));
                    if row.member {
                        let (e, user, space) = (entity.clone(), m.author(), space_id.to_string());
                        name.cursor_pointer().lit_hover(|s| s.underline()).on_click(move |ev, _, cx| {
                            let at = ev.position();
                            let _ = e.update(cx, |this, cx| this.open_profile(&user, Some(space.clone()), gpui::point(at.x + px(20.), at.y - px(10.)), true, cx));
                        })
                        .into_any_element()
                    } else {
                        name.into_any_element()
                    }
                })
                .when(row.is_bot, |d| {
                    d.child(
                        // AuthorTag: the accent's pill, 9 px bold.
                        div()
                            .flex_none()
                            .px(px(4.))
                            .py(px(3.))
                            .rounded(px(4.))
                            .bg(th.c.accent)
                            .text_size(px(9.))
                            .line_height(px(9.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(th.c.on_accent)
                            .child(if m.webhook_id.is_some() { t("people_tag_webhook") } else { t("people_tag_bot") }),
                    )
                })
                // Their custom status's emoji (#845), centred on the line as the tag is in the source (self-center).
                .children(crate::chat::markdown::status_emoji_after_name(SharedString::from(format!("msg-se-{}", m.id)), row.status.0.as_deref(), row.status.1.as_deref(), &names.emojis, 14.).map(|mut e| {
                    e.style().align_self = Some(gpui::AlignItems::Center);
                    e
                }))
                .child(div().flex_none().text_size(px(11.5)).font_weight(FontWeight::NORMAL).text_color(th.c.ink2).child(head_time(&m.created_at))),
        );
    }
    body = body.children(message_content(row, room, space_id, names, seen, entity, th, cx));
    if let Some(reactions) = m.reactions.as_ref().filter(|r| !r.is_empty()) {
        body = body.child(reactions_row(reactions, &m.id, room, true, entity, th, cx));
    }
    if m.is_ephemeral() {
        body = body.child(ephemeral_note(room, &m.id, th));
    }
    let mut r = div()
        .id(SharedString::from(format!("msg-{}", m.id)))
        .group(group)
        .relative()
        .flex()
        .py(px(3.))
        // A mention of the user: the lit 3 px border down its left, its wash behind it, and a run of them as one block.
        .map(|d| match row.mention {
            Some(_) => d.border_l(px(3.)).border_color(th.c.mention_lit).pl(px(25.)).pr(px(28.)),
            None => d.px(px(28.)),
        })
        .when(row.shape.first, |d| if row.mention.is_some_and(|(top, _)| !top) { d.pt(px(6.)) } else { d.mt(px(12.)).pt(px(6.)) })
        .when(row.failed, |d| d.bg(crate::theme::mix_alpha(th.c.danger, 0.1)))
        .when(row.highlighted && !row.failed, |d| d.bg(th.c.accent_tint))
        .when(row.mention.is_some() && !row.failed && !row.highlighted, |d| d.bg(mention_wash(th)))
        .when(!row.failed && row.mention.is_none(), |d| d.hover(move |s| s.bg(hover_bg)))
        .when(pending, |d| d.opacity(0.5))
        // Whether the pointer is on it (#336), a mention's 3 px border included: an absolute child's insets start inside
        // its parent's border.
        .children(hover_probe(row.focus.as_ref(), &m.id, gpui::HitboxBehavior::Normal).map(|probe| if row.mention.is_some() { probe.left(px(-3.)) } else { probe }))
        // A row spans its list: the ring's sides are out of it, as the source's list clips them.
        .children(stop_ring(row, 0., 0., th))
        .child(div().w(px(52.)).flex_none().child(gutter))
        .child(body)
        .children(keyboard_marks(row, Some(0.), th))
        .children(cursor_hint(row, 12., th));
    if let Some(buttons) = &row.bar {
        r = r.child(crate::chat::actions::hover_bar(room, space_id, m, row.mine, buttons, crate::chat::actions::BarPlace::Flat, row.focus.as_ref(), entity, th, cx));
    }
    if row.failed {
        let (a, b) = (m.id.clone(), m.id.clone());
        let (room_a, room_b) = (room.to_string(), room.to_string());
        let retry_view = entity.clone();
        r = r.child(
            div()
                .absolute()
                .top(px(4.))
                .right(px(28.))
                .flex()
                .gap(px(4.))
                .child(ui::button(SharedString::from(format!("retry-{a}")), t("chat_message_retry"), ui::Variant::Secondary, ui::Size::Sm, false, cx).on_click(move |_, _, cx| {
                    retry_message(&room_a, &a, &retry_view, cx);
                }))
                .child(ui::button(SharedString::from(format!("dismiss-{b}")), t("chat_message_dismiss"), ui::Variant::Quiet, ui::Size::Sm, false, cx).on_click(move |_, _, cx| {
                    store(cx).update(cx, |s, cx| s.dismiss_failed(&room_b, &b, cx));
                })),
        );
    }
    let _ = row.mine;
    col.child(r).into_any_element()
}

/// A bubble's row: yours to the right. In a room, the others' avatar sits beside their group's last bubble and their
/// name over its first; the time is under the last, and in the hover bar of the others.
#[allow(clippy::too_many_arguments)]
fn bubble_row(row: &Row, room: &str, space_id: &str, names: &crate::chat::markdown::Names, seen: &crate::chat::embeds::Seen, entity: &WeakEntity<AppView>, th: &Theme, cx: &mut App) -> AnyElement {
    let m = &row.message;
    let mine = row.mine;
    let pending = m.is_pending() && !row.failed;
    let profile = {
        let (e, user, space) = (entity.clone(), m.author(), space_id.to_string());
        move |ev: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
            let at = ev.position();
            let _ = e.update(cx, |this, cx| this.open_profile(&user, Some(space.clone()), gpui::point(at.x + px(20.), at.y - px(20.)), true, cx));
        }
    };
    let mut column = div().relative().max_w(relative(0.65)).min_w_0().flex().flex_col().gap(px(4.)).map(|d| if mine { d.items_end() } else { d.items_start() });
    if !mine && row.shape.first {
        let name = ui::ellipsis(row.author.clone()).id(SharedString::from(format!("msg-name-{}", m.id))).min_w_0().font_weight(FontWeight::SEMIBOLD).text_color(row.color.unwrap_or(th.c.ink2)).on_mouse_down(gpui::MouseButton::Right, author_menu(row, room, space_id, false, entity));
        let name = if row.member { name.cursor_pointer().lit_hover(|s| s.underline()).on_click(profile.clone()).into_any_element() } else { name.into_any_element() };
        column = column.child(
            div()
                .max_w_full()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(4.))
                .text_size(px(12.5))
                .line_height(relative(1.2))
                .child(name)
                .when(row.is_bot, |d| {
                    d.child(div().flex_none().px(px(4.)).py(px(3.)).rounded(px(4.)).bg(th.c.accent).text_size(px(9.)).line_height(px(9.)).font_weight(FontWeight::BOLD).text_color(th.c.on_accent).child(if m.webhook_id.is_some() { t("people_tag_webhook") } else { t("people_tag_bot") }))
                })
                .children(crate::chat::markdown::status_emoji_after_name(SharedString::from(format!("msg-se-{}", m.id)), row.status.0.as_deref(), row.status.1.as_deref(), &names.emojis, 12.5)),
        );
    }
    if let Some(r) = &m.referenced_message {
        column = column.child(with_reference_menu(reference_line(r, names, Tone::Page, th), m, space_id, room, entity, cx));
    } else if let Some(used) = &m.interaction_metadata {
        column = column.child(with_reference_menu(interaction_line(used, &row.author, room, th), m, space_id, room, entity, cx));
    } else if let Some(from) = &m.forwarded_from {
        column = column.child(with_reference_menu(forwarded_line(from, th, cx), m, space_id, room, entity, cx));
    }
    column = column.children(message_content(row, room, space_id, names, seen, entity, th, cx));
    if let Some(buttons) = &row.bar {
        let time = (!row.shape.last).then(|| crate::chat::groups::clock_time(&m.created_at));
        column = column.child(crate::chat::actions::hover_bar(room, space_id, m, mine, buttons, crate::chat::actions::BarPlace::Beside { mine, time }, row.focus.as_ref(), entity, th, cx));
    }
    let mut line = div().w_full().flex().items_end().gap(px(8.)).when(mine, |d| d.flex_row_reverse());
    if !mine {
        let mut gutter = div().w(px(28.)).flex_none();
        if row.shape.last {
            gutter = gutter.child(
                div()
                    .id(SharedString::from(format!("msg-avb-{}", m.id)))
                    .rounded_full()
                    .when(row.member, |d| d.cursor_pointer().on_click(profile.clone()))
                    .on_mouse_down(gpui::MouseButton::Right, author_menu(row, room, space_id, true, entity))
                    .child(avatar(SharedString::from(format!("msg-av-{}", m.id)), row.avatar.clone(), &row.author, 28.)),
            );
        }
        line = line.child(gutter);
    }
    line = line.child(column);
    let mut r = div()
        .id(SharedString::from(format!("msg-{}", m.id)))
        .relative()
        .flex()
        .flex_col()
        .px(px(28.))
        .py(px(1.))
        .map(|d| if mine { d.items_end() } else { d.items_start() })
        .when(row.shape.first, |d| d.mt(px(10.)))
        .when(pending, |d| d.opacity(0.5))
        // Whether the pointer is on it (#336): the source's row, inside the list's 28 px padding, which no row takes (#369).
        .children(hover_probe(row.focus.as_ref(), &m.id, gpui::HitboxBehavior::Normal).map(|probe| probe.left(px(28.)).right(px(28.))))
        // The source's row is the list's width inside its 28 px padding, its corners 16 px.
        .children(stop_ring(row, 16., 28., th))
        .child(line)
        .children(keyboard_marks(row, None, th))
        .children(cursor_hint(row, 40., th));
    let reactions = m.reactions.as_ref().filter(|r| !r.is_empty());
    if row.shape.last || m.is_ephemeral() || reactions.is_some() {
        r = r.child(
            div()
                .mt(px(4.))
                .max_w(relative(0.65))
                .flex()
                .flex_col()
                .gap(px(4.))
                .map(|d| if mine { d.items_end() } else { d.items_start().ml(px(36.)) })
                .children(reactions.map(|rs| reactions_row(rs, &m.id, room, true, entity, th, cx)))
                .when(m.is_ephemeral(), |d| d.child(ephemeral_note(room, &m.id, th)))
                .when(row.shape.last, |d| d.child(div().px(px(4.)).text_size(px(11.)).line_height(relative(1.3)).text_color(th.c.ink2).child(crate::chat::groups::clock_time(&m.created_at)))),
        );
    }
    if row.failed {
        let (a, b) = (m.id.clone(), m.id.clone());
        let (room_a, room_b) = (room.to_string(), room.to_string());
        let retry_view = entity.clone();
        r = r.child(
            div()
                .mt(px(4.))
                .flex()
                .gap(px(4.))
                .child(ui::button(SharedString::from(format!("retry-{a}")), t("chat_message_retry"), ui::Variant::Secondary, ui::Size::Sm, false, cx).on_click(move |_, _, cx| {
                    retry_message(&room_a, &a, &retry_view, cx);
                }))
                .child(ui::button(SharedString::from(format!("dismiss-{b}")), t("chat_message_dismiss"), ui::Variant::Quiet, ui::Size::Sm, false, cx).on_click(move |_, _, cx| {
                    store(cx).update(cx, |s, cx| s.dismiss_failed(&room_b, &b, cx));
                })),
        );
    }
    r.into_any_element()
}

/// ephemeralNote: under a bot's message to this user alone, that only they see it, and its Dismiss: it lasts until
/// dismissed or the app closes. Nothing of the room's (reactions, replies, pins, links) applies to it, so its row has no
/// hover bar.
fn ephemeral_note(room: &str, id: &str, th: &Theme) -> AnyElement {
    let (room, message) = (room.to_string(), id.to_string());
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .px(px(4.))
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(th.c.ink2)
        .child(ui::lucide("eye", 14., th.c.ink2))
        .child(t("chat_ephemeral_note"))
        .child("·")
        .child(
            div()
                .id(SharedString::from(format!("ephemeral-dismiss-{id}")))
                .text_color(th.c.ink)
                .cursor_pointer()
                .lit_hover(|s| s.underline())
                .on_click(move |_, _, cx| store(cx).update(cx, |s, cx| s.dismiss_ephemeral(&room, &message, cx)))
                .child(t("chat_ephemeral_dismiss")),
        )
        .into_any_element()
}

/// MessageText's note in the list (`media_edited_marker`): that the message was edited, and when, as formatTimestamp
/// says it at `now_ms` ("edited 5 minutes ago", "edited just now").
fn edited_note(updated_at: &str, now_ms: u128) -> String {
    let ago = crate::i18n::parse_rfc3339(updated_at).and_then(|then| crate::i18n_units::time_ago(&crate::i18n::locale(), now_ms as f64 / 1000. - then as f64));
    let time = ago.unwrap_or_else(|| t("chat_time_just_now"));
    tv("media_edited_marker", &[("edited", tv("chat_message_edited_ago", &[("time", time.into())]).into())])
}

/// MESSAGE_BODY's own handlers on a message's text (#337): a press there puts the list's focus on the text, not on its
/// row (on_press, list_key), and a double click on one's own message that can be edited edits it, as its onclick's
/// `detail === 2` does.
fn message_body(body: gpui::Div, row: &Row, room: &str, entity: &WeakEntity<AppView>) -> gpui::Div {
    let Some(region) = row.focus.as_ref().map(|f| f.region) else { return body };
    let view = entity.clone();
    let body = body.on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
        let _ = view.update(cx, |this, _| {
            if let Some(lf) = this.list_focus.get_mut(&region) {
                lf.pressed_text = true;
            }
        });
    });
    if !crate::chat::actions::editable(&row.message, row.mine) {
        return body;
    }
    let (view, room, m) = (entity.clone(), room.to_string(), row.message.clone());
    body.on_mouse_up(gpui::MouseButton::Left, move |ev, window, cx| {
        if ev.click_count == 2 {
            let _ = view.update(cx, |this, cx| this.start_edit(&room, &m, window, cx));
        }
    })
}

/// The tone a flat row's text and its reply's quote sit on (#364): the lit one under the row's wash (PRISM_WASH, whose
/// --mention-ink is the lit violet), drawn as message_row_inner draws it, else the page's.
fn flat_tone(row: &Row) -> Tone {
    if row.mention.is_some() && !row.failed && !row.highlighted { Tone::Lit } else { Tone::Page }
}

/// What a message holds, each a piece of its own in the column: its text (a bubble unless the rows are flat or it's only
/// emojis, which show large), its cards, its files and its components; or the editor while it's edited.
fn message_content(row: &Row, room: &str, space_id: &str, names: &crate::chat::markdown::Names, seen: &crate::chat::embeds::Seen, entity: &WeakEntity<AppView>, th: &Theme, cx: &mut App) -> Vec<AnyElement> {
    let m = &row.message;
    let mut body: Vec<AnyElement> = vec![];
    let content = m.content.clone().unwrap_or_default();
    let link = crate::chat::context_menus::message_in(space_id, room, &m.id);
    let place = crate::chat::embeds::Place { room: Some(room), message: &m.id, link: Some(link), compact: false, entity, seen };
    let flags = m.flags.unwrap_or(0);
    if row.editing.is_some() {
        if let Some(e) = entity.upgrade() {
            let e = e.read(cx);
            if let Some(ed) = e.editing.get(room) {
                body.push(crate::chat::actions::editor(ed, entity, th, cx));
            }
        }
    } else if m.held == crate::chat::model::Held::Loading {
        // A conversation's message the engine hasn't applied or read yet: neither empty nor waiting.
        let bar = div().h(px(16.)).w(px(160.)).rounded_full().bg(th.c.ink.opacity(0.1));
        body.push(if row.bubbles { div().px(px(12.)).py(px(8.)).rounded(crate::theme::radius::CARD).bg(th.c.card).child(bar).into_any_element() } else { div().py(px(2.)).child(bar).into_any_element() });
    } else if let crate::chat::model::Held::Waiting { before_device } = m.held {
        // WaitingMessage: a conversation's message this device doesn't hold yet, or from before it joined the group.
        let detail = t(if before_device { "e2e_before_device_detail" } else { "e2e_waiting_detail" });
        let line = div()
            .id(SharedString::from(format!("waiting-{}", m.id)))
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(13.))
            .italic()
            .text_color(th.c.ink2)
            .child(ui::lucide("clock", 14., th.c.ink2))
            .child(t(if before_device { "e2e_before_device" } else { "e2e_waiting" }))
            .tooltip(ui::tooltip::tip(detail, None));
        body.push(if row.bubbles { div().px(px(12.)).py(px(8.)).rounded(crate::theme::radius::CARD).bg(th.c.card).child(line).into_any_element() } else { line.into_any_element() });
    } else if m.kind == kind::VOICE || m.only_sticker() {
        body.extend(crate::chat::attachments::attachments(m, &place, th, cx));
    } else if flags & crate::chat::model::flags::LOADING != 0 {
        let pending = deferred_response(m, &row.author, th);
        body.push(if row.bubbles { div().px(px(12.)).py(px(8.)).rounded(crate::theme::radius::CARD).bg(th.c.card).shadow(th.shadow.raised.clone()).child(pending).into_any_element() } else { pending });
    } else if flags & crate::chat::model::flags::IS_COMPONENTS_V2 != 0 {
        body.push(crate::chat::embeds::components(m.components.as_deref().unwrap_or(&[]), &place, th, cx));
    } else {
        if !content.is_empty() && !m.preview_replaces_text() {
            // MessageText's note after the text: that it was edited, and when.
            let edited = m.edited().then(|| edited_note(&m.updated_at, crate::common::now_ms()));
            if crate::chat::markdown::large_emojis(&content) {
                // MESSAGE_EMOJI_ONLY with JUMBO_EMOJI: 40 px emojis, no bubble, nothing that takes a tone.
                body.push(message_body(div().px(px(2.)).text_size(px(40.)).line_height(relative(1.15)).font_family(faces::CONTENT).child(crate::chat::markdown::render_noted(&content, names, 40., th.c.ink, Tone::Page, th, edited, cx)), row, room, entity).into_any_element());
            } else if row.bubbles {
                // MESSAGE_BUBBLE: one's own on the azure, a mention lit (PRISM_BUBBLE), a failed one in the danger's tint.
                let own = row.mine;
                let lit = row.mention.is_some() && !own;
                let (bg, ink) = if row.failed {
                    (crate::theme::mix_alpha(th.c.danger, 0.15), th.c.danger)
                } else if own {
                    (th.c.azure, gpui::white())
                } else {
                    (th.c.card, th.c.ink)
                };
                let mut shadow = th.shadow.raised.clone();
                if lit {
                    shadow.extend(th.shadow.prism.clone());
                }
                // Its text's tone (messageTextClass(own), and PRISM_BUBBLE's --mention-ink).
                let tone = if own { Tone::Own } else if lit { Tone::Lit } else { Tone::Page };
                body.push(
                    message_body(
                        div()
                            .relative()
                            .max_w_full()
                            .px(px(12.))
                            .py(px(8.))
                            .rounded(crate::theme::radius::CARD)
                            .bg(bg)
                            .when(!row.highlighted, |d| d.shadow(shadow))
                            .when(row.highlighted, |d| d.shadow(th.shadow.raised.clone()).child(ui::ring(3., th.c.accent, crate::theme::radius::CARD)))
                            // PRISM_RIM: the lit bubble's 1 px edge, from violet to blue (one colour here: GPUI draws no gradient border).
                            .when(lit && !row.highlighted, |d| d.child(ui::ring(1., crate::theme::mix_alpha(th.c.mention_lit, 0.55), crate::theme::radius::CARD).top_0().left_0().right_0().bottom_0()))
                            .font_family(faces::CONTENT)
                            .text_size(px(16.))
                            .line_height(relative(1.45))
                            .text_color(ink)
                            .child(crate::chat::markdown::render_noted(&content, names, 16., ink, tone, th, edited, cx)),
                        row,
                        room,
                        entity,
                    )
                    .into_any_element(),
                );
            } else {
                body.push(
                    // The column's width, 760 px at most: in a narrow pane a code block scrolls inside it. Stretched, not
                    // 100% wide: taffy measures a flex column's 100% wide child at the column's width, before its max-width,
                    // and the text, wrapped onto fewer lines there, drew past its row (#437).
                    message_body(
                        div()
                            .map(|mut d| {
                                d.style().align_self = Some(gpui::AlignItems::Stretch);
                                d
                            })
                            .max_w(px(760.))
                            .font_family(faces::CONTENT)
                            .text_size(px(16.))
                            .line_height(relative(1.25))
                            .text_color(if row.failed { th.c.danger } else { th.c.ink })
                            .child(crate::chat::markdown::render_noted(&content, names, 16., if row.failed { th.c.danger } else { th.c.ink }, flat_tone(row), th, edited, cx)),
                        row,
                        room,
                        entity,
                    )
                    .into_any_element(),
                );
            }
        }
        if let Some(by) = &m.shared_by {
            // A conversation's message a shared history brought to this device.
            let name = names.users.get(by).cloned().unwrap_or_else(|| by.chars().take(8).collect());
            body.push(div().px(px(4.)).text_size(px(11.)).text_color(th.c.ink2).child(tv("e2e_shared_by", &[("name", name.into())])).into_any_element());
        }
        // MessageCards: the cards of the text's Duvet links, then its link previews.
        body.extend(crate::chat::duvet_cards::cards(&content, &place, names, th, cx));
        for (i, e) in m.embeds.iter().flatten().enumerate() {
            body.extend(crate::chat::embeds::embed_card(e, &format!("e{i}"), &place, th, cx));
        }
        body.extend(crate::chat::attachments::attachments(m, &place, th, cx));
        if let Some(list) = m.components.as_ref().filter(|l| !l.is_empty()) {
            body.push(crate::chat::embeds::components(list, &place, th, cx));
        }
    }
    body
}

/// A reply's quote, a forward's label or a command's line, with its menu (#445) where it names a message. A quote's click
/// jumps to the message it quotes, and a label's to the original (quote_click), which light under the pointer; a command's
/// line has its own.
pub(crate) fn with_reference_menu(line: AnyElement, m: &GatewayMessage, space: &str, room: &str, entity: &WeakEntity<AppView>, cx: &App) -> AnyElement {
    let spaces = &store(cx).read(cx).state.spaces;
    let Some(menu) = crate::chat::context_menus::reference_menu(m, space, room, spaces, entity) else { return line };
    let wrap = div().max_w_full().min_w_0().on_mouse_down(gpui::MouseButton::Right, menu);
    match crate::chat::context_menus::quote_click(m, space, room, spaces) {
        Some(link) => {
            let view = entity.clone();
            ui::lit(wrap.id(SharedString::from(format!("quote-{}", m.id))))
                .cursor_pointer()
                .when(m.forwarded_from.is_some(), |d| d.tooltip(ui::tooltip::tip(t("chat_jump_to_message"), None)))
                .on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.jump_to_link(&link, cx));
                })
                .child(line)
                .into_any_element()
        }
        None => wrap.child(line).into_any_element(),
    }
}

/// MessageReference's quote of a reply: who, and the start of what they said, or that it was deleted.
/// Its text through renderMarkdownLine, in the content face, on `tone` (messageTextClass(), under a flat row's wash);
/// one without text says so (chat_quote_without_text).
/// It lights, but its author's name, under the pointer on its click (hover:text-duvet-ink).
pub(crate) fn reference_line(r: &crate::chat::model::ReferencedMessage, names: &crate::chat::markdown::Names, tone: Tone, th: &Theme) -> AnyElement {
    ui::lit_part(quote(r, names, tone, th, th.c.ink2), quote(r, names, tone, th, th.c.ink)).into_any_element()
}

/// The quote in `ink`.
fn quote(r: &crate::chat::model::ReferencedMessage, names: &crate::chat::markdown::Names, tone: Tone, th: &Theme, ink: gpui::Hsla) -> AnyElement {
    let deleted = r.created_at.is_none();
    let content = r.content.clone().filter(|c| !c.trim().is_empty());
    let text: AnyElement = if deleted {
        div().min_w_0().truncate().italic().child(t("chat_quote_deleted")).into_any_element()
    } else if let Some(c) = content {
        div().min_w_0().font_family(faces::CONTENT).child(crate::chat::markdown::render_line(&c, names, 12.5, ink, tone, th, 0)).into_any_element()
    } else {
        div().min_w_0().truncate().italic().child(t("chat_quote_without_text")).into_any_element()
    };
    let name = r.author_name.clone().map(|n| if r.mention_author == Some(true) { format!("@{n}") } else { n });
    div()
        .max_w(px(560.))
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.5))
        .line_height(relative(1.3))
        .text_color(ink)
        .child(ui::lucide("reply", 13., ink))
        .children(name.filter(|_| !deleted).map(|n| div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(n)))
        .child(text)
        .into_any_element()
}

/// MessageReference's other strip: who used the interaction this message answers, and what (its command, or the
/// bot's name for a button or a menu). Each piece is its own item, so the name is never cut and only the command
/// truncates; a click goes to the component's message.
pub(crate) fn interaction_line(used: &serde_json::Value, bot: &str, room: &str, th: &Theme) -> AnyElement {
    let user = &used["user"];
    let by = user["alias"].as_str().or(user["username"].as_str()).unwrap_or("").to_string();
    let what = used["name"].as_str().filter(|n| !n.is_empty()).map(|n| format!("/{n}")).unwrap_or_else(|| bot.to_string());
    let target = used["interacted_message_id"].as_str().map(str::to_string);
    let mut strip = div()
        .id(SharedString::from(format!("used-{}-{}", used["id"].as_str().unwrap_or(""), room)))
        .max_w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(5.))
        .px(px(4.))
        .text_size(px(12.5))
        .line_height(relative(1.3))
        .text_color(th.c.ink2)
        .child(ui::lit_lucide("square-slash", 12., th.c.ink2, th.c.ink));
    for piece in crate::i18n::rich(&tv("chat_interaction_used", &[("user", by.into()), ("command", what.into())])) {
        strip = strip.child(match piece {
            crate::i18n::Piece::Tag(tag, text) if tag == "who" => div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(text),
            crate::i18n::Piece::Tag(_, text) => div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(text),
            crate::i18n::Piece::Plain(text) => div().flex_none().child(text.trim().to_string()),
        });
    }
    match target {
        Some(id) => {
            let (r, hover) = (room.to_string(), th.c.ink);
            strip.cursor_pointer().lit_hover(move |s| s.text_color(hover)).on_click(move |_, _, cx| store(cx).update(cx, |s, cx| s.jump_to(&r, &id, cx))).into_any_element()
        }
        None => strip.into_any_element(),
    }
}

/// MessageReference's strip over a forward (#375): Forwarded, from whom when the app knows them. It lights, but the name,
/// under the pointer on its click.
pub(crate) fn forwarded_line(from: &crate::chat::model::ForwardOrigin, th: &Theme, cx: &App) -> AnyElement {
    let by = crate::chat::forward::original_author(from, &store(cx).read(cx).state);
    let strip = |ink: gpui::Hsla| {
        let strip = div()
            .max_w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(5.))
            .px(px(4.))
            .text_size(px(12.5))
            .line_height(relative(1.3))
            .text_color(ink)
            .child(ui::lucide("forward", 12., ink));
        let Some(name) = by.clone() else { return strip.child(div().flex_none().child(t("chat_forwarded"))).into_any_element() };
        strip
            .children(crate::i18n::rich(&tv("chat_forwarded_from", &[("name", name.into())])).into_iter().map(|piece| match piece {
                crate::i18n::Piece::Tag(_, text) => ui::ellipsis(text).min_w_0().font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink),
                crate::i18n::Piece::Plain(text) => div().flex_none().child(text.trim().to_string()),
            }))
            .into_any_element()
    };
    ui::lit_part(strip(th.c.ink2), strip(th.c.ink)).into_any_element()
}

/// DeferredResponse: a bot's deferred answer, thinking for its 15 minutes, then said to have not responded.
fn deferred_response(m: &GatewayMessage, author: &str, th: &Theme) -> AnyElement {
    let age = crate::i18n::parse_rfc3339(&m.created_at).map(|s| crate::common::now_ms() as i64 / 1000 - s).unwrap_or(0);
    if age > 15 * 60 {
        return div().flex().items_center().gap(px(6.)).text_size(px(14.)).text_color(th.c.danger).child(ui::lucide("circle-alert", 16., th.c.danger)).child(t("chat_interaction_no_response")).into_any_element();
    }
    let dots = (0..3).map(|i| {
        div().size(px(4.)).rounded_full().bg(th.c.ink2).moving(
            SharedString::from(format!("think-{}-{i}", m.id)),
            gpui::Animation::new(std::time::Duration::from_millis(1400)).repeat(),
            move |d, delta| {
                let phase = (delta - i as f32 * 0.143).rem_euclid(1.);
                let up = if phase < 0.3 { (phase / 0.3 * std::f32::consts::PI).sin() } else { 0. };
                d.mt(px(-3. * up))
            },
        )
    });
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(14.))
        .text_color(th.c.ink2)
        .child(tv("chat_bot_thinking", &[("name", author.to_string().into())]))
        .child(div().flex().items_center().gap(px(3.)).children(dots))
        .into_any_element()
}

/// MessageReactions: each reaction's chip, lit when it's the user's own; a click adds or takes back theirs, and a right
/// click opens its menu (#445): the same, who reacted with it (their menus' Mention in the chat's box when `in_chat`,
/// the chat's own list), and its emoji to copy.
pub(crate) fn reactions_row(reactions: &[MessageReaction], message: &str, room: &str, in_chat: bool, entity: &WeakEntity<AppView>, th: &Theme, cx: &App) -> AnyElement {
    let me = store(cx).read(cx).state.me().map(str::to_string);
    let mut row = div().flex().flex_wrap().gap(px(4.));
    for r in reactions {
        let mine = me.as_ref().is_some_and(|m| r.users.contains(m));
        let key = r.key();
        let (mid, rid) = (message.to_string(), room.to_string());
        let emoji = r.emoji_name.clone();
        let emoji_id = r.emoji_id.clone();
        let entity = entity.clone();
        row = row.child(
            div()
                .id(SharedString::from(format!("react-{message}-{key}")))
                .on_mouse_down(gpui::MouseButton::Right, {
                    let (room, message, key, reaction) = (room.to_string(), message.to_string(), key.clone(), r.clone());
                    crate::chat::context_menus::on_right_click(entity.clone(), move |_, _, cx| {
                        use crate::chat::context_menus::{Item, Toggle, reaction_menu};
                        let menu = reaction_menu(&reaction, store(cx).read(cx).state.me());
                        let (r1, m1, name, id) = (room.clone(), message.clone(), reaction.emoji_name.clone(), reaction.emoji_id.clone());
                        let toggle = match menu.toggle {
                            Toggle::Remove => Item::new("circle-minus", t("media_reaction_remove"), move |_, _, cx| toggle_reaction(&r1, &m1, &name, id.as_deref(), true, cx)),
                            Toggle::React => Item::new("smile-plus", tv("chat_react_with", &[("emoji", menu.copy.clone().into())]), move |_, _, cx| toggle_reaction(&r1, &m1, &name, id.as_deref(), false, cx)),
                        };
                        let (r2, m2, k2) = (room.clone(), message.clone(), key.clone());
                        let who = Item::new("users", t("media_reactions_who"), move |this, _, cx| this.show_reactors(&r2, &m2, Some(k2.clone()), in_chat, cx));
                        let copy = Item::copy("copy", t(if menu.custom { "media_reaction_copy_name" } else { "media_reaction_copy" }), menu.copy.clone());
                        vec![vec![toggle, who], vec![copy]]
                    })
                })
                .h(px(24.))
                .flex()
                .items_center()
                .gap(px(4.))
                .px(px(8.))
                .rounded(px(12.))
                .cursor_pointer()
                .bg(if mine { th.c.chosen } else { th.c.secondary_fill })
                .on_click(move |_, _, cx| {
                    let _ = entity.update(cx, |_, cx| crate::chat::view::toggle_reaction(&rid, &mid, &emoji, emoji_id.as_deref(), mine, cx));
                })
                .child(reaction_emoji(r, 16.))
                .child(div().text_size(px(11.5)).line_height(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(if mine { th.c.chosen_ink } else { th.c.ink2 }).child(r.count.to_string())),
        );
    }
    row.into_any_element()
}

/// ReactionEmoji: a custom emoji's picture from the API's /emojis/{id} (named `:name:`, or `:emoji:` when the name is
/// an ID, once it fails), a Unicode one as its Twemoji.
pub fn reaction_emoji(r: &MessageReaction, size: f32) -> AnyElement {
    match &r.emoji_id {
        Some(id) => {
            let label = if crate::common::is_uuid(&r.emoji_name) { ":emoji:".to_string() } else { format!(":{}:", r.emoji_name) };
            crate::ui::picture::picture(format!("{}/emojis/{id}", crate::common::host_url()), size, size, gpui::ObjectFit::Contain)
                .size(px(size))
                .with_fallback(move || div().text_size(px(11.5)).child(label.clone()).into_any_element())
                .into_any_element()
        }
        None => crate::ui::twemoji::emoji_element(&r.emoji_name, size),
    }
}

/// toggleReaction: takes back the user's reaction with that emoji (by its key: a custom emoji's ID, else the Unicode
/// emoji), or adds it with its name and ID in the body (addRoomReaction). A failure is only logged.
pub fn toggle_reaction(room: &str, message: &str, emoji: &str, emoji_id: Option<&str>, mine: bool, cx: &mut gpui::App) {
    let key = emoji_id.map(str::to_string).unwrap_or_else(|| emoji.to_string());
    let base = format!("{}/messages/{message}/reactions", store(cx).read(cx).chat_base(room));
    let body = serde_json::json!({ "emoji_name": emoji, "emoji_id": emoji_id });
    cx.background_spawn(async move {
        let res = if mine {
            crate::api::request("DELETE", &format!("{base}/{}", crate::chat::view::encode(&key)), None, crate::api::ANSWER_MS)
        } else {
            crate::api::request("PUT", &base, Some(&body), crate::api::ANSWER_MS)
        };
        if let Err(e) = res {
            log::warn!("[reactions] {e}");
        }
    })
    .detach();
}

/// Percent-encodes a path segment.
pub fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The reply bar over the box: who the reply is to, its @ toggle, and its ×.
/// The chat's reply bar: the reply icon, whom it replies to (`line`: reply_line, the name in bold), the message's text on
/// one line as its quote draws it (`content` through renderMarkdownLine with `names`, desktop#819), its @ where the reply
/// may mention them (`at`: reply_toggle), and Cancel.
#[allow(clippy::too_many_arguments)]
fn reply_bar(room: &str, line: &str, content: &str, names: &crate::chat::markdown::Names, at: Option<bool>, menu: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static, th: &Theme, cx: &mut Context<AppView>) -> AnyElement {
    let (r1, r2) = (room.to_string(), room.to_string());
    // The bar's menu on a right-click, and on the menu key from its buttons too, as the source's contextmenu reaches the
    // bar from them.
    let menu: crate::ui::focus::OpenMenu = std::rc::Rc::new(menu);
    let (m1, m2, m3) = (menu.clone(), menu.clone(), menu);
    div()
        .on_mouse_down(gpui::MouseButton::Right, move |ev, window, cx| m1(ev, window, cx))
        .mb(px(6.))
        .h(px(32.))
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .rounded(px(12.))
        .bg(th.c.card)
        .text_size(px(12.5))
        .text_color(th.c.ink2)
        .child(ui::lucide("reply", 14., th.c.ink2))
        .child(div().flex_none().child(crate::settings::recipes::rich_text(line, FontWeight::SEMIBOLD, Some(th.c.ink))))
        .child(div().min_w_0().flex_1().font_family(faces::CONTENT).child(crate::chat::markdown::render_line(content, names, 12.5, th.c.ink2, Tone::Page, th, 0)))
        .children(at.map(|mention| {
            div()
                .id("reply-mention")
                .px(px(6.))
                .rounded(px(6.))
                .cursor_pointer()
                .font_weight(FontWeight::BOLD)
                .text_color(if mention { th.c.accent_text } else { th.c.ink2 })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(v) = this.room_views.get_mut(&r1) {
                        if let Some(r) = v.reply.as_mut() {
                            r.1 = !r.1;
                        }
                    }
                    // As the source's, it gives the box the focus back.
                    this.focus_box_of(&crate::chat::context_menus::BoxOf::Chat(r1.clone()), window, cx);
                    cx.notify();
                }))
                .child(format!("@ {}", if mention { t("chat_reply_mention_on") } else { t("chat_reply_mention_off") }))
                .focus_stop(px(6.), Some(m2))
        }))
        .child(
            ui::icon_button("reply-cancel", "x", ui::Size::Sm, false, false, cx.listener(move |this, _, _, cx| {
                if let Some(v) = this.room_views.get_mut(&r2) {
                    v.reply = None;
                }
                cx.notify();
            }), cx)
            .menu(move |ev, window, cx| m3(ev, window, cx)),
        )
        .into_any_element()
}

/// The message box: the card's fill in a hairline, the accent's line and its 4 px tint while focused; Attach, the box,
/// Emoji and the microphone.

impl AppView {
    /// sendMessage: the box's text, trimmed, with the reply it has; the box empties at once.
    pub(crate) fn send_from_box(&mut self, room: &str, cx: &mut Context<Self>) {
        // A conversation's message waits for the person's yes first where a verified contact's key changed; a no keeps
        // the box as it is.
        let to = self.box_room(room);
        if store(cx).read(cx).is_conversation(&to) && !self.send_asked.remove(room) {
            let key = room.to_string();
            return self.ask_before_send(&to, Box::new(move |this, cx| {
                this.send_asked.insert(key.clone());
                this.send_from_box(&key, cx);
            }), None, cx);
        }
        let Some(view) = self.room_views.get_mut(room) else { return };
        let input = view.input.clone();
        let text = input.read(cx).text().trim().to_string();
        if text.is_empty() && view.files.is_empty() {
            return;
        }
        // formBytes: a form over the API's 32 MiB is refused before anything is sent; the box keeps it all.
        let files = std::mem::take(&mut view.files);
        let parts: Vec<crate::api::Part> = std::iter::once(crate::api::Part::Text("content".into(), text.clone()))
            .chain(files.iter().map(|f| crate::api::Part::File { name: "files".into(), filename: f.name.clone(), content_type: f.content_type.clone(), bytes: vec![] }))
            .collect();
        let size = crate::api::form_body(&parts).1.len() + files.iter().map(|f| f.bytes.len()).sum::<usize>();
        if !files.is_empty() && size > crate::api::FORM_LIMIT {
            view.files = files;
            let what = if view.files.len() == 1 { "file" } else { "files" };
            self.box_error.insert(room.to_string(), crate::api::too_large(what, size));
            cx.notify();
            return;
        }
        self.box_error.remove(room);
        let reply = self.take_box_reply(room);
        input.update(cx, |i, cx| i.set_text("", cx));
        let to = self.box_room(room);
        store(cx).update(cx, |s, cx| s.send_room_message(&to, crate::store::messages::Outgoing { content: text, reply_to: reply, files, ..Default::default() }, cx));
        cx.notify();
    }

    /// What a box's next message replies to: a room's reply bar's message; in a thread the message picked with its
    /// Reply, else the root, mentioning its author (sendThreadReply).
    pub(crate) fn take_box_reply(&mut self, key: &str) -> Option<(String, bool)> {
        let view = self.room_views.get_mut(key)?;
        match view.thread.clone() {
            Some((_, root)) => {
                let picked = self.thread.as_mut().filter(|t| t.root.id == root).and_then(|t| t.reply_to.take());
                Some(picked.unwrap_or((root, true)))
            }
            None => view.reply.take(),
        }
    }

    /// checkAutocomplete: what the room's box suggests for the text before its caret, from the room's Space.
    pub(crate) fn refresh_suggestion(&mut self, room: &str, cx: &mut Context<Self>) {
        let Some(view) = self.room_views.get(room) else { return };
        let raw = view.input.read(cx).text().to_string();
        let before = view.input.read(cx).before_caret().to_string();
        // A command's name typed as the whole message opens the "/" menu instead.
        if self.refresh_command_menu(room, &raw, cx) {
            if let Some(v) = self.room_views.get_mut(room) {
                v.suggest = None;
            }
            cx.notify();
            return;
        }
        let real = self.box_room(room);
        let st = &store(cx).read(cx).state;
        let space = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == real)).cloned();
        let (members, rooms) = match space.as_ref() {
            Some(sp) => (
                crate::chat::members::space_members(sp, st),
                crate::permissions::mentionable_rooms(sp).into_iter().map(|r| (r.id.clone(), r.name.clone(), r.kind == 2)).collect::<Vec<_>>(),
            ),
            None => (vec![], vec![]),
        };
        let emojis = crate::chat::emoji_data::custom_emojis(st);
        let next = crate::chat::composer::compute(&before, &members, &rooms, &emojis, space.as_ref().map(|s| s.id.as_str()));
        let view = self.room_views.get_mut(room).expect("read above");
        let keep = view.suggest.as_ref().zip(next.as_ref()).filter(|(a, b)| a.trigger == b.trigger && a.items == b.items).map(|(a, _)| a.selected);
        let open = next.as_ref().is_some_and(|s| !s.items.is_empty());
        view.suggest = next.map(|mut s| {
            s.selected = keep.unwrap_or(0);
            s
        });
        view.input.update(cx, |i, _| i.menu_open = open);
        cx.notify();
    }

    pub(crate) fn close_suggestion(&mut self, room: &str, cx: &mut Context<Self>) {
        if let Some(v) = self.room_views.get_mut(room) {
            v.suggest = None;
            v.input.update(cx, |i, _| i.menu_open = false);
            cx.notify();
        }
    }

    /// insertMentionSuggestion, insertRoomSuggestion, insertSuggestion: the pick in place of its query, the caret
    /// after it; an emoji's pick counts as a use of it.
    pub(crate) fn pick_suggestion(&mut self, room: &str, index: Option<usize>, cx: &mut Context<Self>) {
        let Some(view) = self.room_views.get_mut(room) else { return };
        let Some(s) = view.suggest.take() else { return };
        let Some(item) = s.items.get(index.unwrap_or(s.selected)).cloned() else { return };
        if let crate::chat::composer::Item::Emoji { text, .. } = &item {
            crate::chat::recent_emoji::emoji_used(text);
        }
        let input = view.input.clone();
        let caret = input.read(cx).caret();
        input.update(cx, |i, cx| {
            i.menu_open = false;
            i.replace_range(s.start..caret, &crate::chat::composer::insertion(&item), cx);
        });
        cx.notify();
    }
}

/// The names a room's chips and mentions show: the Space's members, every room the user can view, every custom emoji.
/// MessageText's clicks: a link opens in the browser; an @mention opens the member's profile beside its chip (the same
/// chip closes it); a room mention opens the room, first closing the pins list or a thread it was clicked in, as what
/// a preview opens elsewhere does (onOpenElsewhere); one of Duvet's own links, what it names (openDuvetLink). The
/// search panel stays.
pub(crate) fn text_clicks(space: Option<String>, view: WeakEntity<AppView>) -> crate::chat::markdown::OnClick {
    Rc::new(move |target, at, _, cx| match target {
        crate::chat::markdown::Target::Link(url) => cx.open_url(url),
        crate::chat::markdown::Target::User(user) => {
            let _ = view.update(cx, |this, cx| this.open_profile(user, space.clone(), gpui::point(at.x + px(12.), at.y - px(12.)), true, cx));
        }
        crate::chat::markdown::Target::Room(room) => {
            let _ = view.update(cx, |this, cx| {
                let st = store(cx).read(cx).state.clone();
                let Some(sp) = st.spaces.iter().find(|s| s.rooms.iter().any(|r| &r.id == room)) else { return };
                this.pins_panel = None;
                this.thread = None;
                this.open_room(&sp.id.clone(), room, crate::shell::pane::OpenHow::Here, cx);
            });
        }
        crate::chat::markdown::Target::Duvet(link) => {
            let _ = view.update(cx, |this, cx| this.open_duvet_link(link, cx));
        }
        // Custom emojis and code blocks take no click.
        crate::chat::markdown::Target::Emoji(_) | crate::chat::markdown::Target::Code(_) => {}
    })
}

pub(crate) fn chip_names(room: &str, st: &crate::store::state::State) -> crate::ui::message_box::ChipNames {
    let space = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == room));
    crate::ui::message_box::ChipNames {
        users: space.map(|sp| crate::chat::members::space_members(sp, st).into_iter().map(|m| (m.user_id, m.name)).collect()).unwrap_or_default(),
        rooms: st.spaces.iter().flat_map(|sp| crate::permissions::mentionable_rooms(sp).into_iter().map(|r| (r.id.clone(), r.name.clone())).collect::<Vec<_>>()).collect(),
        emojis: crate::chat::emoji_data::custom_emojis(st).into_iter().map(|e| (e.id, e.name)).collect(),
        unknown_room: t("chat_room_unknown"),
    }
}

impl AppView {
    /// How many entries the room's "/" menu lists.
    pub(crate) fn command_count(&self, room: &str) -> usize {
        let Some(v) = self.room_views.get(room) else { return 0 };
        let Some(m) = v.command_menu.as_ref() else { return 0 };
        self.space_commands.get(&v.space).and_then(|(_, l)| l.as_ref()).map(|l| crate::chat::commands::matching(l, &m.query).len()).unwrap_or(0)
    }
}

/// Retry of a message that didn't go: in a conversation, after the person's yes where a verified contact's key changed
/// (askBeforeSend).
pub(crate) fn retry_message(room: &str, nonce: &str, view: &WeakEntity<AppView>, cx: &mut gpui::App) {
    if !store(cx).read(cx).is_conversation(room) {
        store(cx).update(cx, |s, cx| s.retry_failed(room, nonce, cx));
        return;
    }
    let (r, n) = (room.to_string(), nonce.to_string());
    let _ = view.update(cx, |this, cx| {
        this.ask_before_send(&r.clone(), Box::new(move |_, cx| store(cx).update(cx, |s, cx| s.retry_failed(&r, &n, cx))), None, cx);
    });
}

/// What a list's keys need of its frame (#316): its rows, its chat, its GPUI list, and whether it has pages above or
/// below to load as the focus reaches its ends.
struct ListKeys {
    rows: Rc<Vec<Row>>,
    room: String,
    space: String,
    list: ListState,
    has_more: bool,
    more_below: bool,
    /// The pane whose list it is: the way the keys take the reader is its window's (#865).
    pane: String,
}

impl AppView {
    /// rowKeys (#316): a key while the list has the focus itself, on its stop or on a button of its bar. Whether it took
    /// the key.
    fn list_key(&mut self, region: gpui::EntityId, k: &gpui::Keystroke, l: &ListKeys, window: &mut Window, cx: &mut Context<Self>) -> bool {
        use crate::chat::actions::{BarButton, bar_buttons, bar_reactions, can_delete_notices, has_bar};
        // A menu or a dialog over it has the keys.
        if self.dialog_or_menu_open(cx) {
            return false;
        }
        // keyHeading (#865): the way a key takes the reader, for the list's window.
        if let Some(heading) = key_heading(&k.key) {
            if let Some(v) = self.pane_lists.get_mut(&l.pane) {
                v.heading = heading;
            }
        }
        let Some(lf) = self.list_focus.get_mut(&region) else { return false };
        let ids: Vec<&str> = l.rows.iter().rev().map(|r| r.message.id.as_str()).collect();
        let Some(id) = tab_stop(&ids, lf.last.as_deref()) else { return false };
        let Some(at) = l.rows.iter().position(|r| r.message.id == id) else { return false };
        let (row, on, drawn) = (&l.rows[at], lf.bar_at, lf.drawn.clone());
        let m = &row.message;
        // Its bar's buttons as the bar is drawn, in the order it took as it showed (#332); before it shows, as it would show
        // now, which Tab from the message brings it in with: a notice's, its Delete for whoever may delete it (#333).
        let buttons = match &row.bar {
            Some(buttons) => buttons.clone(),
            None if has_bar(m) && row.editing.is_none() => bar_buttons(m, row.mine, &bar_reactions()),
            None if m.is_notice() => row_bar(row, None, true, can_delete_notices(&l.room, &l.space, &store(cx).read(cx).state)).unwrap_or_default(),
            None => vec![],
        };
        let mods = k.modifiers;
        let plain = !mods.shift && !mods.alt && !mods.control && !mods.platform;
        // Tab and Shift+Tab: from the message along its bar, then on to what the list is followed by in the window's
        // order (#339): the chat's box, or what's drawn in its place, a command's or a recording's own stops, as the
        // browser's Tab goes to the next element that takes the focus. The box, which isn't drawn then, would leave it
        // on nothing.
        if k.key == "tab" && !mods.alt && !mods.control && !mods.platform {
            match tab_to(on, buttons.len(), mods.shift) {
                Some(TabTo::Out) => crate::ui::focus::tab(false, window, cx),
                Some(to) => {
                    lf.bar_at = if let TabTo::Button(i) = to { Some(i) } else { None };
                    lf.keyboard = true;
                    cx.notify();
                }
                None => return false,
            }
            return true;
        }
        // The keys rowKeys leaves to the browser, which scrolls the list by them (#340): PgUp and PgDn on the message
        // and on a button of its bar, and ↑ ↓ Home End where they aren't the row's, on a button of its bar or on its
        // text. The pages past where it goes come as its scroll would bring them; the focus stays where it is.
        if let Some(scroll) = scroll_key(k, on.is_some() || (lf.text && !lf.keyboard)) {
            scroll_list(&l.list, scroll);
            ask_pages(&l.list, &l.room, l.has_more, l.more_below, cx);
            cx.notify();
            return true;
        }
        // A press put the focus on the message's text (#337): its Enter edits, and the row's arrows aren't its.
        if lf.text && !lf.keyboard {
            match text_key(k, row.editing.is_none() && crate::chat::actions::editable(m, row.mine)) {
                TextKey::Edit => {
                    self.start_edit(&l.room, m, window, cx);
                    return true;
                }
                TextKey::Nothing => return false,
                TextKey::List => {}
            }
        }
        let key = row_key(k);
        if let Some(i) = on {
            // A button of the bar has a button's keys: Enter and Space press it, and the menu key opens the message's
            // own menu at it (the system's menu event, which the list's right-click takes). The arrows aren't the row's.
            let Some(button) = buttons.get(i).cloned() else { return false };
            if plain && (k.key == "enter" || k.key == "space") {
                let place = {
                    let d = drawn.borrow();
                    if d.bar_of == m.id { d.bar.get(i).copied() } else { None }
                };
                // Add's picker and More's menu open at the button, as the list drew it; the others need no place.
                let place = match (place, &button) {
                    (Some(b), _) => b,
                    (None, BarButton::Add | BarButton::More) => return true,
                    (None, _) => gpui::Bounds::default(),
                };
                // A quick reaction counts as a use, which moves nothing along a bar that shows (#332): the focus stays on it.
                self.press_bar(&button, place, &l.room, &l.space, m, row.mine, Some((region, i)), window, cx);
                return true;
            }
            if key == Some(RowKey::Menu) && k.key != "enter" {
                self.open_key_menu(region, row, Some(i), l, at, window, cx);
                return true;
            }
            return false;
        }
        let Some(key) = key else { return false };
        if key == RowKey::Menu {
            if has_bar(m) {
                // Its More menu, under the More button of the bar that shows as the keyboard has the focus there
                // (moreMenuFor); none while it's edited, which shows no bar.
                lf.keyboard = true;
                if row.editing.is_none() {
                    self.open_key_menu(region, row, None, l, at, window, cx);
                } else {
                    cx.notify();
                }
                return true;
            }
            // With no bar it has no menu of its own: Enter does nothing, and the menu key's system event opens its
            // right-click menu (an ephemeral message's Dismiss), which a message still sending has none of, nor a notice
            // with nothing to offer.
            let menu = (!m.is_pending() || row.failed) && (!m.is_notice() || crate::chat::actions::notice_menu_of(&l.room, &l.space, m, &store(cx).read(cx).state).is_some());
            if k.key == "enter" || !menu {
                return false;
            }
            self.open_key_menu(region, row, None, l, at, window, cx);
            return true;
        }
        // ↑ ↓ Home End: the focus to the message that way, scrolled into view as focus() does; at an end, nothing.
        if let Some(to) = row_toward(&ids, id, key) {
            let ix = l.rows.iter().position(|r| r.message.id == to).unwrap_or(0);
            let place = drawn.borrow().rows.iter().find(|(x, _)| x == to).map(|(_, b)| *b);
            lf.last = Some(to.to_string());
            lf.keyboard = true;
            lf.bar_at = None;
            reveal(&l.list, ABOVE + ix, place, ix + 1 == l.rows.len());
            // The pages past it come as the list's scroll would bring them.
            if ix <= 2 && l.has_more {
                store(cx).update(cx, |s, cx| s.load_older(&l.room, cx));
            }
            if ix + 3 >= l.rows.len() && l.more_below {
                store(cx).update(cx, |s, cx| s.load_newer(&l.room, cx));
            }
            cx.notify();
        }
        true
    }

    /// The menu the keys open on a row, or on a button of its bar (`on`): at once where they were drawn, else once the
    /// row (scrolled into view first when it wasn't drawn) and its bar are.
    #[allow(clippy::too_many_arguments)]
    fn open_key_menu(&mut self, region: gpui::EntityId, row: &Row, on: Option<usize>, l: &ListKeys, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lf) = self.list_focus.get_mut(&region) else { return };
        let (menu, drawn) = {
            let d = lf.drawn.borrow();
            (key_menu(row, &l.room, &l.space, on, &d, window.viewport_size(), region), d.rows.iter().any(|(id, _)| *id == row.message.id))
        };
        match menu {
            Some(menu) => self.message_menu = Some(menu),
            None => {
                if !drawn {
                    reveal(&l.list, ABOVE + at, None, false);
                }
                lf.menu_soon = Some((row.message.id.clone(), on, MENU_FRAMES));
            }
        }
        cx.notify();
    }

    /// The focus back on a list's message `id`, on its bar's button `on` when there's one, as the keyboard puts it: where
    /// bits-ui's menus and popovers give it back to their trigger as they close. Nothing while the list shows another
    /// chat.
    pub(crate) fn focus_list_at(&mut self, region: gpui::EntityId, room: &str, id: &str, on: Option<usize>, window: &mut Window) {
        if let Some(lf) = self.list_focus.get_mut(&region).filter(|lf| lf.chat.as_deref() == Some(room)) {
            lf.last = Some(id.to_string());
            lf.bar_at = on;
            lf.keyboard = true;
            window.focus(&lf.handle);
        }
    }

    /// Esc on a message's menu: it closes, and the focus goes back to what opened it, its row's More button or the row.
    pub(crate) fn close_message_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.message_menu.take() else { return };
        if let Some((region, on)) = menu.from {
            self.focus_list_at(region, &menu.room, &menu.message.id, on, window);
        }
        cx.notify();
    }
}

/// Whether a chat's box stays once the panes change (AppView::let_go_of_boxes): one a pane shows, the open thread's,
/// or one holding a draft.
fn box_stays(key: &str, held: &std::collections::HashSet<String>, open_thread: Option<&str>, draft: bool) -> bool {
    held.contains(key) || open_thread == Some(key) || draft
}

/// Whether a chat's edit stays once the panes change (shownChat's effect, which ends it): while a pane shows its chat,
/// or while the chat keeps it for its save (keptIn).
fn edit_stays(chat: &str, held: &std::collections::HashSet<String>, kept: bool) -> bool {
    held.contains(chat) || kept
}

#[cfg(test)]
mod tests {
    use super::{FADE_MS, FADE_RISE, RowFades};
    use std::collections::HashSet;

    // The file as committed: a Windows checkout has CRLF.
    fn source(s: &str) -> String {
        s.replace("\r\n", "\n")
    }

    // desktop#769: who's typing is the composer bar's last row, a strip of TYPING_STRIP px whether or not anyone types,
    // in place of a pill over the list; the bar has no padding under the field, as the sidebar's foot keeps the strip's
    // height under the profile row, so the two stay level; and the message box shows no ring as it takes the focus.
    #[test]
    fn who_is_typing_is_the_strip_under_the_box_and_the_box_has_no_focus_ring() {
        assert_eq!(super::TYPING_STRIP, 20.);
        let view = source(include_str!("view.rs"));
        let chat = &view[view.find("pub(crate) fn room_chat(").unwrap()..view.find("/// A conversation's call notice").unwrap()];
        let bar = &chat[chat.find(".child(body)").unwrap()..];
        let padding = &bar[bar.find(".flex_none()\n                    .px(px(28.))\n").unwrap()..bar.find(".children(key_notices)").unwrap()];
        assert!(![".p(", ".py(", ".pb("].iter().any(|p| padding.contains(p)), "the composer bar keeps no padding under the field");
        let field = bar.find("crate::chat::composer::field(").unwrap();
        assert!(bar[field..].contains(".child(typing_line(&typers, &th)),\n            )"), "the strip is the bar's last row");
        assert!(!chat.contains("(!typers.is_empty()).then(|| typing_line"), "the strip is there while nobody types too");
        let line = &view[view.find("fn typing_line(").unwrap()..view.find("/// ChatIntro").unwrap()];
        assert!(line.contains("let strip = div().h(px(TYPING_STRIP)).flex_none().flex().items_center().gap(px(6.)).px(px(6.)).text_size(px(12.)).text_color(th.c.ink2);"));
        assert!(!line.contains(".absolute()"), "no pill over the list");
        // The list leaves 14 px over the bar, as it holds no typing line any more.
        assert!(chat.contains("None => div().h(px(14.)).into_any_element(),"));
        // The sidebar's foot keeps the strip's height under the profile row.
        assert!(source(include_str!("../shell/sidebar.rs")).contains(".pt(px(8.))\n            .pb(px(crate::chat::view::TYPING_STRIP))"));
        // The field looks the same focused or not (its own look, flush with the bar, is composer.rs's to check).
        let composer = source(include_str!("composer.rs"));
        let field = &composer[composer.find("pub fn field(").unwrap()..composer.find("impl AppView").unwrap()];
        assert!(!field.contains("focused") && !field.contains("th.c.accent_tint, px(16.)"));
    }

    // desktop#803: with no edge round the field, the bar's padding beside it and the strip under it show as the field's
    // room, and a press there goes into the box's text, while the field is there; the command's row and the recording
    // that take its place are flush with the bar too, the recording keeping the field's 48 px.
    #[test]
    fn a_press_on_the_bar_round_the_field_goes_into_its_text() {
        let view = source(include_str!("view.rs"));
        let chat = &view[view.find("pub(crate) fn room_chat(").unwrap()..view.find("/// A conversation's call notice").unwrap()];
        assert!(chat.contains("let field_shown = command_row.is_none();"));
        assert!(chat.contains(".px(px(28.))\n                    .child(gpui::canvas(move |b, _, _| noted.set(b), |_, _, _, _| {}).absolute().inset_0())\n                    .when(field_shown, |d| {\n                        d.on_mouse_down(gpui::MouseButton::Left, move |e, window, cx| {\n                            if crate::chat::composer::on_padding(e.position, bar_at.get(), BAR_ROOM) {\n                                crate::chat::composer::take_press(&bar_input, e.position, window, cx);"));
        assert_eq!(super::BAR_ROOM, gpui::Edges { top: gpui::px(0.), right: gpui::px(28.), bottom: gpui::px(super::TYPING_STRIP), left: gpui::px(28.) });
        let command = source(include_str!("command_mode.rs"));
        let row = &command[command.find("pub(crate) fn command_row(").unwrap()..];
        let row = &row[..row.find(".on_key_down(").unwrap()];
        assert!(row.contains(".gap(px(8.))\n            .px(px(12.))\n            .py(px(8.))\n            "));
        assert!(![".bg(", ".shadow(", ".rounded(", ".border_1()"].iter().any(|card| row.contains(card)));
        let recording = source(include_str!("recording.rs"));
        let rec = &recording[recording.find("pub(crate) fn recording_row(").unwrap()..recording.find("#[cfg(test)]").unwrap()];
        assert!(rec.contains("            div()\n                .min_h(px(48.))\n                .flex()\n                .items_center()\n                .gap(px(8.))\n                .px(px(4.))\n                .child(discard)"));
        assert!(!["padding_fill", ".border_1()", ".m(px(-1.))", "th.c.card"].iter().any(|card| rec.contains(card)));
    }

    // desktop#780: a mention's wash is one gradient straight across its row, from the mention's violet at its left to
    // nothing at its right, a lone mention's and a run's alike, where a lone one's ended a little past the middle.
    #[test]
    fn a_mentions_wash_runs_from_its_violet_on_the_left_to_nothing_on_the_right() {
        let th = crate::theme::Theme::new(crate::theme::Mode::Dark);
        let gem = th.c.prism_gem;
        assert_eq!(super::mention_wash(&th), gpui::linear_gradient(90., gpui::linear_color_stop(gem, 0.), gpui::linear_color_stop(crate::theme::mix_alpha(gem, 0.), 1.)));
        let view = source(include_str!("view.rs"));
        assert!(view.contains("\n        .when(row.mention.is_some() && !row.failed && !row.highlighted, |d| d.bg(mention_wash(th)))\n"));
        assert!(!view.contains(&["let reach", " = if row.mention"].concat()));
    }

    // #321: Chat hands MessageList `replyTo?.id ?? highlightedMessageId`, so while the box replies to a message its row is
    // the lit one, over a jump's, and each new reply target goes to the list's middle once, however the reply was picked.
    #[test]
    fn the_message_replied_to_is_lit_over_a_jumps_and_goes_to_the_lists_middle_each_time_the_reply_changes() {
        use super::{lit_row, newly_replied};
        // The reply's row alone is lit, a jump's going dark while the reply lasts; with no reply, the jump's is.
        assert!(lit_row(Some("a"), false, "a"));
        assert!(!lit_row(Some("a"), true, "b"));
        assert!(lit_row(None, true, "b"));
        assert!(!lit_row(None, false, "b"));
        // A reply to a message the list didn't draw lit scrolls to it: a first reply, the next one Ctrl+↑ steps to, one
        // over a jump's. The same message again, which a jump may have lit already, or no reply, doesn't.
        assert!(newly_replied(None, Some("a")));
        assert!(newly_replied(Some("a"), Some("b")));
        assert!(!newly_replied(Some("a"), Some("a")));
        assert!(!newly_replied(Some("a"), None));
        assert!(!newly_replied(None, None));
        // Every way the reply changes goes through the list's frame: the rows lit, then the scroll, which compares with
        // the rows the list drew last before they're replaced; a jump still scrolls to its message as before.
        let view = source(include_str!("view.rs"));
        let chat = &view[view.find("pub(crate) fn room_chat(").unwrap()..view.find("/// A conversation's call notice").unwrap()];
        let lights = chat.find("row.highlighted = lit_row(replying.as_deref(), row.highlighted, &row.message.id);").unwrap();
        let jump = chat.find("// scrollIntoView of a jump's message, once per jump.").unwrap();
        let middle = chat.find("scroll_to_middle(&view.list, ABOVE + i, on_screen, i + 1 == rows.len());").unwrap();
        assert!(lights < jump && jump < middle && middle < chat.find("v.rows = rows.clone();").unwrap());
    }

    // desktop#781 (lib/arrivals.ts's rowFades): the rows of a list that fade up as it draws them, each once: those of
    // messages that just came, new to the list since it last drew, once its first page is in and while it's at the
    // chat's newest messages. Nothing else a list draws fades.
    fn page(from: u32, to: u32) -> Vec<String> {
        (from..=to).map(|n| format!("m{n:03}")).collect()
    }

    fn with(list: &[String], more: &[&str]) -> Vec<String> {
        list.iter().cloned().chain(more.iter().map(|id| id.to_string())).collect()
    }

    /// One draw of `chat`'s rows, its first page in, at the present or on a jump's pages, at 0 ms.
    fn draw(fades: &mut RowFades, chat: &str, rows: &[String], present: bool, came: &HashSet<String>) -> Vec<String> {
        let ids: Vec<&str> = rows.iter().map(String::as_str).collect();
        fades.step(chat, &ids, true, present, 0, |id| came.contains(id))
    }

    /// A room's list on screen, its newest page drawn as its first page came in.
    fn opened(list: &[String], came: &HashSet<String>) -> RowFades {
        let mut fades = RowFades::default();
        let ids: Vec<&str> = list.iter().map(String::as_str).collect();
        assert!(fades.step("room", &ids, false, true, 0, |id| came.contains(id)).is_empty());
        assert!(draw(&mut fades, "room", list, true, came).is_empty());
        fades
    }

    #[test]
    fn a_message_that_comes_fades_up_as_its_list_draws_it_once() {
        let list = page(31, 130);
        let mut came = HashSet::new();
        let mut fades = opened(&list, &came);
        came.insert("m131".to_string());
        assert_eq!(draw(&mut fades, "room", &with(&list, &["m131"]), true, &came), ["m131"]);
        // Its list draws it again for a reaction, an edit, its card: it stays.
        assert!(draw(&mut fades, "room", &with(&list, &["m131"]), true, &came).is_empty());
    }

    #[test]
    fn two_messages_that_come_together_both_fade() {
        let list = page(31, 130);
        let mut came = HashSet::new();
        let mut fades = opened(&list, &came);
        came.extend(["m131".to_string(), "m132".to_string()]);
        assert_eq!(draw(&mut fades, "room", &with(&list, &["m131", "m132"]), true, &came), ["m131", "m132"]);
    }

    #[test]
    fn nothing_fades_as_a_list_opens_on_a_chat_what_just_came_there_too() {
        let came: HashSet<String> = ["m130".to_string(), "m020".to_string()].into();
        let mut fades = RowFades::default();
        // A list the store kept, whose first page is in as it's first drawn.
        assert!(draw(&mut fades, "room", &page(31, 130), true, &came).is_empty());
        // Another chat's: the list opens on it.
        assert!(draw(&mut fades, "other", &page(1, 20), true, &came).is_empty());
    }

    #[test]
    fn a_page_of_history_above_or_a_jumps_pages_below_never_fades() {
        let list = page(31, 130);
        let came = HashSet::new();
        let mut fades = opened(&list, &came);
        assert!(draw(&mut fades, "room", &[page(1, 30), list.clone()].concat(), true, &came).is_empty());
        assert!(draw(&mut fades, "room", &[page(1, 30), list.clone(), page(131, 140)].concat(), false, &came).is_empty());
    }

    #[test]
    fn nothing_fades_on_a_jumps_pages_and_what_came_meanwhile_stays_as_it_is_once_back() {
        let list = page(31, 130);
        let mut came = HashSet::new();
        let mut fades = opened(&list, &came);
        came.insert("m131".to_string());
        assert!(draw(&mut fades, "room", &with(&list, &["m131"]), false, &came).is_empty());
        assert!(draw(&mut fades, "room", &with(&list, &["m131"]), true, &came).is_empty());
        // Nor before the list's first page is in.
        let mut fades = RowFades::default();
        let ids = ["m131"];
        assert!(fades.step("room", &ids, false, true, 0, |id| came.contains(id)).is_empty());
        assert!(fades.step("room", &ids, false, true, 0, |id| came.contains(id)).is_empty());
    }

    #[test]
    fn a_row_that_faded_doesnt_fade_again_as_it_comes_back_a_moment_later() {
        let list = page(31, 130);
        let mut came = HashSet::new();
        let mut fades = opened(&list, &came);
        came.insert("m131".to_string());
        assert_eq!(draw(&mut fades, "room", &with(&list, &["m131"]), true, &came), ["m131"]);
        // A jump's pages leave it out, and the present's bring it back.
        assert!(draw(&mut fades, "room", &page(1, 100), false, &came).is_empty());
        assert!(draw(&mut fades, "room", &with(&list, &["m131"]), true, &came).is_empty());
    }

    #[test]
    fn each_list_follows_its_own_rows_a_chat_in_two_panes_fades_in_both() {
        let list = page(31, 130);
        let mut came = HashSet::new();
        let mut first = opened(&list, &came);
        let mut second = opened(&list, &came);
        came.insert("m131".to_string());
        assert_eq!(draw(&mut first, "room", &with(&list, &["m131"]), true, &came), ["m131"]);
        assert_eq!(draw(&mut second, "room", &with(&list, &["m131"]), true, &came), ["m131"]);
    }

    // app.css's message-in: up 4 px into its place as it fades in, in 180 ms, then the row is drawn as any other; the
    // frames go on while a row fades. The unread line over it doesn't fade.
    #[test]
    fn a_fade_rises_four_pixels_into_place_in_180_ms_then_is_over() {
        assert_eq!((FADE_MS, FADE_RISE), (180, 4.));
        let list = page(1, 3);
        let mut came = HashSet::new();
        let mut fades = opened(&list, &came);
        came.insert("m004".to_string());
        let rows = with(&list, &["m004"]);
        let ids: Vec<&str> = rows.iter().map(String::as_str).collect();
        assert_eq!(fades.step("room", &ids, true, true, 1_000, |id| came.contains(id)), ["m004"]);
        assert_eq!(fades.progress("m004", 1_000), Some(0.));
        let mid = fades.progress("m004", 1_000 + FADE_MS / 2).unwrap();
        assert!(mid > 0.5 && mid < 1., "eased out: {mid}");
        assert!(fades.running(1_000 + FADE_MS - 1));
        assert_eq!(fades.progress("m004", 1_000 + FADE_MS), None);
        assert!(!fades.running(1_000 + FADE_MS));
        assert_eq!(fades.progress("m003", 1_000), None);
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        assert!(code.contains("Some(f) => div().w_full().relative().top(px(FADE_RISE * (1. - f))).opacity(f).child(inner).into_any_element(),"));
        assert!(code.contains("Some(n) => div().w_full().flex().flex_col().child(unread_divider(n, th)).child(inner).into_any_element(),"));
        assert!(code.contains("fades.step(room_id, &ids, !room_list.loading, !room_list.has_more_below && !room_list.loading_below, now, |id| !reduced && st.just_came(id, now));"));
        assert!(code.contains("if fades.running(now) {\n            window.request_animation_frame();"));
    }

    // With motion reduced (#399) what comes is simply there: a list that takes nothing for just come fades nothing,
    // and a row it drew so doesn't fade later, once motion is full again.
    #[test]
    fn with_motion_reduced_nothing_fades() {
        let list = page(1, 3);
        let mut came = HashSet::new();
        let mut fades = opened(&list, &came);
        came.insert("m004".to_string());
        let rows = with(&list, &["m004"]);
        let ids: Vec<&str> = rows.iter().map(String::as_str).collect();
        let reduced = true;
        assert!(fades.step("room", &ids, true, true, 1_000, |id| !reduced && came.contains(id)).is_empty());
        assert_eq!(fades.progress("m004", 1_000), None);
        assert!(!fades.running(1_000));
        assert!(fades.step("room", &ids, true, true, 1_050, |id| came.contains(id)).is_empty(), "drawn already");
    }

    #[test]
    fn only_the_boxes_shown_with_a_draft_or_of_the_open_thread_stay() {
        let held: HashSet<String> = ["room-a".to_string()].into();
        let open = Some("thread:0193");
        assert!(super::box_stays("room-a", &held, open, false));
        assert!(super::box_stays("room-b", &held, open, true));
        assert!(!super::box_stays("room-b", &held, open, false));
        // A thread's box: while its thread is open, or with a draft.
        assert!(super::box_stays("thread:0193", &held, open, false));
        assert!(super::box_stays("thread:0194", &held, open, true));
        assert!(!super::box_stays("thread:0194", &held, open, false));
        assert!(!super::box_stays("thread:0193", &held, None, false));
    }

    // #334: each pane lists the chat it shows apart, as each PaneView mounts a MessageList of its own: two panes on one
    // chat scroll it and place it apart (and mark its "new messages" line apart: reads.rs); the pane keeps its list while
    // it shows the chat (under the Friends view too, which hides the panes, not their chats), and another chat or the
    // pane's end starts a new visit, placed anew.
    #[test]
    fn each_pane_lists_its_chat_apart_for_the_visit() {
        use super::{keep_visits, pane_list};
        let mut lists = std::collections::HashMap::new();
        pane_list(&mut lists, "left", "room").list.reset(5);
        let right = pane_list(&mut lists, "right", "room");
        assert_eq!(right.list.item_count(), 0);
        right.list.reset(2);
        keep_visits(&mut lists, [("left", Some("room")), ("right", Some("room"))]);
        let left = pane_list(&mut lists, "left", "room");
        assert_eq!(left.list.item_count(), 5);
        assert_eq!(pane_list(&mut lists, "right", "room").list.item_count(), 2);
        // The left pane goes to another chat and the right one closes: both visits end.
        keep_visits(&mut lists, [("left", Some("other"))]);
        assert!(lists.is_empty());
        // A pane that draws another chat before a frame's keep starts that chat's visit there and then.
        pane_list(&mut lists, "left", "room").list.reset(3);
        let other = pane_list(&mut lists, "left", "other");
        assert_eq!((other.chat.as_str(), other.list.item_count()), ("other", 0));
        // Nothing shown in the pane (a voice room, an empty pane) ends its visit too.
        keep_visits(&mut lists, [("left", None)]);
        assert!(lists.is_empty());
    }

    // #325: an edit is its chat's (Chat's editingMessageId, one per chat view), under its chat's key, so an edit opened
    // in another pane's chat leaves it be; and it ends as no pane shows its chat any more, but one the chat keeps from
    // its first save (keptIn, #326).
    #[test]
    fn an_edit_is_its_chats_and_ends_as_no_pane_shows_the_chat() {
        let held: HashSet<String> = ["room-a".to_string(), "conv-b".to_string()].into();
        assert!(super::edit_stays("room-a", &held, false));
        assert!(super::edit_stays("conv-b", &held, false));
        assert!(!super::edit_stays("room-c", &held, false));
        assert!(super::edit_stays("room-c", &held, true));
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        let let_go = &code[code.find("pub(crate) fn let_go_of_boxes(").unwrap()..];
        let let_go = &let_go[..let_go.find("\n    }\n").unwrap()];
        assert!(let_go.contains("self.editing.retain(|chat, e| edit_stays(chat, held, e.hold.kept));"));
        // A row shows its own chat's edit, and the chat's steps go by it.
        assert!(code.contains("editing: self.editing.get(room_id).filter(|e| e.id == m.id).map(|e| e.input.clone()),"));
        assert!(code.contains("let editing_here = self.editing.contains_key(room_id);"));
        // An edit opened takes its own chat's place, never every chat's.
        let actions = source(include_str!("actions.rs"));
        assert!(actions.contains("self.editing.insert(room.to_string(), Editing {"));
        assert!(!actions.contains("self.editing = ") && !actions.contains("this.editing = "));
    }

    // #328, shownChat's effect: a command being filled in is the chat's it started in, no draft that keeps the chat's
    // box, and leaving the chat ends it; the answer to its send, come after, touches no command picked since
    // (CommandOptions' `gone`).
    #[test]
    fn leaving_a_chat_ends_its_command() {
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        let let_go = &code[code.find("pub(crate) fn let_go_of_boxes(").unwrap()..];
        let let_go = &let_go[..let_go.find("\n    }\n").unwrap()];
        assert!(let_go.contains("let draft = !v.input.read(cx).text().is_empty() || !v.files.is_empty() || v.reply.is_some() || v.picking;"));
        assert!(!let_go.contains("v.command.is_some()"));
        let left = &let_go[let_go.find("for (_, v) in self.room_views.iter_mut().filter(|(key, _)| !held.contains(*key)) {").unwrap()..];
        assert!(left.contains("v.command = None;"));
        let commands = source(include_str!("command_mode.rs"));
        assert!(commands.contains("choosing: None, mark: std::rc::Rc::new(()) });"));
        let send = &commands[commands.find("pub(crate) fn send_command(").unwrap()..commands.find("/// The \"/\" menu over the box: what matches").unwrap()];
        assert!(send.contains("let mark = std::rc::Rc::downgrade(&mode.mark);"));
        let gone = send.find("if mark.upgrade().is_none() {\n                    return;\n                }").unwrap();
        assert!(send.find("this.modal_answer(").unwrap() < gone && gone < send.find("Ok(_) => view.command = None,").unwrap());
    }

    // MessageList's authorName under the pointer (#278): a flat row's, 14 px on the 1.2 leading, lays out a 16.8 px line
    // that taffy can round to a 16 px box, and the box's clip cut the underline at the line's foot there. The box is at
    // least the line, in whole pixels, and keeps the clip, which a long name's text needs; a bubble's, 12.5 px on the
    // same leading, has a whole 15 px line. Both are `min-w-0 truncate`, a long name ending in «…» where the row leaves
    // it no more room (#303), which GPUI's truncate never drew in a box sized by its text.
    #[test]
    fn a_flat_rows_author_name_box_holds_its_whole_line() {
        let view = source(include_str!("view.rs"));
        let flat = &view[view.find("fn message_row_inner(").unwrap()..view.find("fn bubble_row(").unwrap()];
        let at = flat.find("let name = ui::ellipsis(row.author.clone())").unwrap();
        let head = &flat[flat[..at].rfind("div()\n").unwrap()..at];
        assert!(head.contains(".text_size(px(14.))") && head.contains(".line_height(relative(1.2))"), "{head}");
        let name = &flat[at..];
        let name = &name[..name.find(';').unwrap()];
        assert!(name.contains(&format!(".min_h(px({}.))", (14f32 * 1.2).ceil())), "the box can round below its line: {name}");
        assert!(name.contains(".min_w_0()") && !name.contains(".truncate()"));
        assert!(flat[at..].contains("name.cursor_pointer().lit_hover(|s| s.underline())"));
        let bubble = &view[view.find("fn bubble_row(").unwrap()..];
        let name = &bubble[bubble.find("let name = ").unwrap()..];
        let name = &name[..name.find(';').unwrap()];
        assert!(name.starts_with("let name = ui::ellipsis(row.author.clone())") && name.contains(".min_w_0()") && !name.contains(".truncate()"), "{name}");
    }

    // lib/message-focus.test.ts (#316): a focused message's keys, moving between messages, the list's tab stop.
    fn key(name: &str, held: fn(&mut gpui::Modifiers)) -> gpui::Keystroke {
        let mut modifiers = gpui::Modifiers::default();
        held(&mut modifiers);
        gpui::Keystroke { modifiers, key: name.into(), key_char: None }
    }

    #[test]
    fn the_arrows_home_and_end_move_between_messages() {
        use super::{RowKey, row_key};
        assert_eq!(row_key(&key("up", |_| {})), Some(RowKey::Older));
        assert_eq!(row_key(&key("down", |_| {})), Some(RowKey::Newer));
        assert_eq!(row_key(&key("home", |_| {})), Some(RowKey::Oldest));
        assert_eq!(row_key(&key("end", |_| {})), Some(RowKey::Newest));
    }

    #[test]
    fn enter_the_menu_key_and_shift_f10_open_its_menu() {
        use super::{RowKey, row_key};
        assert_eq!(row_key(&key("enter", |_| {})), Some(RowKey::Menu));
        assert_eq!(row_key(&key("menu", |_| {})), Some(RowKey::Menu));
        assert_eq!(row_key(&key("f10", |m| m.shift = true)), Some(RowKey::Menu));
    }

    #[test]
    fn held_with_a_modifier_they_are_someone_elses_shortcut() {
        use super::row_key;
        assert_eq!(row_key(&key("up", |m| m.alt = true)), None);
        assert_eq!(row_key(&key("down", |m| m.shift = true)), None);
        assert_eq!(row_key(&key("enter", |m| m.platform = true)), None);
        assert_eq!(row_key(&key("f10", |_| {})), None);
        assert_eq!(
            row_key(&key("f10", |m| {
                m.shift = true;
                m.control = true;
            })),
            None
        );
    }

    #[test]
    fn every_other_key_is_left_alone_so_that_typing_still_reaches_the_message_box() {
        for name in ["a", "space", "tab", "escape", "pageup", "r", "e"] {
            assert_eq!(super::row_key(&key(name, |_| {})), None, "{name}");
        }
    }

    // #340: the keys rowKeys leaves go to the browser, which scrolls the list's scroller by them: PgUp and PgDn on the
    // message or on a button of its bar, and ↑ ↓ Home End on a button of its bar or on the message's text (on the
    // message they're rowKeys' own), by a line (Chromium's 40 px), by seven eighths of what shows, or to an end, within
    // the list's ends; the pages past where it goes come as the wheel's scroll brings them (handleScroll's). Space
    // stays the box's, and a key with a modifier scrolls nothing.
    #[test]
    fn the_keys_the_row_leaves_scroll_the_list_as_the_browser_does() {
        use super::{ListScroll, pages_for, scroll_key, scroll_list, scrolled_to};
        use gpui::{ListAlignment, ListState, px};
        let key = |k: &str| gpui::Keystroke::parse(k).expect("a keystroke");
        assert_eq!(scroll_key(&key("pageup"), false), Some(ListScroll::Page(false)));
        assert_eq!(scroll_key(&key("pagedown"), false), Some(ListScroll::Page(true)));
        for k in ["up", "down", "home", "end", "space", "a", "shift-pagedown", "ctrl-pageup"] {
            assert_eq!(scroll_key(&key(k), false), None, "{k} on the message");
        }
        assert_eq!(scroll_key(&key("up"), true), Some(ListScroll::Line(false)));
        assert_eq!(scroll_key(&key("down"), true), Some(ListScroll::Line(true)));
        assert_eq!(scroll_key(&key("home"), true), Some(ListScroll::End(false)));
        assert_eq!(scroll_key(&key("end"), true), Some(ListScroll::End(true)));
        assert_eq!(scroll_key(&key("pagedown"), true), Some(ListScroll::Page(true)));
        for k in ["space", "enter", "alt-up", "ctrl-down", "shift-end"] {
            assert_eq!(scroll_key(&key(k), true), None, "{k} on a button of the bar");
        }
        let (height, max) = (px(400.), px(1000.));
        assert_eq!(scrolled_to(ListScroll::Line(true), px(100.), height, max), Some(px(140.)));
        assert_eq!(scrolled_to(ListScroll::Line(false), px(10.), height, max), Some(px(0.)));
        assert_eq!(scrolled_to(ListScroll::Page(false), px(600.), height, max), Some(px(250.)));
        assert_eq!(scrolled_to(ListScroll::Page(true), px(900.), height, max), Some(max));
        // Home and End, over rows no layout measured.
        let list = ListState::new(40, ListAlignment::Bottom, px(800.));
        scroll_list(&list, ListScroll::End(false));
        assert_eq!(list.logical_scroll_top().item_ix, 0);
        scroll_list(&list, ListScroll::End(true));
        assert_eq!(list.logical_scroll_top().item_ix, 40);
        // handleScroll's pages, for the keys' scroll as for the wheel's: within 2 items of an end, while there's a
        // page.
        assert_eq!(pages_for(&(2..9), 40, true, true), (true, false));
        assert_eq!(pages_for(&(3..38), 40, true, true), (false, true));
        assert_eq!(pages_for(&(0..40), 40, false, false), (false, false));
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        let keys = &code[code.find("    fn list_key(").unwrap()..];
        let scroll = keys.find("if let Some(scroll) = scroll_key(k, on.is_some() || (lf.text && !lf.keyboard)) {").unwrap();
        assert!(keys.find("if k.key == \"tab\"").unwrap() < scroll && scroll < keys.find("if lf.text && !lf.keyboard {").unwrap());
        assert!(keys.contains("scroll_list(&l.list, scroll);\n            ask_pages(&l.list, &l.room, l.has_more, l.more_below, cx);"));
        // The wheel's, once its scroll is in (#452): GPUI's handler gets the items in view before it.
        assert!(code.contains("cx.defer(move |cx| {\n                    let _ = entity.update(cx, |this, cx| {\n                        if let Some(list) = this.pane_lists.get(&pane).map(|v| v.list.clone()) {\n                            ask_pages(&list, &room, has_more, more_below, cx);"));
        assert!(code.contains("fn ask_pages(list: &ListState, room: &str, has_more: bool, more_below: bool, cx: &mut App) {\n    let (older, newer) = pages_for(&in_view(list), list.item_count(), has_more, more_below);"));
    }

    // #462: a scroll by the wheel or the keys stops at the last row the list measured, and its next layout measures on from
    // there, as vendor/gpui.patch has it (GPUI's list has the test that scrolls one): 0.2.2 counted a row it hadn't laid out
    // as 0 px, so a scroll past the 800 px it measures went over a whole page that had just come.
    #[test]
    fn a_scroll_stops_where_the_rows_arent_measured_yet() {
        let list = source(include_str!("../../vendor/gpui/src/elements/list.rs"));
        let body = |name: &str| {
            let start = list.find(name).unwrap_or_else(|| panic!("{name}"));
            &list[start..start + list[start..].find("\n    }\n").unwrap()]
        };
        assert!(body("    fn scroll(\n").contains("self.scroll_within_measured(scroll_top, new_scroll_top, height);"));
        assert!(body("    fn set_offset_from_scrollbar(&mut self").contains("self.scroll_within_measured(&scroll_top, new_scroll_top, bounds.size.height);"));
        // A page's scroll stays within what's measured, however tall the list.
        assert!(body("    fn layout_items(\n").contains("let overdraw = self.overdraw.max(available_height);"));
    }

    // #482: a row past others the list hasn't measured goes to the list's top, where it shows whatever their heights
    // (vendor/gpui.patch; GPUI's list has the test that lays one out): 0.2.2 counted them as 0 px, and stopped short of
    // the row by as much. The cursor's hint has its room under the row there, so placeCursor goes no further down.
    #[test]
    fn a_row_past_others_not_measured_yet_comes_into_view() {
        use super::{ABOVE, PaneList};
        let mut pane = PaneList::new("room");
        pane.rows = std::rc::Rc::new((0..200).map(|i| row_of(crate::chat::model::GatewayMessage { id: format!("m{i:03}"), ..Default::default() }, false)).collect());
        pane.list.reset(ABOVE + 200 + 1);
        pane.list.scroll_to(gpui::ListOffset { item_ix: ABOVE + 3, offset_in_item: gpui::px(5.) });
        pane.reveal("m150");
        let top = pane.list.logical_scroll_top();
        assert_eq!((top.item_ix, top.offset_in_item), (ABOVE + 150, gpui::px(0.)));
    }

    // #865: rows taken out of a list (a window's cut, a deletion) leave their items and the reader stays where they are; a
    // cut below brings the row under the messages. Anything but rows taken out isn't one.
    #[test]
    fn rows_taken_out_leave_the_reader_where_they_are() {
        use super::{ABOVE, Shape, removed_runs, splice_list, splice_out};
        use gpui::{ListAlignment, ListOffset, ListState, px};
        let ids: Vec<String> = (0..300).map(|i| format!("m{i:03}")).collect();
        let was: Vec<&str> = ids.iter().map(String::as_str).collect();
        let now: Vec<&str> = was[100..200].to_vec();
        assert_eq!(removed_runs(&was, &now), Some(vec![(0, 100), (200, 100)]));
        let mut gone = was.clone();
        gone.remove(150);
        assert_eq!(removed_runs(&was, &gone), Some(vec![(150, 1)]));
        assert_eq!(removed_runs(&now, &was), None);
        assert_eq!(removed_runs(&was, &was), None);
        let mut moved = now.clone();
        moved.swap(0, 1);
        assert_eq!(removed_runs(&was, &moved), None);
        let mut other = now.clone();
        other.push("new");
        assert_eq!(removed_runs(&was, &other), None);
        // The reader on message 150, 2 px into it: the window keeps messages 100 to 199.
        let list = ListState::new(0, ListAlignment::Bottom, px(800.));
        let full = Shape { rows: 300, below: 0 };
        splice_list(&list, None, full, false, false);
        list.scroll_to(ListOffset { item_ix: ABOVE + 150, offset_in_item: px(2.) });
        let cut = Shape { rows: 100, below: 1 };
        splice_out(&list, full, cut, &[(0, 100), (200, 100)]);
        let top = list.logical_scroll_top();
        assert_eq!((list.item_count(), top.item_ix, top.offset_in_item), (ABOVE + 100 + 1 + 1, ABOVE + 50, px(2.)));
    }

    // #871: a reader who scrolls on never rests, and every page they passed stayed. As a page lands (no page on its way
    // any more), the rows behind them go on a later frame that laid it out, all those ahead staying until the rest.
    #[test]
    fn as_a_page_lands_the_rows_behind_the_reader_go() {
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        let rest = &code[code.find("    fn rest_list(").unwrap()..code.find("    fn room_view(").unwrap()];
        assert!(rest.contains("let (was_loading, drawn) = v.rest.as_ref().map_or((false, false), |(was, _, _)| (was.loading, was.shape == state.shape));"));
        assert!(rest.contains("if was_loading && !loading {\n            v.landed = true;"));
        // The frame comes without a scroll too: 50 ms on, the page is laid out.
        assert!(rest.contains("timer(std::time::Duration::from_millis(50)).await;\n                let _ = this.update(cx, |_, cx| cx.notify());"));
        assert!(rest.contains("} else if v.landed && drawn && !loading {\n            v.landed = false;\n            if !editing && !thread && placed && alone && !rows.is_empty() {\n                cut_to_window(&v.list, rows, v.heading, at_bottom, focus, usize::MAX, chat, cx);"));
        // The rest keeps WINDOW_MARGIN ahead, as before.
        assert!(rest.contains("cut_to_window(&v.list, rows, v.heading, at_bottom, focus, WINDOW_MARGIN, chat, cx);"));
        assert!(code.contains("let Some(kept) = window_rows(rows.len(), first, last, heading, at_bottom, stays, ahead) else { return };"));
    }

    // #484: the visit is placed on a frame that hasn't laid its list out, where a reader put at their line counted as at
    // its bottom, going up: a second later the list let go of the messages they were about to read.
    #[test]
    fn a_reader_placed_at_their_line_goes_down() {
        use super::{ABOVE, AT_BOTTOM, Heading, WINDOW_MARGIN, from_bottom, window_rows};
        use gpui::{ListAlignment, ListOffset, ListState, px};
        let list = ListState::new(ABOVE + 54 + 1, ListAlignment::Bottom, px(800.));
        list.scroll_to(ListOffset { item_ix: ABOVE + 29, offset_in_item: px(0.) });
        assert!(from_bottom(&list) <= px(AT_BOTTOM));
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        let rest = &code[code.find("    fn rest_list(").unwrap()..code.find("    fn room_view(").unwrap()];
        assert!(rest.contains("v.heading = if following { Heading::Up } else { Heading::Down };"));
        // With messages 30 to 35 of 54 in view, every one below stays.
        assert_eq!(window_rows(54, 29, 34, Heading::Down, false, |_| false, WINDOW_MARGIN), Some((27, 53)));
    }

    // #488: a line placed later in the visit (messages that came while the window was away), or as the panes show again,
    // took the list to it with its reader's way still up, from the bottom, and the list let go of what was under it.
    #[test]
    fn a_list_that_goes_to_its_line_turns_its_reader_down() {
        let reads = source(include_str!("reads.rs"));
        let code = &reads[..reads.find("mod tests {").unwrap()];
        let after = &code[code.find("    pub(crate) fn read_after_rows(").unwrap()..];
        assert!(after.contains("if moved {\n            // Its reader reads on down from the line, whichever way they went before it (rest_list, #488).\n            if let Some(v) = self.pane_lists.get_mut(pane) {\n                v.headed = false;"));
        // rest_list sets the way from there, later in the same frame.
        let view = source(include_str!("view.rs"));
        assert!(view.find("self.read_after_rows(pane, room_id,").unwrap() < view.find("self.rest_list(pane, room_id, &rows,").unwrap());
    }

    // #492: on screen without the focus, the list went to its line once. All under it fit, so GPUI took the list back to its
    // end, which follows what comes: it ran on past the line, and all of it counted as read as the focus came back.
    #[test]
    fn a_list_is_kept_at_its_line_while_its_reader_is_away() {
        let reads = source(include_str!("reads.rs"));
        let code = &reads[..reads.find("mod tests {").unwrap()];
        let after = &code[code.find("    pub(crate) fn read_after_rows(").unwrap()..];
        // Until the reader moves it, or the line is at its top with more under it than fits.
        assert!(after.contains("let at_end = list_state.logical_scroll_top().item_ix >= list_state.item_count();\n        r.at_line &= at_end;"));
        assert!(after.contains("r.at_line = !visible;\n            window.request_animation_frame();\n            return;"));
        // As they come back, it goes there once more before anything counts as read.
        let again = after.find("if (r.at_bottom && !r.scrolled.contains(line)) || (r.at_line && visible) {").unwrap();
        assert!(again < after.find("if shown && visible && r.at_bottom && !loading && !more_below {").unwrap());
        // With each frame, between the window's rest, which goes by what the list shows, and the list's layout.
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        let kept = code.find("if let Some(ix) = target.filter(|_| self.pane_reads.get(pane).is_some_and(|r| r.at_line)) {\n            list_state.scroll_to(").unwrap();
        assert!(code.find("self.rest_list(pane, room_id, &rows,").unwrap() < kept);
        assert!(kept < code.find("let list_el = list(list_state.clone(),").unwrap());
    }

    // #876: a press gives the list the focus, and its stop kept every row between it and the reader in the window. Only
    // the keyboard's focus keeps its row: a press takes the keyboard's mark off the list's focus.
    #[test]
    fn only_the_keyboards_focus_keeps_its_row_in_the_window() {
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        assert!(code.contains("let keyed = held && lf.keyboard;"));
        assert!(code.contains("let focus_row = if keyed { stop.as_deref() } else { None };"));
        assert!(code.contains("if lf.keyboard || lf.bar_at.is_some() || lf.text != text {\n                        lf.keyboard = false;"));
    }

    // #865's mustStay: a row whose video plays, its file's or its embeds' and components', stays in the window.
    #[test]
    fn a_row_plays_a_video_by_its_players_keys() {
        use super::plays_video;
        let m = crate::chat::model::GatewayMessage { id: "m1".into(), attachments: Some(vec![crate::chat::model::Attachment { id: "a1".into(), ..Default::default() }]), ..Default::default() };
        let keys = |list: &[&str]| list.iter().map(|k| k.to_string()).collect::<Vec<String>>();
        assert!(plays_video(&m, &keys(&["file-a1"])));
        assert!(plays_video(&m, &keys(&["embed-m1-0"])));
        assert!(plays_video(&m, &keys(&["media-m1-2"])));
        assert!(!plays_video(&m, &keys(&["file-a2", "embed-m10-0", "media-m2-1"])));
        assert!(!plays_video(&m, &[]));
    }

    // #452: MessageList's sentinels. Above the oldest message while there are older ones, a row of 16 px over and under
    // the LoaderCircle that turns while they load; under the newest one of a jump's pages, a row of 44 px with the
    // LoaderCircle while the page below loads, else «Newer messages below». The list keeps the reader's place as pages
    // go in: an older page under the row above, a reader on that row getting the page's newest message in its place; a
    // newer page under the last message, a reader at the bottom of a jump's pages held where they are.
    #[test]
    fn a_list_shows_its_pages_loading_and_keeps_the_reader_as_they_come() {
        use super::{ABOVE, Shape, splice_list};
        use gpui::{ListAlignment, ListOffset, ListState, px};
        let at = |list: &ListState| {
            let top = list.logical_scroll_top();
            (top.item_ix, top.offset_in_item)
        };
        // The first frame: the row above, the first page, the room over the composer bar.
        let list = ListState::new(0, ListAlignment::Bottom, px(800.));
        let first = Shape { rows: 100, below: 0 };
        splice_list(&list, None, first, false, false);
        assert_eq!(list.item_count(), 102);
        // A reader on a message: an older page goes in above it, and the message stays where it was.
        list.scroll_to(ListOffset { item_ix: ABOVE + 3, offset_in_item: px(5.) });
        let older = Shape { rows: 200, below: 0 };
        splice_list(&list, Some(first), older, false, true);
        assert_eq!((list.item_count(), at(&list)), (202, (ABOVE + 103, px(5.))));
        // A reader on the row above, its spinner: the page's newest message takes the row's place.
        list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(7.) });
        let oldest = Shape { rows: 250, below: 0 };
        splice_list(&list, Some(older), oldest, false, true);
        assert_eq!((list.item_count(), at(&list)), (252, (ABOVE + 49, px(7.))));
        // At the present, at the list's end: a message that comes is followed.
        list.scroll_to(ListOffset { item_ix: list.item_count(), offset_in_item: px(0.) });
        let came = Shape { rows: 251, below: 0 };
        splice_list(&list, Some(oldest), came, true, false);
        assert_eq!(list.item_count(), 253);
        assert!(list.logical_scroll_top().item_ix >= list.item_count());
        // A jump's pages take the list's place, the row under them with them.
        let jumped = Shape { rows: 201, below: 1 };
        splice_list(&list, Some(came), jumped, false, false);
        assert_eq!(list.item_count(), 204);
        // The page below goes in under the last message, above the row under them, and the reader stays.
        list.scroll_to(ListOffset { item_ix: ABOVE + 150, offset_in_item: px(2.) });
        let below = Shape { rows: 301, below: 1 };
        splice_list(&list, Some(jumped), below, true, false);
        assert_eq!((list.item_count(), at(&list)), (304, (ABOVE + 150, px(2.))));
        // The last page below came back empty: the row under them goes, and the reader stays.
        let ended = Shape { rows: 301, below: 0 };
        splice_list(&list, Some(below), ended, true, true);
        assert_eq!((list.item_count(), at(&list)), (303, (ABOVE + 150, px(2.))));
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        // The rows, as the list's items: the one above for older messages, the one under them on a jump's pages.
        assert!(code.contains("if ix < ABOVE {\n                if has_more {\n                    return top_sentinel(loading, &th);\n                }"));
        assert!(code.contains("None if more_below && i == all_rows.len() => bottom_sentinel(loading_below, &th),"));
        assert!(code.contains("div().w_full().flex().justify_center().py(px(16.)).when(loading, |d| d.child(ui::loader_circle(\"older-messages\", 20., th.c.ink2))).into_any_element()"));
        assert!(code.contains("ui::loader_circle(\"newer-messages\", 20., th.c.ink2).into_any_element()"));
        assert!(code.contains("div().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(t(\"chat_list_newer_below\")).into_any_element()"));
        assert!(code.contains("div().w_full().h(px(44.)).flex_none().flex().flex_col().items_center().justify_center().child(inside).into_any_element()"));
        // A reader at the bottom of a jump's pages (the list following its end) is held where they are before the page
        // below goes in, which GPUI would follow as it follows a message that comes.
        assert!(code.contains("if was.below > 0 && list.logical_scroll_top().item_ix >= list.item_count() {\n            hold_place(list);\n        }\n        list.splice(ABOVE + was.rows..ABOVE + was.rows, now.rows - was.rows);"));
        assert!(code.contains("fn hold_place(list: &ListState) {\n    list.scroll_by(-list.viewport_bounds().size.height);\n}"));
        let ui = source(include_str!("../ui/mod.rs"));
        assert!(ui.contains("pub fn loader_circle(id: impl Into<ElementId>, size: f32, color: Hsla) -> impl IntoElement {\n    turning(id, lucide(\"loader-circle\", size, color))\n}"));
    }

    #[test]
    fn up_is_the_older_message_down_the_newer_and_home_and_end_go_to_the_ends() {
        use super::{RowKey, row_toward};
        // As the list holds them: newest first.
        let ids = ["newest", "middle", "oldest"];
        assert_eq!(row_toward(&ids, "middle", RowKey::Older), Some("oldest"));
        assert_eq!(row_toward(&ids, "middle", RowKey::Newer), Some("newest"));
        assert_eq!(row_toward(&ids, "newest", RowKey::Oldest), Some("oldest"));
        assert_eq!(row_toward(&ids, "middle", RowKey::Newest), Some("newest"));
        // It stops at both ends, and goes nowhere from a message the list doesn't hold.
        assert_eq!(row_toward(&ids, "oldest", RowKey::Older), None);
        assert_eq!(row_toward(&ids, "newest", RowKey::Newer), None);
        assert_eq!(row_toward(&ids, "oldest", RowKey::Oldest), None);
        assert_eq!(row_toward(&ids, "newest", RowKey::Newest), None);
        assert_eq!(row_toward(&ids, "gone", RowKey::Older), None);
        assert_eq!(row_toward(&[], "gone", RowKey::Newest), None);
    }

    #[test]
    fn the_tab_stop_is_the_message_focused_last_else_the_newest() {
        use super::tab_stop;
        assert_eq!(tab_stop(&["c", "b", "a"], None), Some("c"));
        assert_eq!(tab_stop(&["c", "b", "a"], Some("b")), Some("b"));
        assert_eq!(tab_stop(&["c", "b", "a"], Some("deleted")), Some("c"));
        assert_eq!(tab_stop(&[], None), None);
    }

    // Tab from the message enters its bar and goes along it, then out of the list; Shift+Tab goes back to the message.
    #[test]
    fn tab_goes_along_the_bar_then_out_and_shift_tab_back_to_the_message() {
        use super::{TabTo, tab_to};
        assert_eq!(tab_to(None, 7, false), Some(TabTo::Button(0)));
        assert_eq!(tab_to(Some(5), 7, false), Some(TabTo::Button(6)));
        assert_eq!(tab_to(Some(6), 7, false), Some(TabTo::Out));
        assert_eq!(tab_to(Some(3), 7, true), Some(TabTo::Button(2)));
        assert_eq!(tab_to(Some(0), 7, true), Some(TabTo::Message));
        assert_eq!(tab_to(None, 7, true), None);
        // A message with no bar (a notice, a message still sending): from it out of the list.
        assert_eq!(tab_to(None, 0, false), Some(TabTo::Out));
    }

    // #339: Tab out of the list goes on to what follows it in the window's order, as the browser's Tab goes to the next
    // element that takes the focus: the chat's box, a stop as the source's field is, or what's drawn in its place: a
    // command's first text field, else its row, a stop while none of its fields is (where pickCommand puts the focus),
    // or a recording's discard, pause and send, which are stops. It went to the box whatever was drawn, and a box that
    // isn't drawn left the focus on nothing, which the window's root took back.
    #[test]
    fn tab_out_of_the_list_goes_to_whats_drawn_in_the_boxs_place() {
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        let keys = &code[code.find("    fn list_key(").unwrap()..];
        assert!(keys.contains("Some(TabTo::Out) => crate::ui::focus::tab(false, window, cx),"));
        assert!(!code.contains("fn focus_box("));
        // What stands in the box's place, under the list.
        assert!(code.contains("let command_row = self.command_row(room_id, window, cx).or_else(|| self.recording_row(room_id, &th, cx));"));
        assert!(code.contains("Some(row) => d.child(row),\n                        None => d.child(crate::chat::composer::field("));
        assert!(source(include_str!("../ui/message_box.rs")).contains("focus_handle: cx.focus_handle().tab_stop(true),"));
        let command = source(include_str!("command_mode.rs"));
        assert!(command.contains(".track_focus(&self.command_focus.clone().tab_stop(mode.inputs.is_empty()))"));
        assert!(command.contains("let input = cx.new(|cx| TextInput::new(cx, o.description.clone()));"));
        let recording = source(include_str!("recording.rs"));
        let row = &recording[recording.find("pub(crate) fn recording_row(").unwrap()..recording.find("#[cfg(test)]").unwrap()];
        assert_eq!(row.matches(".focus_stop(px(12.), None);").count(), 2, "discard and pause");
        assert_eq!(row.matches(".focus_stop(px(17.), None);").count(), 1, "send, a round button");
    }

    // #845: an author's custom status, whose emoji goes after their name, is the chat's member's when the chat has them,
    // else the one their message brought, and none without either; a webhook has none.
    #[test]
    fn an_authors_custom_status_is_the_members_else_the_messages() {
        let member = |status_emoji: Option<&str>| crate::chat::members::Member { user_id: "ana".into(), member_id: None, name: "Ana".into(), username: "ana".into(), banner: None, avatar: None, status: 1, mobile: false, roles: vec![], owner: false, bot: false, status_text: Some("Away".into()), status_emoji: status_emoji.map(str::to_string) };
        let user = crate::model::GatewayUser { id: "ana".into(), status_text: Some("Lunch".into()), status_emoji: Some("🍕".into()), ..Default::default() };
        let brought = crate::chat::model::GatewayMessage { id: "m".into(), author_id: Some("ana".into()), user: Some(user), ..Default::default() };
        let status = |s: Option<&str>, e: Option<&str>| (s.map(str::to_string), e.map(str::to_string));
        assert_eq!(super::author_status(&brought, &[member(Some("🌴"))]), status(Some("Away"), Some("🌴")));
        assert_eq!(super::author_status(&brought, &[]), status(Some("Lunch"), Some("🍕")));
        assert_eq!(super::author_status(&brought, &[member(None)]), status(Some("Away"), None));
        let plain = crate::chat::model::GatewayMessage { id: "m".into(), author_id: Some("ana".into()), ..Default::default() };
        assert_eq!(super::author_status(&plain, &[]), (None, None));
        let hook = crate::chat::model::GatewayMessage { id: "w".into(), webhook_id: Some("ana".into()), ..Default::default() };
        assert_eq!(super::author_status(&hook, &[member(Some("🌴"))]), (None, None));
        // After the name and its tag in a flat row, before its time, and over a group's first bubble.
        let src = include_str!("view.rs").replace("\r\n", "\n");
        let flat = &src[src.find("let name = ui::ellipsis(row.author.clone()).id(SharedString::from(format!(\"msg-name-{}\", m.id))).min_w_0().min_h(px(17.))").unwrap()..src.find("fn bubble_row(").unwrap()];
        let (tag, emoji, time) = (flat.find("people_tag_webhook").unwrap(), flat.find("status_emoji_after_name(").unwrap(), flat.find("head_time(&m.created_at)").unwrap());
        assert!(tag < emoji && emoji < time);
        assert!(flat.contains("&names.emojis, 14.).map(|mut e| {\n                    e.style().align_self = Some(gpui::AlignItems::Center);"));
        let bubble = &src[src.find("fn bubble_row(").unwrap()..];
        assert!(bubble.contains("people_tag_bot\") }))\n                })\n                .children(crate::chat::markdown::status_emoji_after_name(SharedString::from(format!(\"msg-se-{}\", m.id)), row.status.0.as_deref(), row.status.1.as_deref(), &names.emojis, 12.5)),"));
    }

    fn row_of(message: crate::chat::model::GatewayMessage, mine: bool) -> super::Row {
        let shape = crate::chat::groups::GroupShape { first: true, last: true, new_day: false };
        super::Row { message, shape, divider: None, author: String::new(), avatar: None, mine, failed: false, is_bot: false, hovered: false, highlighted: false, member: false, color: None, status: Default::default(), editing: None, mention: None, bubbles: false, fade: None, cursor: false, focused: false, focus: None, bar: None }
    }

    // MessageList's rowKeys and pickMenu (#316): Enter opens a message's More menu under its bar's More button, its
    // start under the button's for one's own and its end for anyone else's; the menu key on a button of the bar, or on a
    // notice, opens the message's own menu at its bottom left; nothing opens before what it needs was drawn.
    #[test]
    fn a_menu_the_keys_open_goes_under_the_more_button_or_at_the_rows_bottom_left() {
        use crate::ui::floating::{Align, Anchor, Side};
        use gpui::{bounds, point, px, size};
        let view = size(px(1440.), px(900.));
        let list = gpui::EntityId::from(7u64);
        let message = crate::chat::model::GatewayMessage { id: "m1".into(), ..Default::default() };
        let button = |x: f32| bounds(point(px(x), px(100.)), size(px(26.), px(26.)));
        let mut drawn = super::Drawn { bar_of: "m1".into(), bar: (0..6).map(|i| button(800. + 27. * i as f32)).collect(), ..Default::default() };
        let more = super::key_menu(&row_of(message.clone(), false), "r", "s", None, &drawn, view, list).unwrap();
        assert_eq!(more.at, point(px(800. + 27. * 5. + 26.), px(132.)));
        assert_eq!(more.anchor, Anchor::new(button(800. + 27. * 5.), Side::Bottom, Align::End, px(6.)));
        // Esc gives the focus back to what opened the menu: the More button, the bar's sixth; else the row.
        assert_eq!(more.from, Some((list, Some(5))));
        let mine = super::key_menu(&row_of(message.clone(), true), "r", "s", None, &drawn, view, list).unwrap();
        assert_eq!(mine.at, point(px(800. + 27. * 5.), px(132.)));
        assert_eq!(mine.anchor, Anchor::new(button(800. + 27. * 5.), Side::Bottom, Align::Start, px(6.)));
        let on = super::key_menu(&row_of(message.clone(), false), "r", "s", Some(1), &drawn, view, list).unwrap();
        assert_eq!(on.at, point(px(827.), px(126.)));
        assert!(on.anchor == Anchor::pointer(on.at) && on.message.id == "m1" && on.room == "r" && on.space == "s");
        assert_eq!(on.from, Some((list, None)));
        // Another message's bar is no place for this one's menu.
        drawn.bar_of = "m0".into();
        assert!(super::key_menu(&row_of(message, false), "r", "s", None, &drawn, view, list).is_none());
        let notice = crate::chat::model::GatewayMessage { id: "n1".into(), kind: crate::chat::model::kind::PIN_NOTICE, ..Default::default() };
        assert!(super::key_menu(&row_of(notice.clone(), false), "r", "s", None, &drawn, view, list).is_none());
        drawn.rows.push(("n1".into(), bounds(point(px(0.), px(300.)), size(px(900.), px(40.)))));
        let menu = super::key_menu(&row_of(notice, false), "r", "s", None, &drawn, view, list).unwrap();
        assert_eq!(menu.at, point(px(0.), px(340.)));
        assert_eq!(menu.anchor, Anchor::pointer(menu.at));
        assert_eq!(menu.from, Some((list, None)));
    }

    // #368: a message's More shows picked while its More menu is open (active={moreMenuFor === message.id}): the menu
    // More opened, by the pointer or the keys, or the one the keys open on the row, under More (rowKeys sets moreMenuFor
    // too); not a right-click's menu, nor the one the menu key opens on another button of the bar, and only in the list
    // it was opened from.
    #[test]
    fn more_shows_picked_while_its_menu_is_open() {
        use crate::chat::actions::{more_menu, more_menu_for};
        use gpui::{bounds, point, px, size};
        let (list, other) = (gpui::EntityId::from(7u64), gpui::EntityId::from(8u64));
        let view = size(px(1440.), px(900.));
        let message = crate::chat::model::GatewayMessage { id: "m1".into(), ..Default::default() };
        let button = |x: f32| bounds(point(px(x), px(100.)), size(px(26.), px(26.)));
        let drawn = super::Drawn { bar_of: "m1".into(), bar: (0..6).map(|i| button(800. + 27. * i as f32)).collect(), ..Default::default() };
        let from_more = more_menu("r", "s", &message, false, button(935.), Some((list, 5)));
        assert_eq!(more_menu_for(Some(&from_more), list), Some("m1"));
        assert_eq!(more_menu_for(Some(&from_more), other), None, "another pane's list");
        let keys = super::key_menu(&row_of(message.clone(), false), "r", "s", None, &drawn, view, list).unwrap();
        assert_eq!(more_menu_for(Some(&keys), list), Some("m1"), "the row's keys open the More menu");
        let on_button = super::key_menu(&row_of(message, false), "r", "s", Some(1), &drawn, view, list).unwrap();
        assert_eq!(more_menu_for(Some(&on_button), list), None, "the menu key on Reply opens the context menu");
        let mut right_click = from_more;
        right_click.from = Some((list, None));
        assert_eq!(more_menu_for(Some(&right_click), list), None);
        assert_eq!(more_menu_for(None, list), None);
        let actions = source(include_str!("actions.rs"));
        let actions = &actions[..actions.find("mod tests {").unwrap()];
        assert!(actions.contains("from: from.map(|r| (r, None)), reactions: None });"), "a right-click's menu has no place in the bar");
        assert!(actions.contains("ui::icon_button(SharedString::from(format!(\"more-{}\", m.id)), \"ellipsis\", Size::Sm, more_open, false, |_, _, _| {}, cx)"));
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        assert!(code.contains("let more_on = crate::chat::actions::more_menu_for(self.message_menu.as_ref(), region);"));
        assert!(code.contains("more: more_on == Some(row.message.id.as_str()) });"));
    }

    // #316's wiring: the list is the tab stop, but under a dialog or while it's empty; it takes the keys while it has the
    // focus itself, and a press in it shows no ring; the keyboard's focus shows a row's bar as the pointer does; each row
    // says where it was drawn and becomes the stop when pressed; the bar's buttons are the ones Tab walks, pressed as one.
    #[test]
    fn the_list_is_one_tab_stop_whose_keys_move_between_its_rows_and_into_their_bar() {
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        assert!(code.contains("let handle = lf.handle.clone().tab_stop(!dialog && !rows.is_empty());"));
        assert!(code.contains("div().flex_1().min_h_0().flex().flex_col().track_focus(&handle).on_key_down(on_key).on_any_mouse_down(on_press).child(list_el)"));
        assert!(code.contains("if handle.is_focused(window) && entity.update(cx, |this, cx| this.list_key(region, &ev.keystroke, &list_keys, window, cx)).unwrap_or(false) {"));
        assert_eq!(code.matches("if let Some(buttons) = &row.bar {").count(), 2);
        assert_eq!(code.matches("row.focus.as_ref(), entity, th, cx)").count(), 3, "flat rows, bubbles and notices");
        // From the row to the "new messages" line's function after it.
        let start = code.find("fn message_row(").unwrap();
        let row = &code[start..start + code[start..].find("/// The \"new messages\" line").unwrap()];
        assert!(row.contains("drawn.borrow_mut().place(id, at)") && row.contains("lf.last = Some(pressed.clone());"));
        let actions = source(include_str!("actions.rs"));
        let bar = &actions[actions.find("pub fn hover_bar(").unwrap()..actions.find("/// The inline editor").unwrap()];
        assert!(bar.contains("for (i, button) in buttons.iter().cloned().enumerate() {"));
        assert!(bar.contains("this.press_bar(&button, at, &room, &space, &msg, mine, from, window, cx)"));
        assert!(!bar.contains("this.start_reply(") && !bar.contains("quick_react(") && !bar.contains("this.open_picker("));
    }

    // MessageList's menus are bits-ui's, which Esc closes and which give the focus back to their trigger: the window's
    // keys close a message's menu before anything that waits for menus hears Esc, the menu's own keys among them, and the
    // focus goes back to the More button, keyed, or to the row with its ring, whether a click or the keys opened it.
    #[test]
    fn esc_closes_a_messages_menu_and_gives_the_focus_back_to_what_opened_it() {
        use gpui::{bounds, point, px, size};
        let list = gpui::EntityId::from(3u64);
        let message = crate::chat::model::GatewayMessage { id: "m1".into(), ..Default::default() };
        let button = bounds(point(px(900.), px(100.)), size(px(26.), px(26.)));
        assert_eq!(crate::chat::actions::more_menu("r", "s", &message, false, button, Some((list, 6))).from, Some((list, Some(6))));
        assert_eq!(crate::chat::actions::more_menu("r", "s", &message, false, button, None).from, None);
        let keyboard = source(include_str!("../shell/keyboard.rs"));
        let layer = &keyboard[keyboard.find("fn layer_key(").unwrap()..];
        let esc = layer.find("if ks.key == \"escape\" && self.message_menu.is_some() {\n            cx.stop_propagation();\n            self.close_message_menu(window, cx);").unwrap();
        assert!(layer.find("if self.keyboard.help && ks.key == \"escape\" {").unwrap() < esc);
        assert!(esc < layer.find("self.dialog_or_menu_open(cx)").unwrap());
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        let close = &code[code.find("pub(crate) fn close_message_menu(").unwrap()..];
        assert!(close.contains("let Some(menu) = self.message_menu.take() else { return };"));
        assert!(close.contains("self.focus_list_at(region, &menu.room, &menu.message.id, on, window);"));
        let back = &code[code.find("pub(crate) fn focus_list_at(").unwrap()..code.find("pub(crate) fn close_message_menu(").unwrap()];
        assert!(back.contains("lf.last = Some(id.to_string());\n            lf.bar_at = on;\n            lf.keyboard = true;\n            window.focus(&lf.handle);"));
        // A right-click's menu and the bar's More know their list too: every row's place reaches its bar.
        assert!(code.contains("row_menu(room, space_id, &row.message, row.failed, row.focus.as_ref().map(|f| f.region), entity)"));
        assert!(code.contains("self.press_bar(&button, place, &l.room, &l.space, m, row.mine, Some((region, i)), window, cx);"));
    }

    // MessageList's rows go with their chat, and a focus one of them held falls to body: a pane whose chat changes while
    // its list holds the focus (Ctrl+Tab, Ctrl+1 to 9, Alt+↑ and ↓, J, K, 1 to 9, u) hands the focus to the window before
    // the new chat's rows are drawn, so none shows the ring or the bar and its keys aren't the list's; the box still takes
    // the focus as its chat comes on screen, after.
    #[test]
    fn a_chat_that_changes_under_the_lists_focus_hands_the_focus_to_the_window() {
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        let changed = code.find("if lf.chat.as_deref() != Some(room_id) {").unwrap();
        let to_window = code.find("if lf.handle.is_focused(window) {\n                window.focus(&self.focus);\n            }\n            *lf = ListFocus { chat: Some(room_id.to_string()), ..ListFocus::new(lf.handle.clone()) };").unwrap();
        let held = code.find("let held = lf.handle.is_focused(window);").unwrap();
        let takes = code.find("// The box takes the focus as its room comes on screen (takeFocus)").unwrap();
        assert!(changed < to_window && to_window < held && held < takes);
        let shell = source(include_str!("../shell/mod.rs"));
        assert!(shell.contains("    pub(crate) focus: gpui::FocusHandle,") && shell.contains(".track_focus(&self.focus)"));
    }

    // MessageList's focusRow notes lastFocusedId on any focusin: the message the list holds the focus on is noted as it's
    // drawn, however the focus came there (Tab, the bar, the arrows, a press), so the stop stays on it as newer messages
    // come.
    #[test]
    fn the_message_the_list_holds_the_focus_on_stays_its_stop_as_newer_ones_come() {
        use super::tab_stop;
        // Tab puts the focus on the newest, which the list notes as it draws it...
        let noted = tab_stop(&["b", "a"], None).map(str::to_string);
        assert_eq!(noted.as_deref(), Some("b"));
        // ...so a message that comes then doesn't take the stop.
        assert_eq!(tab_stop(&["c", "b", "a"], noted.as_deref()), Some("b"));
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        let stop = code.find("tab_stop(&ids, lf.last.as_deref()).map(str::to_string)").unwrap();
        let notes = code.find("if held {\n            lf.last.clone_from(&stop);\n        }").unwrap();
        assert!(stop < notes && notes < code.find("let keyed = held && lf.keyboard;").unwrap());
    }

    // A list that lays its items out again in a frame (an autoscroll) draws a row twice: the keys scroll by, and open the
    // menus at, its last place, never the first one it was drawn at.
    #[test]
    fn a_row_drawn_twice_in_a_frame_keeps_its_last_place() {
        use gpui::{bounds, point, px, size};
        let at = |y: f32| bounds(point(px(0.), px(y)), size(px(900.), px(40.)));
        let mut drawn = super::Drawn::default();
        drawn.place("a".into(), at(100.));
        drawn.place("b".into(), at(140.));
        drawn.place("a".into(), at(300.));
        assert_eq!(drawn.rows, vec![("b".to_string(), at(140.)), ("a".to_string(), at(300.))]);
    }

    // #336: hoverRow follows the row under the pointer as each frame lays the rows out, as the hover fill does. Rows that
    // move under a pointer at rest take the bar to the row now under it, or away when the pointer is on none (the bar's row
    // scrolled out or deleted, which the frame didn't draw, counts for nothing); a message's menu holds it where it is, as
    // when the pointer leaves a row; and a frame that finds what it was drawn with moves nothing, so the list settles.
    // Each pane's list has its own hover, which a move or a frame changes only while it's still what they went by.
    #[test]
    fn the_hover_bar_follows_the_row_under_a_resting_pointer_as_each_frame_lays_the_rows_out() {
        use super::next_hover;
        assert_eq!(next_hover(Some("a"), Some("b"), false), Some(Some("b".to_string())));
        assert_eq!(next_hover(None, Some("b"), false), Some(Some("b".to_string())));
        assert_eq!(next_hover(Some("a"), None, false), Some(None));
        assert_eq!(next_hover(Some("a"), None, true), None);
        assert_eq!(next_hover(Some("a"), Some("b"), true), Some(Some("b".to_string())));
        assert_eq!(next_hover(Some("a"), Some("a"), false), None);
        assert_eq!(next_hover(None, None, false), None);
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        // Every row says whether it's under the pointer, in place of GPUI's on_hover; the list reads it once it painted them.
        assert_eq!(code.matches(".children(hover_probe(row.focus.as_ref(), &m.id, gpui::HitboxBehavior::Normal)").count(), 2, "flat rows and bubbles");
        assert!(!code.contains(".on_hover("));
        assert!(code.contains(".child(list_el).child(paint_over_rows(over_rows)).child(hover)"));
        assert!(code.contains("hovered: hovered_here.as_deref() == Some(m.id.as_str()),"));
        assert!(code.contains("self.hovered_message.as_ref().filter(|(r, _)| *r == region).map(|(_, id)| id.as_str())"));
        assert!(code.contains("if self.hover_in(region) != was {\n            return;\n        }"));
    }

    // #369: a row's bar is its row's wherever it hangs, as the source's bar is its row's child: the pointer on a flat
    // row's bar where it hangs over the row above stays on its row, and the row above, under the bar, takes nothing of it;
    // and a bubble row's hover stops at the list's 28 px padding, which no row takes.
    #[test]
    fn the_pointer_on_a_rows_bar_is_on_that_row() {
        use super::row_under;
        // In the order a frame paints them: the row above's box, then the row's box and its bar, which hangs over it.
        let probes = [("above".to_string(), 1), ("row".to_string(), 2), ("row".to_string(), 3)];
        assert_eq!(row_under(&probes, |h| h == 3), Some("row".to_string()), "on the bar, where it hangs over the row above");
        assert_eq!(row_under(&probes, |h| h == 1 || h == 3), Some("row".to_string()), "the bar before what it's drawn over");
        assert_eq!(row_under(&probes, |h| h == 2 || h == 3), Some("row".to_string()));
        assert_eq!(row_under(&probes, |h| h == 1), Some("above".to_string()));
        assert_eq!(row_under(&probes, |_| false), None);
        let actions = source(include_str!("actions.rs"));
        let probe = &actions[actions.find("fn bar_probe(").unwrap()..actions.find("/// The hover bar, with its buttons").unwrap()];
        assert!(probe.contains("BarPlace::Flat => hover_probe(focus, id, gpui::HitboxBehavior::BlockMouseExceptScroll)?.inset(px(-1.)).h(px(16.)),"));
        assert!(actions.contains(".children(bar_probe(&place, focus, &m.id));"));
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        assert!(code.contains(".children(hover_probe(row.focus.as_ref(), &m.id, gpui::HitboxBehavior::Normal).map(|probe| probe.left(px(28.)).right(px(28.))))"));
        // The parts don't listen each for itself: one reading of them all, as the frame paints and as the pointer moves.
        let part = &code[code.find("pub(crate) fn hover_probe(").unwrap()..code.find("fn row_under<").unwrap()];
        assert!(!part.contains("on_mouse_event"));
        let read = &code[code.find("fn read_hover(").unwrap()..code.find("fn next_hover(").unwrap()];
        assert_eq!(read.matches("row_under(&probes, |h| h.is_hovered(window) && !cx.has_active_drag())").count(), 2);
    }

    // #331: a row's bar stays while its message's reaction picker is open (barShown's reactingMessageId), as it does while
    // its menu is (moreMenuFor), however it was opened: from the bar's Add reaction, or from the menu's own.
    #[test]
    fn a_messages_bar_stays_while_its_reaction_picker_is_open() {
        use crate::chat::picker::Target;
        let from_bar = Target::Reaction { room: "r".into(), message: "m1".into(), from: Some((gpui::EntityId::from(3u64), 5)) };
        let from_menu = Target::Reaction { room: "r".into(), message: "m1".into(), from: None };
        assert!(super::reacting_to(&from_bar, "m1") && super::reacting_to(&from_menu, "m1"));
        assert!(!super::reacting_to(&from_bar, "m2"));
        assert!(!super::reacting_to(&Target::Box("m1".into()), "m1") && !super::reacting_to(&Target::Status, "m1"));
        // Neither the pointer nor the keyboard on its row: its picker, as its menu, keeps its bar.
        let row = row_of(crate::chat::model::GatewayMessage { id: "m1".into(), ..Default::default() }, false);
        assert!(super::bar_shown(&row, false, true) && !super::bar_shown(&row, false, false));
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        assert!(code.contains("bar_shown(r, keyed && stop.as_deref() == Some(id), menu_on == Some(id) || picker.is_some_and(|t| reacting_to(t, id)))"));
    }

    // #332: a bar's quick reactions are ranked as it shows and keep their order while it does, as the source's bar ranks
    // them as it mounts: a use that ranks another emoji first moves nothing under the pointer, nor the button the keyboard
    // is on, which the keys find in the bar as drawn. A bar that hides lets its order go and shows again in the order of
    // the moment, as does one that shows meanwhile. The menu's row is ranked as the menu opens.
    #[test]
    fn a_bars_quick_reactions_keep_their_order_while_it_shows() {
        use super::keep_bars;
        let rank = |first: &'static str| move || vec![first.to_string(), "😂".to_string(), "❤️".to_string()];
        let mut kept = std::collections::HashMap::new();
        keep_bars(&mut kept, &["m1"], rank("👍"));
        keep_bars(&mut kept, &["m1", "m2"], rank("🔥"));
        assert_eq!(kept["m1"], ["👍", "😂", "❤️"]);
        assert_eq!(kept["m2"], ["🔥", "😂", "❤️"]);
        keep_bars(&mut kept, &["m2"], rank("🔥"));
        assert!(!kept.contains_key("m1"));
        keep_bars(&mut kept, &["m1", "m2"], rank("🎉"));
        assert_eq!(kept["m1"], ["🎉", "😂", "❤️"]);
        assert_eq!(kept["m2"], ["🔥", "😂", "❤️"]);
        // The bar draws its buttons in its kept order, which the keys go by; the menu's row is ranked once, as it opens.
        let quick = kept["m2"].clone();
        let message = crate::chat::model::GatewayMessage { id: "m2".into(), ..Default::default() };
        let buttons = crate::chat::actions::bar_buttons(&message, false, &quick);
        assert_eq!(buttons[0], crate::chat::actions::BarButton::React("🔥".into()));
        assert_eq!(buttons.len(), 6);
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        assert!(code.contains("keep_bars(&mut lf.bars, &shown, crate::chat::actions::bar_reactions);"));
        assert!(code.contains("row.bar = row_bar(row, lf.bars.get(&row.message.id), on_stop && keyed, deletes_notices);"));
        assert!(code.contains("kept.map(|quick| crate::chat::actions::bar_buttons(&row.message, row.mine, quick))"));
        assert!(code.contains("Some(buttons) => buttons.clone(),"));
        assert!(!code.contains("position(|b| *b == button)"));
        let actions = source(include_str!("actions.rs"));
        assert!(actions.contains("mm.reactions.get_or_insert_with(|| quick_reactions(&MENU_REACTIONS, &recent_emoji()))"));
        assert_eq!(actions.matches("recent_emoji()").count(), 2, "the bar's ranking as it shows, the menu's as it opens");
    }

    // #333: a notice (a pin's, a call's, a shared history's) shows a Delete at its right while the pointer or the
    // keyboard's focus is on it, for whoever may delete the notices there (canDeleteNotices, then deleteButton); Tab from
    // the notice reaches it, then goes on to the box, and it asks first, as the menu's Delete does.
    #[test]
    fn a_notice_shows_its_delete_while_hovered_or_focused_for_whoever_may_delete_it() {
        use crate::chat::actions::BarButton;
        use crate::chat::model::{GatewayMessage, kind};
        use super::{TabTo, row_bar, tab_to};
        let delete = Some(vec![BarButton::Delete]);
        for k in [kind::PIN_NOTICE, kind::CALL, kind::HISTORY_SHARE] {
            let mut notice = row_of(GatewayMessage { id: "n1".into(), kind: k, ..Default::default() }, false);
            assert_eq!(row_bar(&notice, None, false, true), None, "neither the pointer nor the keyboard on it");
            assert_eq!(row_bar(&notice, None, true, true), delete, "the keyboard's focus on it");
            assert_eq!(row_bar(&notice, None, true, false), None, "never for whoever may not delete it");
            notice.hovered = true;
            assert_eq!(row_bar(&notice, None, false, true), delete, "the pointer on it");
            assert_eq!(row_bar(&notice, None, false, false), None);
        }
        // A message's bar is still its own, the quick reactions in the order it keeps, whoever may delete notices.
        let message = row_of(GatewayMessage { id: "m1".into(), ..Default::default() }, false);
        let kept = vec!["🔥".to_string(), "😂".to_string(), "❤️".to_string()];
        let bar = row_bar(&message, Some(&kept), true, true).unwrap();
        assert_eq!(bar[0], BarButton::React("🔥".into()));
        assert!(!bar.contains(&BarButton::Delete));
        assert_eq!(row_bar(&message, None, true, true), None, "a message's bar shows only as barShown keeps its order");
        // Tab from the notice reaches its Delete, then goes on to the box; Shift+Tab from it goes back to the notice.
        assert_eq!(tab_to(None, 1, false), Some(TabTo::Button(0)));
        assert_eq!(tab_to(Some(0), 1, false), Some(TabTo::Out));
        assert_eq!(tab_to(Some(0), 1, true), Some(TabTo::Message));
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        assert!(code.contains("let deletes_notices = crate::chat::actions::can_delete_notices(room_id, &space_key, &st);"));
        assert!(code.contains("None if m.is_notice() => row_bar(row, None, true, can_delete_notices(&l.room, &l.space, &store(cx).read(cx).state)).unwrap_or_default(),"));
        assert_eq!(code.matches("return col.child(notice_row(").count(), 3, "calls, shared histories and pins");
        let notice = &code[code.find("fn notice_row(").unwrap()..code.find("fn message_row_inner(").unwrap()];
        assert!(notice.contains("crate::chat::actions::BarPlace::Notice") && notice.contains("hover_probe(row.focus.as_ref(), &row.message.id, gpui::HitboxBehavior::Normal)"));
        let actions = source(include_str!("actions.rs"));
        let bar = &actions[actions.find("pub fn hover_bar(").unwrap()..actions.find("/// The inline editor").unwrap()];
        assert!(bar.contains("BarPlace::Notice => bar.top(gpui::relative(0.5)).mt(px(-16.)).right(px(4.)),"));
        let button = &bar[bar.find("BarButton::Delete => {").unwrap()..];
        assert!(button.contains(".lit_hover(move |s| s.bg(hover).text_color(danger))") && button.contains("t(\"chat_delete_message\")") && button.contains("\"trash-2\""));
        assert!(actions.contains("BarButton::Delete => self.ask_delete(room, &m.id, cx),"));
    }

    // #344: the cursor's hint shows whole, as the source's, over the rows after its own (-bottom-3 under z-10). Its row
    // hands it over to be painted after the list, in the list's clip; and placeCursor brings the row into view with the
    // hint's room under it, which the list's clip would cut at its bottom: a row that shows with the room stays, one whose
    // room is cut comes up by what's cut, its top no higher than the list's; a row above goes to the list's top, and one
    // the list didn't draw below what shows to its bottom, then up by the room.
    #[test]
    fn the_cursors_hint_shows_whole_over_the_rows_after_it() {
        use super::{Bring, HINT_BELOW, bring};
        use gpui::{bounds, point, px, size};
        let list = bounds(point(px(0.), px(100.)), size(px(900.), px(500.)));
        let row = |y: f32, h: f32| Some(bounds(point(px(0.), px(y)), size(px(900.), px(h))));
        // The newest message of a list that follows its end, with the 14 px the list leaves under it.
        assert_eq!(bring(row(546., 40.), list, false), Bring::Stay);
        // Its bottom at the list's: up by the hint's room. Cut at the list's bottom: up by what's cut, and the room.
        assert_eq!(bring(row(560., 40.), list, false), Bring::Down(px(HINT_BELOW)));
        assert_eq!(bring(row(580., 40.), list, false), Bring::Down(px(32.)));
        // A row taller than what shows with its room: its top goes no higher than the list's.
        assert_eq!(bring(row(110., 600.), list, false), Bring::Down(px(10.)));
        assert_eq!(bring(row(100., 600.), list, false), Bring::Stay);
        // Above the list's top, drawn or not: to the list's top, its hint under it.
        assert_eq!(bring(row(80., 40.), list, false), Bring::ToRow(px(0.)));
        assert_eq!(bring(None, list, false), Bring::ToRow(px(0.)));
        // Below what shows, not drawn: to the list's bottom, then up by the room.
        assert_eq!(bring(None, list, true), Bring::ToRow(px(HINT_BELOW)));
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        assert!(code.contains(".bottom(px(-HINT_BELOW))"));
        assert!(code.contains("Some(f) => OverRows { child: Some(hint), drawn: f.drawn.clone() }.into_any_element(),"));
        assert!(code.contains("self.drawn.borrow_mut().above.push((child, mask));"));
        assert!(code.contains(".child(list_el).child(paint_over_rows(over_rows))"));
        assert!(code.contains("window.with_content_mask(Some(mask), |window| element.paint(window, cx));"));
    }

    // MessageText's note (#335): in the list, that the message was edited and when, as formatTimestamp says it, in
    // media_edited_marker's brackets, drawn after the text (render_noted) in every row's shape, and again as the list's
    // clock goes on; a preview's says it was edited.
    #[test]
    fn an_edited_messages_note_says_when_after_its_text() {
        let at = crate::i18n::parse_rfc3339("2026-12-04T10:00:00Z").unwrap() as u128 * 1000;
        assert_eq!(super::edited_note("2026-12-04T10:00:00Z", at + 20_000), "(edited just now)");
        assert_eq!(super::edited_note("2026-12-04T10:00:00Z", at + 5 * 60_000), "(edited 5 minutes ago)");
        assert_eq!(super::edited_note("2026-12-04T10:00:00Z", at + 26 * 3_600_000), "(edited yesterday)");
        let view = source(include_str!("view.rs"));
        let content = &view[view.find("fn message_content(").unwrap()..view.find("/// A reply's quote, or a command's line").unwrap()];
        assert_eq!(content.matches("render_noted(&content, names, ").count(), 3, "{content}");
        assert_eq!(content.matches(", edited, cx))").count(), 3, "{content}");
        assert!(content.contains("let edited = m.edited().then(|| edited_note(&m.updated_at, crate::common::now_ms()));"));
        let chat = &view[view.find("pub(crate) fn room_chat(").unwrap()..view.find("fn message_row(").unwrap()];
        assert!(chat.contains("if !self.list_clock {\n            self.list_clock = true;"));
        assert!(chat.contains("timer(std::time::Duration::from_secs(30)).await;\n                let _ = this.update(cx, |this, cx| {\n                    this.list_clock = false;\n                    cx.notify();"));
        let pins = source(include_str!("pins.rs"));
        assert!(pins.contains("render_noted(&text, names, 14., th.c.ink, Tone::Page, th, m.edited().then(edited_marker), cx)"));
        assert!(pins.contains("tv(\"media_edited_marker\", &[(\"edited\", t(\"chat_message_edited\").into())])"));
    }

    // MESSAGE_BODY (#337): a press on a message's text puts the list's focus on the text, not on its row. There Enter,
    // whatever is held with it, edits one's own message that can be edited and is nothing else, ↑ ↓ Home End don't move
    // between messages, and the list's other keys stay. A press anywhere else in the list, or the keyboard, puts it on
    // the row, whose Enter opens its menu. A double click on the text of one's own message that can be edited edits it.
    #[test]
    fn a_press_on_a_messages_text_focuses_the_text_where_enter_edits_as_a_double_click_does() {
        use super::{RowKey, TextKey, row_key, text_key};
        let key = |k: &str| gpui::Keystroke::parse(k).expect("a keystroke");
        assert_eq!(text_key(&key("enter"), true), TextKey::Edit);
        assert_eq!(text_key(&key("shift-enter"), true), TextKey::Edit);
        assert_eq!(text_key(&key("enter"), false), TextKey::Nothing);
        for k in ["up", "down", "home", "end"] {
            assert_eq!(text_key(&key(k), true), TextKey::Nothing, "{k}");
        }
        for k in ["tab", "shift-tab", "menu", "shift-f10", "a", "space"] {
            assert_eq!(text_key(&key(k), true), TextKey::List, "{k}");
        }
        assert_eq!(row_key(&key("enter")), Some(RowKey::Menu));
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        // The text notes its press for the list's handler of the same press, which runs after it; the text's double click
        // edits what can be edited.
        let body = &code[code.find("fn message_body(").unwrap()..code.find("/// What a message holds").unwrap()];
        assert!(body.contains("lf.pressed_text = true;"));
        assert!(body.contains("if !crate::chat::actions::editable(&row.message, row.mine) {\n        return body;\n    }"));
        assert!(body.contains("if ev.click_count == 2 {\n            let _ = view.update(cx, |this, cx| this.start_edit(&room, &m, window, cx));"));
        let content = &code[code.find("fn message_content(").unwrap()..code.find("/// A reply's quote, a forward's label or a command's line").unwrap()];
        assert_eq!(content.matches("message_body(").count(), 3);
        // The list's press puts the focus on the text or on the row; a focus the list lost, or the keyboard's, isn't the
        // text's.
        assert!(code.contains("let text = std::mem::take(&mut lf.pressed_text);\n                    if lf.keyboard || lf.bar_at.is_some() || lf.text != text {\n                        lf.keyboard = false;\n                        lf.text = text;"));
        assert!(code.contains("if !held {\n            lf.keyboard = true;\n            lf.text = false;"));
        let keys = &code[code.find("    fn list_key(").unwrap()..];
        let text = keys.find("if lf.text && !lf.keyboard {\n            match text_key(k, row.editing.is_none() && crate::chat::actions::editable(m, row.mine)) {\n                TextKey::Edit => {\n                    self.start_edit(&l.room, m, window, cx);\n                    return true;").unwrap();
        assert!(text < keys.find("let key = row_key(k);").unwrap());
    }

    // desktop#342: a bot's ephemeral messages show among the room's, each in its time's place, above the sends still
    // going, whose nonces are older; the room is acked at its newest message the API took, never at an ephemeral one,
    // which isn't the room's. Their rows note that only the user sees them, with Dismiss, and have no keys' hint.
    #[test]
    fn ephemeral_messages_show_in_their_place_and_the_room_isnt_acked_at_one() {
        use crate::chat::model::{GatewayMessage, flags::EPHEMERAL};
        let message = |id: &str| GatewayMessage { id: id.into(), ..Default::default() };
        let ephemeral = |id: &str| GatewayMessage { id: id.into(), flags: Some(EPHEMERAL), ..Default::default() };
        let sending = GatewayMessage { id: "0193-c5".into(), nonce: Some("0193-c5".into()), ..Default::default() };
        let mut messages = vec![message("0193-a"), message("0193-c"), sending];
        super::with_ephemeral(&mut messages, &[ephemeral("0193-d"), ephemeral("0193-b")]);
        let ids: Vec<&str> = messages.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["0193-a", "0193-b", "0193-c", "0193-d", "0193-c5"]);
        assert_eq!(super::newest_confirmed(messages.iter()).as_deref(), Some("0193-c"));
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        assert_eq!(code.matches("ephemeral_note(room, &m.id, th)").count(), 2, "flat rows and bubbles");
        assert!(code.contains("if !row.cursor || row.message.is_pending() || row.message.is_ephemeral() {"));
    }

    /// A flat row's text and the edited message's box are as wide as the column, 760 px at most, stretched across it
    /// rather than 100% wide: taffy measures a flex column's 100% wide child at the column's width, before its
    /// max-width, so in a pane wider than that a long message's text wrapped onto fewer lines than it drew, past its row
    /// and over the next messages (#437).
    #[test]
    fn a_long_flat_message_and_its_editor_are_measured_at_the_width_they_are_drawn() {
        let stretch = "d.style().align_self = Some(gpui::AlignItems::Stretch);";
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        let flat = &code[code.find("// The column's width, 760 px at most").unwrap()..];
        let flat = &flat[..flat.find("row,").unwrap()];
        assert!(flat.contains(stretch) && flat.contains(".max_w(px(760.))"));
        assert!(!flat.contains("w_full()"));
        let actions = source(include_str!("actions.rs"));
        let editor = &actions[actions.find("pub fn editor(").unwrap()..];
        let editor = &editor[..editor.find("\n}\n").unwrap()];
        let wrapper = &editor[editor.rfind("    div()").unwrap()..];
        assert!(wrapper.contains(stretch) && wrapper.contains(".max_w(px(760.))") && wrapper.contains(".child(editor)"));
        assert!(!wrapper.contains("w_full()"));
    }

    /// The composer bar starts with a line across the chat, in the theme's line colour, as the source's (`border-t
    /// border-duvet-line`): without it the message box wasn't told apart from the messages above it (#440).
    #[test]
    fn the_message_boxs_bar_has_a_line_over_it() {
        let view = source(include_str!("view.rs"));
        let chat = &view[view.find("pub(crate) fn room_chat(").unwrap()..view.find("/// A conversation's call notice").unwrap()];
        assert!(chat.contains(".relative()\n                    // Under a line across the chat (border-t border-duvet-line), which tells the box from the messages (#440).\n                    .border_t_1()\n                    .border_color(th.c.line)\n                    .flex_none()\n                    .px(px(28.))\n                    .child(gpui::canvas(move |b, _, _| noted.set(b)"));
    }

    /// MessageList's jump to the newest message (#443): shown once the list is 320 px or more above its bottom, or on a
    /// jump's pages, while it has messages; drawn after the rows and what they draw over the rows after them (a row's
    /// bar), so it's above them; a round 40 px floating card with an arrow down and the count of new messages in the
    /// accent's badge. Its click takes a jump's pages to the present, as a message sent from there does, then the list to
    /// its end.
    #[test]
    fn the_jump_to_the_newest_message_shows_above_the_rows_bars() {
        assert_eq!(super::JUMP_BUTTON_FROM, 320.);
        let view = source(include_str!("view.rs"));
        let code = &view[..view.find("mod tests {").unwrap()];
        assert!(code.contains("let jump = (!rows.is_empty() && (more_below || (!following && from_bottom(&list_state) >= px(JUMP_BUTTON_FROM)))).then(|| {"));
        assert!(code.contains(".child(list_el).child(paint_over_rows(over_rows)).child(hover).children(jump).on_scroll_wheel(on_wheel).into_any_element()"));
        // The wheel says which way the reader goes, for the list's window (#865): a delta up is toward older messages.
        assert!(code.contains("v.heading = if y > px(0.) { Heading::Up } else { Heading::Down };"));
        let click = &code[code.find("jump_button(unread_count, &th).on_click(move |_, _, cx| {").unwrap()..];
        let click = &click[..click.find("})\n            });").unwrap()];
        let (present, end, drawn) = (click.find("s.to_present(&room, cx)").unwrap(), click.find("scroll_list(&list, ListScroll::End(true));").unwrap(), click.find("cx.notify()").unwrap());
        assert!(present < end && end < drawn);
        let button = &code[code.find("fn jump_button(").unwrap()..code.find("/// The \"new messages\" line").unwrap()];
        for part in [".right(px(30.))", ".bottom(px(12.))", ".size(px(40.))", ".rounded_full()", ".bg(th.c.card)", ".border_1()", ".border_color(th.c.line)", ".shadow(th.shadow.float.clone())", ".occlude()", "t(\"chat_jump_newest\")", "ui::lucide(\"arrow-down\", 16., th.c.ink)", ".when(count > 0,", "crate::i18n::format_number(count as u64), th.c.accent, th.c.on_accent"] {
            assert!(button.contains(part), "{part}");
        }
        // A message sent from a jump's pages goes to the present the same way.
        let store = source(include_str!("../store/messages.rs"));
        assert!(store.contains("    fn send_room_with(&mut self, room: &str, nonce: String, out: Outgoing, cx: &mut Context<Self>) {\n        // A message sent from a jump's pages takes the list to the room's newest page.\n        self.to_present(room, cx);"));
    }
}
