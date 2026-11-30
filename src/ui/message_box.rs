//! ChatInput's field (lib/message-box.ts): a wrapping, several-line text box over the message's raw text. A user's,
//! a room's and a custom emoji's mention (`<@id>`, `<#id>`, `<:id:>`) shows as its name, a chip the caret steps over
//! whole, while the text keeps the IDs, as the source rebuilds its HTML from the raw text on every input.
//!
//! Enter sends; Shift+Enter puts one line break at the caret. While a suggestions menu is open, Up, Down, Tab, Enter
//! and Escape are the menu's (`MessageBoxEvent::MenuKey`). Arrow Up in an empty box asks to edit the last message.
//! It grows to 132 px, then scrolls; copying puts the names in the plain text and the raw text beside it.
use std::collections::HashMap;
use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardEntry, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, FontWeight, GlobalElementId, Hsla, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ScrollWheelEvent, SharedString, Style, TextAlign, TextRun,
    UTF16Selection, UnderlineStyle, Window, WrappedLine, actions, div, fill, point, prelude::*, px, size,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::{faces, mix_alpha, theme};

actions!(
    message_box,
    [
        Backspace, Delete, Left, Right, Up, Down, SelectLeft, SelectRight, SelectUp, SelectDown, SelectAll, Home, End,
        SelectHome, SelectEnd, TextStart, TextEnd, SelectTextStart, SelectTextEnd, Paste, Cut, Copy, WordLeft, WordRight, SelectWordLeft, SelectWordRight, BackspaceWord, DeleteWord, Submit, Newline, Escape, Tab, Undo,
        Redo, SubmitArea
    ]
);

pub fn bind_keys(cx: &mut App) {
    use crate::ui::text_input::keys;
    let ctx = Some("MessageBox");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, ctx),
        KeyBinding::new("delete", Delete, ctx),
        KeyBinding::new("left", Left, ctx),
        KeyBinding::new("right", Right, ctx),
        KeyBinding::new("up", Up, ctx),
        KeyBinding::new("down", Down, ctx),
        KeyBinding::new("shift-left", SelectLeft, ctx),
        KeyBinding::new("shift-right", SelectRight, ctx),
        KeyBinding::new("shift-up", SelectUp, ctx),
        KeyBinding::new("shift-down", SelectDown, ctx),
        KeyBinding::new("secondary-a", SelectAll, ctx),
        KeyBinding::new("secondary-v", Paste, ctx),
        KeyBinding::new("secondary-c", Copy, ctx),
        KeyBinding::new("secondary-x", Cut, ctx),
        KeyBinding::new(keys::WORD_LEFT, WordLeft, ctx),
        KeyBinding::new(keys::WORD_RIGHT, WordRight, ctx),
        KeyBinding::new(keys::SELECT_WORD_LEFT, SelectWordLeft, ctx),
        KeyBinding::new(keys::SELECT_WORD_RIGHT, SelectWordRight, ctx),
        KeyBinding::new(keys::BACKSPACE_WORD, BackspaceWord, ctx),
        KeyBinding::new(keys::DELETE_WORD, DeleteWord, ctx),
        KeyBinding::new("home", Home, ctx),
        KeyBinding::new("end", End, ctx),
        KeyBinding::new("shift-home", SelectHome, ctx),
        KeyBinding::new("shift-end", SelectEnd, ctx),
        KeyBinding::new(keys::LINE_START, Home, ctx),
        KeyBinding::new(keys::LINE_END, End, ctx),
        KeyBinding::new(keys::SELECT_LINE_START, SelectHome, ctx),
        KeyBinding::new(keys::SELECT_LINE_END, SelectEnd, ctx),
        KeyBinding::new(keys::TEXT_START, TextStart, ctx),
        KeyBinding::new(keys::TEXT_END, TextEnd, ctx),
        KeyBinding::new(keys::SELECT_TEXT_START, SelectTextStart, ctx),
        KeyBinding::new(keys::SELECT_TEXT_END, SelectTextEnd, ctx),
        KeyBinding::new("enter", Submit, ctx),
        KeyBinding::new("shift-enter", Newline, ctx),
        KeyBinding::new("secondary-enter", SubmitArea, ctx),
        KeyBinding::new("escape", Escape, ctx),
        KeyBinding::new("tab", Tab, ctx),
        KeyBinding::new("secondary-z", Undo, ctx),
        KeyBinding::new("secondary-shift-z", Redo, ctx),
        KeyBinding::new("secondary-y", Redo, ctx),
    ]);
}

/// The keys a suggestions menu takes while it's open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKey {
    Up,
    Down,
    Pick,
    Close,
}

pub enum MessageBoxEvent {
    Changed,
    Submitted,
    MenuKey(MenuKey),
    /// Arrow Up in the empty box: edit the user's last message.
    EditLast,
    Escape,
    Focused,
    Blurred,
    /// A paste's pictures, for the draft's files (handlePaste's clipboardData.files).
    Pasted(Vec<crate::store::messages::DraftFile>),
}

/// The names the chips show, by ID: a user or an emoji nobody knows shows its ID's first 8 characters, as the source.
#[derive(Clone, Default, PartialEq)]
pub struct ChipNames {
    pub users: HashMap<String, String>,
    pub rooms: HashMap<String, String>,
    pub emojis: HashMap<String, String>,
    /// A room the user can't view, or one that's gone: `#unknown` in the app's words.
    pub unknown_room: String,
}

/// A piece of the raw text and where it shows: a chip is one step for the caret.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub raw: Range<usize>,
    pub shown: Range<usize>,
    pub chip: bool,
}

/// The text as it shows, and its pieces against the raw text.
pub fn display(raw: &str, names: &ChipNames) -> (String, Vec<Piece>) {
    let mut out = String::new();
    let mut pieces = vec![];
    let mut plain_from = 0;
    let mut i = 0;
    let b = raw.as_bytes();
    while i < b.len() {
        if b[i] == b'<' {
            let rest = &raw[i..];
            let chip = chip_at(rest, names);
            if let Some((len, shown)) = chip {
                if plain_from < i {
                    let s = out.len();
                    out.push_str(&raw[plain_from..i]);
                    pieces.push(Piece { raw: plain_from..i, shown: s..out.len(), chip: false });
                }
                let s = out.len();
                out.push_str(&shown);
                pieces.push(Piece { raw: i..i + len, shown: s..out.len(), chip: true });
                i += len;
                plain_from = i;
                continue;
            }
        }
        i += 1;
    }
    if plain_from < raw.len() {
        let s = out.len();
        out.push_str(&raw[plain_from..]);
        pieces.push(Piece { raw: plain_from..raw.len(), shown: s..out.len(), chip: false });
    }
    (out, pieces)
}

fn chip_at(rest: &str, names: &ChipNames) -> Option<(usize, String)> {
    let id_after = |prefix: &str, suffix: &str| -> Option<(usize, String)> {
        let body = rest.strip_prefix(prefix)?;
        let id = body.get(..36)?;
        if !crate::common::is_uuid(id) || !body[36..].starts_with(suffix) {
            return None;
        }
        Some((prefix.len() + 36 + suffix.len(), id.to_string()))
    };
    if let Some((len, id)) = id_after("<@", ">") {
        return Some((len, format!("@{}", names.users.get(&id).cloned().unwrap_or_else(|| id[..8].to_string()))));
    }
    if let Some((len, id)) = id_after("<#", ">") {
        return Some((len, format!("#{}", names.rooms.get(&id).cloned().unwrap_or_else(|| names.unknown_room.clone()))));
    }
    if let Some((len, id)) = id_after("<:", ":>") {
        return Some((len, format!(":{}:", names.emojis.get(&id).cloned().unwrap_or_else(|| id[..8].to_string()))));
    }
    None
}

/// A raw offset's place in the shown text: a chip's inside goes to its nearer end.
pub fn shown_of(pieces: &[Piece], raw: usize) -> usize {
    for p in pieces {
        if raw <= p.raw.end {
            let at = raw.max(p.raw.start);
            if p.chip && at != p.raw.start && at != p.raw.end {
                return if at - p.raw.start <= p.raw.end - at { p.shown.start } else { p.shown.end };
            }
            return if p.chip && at == p.raw.end { p.shown.end } else { p.shown.start + (at - p.raw.start) };
        }
    }
    pieces.last().map(|p| p.shown.end).unwrap_or(0)
}

/// A shown offset's place in the raw text: a chip's inside goes to its nearer end.
pub fn raw_of(pieces: &[Piece], shown: usize) -> usize {
    for p in pieces {
        if shown <= p.shown.end {
            if shown <= p.shown.start {
                return p.raw.start;
            }
            if p.chip {
                return if shown - p.shown.start <= p.shown.end - shown { p.raw.start } else { p.raw.end };
            }
            return p.raw.start + (shown - p.shown.start);
        }
    }
    pieces.last().map(|p| p.raw.end).unwrap_or(0)
}

struct Layout {
    lines: Vec<WrappedLine>,
    /// Each paragraph's start in the shown text.
    starts: Vec<usize>,
    line_height: Pixels,
}

impl Layout {
    /// The paragraph a shown offset is in, and its offset there.
    fn locate(&self, shown: usize) -> (usize, usize) {
        let mut i = 0;
        while i + 1 < self.starts.len() && self.starts[i + 1] <= shown {
            i += 1;
        }
        (i, shown - self.starts[i])
    }

    fn line_top(&self, para: usize) -> Pixels {
        self.lines[..para].iter().map(|l| l.size(self.line_height).height).fold(px(0.), |a, b| a + b)
    }

    /// Where a shown offset's caret stands, from the text's top left.
    fn position(&self, shown: usize) -> Point<Pixels> {
        let (para, at) = self.locate(shown);
        let top = self.line_top(para);
        let p = self.lines[para].position_for_index(at, self.line_height).unwrap_or(point(px(0.), px(0.)));
        point(p.x, top + p.y)
    }

    /// The shown offset closest to a point from the text's top left.
    fn index_at(&self, p: Point<Pixels>) -> usize {
        let mut top = px(0.);
        for (i, line) in self.lines.iter().enumerate() {
            let h = line.size(self.line_height).height;
            if p.y < top + h || i + 1 == self.lines.len() {
                let local = point(p.x.max(px(0.)), (p.y - top).max(px(0.)).min(h - px(1.)));
                let at = match line.closest_index_for_position(local, self.line_height) {
                    Ok(ix) | Err(ix) => ix,
                };
                return self.starts[i] + at.min(line.len());
            }
            top += h;
        }
        0
    }

    fn height(&self) -> Pixels {
        self.lines.iter().map(|l| l.size(self.line_height).height).fold(px(0.), |a, b| a + b)
    }
}

pub struct MessageBox {
    focus_handle: FocusHandle,
    content: String,
    placeholder: SharedString,
    names: ChipNames,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    layout: Option<Layout>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    /// Whether a suggestions menu takes Up, Down, Tab, Enter and Escape.
    pub menu_open: bool,
    /// The steps undo goes back through: the text and the selection before each.
    undo: Vec<(String, Range<usize>)>,
    redo: Vec<(String, Range<usize>)>,
    /// The column Up and Down keep through short lines.
    goal_x: Option<Pixels>,
    scroll_y: Pixels,
    autoscroll: bool,
    was_focused: bool,
    max_height: Pixels,
    /// A textarea's keys: Enter puts a line break, Ctrl/Cmd+Enter submits (BanDialog's reason).
    pub area: bool,
}

impl EventEmitter<MessageBoxEvent> for MessageBox {}

impl MessageBox {
    pub fn new(cx: &mut Context<Self>, placeholder: impl Into<SharedString>) -> Self {
        MessageBox {
            focus_handle: cx.focus_handle(),
            content: String::new(),
            placeholder: placeholder.into(),
            names: ChipNames::default(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            layout: None,
            last_bounds: None,
            is_selecting: false,
            menu_open: false,
            undo: vec![],
            redo: vec![],
            goal_x: None,
            scroll_y: px(0.),
            autoscroll: false,
            was_focused: false,
            max_height: px(132.),
            area: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    /// The raw text before the caret, which the suggestions read.
    pub fn before_caret(&self) -> &str {
        &self.content[..self.cursor_offset().min(self.content.len())]
    }

    pub fn caret(&self) -> usize {
        self.cursor_offset()
    }

    /// Sets the text with the caret at its end; the undo stack starts over from it (a sent message, a draft).
    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.content = text.into();
        let end = self.content.len();
        self.selected_range = end..end;
        self.undo.clear();
        self.redo.clear();
        self.autoscroll = true;
        cx.emit(MessageBoxEvent::Changed);
        cx.notify();
    }

    /// Replaces a raw range (a suggestion's query) with text, the caret after it, as one undo step.
    pub fn replace_range(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        self.push_undo();
        let range = range.start.min(self.content.len())..range.end.min(self.content.len());
        self.content.replace_range(range.clone(), text);
        let at = range.start + text.len();
        self.selected_range = at..at;
        self.autoscroll = true;
        cx.emit(MessageBoxEvent::Changed);
        cx.notify();
    }

    /// Inserts text at the caret, over the selection, as one undo step (an emoji from the picker).
    /// addAtEnd: `text` after the box's text, the caret after it (a member's Mention, a quote).
    pub fn insert_at_end(&mut self, text: &str, cx: &mut Context<Self>) {
        let end = self.content.len();
        self.replace_range(end..end, text, cx);
    }

    pub fn insert(&mut self, text: &str, cx: &mut Context<Self>) {
        let r = self.selected_range.clone();
        self.replace_range(r, text, cx);
    }

    pub fn set_placeholder(&mut self, p: impl Into<SharedString>) {
        self.placeholder = p.into();
    }

    pub fn set_names(&mut self, names: ChipNames, cx: &mut Context<Self>) {
        if self.names != names {
            self.names = names;
            cx.notify();
        }
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }

    fn pieces(&self) -> (String, Vec<Piece>) {
        display(&self.content, &self.names)
    }

    fn push_undo(&mut self) {
        if self.undo.last().is_none_or(|(t, _)| *t != self.content) {
            self.undo.push((self.content.clone(), self.selected_range.clone()));
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
    }

    fn chip_ranges(&self) -> Vec<Range<usize>> {
        self.pieces().1.into_iter().filter(|p| p.chip).map(|p| p.raw).collect()
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        if let Some(c) = self.chip_ranges().into_iter().find(|c| c.end == offset || (c.start < offset && offset < c.end)) {
            return c.start;
        }
        self.content.grapheme_indices(true).rev().find_map(|(i, _)| (i < offset).then_some(i)).unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        if let Some(c) = self.chip_ranges().into_iter().find(|c| c.start == offset || (c.start < offset && offset < c.end)) {
            return c.end;
        }
        self.content.grapheme_indices(true).find_map(|(i, _)| (i > offset).then_some(i)).unwrap_or(self.content.len())
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed { self.selected_range.start } else { self.selected_range.end }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.autoscroll = true;
        cx.notify()
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.autoscroll = true;
        cx.notify()
    }

    /// The raw offset a visual line up or down, keeping the goal column; None past the first or last line.
    fn vertical(&mut self, down: bool) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        let (_, pieces) = self.pieces();
        let shown = shown_of(&pieces, self.cursor_offset());
        let p = layout.position(shown);
        let x = *self.goal_x.get_or_insert(p.x);
        let y = if down { p.y + layout.line_height * 1.5 } else { p.y - layout.line_height * 0.5 };
        if y < px(0.) || y >= layout.height() {
            return None;
        }
        Some(raw_of(&pieces, layout.index_at(point(x, y))))
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx)
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), cx);
        } else {
            self.move_to(self.selected_range.end, cx)
        }
    }

    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        if self.menu_open {
            cx.emit(MessageBoxEvent::MenuKey(MenuKey::Up));
            return;
        }
        if self.content.is_empty() {
            cx.emit(MessageBoxEvent::EditLast);
            return;
        }
        let to = self.vertical(false).unwrap_or(0);
        self.selected_range = to..to;
        self.autoscroll = true;
        cx.notify();
    }

    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        if self.menu_open {
            cx.emit(MessageBoxEvent::MenuKey(MenuKey::Down));
            return;
        }
        let to = self.vertical(true).unwrap_or(self.content.len());
        self.selected_range = to..to;
        self.autoscroll = true;
        cx.notify();
    }

    fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.vertical(false).unwrap_or(0);
        self.select_to(to, cx);
    }

    fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.vertical(true).unwrap_or(self.content.len());
        self.select_to(to, cx);
    }

    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(crate::ui::text_input::word_start_before(&self.content, self.cursor_offset()), cx);
    }

    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(crate::ui::text_input::word_end_after(&self.content, self.cursor_offset()), cx);
    }

    /// Ctrl+Shift+← and →: the selection grows (or shrinks) to the word's start or end, as a browser field's.
    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(crate::ui::text_input::word_start_before(&self.content, self.cursor_offset()), cx);
    }

    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(crate::ui::text_input::word_end_after(&self.content, self.cursor_offset()), cx);
    }

    fn backspace_word(&mut self, _: &BackspaceWord, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let at = self.cursor_offset();
            let to = self.content.unicode_word_indices().rev().find(|(i, _)| *i < at).map(|(i, _)| i).unwrap_or(0);
            self.select_to(to, cx);
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx)
    }

    /// The start or end of the caret's paragraph.
    fn line_edge(&self, end: bool) -> usize {
        let at = self.cursor_offset();
        if end {
            self.content[at..].find('\n').map(|i| at + i).unwrap_or(self.content.len())
        } else {
            self.content[..at].rfind('\n').map(|i| i + 1).unwrap_or(0)
        }
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_edge(false), cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_edge(true), cx);
    }

    fn select_home(&mut self, _: &SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.line_edge(false), cx);
    }

    fn select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.line_edge(true), cx);
    }

    /// Ctrl+Home and End (Cmd+↑ and ↓ on macOS): the text's start or end; with Shift, the selection to it.
    fn text_start(&mut self, _: &TextStart, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn text_end(&mut self, _: &TextEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn select_text_start(&mut self, _: &SelectTextStart, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, cx);
    }

    fn select_text_end(&mut self, _: &SelectTextEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.content.len(), cx);
    }

    /// Ctrl+Delete (Option+Delete on macOS): the selection, or up to the end of the word after the caret.
    fn delete_word(&mut self, _: &DeleteWord, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(crate::ui::text_input::word_end_after(&self.content, self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn submit_area(&mut self, _: &SubmitArea, _: &mut Window, cx: &mut Context<Self>) {
        if self.area && self.marked_range.is_none() {
            cx.emit(MessageBoxEvent::Submitted);
        }
    }

    fn submit(&mut self, _: &Submit, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked_range.is_some() {
            return;
        }
        if self.area {
            self.newline(&Newline, window, cx);
            return;
        }
        cx.emit(if self.menu_open { MessageBoxEvent::MenuKey(MenuKey::Pick) } else { MessageBoxEvent::Submitted });
    }

    fn tab(&mut self, _: &Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu_open {
            cx.emit(MessageBoxEvent::MenuKey(MenuKey::Pick));
        } else {
            window.focus_next();
        }
    }

    /// Shift+Enter: one line break at the caret, over the selection; with a menu open it also closes it.
    fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu_open {
            cx.emit(MessageBoxEvent::MenuKey(MenuKey::Close));
        }
        self.replace_text_in_range(None, "\n", window, cx);
    }

    fn escape(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(if self.menu_open { MessageBoxEvent::MenuKey(MenuKey::Close) } else { MessageBoxEvent::Escape });
    }

    fn undo_step(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((text, sel)) = self.undo.pop() {
            self.redo.push((std::mem::replace(&mut self.content, text), self.selected_range.clone()));
            self.selected_range = sel.start.min(self.content.len())..sel.end.min(self.content.len());
            self.autoscroll = true;
            cx.emit(MessageBoxEvent::Changed);
            cx.notify();
        }
    }

    fn redo_step(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((text, sel)) = self.redo.pop() {
            self.undo.push((std::mem::replace(&mut self.content, text), self.selected_range.clone()));
            self.selected_range = sel.start.min(self.content.len())..sel.end.min(self.content.len());
            self.autoscroll = true;
            cx.emit(MessageBoxEvent::Changed);
            cx.notify();
        }
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.previous_boundary(self.cursor_offset()), cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()), cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(layout)) = (self.last_bounds.as_ref(), self.layout.as_ref()) else { return 0 };
        let local = point(position.x - bounds.left(), position.y - bounds.top() + self.scroll_y);
        raw_of(&self.pieces().1, layout.index_at(local))
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle);
        self.goal_x = None;
        self.is_selecting = true;
        let at = self.index_for_mouse_position(event.position);
        if event.modifiers.shift {
            self.select_to(at, cx);
        } else if event.click_count >= 2 {
            // A double click takes the word under it.
            let (s, e) = self.content.unicode_word_indices().map(|(i, w)| (i, i + w.len())).find(|(s, e)| *s <= at && at <= *e).unwrap_or((at, at));
            self.selected_range = s..e;
            self.selection_reversed = false;
            cx.notify();
        } else {
            self.move_to(at, cx)
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        }
    }

    fn on_scroll(&mut self, event: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(layout) = self.layout.as_ref() else { return };
        let overflow = (layout.height() - self.max_height).max(px(0.));
        if overflow > px(0.) {
            let dy = event.delta.pixel_delta(layout.line_height).y;
            self.scroll_y = (self.scroll_y - dy).max(px(0.)).min(overflow);
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// handlePaste: the raw text a copy from a box left beside its plain text, else the plain text.
    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let item = cx.read_from_clipboard();
        // Its pictures go to the draft's files; on Windows a bitmap GPUI doesn't read too.
        let mut images = item.as_ref().map(crate::ui::clipboard_image::pasted_images).unwrap_or_default();
        #[cfg(windows)]
        if images.is_empty() && item.as_ref().is_none_or(|i| i.text().is_none()) {
            images.extend(crate::ui::clipboard_image::windows_bitmap());
        }
        if !images.is_empty() {
            cx.emit(MessageBoxEvent::Pasted(images));
        }
        // Files copied in a file manager: their list on Windows, a text of `file://` URIs elsewhere, which then isn't
        // pasted as text. They're read off this thread.
        #[cfg(windows)]
        let copied = crate::ui::clipboard_image::windows_files();
        #[cfg(not(windows))]
        let copied = item.as_ref().and_then(|i| i.text()).and_then(|t| crate::ui::clipboard_image::uri_list_paths(&t)).unwrap_or_default();
        #[cfg(not(windows))]
        let files_named = !copied.is_empty();
        if !copied.is_empty() {
            cx.spawn(async move |this, cx| {
                use gpui::AppContext as _;
                let files = cx.background_spawn(async move { crate::ui::clipboard_image::read_files(copied) }).await;
                if !files.is_empty() {
                    let _ = this.update(cx, |_, cx| cx.emit(MessageBoxEvent::Pasted(files)));
                }
            })
            .detach();
        }
        #[cfg(not(windows))]
        if files_named {
            return;
        }
        let Some(item) = item else { return };
        let mut text = None;
        for e in item.entries() {
            if let ClipboardEntry::String(s) = e {
                text = Some(s.metadata_json::<String>().unwrap_or_else(|| s.text().to_string()));
                break;
            }
        }
        if let Some(text) = text {
            self.replace_text_in_range(None, &text.replace("\r\n", "\n"), window, cx);
        }
    }

    /// handleCopy: the names in the plain text, the raw text beside it.
    fn copy_item(&self) -> Option<ClipboardItem> {
        if self.selected_range.is_empty() {
            return None;
        }
        let raw = self.content[self.selected_range.clone()].to_string();
        let shown = display(&raw, &self.names).0;
        Some(ClipboardItem::new_string_with_json_metadata(shown, raw))
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = self.copy_item() {
            cx.write_to_clipboard(item);
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = self.copy_item() {
            cx.write_to_clipboard(item);
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let (mut utf8, mut utf16) = (0, 0);
        for ch in self.content.chars() {
            if utf16 >= offset {
                break;
            }
            utf16 += ch.len_utf16();
            utf8 += ch.len_utf8();
        }
        utf8
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let (mut utf16, mut utf8) = (0, 0);
        for ch in self.content.chars() {
            if utf8 >= offset {
                break;
            }
            utf8 += ch.len_utf8();
            utf16 += ch.len_utf16();
        }
        utf16
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(r.start)..self.offset_to_utf16(r.end)
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(r.start)..self.offset_from_utf16(r.end)
    }

    /// A range widened over any chip it cuts into, so an edit never leaves half an ID.
    fn whole_chips(&self, r: Range<usize>) -> Range<usize> {
        let mut r = r;
        for c in self.chip_ranges() {
            if c.start < r.start && r.start < c.end {
                r.start = c.start;
            }
            if c.start < r.end && r.end < c.end {
                r.end = c.end;
            }
        }
        r
    }
}

impl EntityInputHandler for MessageBox {
    fn text_for_range(&mut self, range_utf16: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selected_range), reversed: self.selection_reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(&mut self, range_utf16: Option<Range<usize>>, new_text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let range = range_utf16.as_ref().map(|r| self.range_from_utf16(r)).or(self.marked_range.clone()).unwrap_or(self.selected_range.clone());
        let range = self.whole_chips(range);
        // Typing one character more joins the step before; anything else (a paste, a deletion of a selection, a line
        // break) is a step of its own.
        let joins = self.marked_range.is_some() || (new_text.chars().count() == 1 && new_text != "\n" && range.is_empty());
        if !joins || self.undo.is_empty() {
            self.push_undo();
        } else {
            self.redo.clear();
        }
        self.content.replace_range(range.clone(), new_text);
        let at = range.start + new_text.len();
        self.selected_range = at..at;
        self.selection_reversed = false;
        self.marked_range = None;
        self.goal_x = None;
        self.autoscroll = true;
        cx.emit(MessageBoxEvent::Changed);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(&mut self, range_utf16: Option<Range<usize>>, new_text: &str, new_sel: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
        let range = range_utf16.as_ref().map(|r| self.range_from_utf16(r)).or(self.marked_range.clone()).unwrap_or(self.selected_range.clone());
        self.content.replace_range(range.clone(), new_text);
        self.marked_range = (!new_text.is_empty()).then(|| range.start..range.start + new_text.len());
        self.selected_range = new_sel
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .map(|n| n.start + range.start..n.end + range.start)
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.autoscroll = true;
        cx.emit(MessageBoxEvent::Changed);
        cx.notify();
    }

    fn bounds_for_range(&mut self, range_utf16: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let pieces = self.pieces().1;
        let range = self.range_from_utf16(&range_utf16);
        let a = layout.position(shown_of(&pieces, range.start));
        let b = layout.position(shown_of(&pieces, range.end));
        let top = bounds.top() - self.scroll_y;
        Some(Bounds::from_corners(point(bounds.left() + a.x, top + a.y), point(bounds.left() + b.x, top + b.y + layout.line_height)))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let bounds = self.last_bounds?;
        let layout = self.layout.as_ref()?;
        let local = point(p.x - bounds.left(), p.y - bounds.top() + self.scroll_y);
        Some(self.offset_to_utf16(raw_of(&self.pieces().1, layout.index_at(local))))
    }
}

/// The runs of the shown text: chips in the accent's ink on its tint, emoji in Twemoji, an IME's text underlined.
fn runs_for(shown: &str, pieces: &[Piece], marked: Option<Range<usize>>, base: &gpui::TextStyle, chip_ink: Hsla, chip_bg: Hsla) -> Vec<TextRun> {
    let font = base.font();
    let mut runs: Vec<TextRun> = vec![];
    // An emoji is its Twemoji glyph, which sets its width and the caret's places, drawn transparent under its picture
    // (painted over it, BoxElement::paint); one whose picture didn't load shows the glyph.
    let mut push = |len: usize, chip: bool, emoji: Option<bool>, underline: bool| {
        if len == 0 {
            return;
        }
        let mut f = font.clone();
        if emoji.is_some() {
            f.family = faces::EMOJI.into();
        }
        if chip {
            f.weight = FontWeight::MEDIUM;
        }
        runs.push(TextRun {
            len,
            font: f,
            color: if chip { chip_ink } else if emoji == Some(true) { gpui::transparent_black() } else { base.color },
            background_color: chip.then_some(chip_bg),
            underline: underline.then_some(UnderlineStyle { color: Some(base.color), thickness: px(1.), wavy: false }),
            strikethrough: None,
        });
    };
    for p in pieces {
        let text = &shown[p.shown.clone()];
        let mut at = p.shown.start;
        for (r, is_emoji) in crate::ui::twemoji::emoji_graphemes(text) {
            let piece = &text[r];
            let emoji = is_emoji.then(|| !p.chip && !crate::ui::twemoji::failed(&crate::ui::twemoji::twemoji_url(piece, false)));
            // An IME's composition is underlined: split the piece where it starts and ends.
            let end = at + piece.len();
            let mut cuts = vec![at, end];
            if let Some(m) = marked.as_ref() {
                for c in [m.start, m.end] {
                    if at < c && c < end {
                        cuts.push(c);
                    }
                }
            }
            cuts.sort_unstable();
            for w in cuts.windows(2) {
                let underline = marked.as_ref().is_some_and(|m| m.start <= w[0] && w[1] <= m.end);
                push(w[1] - w[0], p.chip, emoji, underline);
            }
            at = end;
        }
    }
    runs
}

struct BoxElement {
    input: Entity<MessageBox>,
}

struct Prepaint {
    layout: Option<Layout>,
    /// Each emoji's picture: its glyph's place from the text's top left, its width, and its Twemoji URL.
    emojis: Vec<(Point<Pixels>, Pixels, String)>,
    cursor: Option<PaintQuad>,
    selections: Vec<PaintQuad>,
    placeholder: Option<gpui::ShapedLine>,
}

impl IntoElement for BoxElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

fn shape(input: &MessageBox, width: Pixels, window: &mut Window, cx: &App) -> (Layout, String, Vec<Piece>) {
    let style = window.text_style();
    let th = theme(cx);
    let (shown, pieces) = input.pieces();
    let marked = input.marked_range.as_ref().map(|r| shown_of(&pieces, r.start)..shown_of(&pieces, r.end));
    let runs = runs_for(&shown, &pieces, marked, &style, th.c.accent_text, th.c.accent_tint);
    let font_size = style.font_size.to_pixels(window.rem_size());
    let line_height = window.line_height();
    let lines: Vec<WrappedLine> = if shown.is_empty() {
        vec![]
    } else {
        window.text_system().shape_text(shown.clone().into(), font_size, &runs, Some(width), None).map(|l| l.into_iter().collect()).unwrap_or_default()
    };
    let (lines, starts) = if lines.is_empty() {
        // An empty box still has its one line, for the caret.
        let empty = window.text_system().shape_text(" ".into(), font_size, &[TextRun { len: 1, font: style.font(), color: style.color, background_color: None, underline: None, strikethrough: None }], Some(width), None).map(|l| l.into_iter().map(|mut w| { w.text = "".into(); w }).collect()).unwrap_or_default();
        (empty, vec![0])
    } else {
        let mut starts = vec![];
        let mut at = 0;
        for l in &lines {
            starts.push(at);
            at += l.len() + 1;
        }
        (lines, starts)
    };
    (Layout { lines, starts, line_height }, shown, pieces)
}

impl Element for BoxElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, _: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = gpui::relative(1.).into();
        let input = self.input.clone();
        let id = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.unwrap_or(match available.width {
                gpui::AvailableSpace::Definite(w) => w,
                _ => px(600.),
            });
            let b = input.read(cx);
            let (layout, _, _) = shape(b, width, window, cx);
            let h = layout.height().min(b.max_height).max(window.line_height());
            size(width, h)
        });
        (id, ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Prepaint {
        let th = theme(cx).clone();
        let input = self.input.read(cx);
        let (layout, shown, pieces) = shape(input, bounds.size.width, window, cx);
        let mut emojis = vec![];
        for p in pieces.iter().filter(|p| !p.chip) {
            for (r, is_emoji) in crate::ui::twemoji::emoji_graphemes(&shown[p.shown.clone()]) {
                let piece = &shown[p.shown.start + r.start..p.shown.start + r.end];
                let url = crate::ui::twemoji::twemoji_url(piece, false);
                if !is_emoji || crate::ui::twemoji::failed(&url) {
                    continue;
                }
                let (a, b) = (layout.position(p.shown.start + r.start), layout.position(p.shown.start + r.end));
                // One that the wrap cut between lines takes its own line's room.
                let width = if b.y == a.y { b.x - a.x } else { layout.line_height };
                emojis.push((a, width, url));
            }
        }
        let caret = shown_of(&pieces, input.cursor_offset());
        let sel = shown_of(&pieces, input.selected_range.start)..shown_of(&pieces, input.selected_range.end);
        // Scroll so the caret shows, once per move.
        let mut scroll = input.scroll_y;
        let overflow = (layout.height() - bounds.size.height).max(px(0.));
        if input.autoscroll {
            let p = layout.position(caret);
            if p.y < scroll {
                scroll = p.y;
            } else if p.y + layout.line_height > scroll + bounds.size.height {
                scroll = p.y + layout.line_height - bounds.size.height;
            }
        }
        scroll = scroll.max(px(0.)).min(overflow);
        let origin = point(bounds.left(), bounds.top() - scroll);
        let mut selections = vec![];
        if !sel.is_empty() {
            // One band per visual line the selection crosses.
            let a = layout.position(sel.start);
            let b = layout.position(sel.end);
            let lh = layout.line_height;
            let mut y = a.y;
            while y <= b.y {
                let x0 = if y == a.y { a.x } else { px(0.) };
                let x1 = if y == b.y { b.x } else { bounds.size.width };
                selections.push(fill(Bounds::from_corners(point(origin.x + x0, origin.y + y), point(origin.x + x1.max(x0 + px(4.)), origin.y + y + lh)), mix_alpha(th.c.accent, 0.35)));
                y += lh;
            }
        }
        let p = layout.position(caret);
        let cursor = sel.is_empty().then(|| fill(Bounds::new(point(origin.x + p.x, origin.y + p.y + px(2.)), size(px(1.5), layout.line_height - px(4.))), th.c.ink));
        let placeholder = input.content.is_empty().then(|| {
            let style = window.text_style();
            let run = TextRun { len: input.placeholder.len(), font: style.font(), color: th.c.ink2, background_color: None, underline: None, strikethrough: None };
            window.text_system().shape_line(input.placeholder.clone(), style.font_size.to_pixels(window.rem_size()), &[run], None)
        });
        let input = self.input.clone();
        input.update(cx, |i, _| {
            i.scroll_y = scroll;
            i.autoscroll = false;
        });
        Prepaint { layout: Some(layout), emojis, cursor, selections, placeholder }
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), prepaint: &mut Prepaint, window: &mut Window, cx: &mut App) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(&focus_handle, ElementInputHandler::new(bounds, self.input.clone()), cx);
        let scroll = self.input.read(cx).scroll_y;
        let Some(layout) = prepaint.layout.take() else { return };
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            for s in prepaint.selections.drain(..) {
                window.paint_quad(s);
            }
            if let Some(ph) = prepaint.placeholder.take() {
                let _ = ph.paint(bounds.origin, layout.line_height, window, cx);
            }
            let mut y = bounds.top() - scroll;
            for line in &layout.lines {
                let o = point(bounds.left(), y);
                let _ = line.paint_background(o, layout.line_height, TextAlign::Left, None, window, cx);
                let _ = line.paint(o, layout.line_height, TextAlign::Left, None, window, cx);
                y += line.size(layout.line_height).height;
            }
            // The emojis' pictures, a square in each glyph's box (1.25 em at most: the source's 1.375 em, in its line).
            for (at, width, url) in prepaint.emojis.drain(..) {
                let side = width.min(layout.line_height);
                let origin = point(bounds.left() + at.x + (width - side) / 2., bounds.top() - scroll + at.y + (layout.line_height - side) / 2.);
                crate::ui::twemoji::paint_picture(&url, Bounds::new(origin, size(side, side)), window, cx);
            }
            if focus_handle.is_focused(window) {
                if let Some(c) = prepaint.cursor.take() {
                    window.paint_quad(c);
                }
            }
        });
        self.input.update(cx, |input, _| {
            input.layout = Some(layout);
            input.last_bounds = Some(bounds);
        });
    }
}

impl Render for MessageBox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        if focused != self.was_focused {
            self.was_focused = focused;
            cx.emit(if focused { MessageBoxEvent::Focused } else { MessageBoxEvent::Blurred });
        }
        div()
            .flex()
            .w_full()
            .key_context("MessageBox")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::backspace_word))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::text_start))
            .on_action(cx.listener(Self::text_end))
            .on_action(cx.listener(Self::select_text_start))
            .on_action(cx.listener(Self::select_text_end))
            .on_action(cx.listener(Self::delete_word))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::submit_area))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(Self::tab))
            .on_action(cx.listener(Self::undo_step))
            .on_action(cx.listener(Self::redo_step))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll_wheel(cx.listener(Self::on_scroll))
            .child(BoxElement { input: cx.entity() })
    }
}

impl Focusable for MessageBox {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chips_show_names_and_map_offsets_to_their_ends() {
        let id = "01920000-0000-7000-8000-00000000b0b0";
        let mut names = ChipNames::default();
        names.users.insert(id.into(), "bob".into());
        let raw = format!("hi <@{id}> there <@01920000-0000-7000-8000-000000000000> <@nope>");
        let (shown, pieces) = display(&raw, &names);
        assert_eq!(shown, "hi @bob there @01920000 <@nope>");
        let chip = pieces.iter().find(|p| p.chip).unwrap();
        assert_eq!(&raw[chip.raw.clone()], format!("<@{id}>"));
        assert_eq!(shown_of(&pieces, 3), 3);
        assert_eq!(shown_of(&pieces, chip.raw.end), 7);
        assert_eq!(raw_of(&pieces, 7), chip.raw.end);
        assert_eq!(raw_of(&pieces, 4), chip.raw.start);
        assert_eq!(raw_of(&pieces, 6), chip.raw.end);
        assert_eq!(raw_of(&pieces, 8), chip.raw.end + 1);
    }
}
