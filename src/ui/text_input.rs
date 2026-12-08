//! A one-line text field: GPUI's own input example (gpui 0.2.2, examples/input.rs) with the app's needs: a password
//! mode that draws bullets, a disabled state, a length cap (`maxlength`), and events for each change and for Enter. Its
//! look (the sunk well, the focus ring) is the caller's: this draws the line, caret and selection. It's a tab stop, as
//! an `<input>` is, but while it's disabled (#338).
use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, GlobalElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine, SharedString, Style, TextRun,
    UTF16Selection, UnderlineStyle, Window, actions, div, fill, point, prelude::*, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::{mix_alpha, theme};

actions!(
    text_input,
    [Backspace, Delete, Left, Right, SelectLeft, SelectRight, SelectAll, Home, End, SelectHome, SelectEnd, Paste, Cut, Copy, Submit, WordLeft, WordRight, SelectWordLeft, SelectWordRight, BackspaceWord, DeleteWord]
);

/// The start of the word before `at` (0 when none): where Ctrl+← goes.
pub fn word_start_before(text: &str, at: usize) -> usize {
    text.unicode_word_indices().rev().find(|(i, _)| *i < at).map(|(i, _)| i).unwrap_or(0)
}

/// The end of the word after `at` (the text's end when none): where Ctrl+→ goes.
pub fn word_end_after(text: &str, at: usize) -> usize {
    text.unicode_word_indices().map(|(i, w)| i + w.len()).find(|e| *e > at).unwrap_or(text.len())
}

/// The caret's width, which the line's end leaves room for.
const CARET_WIDTH: Pixels = px(1.5);

/// How far the line is scrolled to the left, as an `<input>` scrolls its text: while focused, from where it was, just
/// enough to bring the caret into view, and never past the line's end, so a text made shorter fills the field again;
/// unfocused, back at its start, where a browser puts it on blur.
fn line_scroll(offset: Pixels, caret_x: Pixels, line_width: Pixels, width: Pixels, focused: bool) -> Pixels {
    if !focused {
        return px(0.);
    }
    let offset = if caret_x < offset {
        caret_x
    } else if caret_x + CARET_WIDTH > offset + width {
        caret_x + CARET_WIDTH - width
    } else {
        offset
    };
    offset.min(line_width + CARET_WIDTH - width).max(px(0.))
}

pub fn bind_keys(cx: &mut App) {
    let ctx = Some("TextInput");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, ctx),
        KeyBinding::new("delete", Delete, ctx),
        KeyBinding::new("left", Left, ctx),
        KeyBinding::new("right", Right, ctx),
        KeyBinding::new("shift-left", SelectLeft, ctx),
        KeyBinding::new("shift-right", SelectRight, ctx),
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
        KeyBinding::new("enter", Submit, ctx),
    ]);
}

/// The keys of a browser's text field, by platform: on macOS words move with Option and a line's ends are Cmd+← and
/// →, the text's Cmd+↑ and ↓; elsewhere words move with Ctrl, and the text's ends are Ctrl+Home and End.
pub mod keys {
    #[cfg(target_os = "macos")]
    mod platform {
        pub const WORD_LEFT: &str = "alt-left";
        pub const WORD_RIGHT: &str = "alt-right";
        pub const SELECT_WORD_LEFT: &str = "alt-shift-left";
        pub const SELECT_WORD_RIGHT: &str = "alt-shift-right";
        pub const BACKSPACE_WORD: &str = "alt-backspace";
        pub const DELETE_WORD: &str = "alt-delete";
        pub const LINE_START: &str = "cmd-left";
        pub const LINE_END: &str = "cmd-right";
        pub const SELECT_LINE_START: &str = "cmd-shift-left";
        pub const SELECT_LINE_END: &str = "cmd-shift-right";
        pub const TEXT_START: &str = "cmd-up";
        pub const TEXT_END: &str = "cmd-down";
        pub const SELECT_TEXT_START: &str = "cmd-shift-up";
        pub const SELECT_TEXT_END: &str = "cmd-shift-down";
    }
    #[cfg(not(target_os = "macos"))]
    mod platform {
        pub const WORD_LEFT: &str = "ctrl-left";
        pub const WORD_RIGHT: &str = "ctrl-right";
        pub const SELECT_WORD_LEFT: &str = "ctrl-shift-left";
        pub const SELECT_WORD_RIGHT: &str = "ctrl-shift-right";
        pub const BACKSPACE_WORD: &str = "ctrl-backspace";
        pub const DELETE_WORD: &str = "ctrl-delete";
        // A line's ends are Home and End, which every binding list has already; these repeat them.
        pub const LINE_START: &str = "home";
        pub const LINE_END: &str = "end";
        pub const SELECT_LINE_START: &str = "shift-home";
        pub const SELECT_LINE_END: &str = "shift-end";
        pub const TEXT_START: &str = "ctrl-home";
        pub const TEXT_END: &str = "ctrl-end";
        pub const SELECT_TEXT_START: &str = "ctrl-shift-home";
        pub const SELECT_TEXT_END: &str = "ctrl-shift-end";
    }
    pub use platform::*;
}

pub enum InputEvent {
    Changed,
    Submitted,
    Focused,
    Blurred,
}

pub struct TextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    /// How far the line is scrolled to the left, as last painted (line_scroll).
    scroll_x: Pixels,
    is_selecting: bool,
    masked: bool,
    disabled: bool,
    max_len: Option<usize>,
    was_focused: bool,
    /// The message search's box: each `key:value` filter as a label on the secondary fill, its key in ink2.
    pub filter_marks: bool,
}

impl EventEmitter<InputEvent> for TextInput {}

impl TextInput {
    pub fn new(cx: &mut Context<Self>, placeholder: impl Into<SharedString>) -> Self {
        TextInput {
            focus_handle: cx.focus_handle().tab_stop(true),
            content: "".into(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            scroll_x: px(0.),
            is_selecting: false,
            masked: false,
            disabled: false,
            max_len: None,
            was_focused: false,
            filter_marks: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    pub fn set_text(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.content = text.into();
        let end = self.content.len();
        self.selected_range = end..end;
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    /// Where the caret is, in bytes of the text.
    pub fn caret(&self) -> usize {
        self.cursor_offset()
    }

    /// Sets the text with the caret at `caret` (a suggestion put in place of a word).
    pub fn set_text_at(&mut self, text: impl Into<SharedString>, caret: usize, cx: &mut Context<Self>) {
        self.content = text.into();
        let at = caret.min(self.content.len());
        self.selected_range = at..at;
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    pub fn set_placeholder(&mut self, p: impl Into<SharedString>) {
        self.placeholder = p.into();
    }

    pub fn set_masked(&mut self, masked: bool, cx: &mut Context<Self>) {
        self.masked = masked;
        cx.notify();
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if self.disabled != disabled {
            self.disabled = disabled;
            // Tab passes a disabled field by, as it passes a disabled <input>.
            self.focus_handle = self.focus_handle.clone().tab_stop(!disabled);
            cx.notify();
        }
    }

    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    pub fn set_max_len(&mut self, max: usize) {
        self.max_len = Some(max);
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }

    fn display(&self) -> SharedString {
        if self.masked {
            "•".repeat(self.content.graphemes(true).count()).into()
        } else {
            self.content.clone()
        }
    }

    /// The display text's byte offset for a content offset (the bullet is 3 bytes, a grapheme any number).
    fn display_offset(&self, offset: usize) -> usize {
        if !self.masked {
            return offset;
        }
        self.content[..offset.min(self.content.len())].graphemes(true).count() * '•'.len_utf8()
    }

    fn content_offset(&self, display: usize) -> usize {
        if !self.masked {
            return display;
        }
        let n = display / '•'.len_utf8();
        self.content.grapheme_indices(true).nth(n).map(|(i, _)| i).unwrap_or(self.content.len())
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx)
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), cx);
        } else {
            self.move_to(self.selected_range.end, cx)
        }
    }

    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(word_start_before(&self.content, self.cursor_offset()), cx);
    }

    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(word_end_after(&self.content, self.cursor_offset()), cx);
    }

    /// Ctrl+Shift+← and →: the selection grows (or shrinks) to the word's start or end, as a browser field's.
    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(word_start_before(&self.content, self.cursor_offset()), cx);
    }

    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(word_end_after(&self.content, self.cursor_offset()), cx);
    }

    fn backspace_word(&mut self, _: &BackspaceWord, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let at = self.cursor_offset();
            let to = self.content.unicode_word_indices().rev().find(|(i, _)| *i < at).map(|(i, _)| i).unwrap_or(0);
            self.select_to(to, cx);
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    /// Ctrl+Delete (Option+Delete on macOS): the selection, or up to the end of the word after the caret.
    fn delete_word(&mut self, _: &DeleteWord, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(word_end_after(&self.content, self.cursor_offset()), cx);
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
        self.select_everything(cx);
    }

    /// Selects the whole text, as a prompt does with a name there is to change, so typing replaces it.
    pub fn select_everything(&mut self, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx)
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    /// Shift+Home and End: the selection from where it started to the line's start or end.
    fn select_home(&mut self, _: &SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.content.len(), cx);
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(InputEvent::Submitted);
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

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        window.focus(&self.focus_handle);
        self.is_selecting = true;
        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), cx)
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text.replace('\n', " "), window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        // A password is never copied out of its field, as a browser's isn't.
        if !self.selected_range.is_empty() && !self.masked {
            cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected_range.clone()].to_string()));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() && !self.masked {
            cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected_range.clone()].to_string()));
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        cx.notify()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed { self.selected_range.start } else { self.selected_range.end }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref()) else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        self.content_offset(line.closest_index_for_x(position.x - bounds.left() + self.scroll_x))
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
        cx.notify()
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }
        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;
        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }
        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).rev().find_map(|(idx, _)| (idx < offset).then_some(idx)).unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }

    /// The text with `new_text` in `range`, cut to `max_len` characters as a browser's `maxlength` cuts what's typed.
    fn spliced(&self, range: &Range<usize>, new_text: &str) -> (String, usize) {
        let mut insert = new_text.to_string();
        if let Some(max) = self.max_len {
            let kept = self.content[..range.start].chars().count() + self.content[range.end..].chars().count();
            let room = max.saturating_sub(kept);
            insert = insert.chars().take(room).collect();
        }
        let len = insert.len();
        (self.content[0..range.start].to_owned() + &insert + &self.content[range.end..], len)
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _window: &mut Window, _cx: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selected_range), reversed: self.selection_reversed })
    }

    fn marked_text_range(&self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.disabled {
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let (text, len) = self.spliced(&range, new_text);
        self.content = text.into();
        self.selected_range = range.start + len..range.start + len;
        self.marked_range.take();
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.disabled {
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let (text, len) = self.spliced(&range, new_text);
        self.content = text.into();
        self.marked_range = if len > 0 { Some(range.start..range.start + len) } else { None };
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .map(|new_range| new_range.start + range.start..new_range.end + range.start)
            .unwrap_or_else(|| range.start + len..range.start + len);
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        let left = bounds.left() - self.scroll_x;
        Some(Bounds::from_corners(
            point(left + last_layout.x_for_index(self.display_offset(range.start)), bounds.top()),
            point(left + last_layout.x_for_index(self.display_offset(range.end)), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;
        let last_layout = self.last_layout.as_ref()?;
        let utf8_index = last_layout.index_for_x(line_point.x + self.scroll_x)?;
        Some(self.offset_to_utf16(self.content_offset(utf8_index)))
    }
}

/// FILTER_KEY: a search's `from:`, `in:`, `has:`… and their values as labels, the rest as it is.
pub fn filter_runs(text: &str, base: &TextRun, key_ink: gpui::Hsla, fill: gpui::Hsla) -> Vec<TextRun> {
    const KEYS: [&str; 8] = ["from:", "mentions:", "in:", "has:", "pinned:", "before:", "after:", "during:"];
    let mut runs = vec![];
    let mut push = |len: usize, color: gpui::Hsla, bg: Option<gpui::Hsla>| {
        if len > 0 {
            runs.push(TextRun { len, color, background_color: bg, ..base.clone() });
        }
    };
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let ws = rest.find(|c: char| !c.is_whitespace()).unwrap_or(rest.len());
        push(ws, base.color, None);
        at += ws;
        let word = &text[at..];
        let len = word.find(char::is_whitespace).unwrap_or(word.len());
        if len == 0 {
            break;
        }
        let lower = word[..len].to_lowercase();
        match KEYS.iter().find(|k| lower.starts_with(*k)) {
            Some(k) => {
                push(k.len(), key_ink, Some(fill));
                push(len - k.len(), base.color, Some(fill));
            }
            None => push(len, base.color, None),
        }
        at += len;
    }
    runs
}

struct TextElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
    scroll: Pixels,
}

impl IntoElement for TextElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let palette = theme(cx).c;
        let input = self.input.read(cx);
        let content = input.display();
        let selected_range = input.display_offset(input.selected_range.start)..input.display_offset(input.selected_range.end);
        let cursor = input.display_offset(input.cursor_offset());
        let marked = input
            .marked_range
            .as_ref()
            .map(|r| input.display_offset(r.start)..input.display_offset(r.end));
        let style = window.text_style();

        let (display_text, text_color) = if content.is_empty() {
            (input.placeholder.clone(), mix_alpha(palette.ink2, 0.7))
        } else {
            (content, style.color)
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = if input.filter_marks && !input.content.is_empty() && marked.is_none() {
            filter_runs(&display_text, &run, palette.ink2, palette.secondary_fill)
        } else if let Some(marked_range) = marked.filter(|_| !input.content.is_empty()) {
            vec![
                TextRun { len: marked_range.start, ..run.clone() },
                TextRun {
                    len: marked_range.end - marked_range.start,
                    underline: Some(UnderlineStyle { color: Some(run.color), thickness: px(1.0), wavy: false }),
                    ..run.clone()
                },
                TextRun { len: display_text.len() - marked_range.end, ..run },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect()
        } else {
            vec![run]
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window.text_system().shape_line(display_text, font_size, &runs, None);

        let cursor_pos = if input.content.is_empty() { px(0.) } else { line.x_for_index(cursor) };
        // The line scrolls sideways to keep the caret in view, and the caret and the selection go with it.
        let scroll = line_scroll(input.scroll_x, cursor_pos, line.width, bounds.size.width, input.focus_handle.is_focused(window));
        let left = bounds.left() - scroll;
        let (selection, cursor) = if selected_range.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(point(left + cursor_pos, bounds.top()), size(CARET_WIDTH, bounds.bottom() - bounds.top())),
                    palette.ink,
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(left + line.x_for_index(selected_range.start), bounds.top()),
                        point(left + line.x_for_index(selected_range.end), bounds.bottom()),
                    ),
                    mix_alpha(palette.accent, 0.35),
                )),
                None,
            )
        };
        PrepaintState { line: Some(line), cursor, selection, scroll }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(&focus_handle, ElementInputHandler::new(bounds, self.input.clone()), cx);
        let Some(line) = prepaint.line.take() else { return };
        // Nothing is drawn outside the field's box, as an `<input>` clips its text.
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if let Some(selection) = prepaint.selection.take() {
                window.paint_quad(selection)
            }
            if let Err(err) = line.paint(point(bounds.left() - prepaint.scroll, bounds.top()), window.line_height(), window, cx) {
                eprintln!("text input: {err:#}");
            }
            if focus_handle.is_focused(window) {
                if let Some(cursor) = prepaint.cursor.take() {
                    window.paint_quad(cursor);
                }
            }
        });
        let scroll = prepaint.scroll;
        self.input.update(cx, |input, _cx| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
            input.scroll_x = scroll;
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        if focused != self.was_focused {
            self.was_focused = focused;
            cx.emit(if focused { InputEvent::Focused } else { InputEvent::Blurred });
        }
        div()
            .flex()
            .w_full()
            .key_context("TextInput")
            .track_focus(&self.focus_handle(cx))
            .cursor(if self.disabled { CursorStyle::Arrow } else { CursorStyle::IBeam })
            .when(self.disabled, |d| d.opacity(0.6))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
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
            .on_action(cx.listener(Self::delete_word))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::submit))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .child(TextElement { input: cx.entity() })
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(test)]
mod word_tests {
    use super::*;

    #[test]
    fn words_bound_where_ctrl_arrows_go() {
        let text = "hello big world";
        assert_eq!(word_start_before(text, 15), 10);
        assert_eq!(word_start_before(text, 10), 6);
        assert_eq!(word_start_before(text, 3), 0);
        assert_eq!(word_start_before(text, 0), 0);
        assert_eq!(word_end_after(text, 0), 5);
        assert_eq!(word_end_after(text, 5), 9);
        assert_eq!(word_end_after(text, 12), 15);
        assert_eq!(word_end_after(text, 15), 15);
        // Accented words are one word, in bytes.
        assert_eq!(word_end_after("árbol niño", 0), "árbol".len());
    }

    // An `<input>` keeps its caret in view, scrolling its line sideways (#301): typing at the end keeps the end at the
    // field's right edge, Home and End take the view with the caret, an arrow within the view moves nothing and one
    // past its edge brings the caret to that edge, a text made shorter fills the field again, and a field that loses
    // the focus shows its start.
    #[test]
    fn a_field_scrolls_its_line_to_keep_the_caret_in_view() {
        let (line, width) = (px(300.), px(100.));
        let end = line + CARET_WIDTH - width;
        assert_eq!(end, px(201.5));
        assert_eq!(line_scroll(px(0.), line, line, width, true), end);
        assert_eq!(line_scroll(end, px(0.), line, width, true), px(0.));
        assert_eq!(line_scroll(px(120.), px(150.), line, width, true), px(120.));
        assert_eq!(line_scroll(px(120.), px(110.), line, width, true), px(110.));
        assert_eq!(line_scroll(px(0.), px(150.), line, width, true), px(51.5));
        assert_eq!(line_scroll(end, px(60.), px(80.), width, true), px(0.));
        assert_eq!(line_scroll(end, px(150.), px(150.), width, true), px(51.5));
        assert_eq!(line_scroll(end, line, line, width, false), px(0.));
    }
}

// Copy on Wayland (#430): GPUI takes the selection with the latest press's serial, of a key or of the pointer, and skips
// the request while there's none, as upstream's #61454 does (vendor/gpui.patch). 0.2.2 took the latest key press's, 0
// before any, which the compositor refuses: a Copy clicked before any key copied nothing.
#[cfg(test)]
mod clipboard_tests {
    #[test]
    fn a_copy_on_wayland_names_the_latest_press() {
        let src = |s: &str| s.replace("\r\n", "\n");
        let client = src(include_str!("../../vendor/gpui/src/platform/linux/wayland/client.rs"));
        let serial = src(include_str!("../../vendor/gpui/src/platform/linux/wayland/serial.rs"));
        assert_eq!(client.matches("let Some(serial) = state.serial_tracker.selection_serial() else {").count(), 2);
        assert!(!client.contains("state.serial_tracker.get(SerialKind::KeyPress)"));
        assert!(client.contains("if key_state == wl_keyboard::KeyState::Pressed {\n                    state.serial_tracker.update(SerialKind::KeyPress, serial);"));
        assert!(client.contains("if button_state == wl_pointer::ButtonState::Pressed {\n                    state.serial_tracker.update(SerialKind::MousePress, serial);"));
        assert!(serial.contains("if matches!(kind, SerialKind::KeyPress | SerialKind::MousePress) {\n            self.latest_press = Some(value);"));
    }
}
