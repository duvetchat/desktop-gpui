//! ChatInput's field (lib/message-box.ts): a wrapping, several-line text box over the message's raw text. A user's and
//! a room's mention (`<@id>`, `<#id>`) shows as its name, a chip, and an emoji, a custom one (`<:id:>`) too, as its
//! picture; the caret steps over each whole, while the text keeps the IDs, as the source rebuilds its HTML from the raw
//! text on every input (lib/message-rich.ts).
//!
//! Enter sends; Shift+Enter puts one line break at the caret. While a suggestions menu is open, Up, Down, Tab, Enter
//! and Escape are the menu's (`MessageBoxEvent::MenuKey`), Tab with Shift too. Arrow Up in an empty box asks to edit
//! the last message, alone, with Shift, with Alt and Shift, and with ⌘ on macOS (`edits_last`). The box is a tab stop,
//! as the source's field is, and with no menu open Tab and Shift+Tab take the focus to the window's next and previous
//! stops (#338).
//! It grows to 132 px, then scrolls; copying puts the names in the plain text and the raw text beside it.
//!
//! In the message box and a message's edit box (`formatting`), Ctrl or ⌘ with B, I or U, and with Shift and X, write
//! Markdown's marks around the selection, and take them off again (#731, `format_key` and `toggle_format`). A message's
//! edit box keeps its own undo history (`keep_own_history`, ui/edit_history.rs), as the source's InlineMessageEditor does.
use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

use gpui::{
    App, Bounds, ClipboardEntry, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, FontWeight, GlobalElementId, Hsla, KeyBinding, KeyDownEvent, Keystroke, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ScrollWheelEvent, SharedString, Style,
    TextAlign, TextRun, TextStyle, UTF16Selection, UnderlineStyle, Window, WrappedLine, actions, div, fill, point, prelude::*, px, size,
};
use regex::Regex;
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::{faces, mix_alpha, theme};
use crate::ui::edit_history::{EditHistory, EditStep};
use crate::ui::twemoji;

actions!(
    message_box,
    [
        Backspace, Delete, Left, Right, Up, Down, SelectLeft, SelectRight, SelectUp, SelectDown, AltShiftUp, SelectAll, Home, End,
        SelectHome, SelectEnd, TextStart, TextEnd, SelectTextStart, SelectTextEnd, Paste, Cut, Copy, WordLeft, WordRight, SelectWordLeft, SelectWordRight, BackspaceWord, DeleteWord, Submit, Newline, Escape, Tab, ShiftTab, Undo,
        Redo, SubmitArea
    ]
);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys(bindings());
}

fn bindings() -> Vec<KeyBinding> {
    use crate::ui::text_input::keys;
    let ctx = Some("MessageBox");
    vec![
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
        // Alt+Shift+↑ does nothing in the box but edit the last message from the empty box, as ↑ does there.
        KeyBinding::new("alt-shift-up", AltShiftUp, ctx),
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
        KeyBinding::new("shift-tab", ShiftTab, ctx),
        KeyBinding::new("secondary-z", Undo, ctx),
        KeyBinding::new("secondary-shift-z", Redo, ctx),
        // Ctrl Y redoes too, and ⌘Y on macOS everywhere but in a message's edit box, as the source's historyKey has it.
        KeyBinding::new("secondary-y", Redo, Some(if cfg!(target_os = "macos") { "MessageBox && !EditBox" } else { "MessageBox" })),
    ]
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

/// tryEditLastMessage: whether a key edits the user's last message, as ↑ alone does in the empty box with no suggestions
/// menu open. ChatInput takes `e.key === "ArrowUp" && isEmpty && !e.ctrlKey`, ↑ with any modifier but Ctrl, so Shift+↑
/// and Alt+Shift+↑ edit too (Alt+↑ alone is the previous chat, taken before the box), and so does ⌘↑, the text's start
/// on macOS. `arrow` says whether the key is an ↑: the text's start is Ctrl+Home on Windows and Linux.
fn edits_last(arrow: bool, empty: bool, menu_open: bool) -> bool {
    arrow && empty && !menu_open
}

/// The names the chips show, by ID, as the source has them: a user nobody knows shows their ID's first 8 characters, and
/// an emoji nobody knows stays as it's written.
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
    /// An emoji's picture, by its URL, drawn over the room the piece shows as (twemoji::ROOM).
    pub picture: Option<String>,
}

/// The text as it shows, and its pieces against the raw text. With `pictures`, as the box draws it, an emoji is the room
/// its picture goes over; without, as a copy says it, it's itself, a custom one its `:name:`.
pub fn display(raw: &str, names: &ChipNames, pictures: bool) -> (String, Vec<Piece>) {
    let (mut out, mut pieces) = (String::new(), vec![]);
    let mut put = |raw: Range<usize>, shown: &str, chip: bool, picture: Option<String>| {
        let from = out.len();
        out.push_str(shown);
        pieces.push(Piece { raw, shown: from..out.len(), chip, picture });
    };
    let mut at = 0;
    while at < raw.len() {
        // The next chip, after the text before it, which the emojis cut.
        let chip = raw[at..].match_indices('<').find_map(|(i, _)| Some((at + i, chip_at(&raw[at + i..], names, pictures)?)));
        let text = &raw[at..chip.as_ref().map_or(raw.len(), |(start, _)| *start)];
        for (r, is_emoji) in twemoji::emoji_graphemes(text) {
            let piece = &text[r.clone()];
            let picture = (pictures && is_emoji).then(|| twemoji::twemoji_url(piece, false)).filter(|url| !twemoji::failed(url));
            put(at + r.start..at + r.end, if picture.is_some() { twemoji::ROOM } else { piece }, picture.is_some(), picture);
        }
        at += text.len();
        if let Some((start, (len, shown, picture))) = chip {
            put(start..start + len, &shown, true, picture);
            at += len;
        }
    }
    (out, pieces)
}

/// The mention or the custom emoji `rest` starts with: its length, what it shows as, and its picture (`display`).
fn chip_at(rest: &str, names: &ChipNames, pictures: bool) -> Option<(usize, String, Option<String>)> {
    let id_after = |prefix: &str, suffix: &str| -> Option<(usize, String)> {
        let body = rest.strip_prefix(prefix)?;
        let id = body.get(..36)?;
        if !crate::common::is_uuid(id) || !body[36..].starts_with(suffix) {
            return None;
        }
        Some((prefix.len() + 36 + suffix.len(), id.to_string()))
    };
    if let Some((len, id)) = id_after("<@", ">") {
        return Some((len, format!("@{}", names.users.get(&id).cloned().unwrap_or_else(|| id[..8].to_string())), None));
    }
    if let Some((len, id)) = id_after("<#", ">") {
        return Some((len, format!("#{}", names.rooms.get(&id).cloned().unwrap_or_else(|| names.unknown_room.clone())), None));
    }
    let (len, id) = id_after("<:", ":>")?;
    let name = names.emojis.get(&id)?;
    // One whose picture didn't load shows its name.
    let picture = pictures.then(|| format!("{}/emojis/{id}", crate::common::host_url())).filter(|url| !twemoji::failed(url));
    Some((len, if picture.is_some() { twemoji::ROOM.to_string() } else { format!(":{name}:") }, picture))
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

/// A word's edge in the raw text, past the chip it's in: a chip is one word, whatever words its ID holds, as an edit
/// inside it would take the whole of it (`whole_chips`).
fn past_chip(pieces: &[Piece], edge: usize, back: bool) -> usize {
    pieces.iter().find(|p| p.chip && p.raw.start < edge && edge < p.raw.end).map_or(edge, |p| if back { p.raw.start } else { p.raw.end })
}

/// pressedPoint (lib/message-box.ts, desktop#803): for a press round a box's text, the point of the text's room nearest
/// it, 1 px inside it, where the box (`shown`, its padding taken in) finds the place in the text for it; None for a
/// press under the box, whose caret goes to the text's end.
pub fn pressed_point(press: Point<Pixels>, shown: Bounds<Pixels>, padding: gpui::Edges<Pixels>) -> Option<Point<Pixels>> {
    if press.y >= shown.bottom() {
        return None;
    }
    let inside = |at: Pixels, from: Pixels, to: Pixels| at.min(to - px(1.)).max(from + px(1.));
    Some(point(
        inside(press.x, shown.left() + padding.left, shown.right() - padding.right),
        inside(press.y, shown.top() + padding.top, shown.bottom() - padding.bottom),
    ))
}

// ── Formatting (#731) ────────────────────────────────────────────────────────
// The box holds raw text, and what a message keeps is its Markdown (chat/markdown.rs): a formatting key writes the
// Markdown's marks around the selection, as text the person sees and can edit. Offsets are the raw text's bytes, as the
// box's selection is, where the source's are UTF-16 units: what's counted is marks and line breaks, one of either.

/// Format: a formatting a key writes as Markdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Bold,
    Italic,
    Underline,
    Strike,
}

impl Format {
    /// FORMAT_MARKS: the Markdown marks each formatting is written with, as chat/markdown.rs reads them.
    pub fn mark(self) -> &'static str {
        match self {
            Format::Bold => "**",
            Format::Italic => "*",
            Format::Underline => "__",
            Format::Strike => "~~",
        }
    }
}

/// formatKey: the formatting a key asks for: B, I and U with ⌘ on macOS and Ctrl elsewhere, and X with Shift as well
/// for a strikethrough. None with Alt, which makes other characters of them on some layouts. On a layout whose keys
/// give no Latin letter (Russian, Greek), GPUI's `key` is already the Latin letter at that key's place (the source's
/// `code`), and a Latin layout's own letter wins over its place (AZERTY's, Dvorak's), as there.
pub fn format_key(keystroke: &Keystroke, mac: bool) -> Option<Format> {
    let m = &keystroke.modifiers;
    let primary = if mac { m.platform && !m.control } else { m.control && !m.platform };
    if !primary || m.alt {
        return None;
    }
    let key = keystroke.key.to_ascii_lowercase();
    if m.shift {
        return (key == "x").then_some(Format::Strike);
    }
    match key.as_str() {
        "b" => Some(Format::Bold),
        "i" => Some(Format::Italic),
        "u" => Some(Format::Underline),
        _ => None,
    }
}

/// run (step -1): how many of `mark` end at `at`.
fn run_before(raw: &str, at: usize, mark: u8) -> usize {
    raw.as_bytes().get(..at).map_or(0, |b| b.iter().rev().take_while(|&&c| c == mark).count())
}

/// run (step 1): how many of `mark` start at `at`.
fn run_after(raw: &str, at: usize, mark: u8) -> usize {
    raw.as_bytes().get(at..).map_or(0, |b| b.iter().take_while(|&&c| c == mark).count())
}

/// holds: whether `count` of a mark's character on each side hold the mark: two or more for a mark of two, and for a
/// mark of one an odd number, as two of them are another mark (* in **, which *** holds with it).
fn holds(count: usize, width: usize) -> bool {
    if width == 2 { count >= 2 } else { count % 2 == 1 }
}

/// blank: nothing, or a space.
fn blank(c: Option<char>) -> bool {
    c.is_none_or(char::is_whitespace)
}

fn char_before(raw: &str, at: usize) -> Option<char> {
    raw.get(..at)?.chars().next_back()
}

fn char_at(raw: &str, at: usize) -> Option<char> {
    raw.get(at..)?.chars().next()
}

/// BLOCK_START: what starts a line that Markdown reads as a block (a quote, a heading, a list's item): a line's marks
/// go after it, as around it they'd make it text (chat/markdown.rs).
static BLOCK_START: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:#{1,3} |-# |>>> |> |\s*[-*]\s+|\s*[0-9]+[.)]\s+)").expect("a valid pattern"));

/// unmarked: the text from `from` to `to` without the mark it holds inside: each run of the mark's character that
/// holds it loses it. A run with a space (or nothing) on both sides is no mark but a character of the text ("2 * 3"),
/// and stays.
fn unmarked(raw: &str, from: usize, to: usize, mark: u8, width: usize) -> String {
    let b = raw.as_bytes();
    let mut out = String::with_capacity(to - from);
    let mut i = from;
    while i < to {
        if b[i] != mark {
            let next = b[i..to].iter().position(|&c| c == mark).map_or(to, |n| i + n);
            out.push_str(&raw[i..next]);
            i = next;
            continue;
        }
        let mut end = i;
        while end < to && b[end] == mark {
            end += 1;
        }
        let count = end - i;
        let is_mark = holds(count, width) && !(blank(char_before(raw, i)) && blank(char_at(raw, end))) && count < to - from;
        out.extend(std::iter::repeat_n(mark as char, if is_mark { count - width } else { count }));
        i = end;
    }
    out
}

/// The text and the selection after a formatting (toggleFormat's `Toggled`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toggled {
    pub raw: String,
    pub start: usize,
    pub end: usize,
}

/// standing: how a stretch of the selection stands to the mark: `on` when it holds it whole, right outside it or at
/// its ends.
struct Standing {
    outside: bool,
    on: bool,
    opened: bool,
    closed: bool,
}

fn standing(raw: &str, from: usize, to: usize, mark: u8, width: usize) -> Standing {
    let before = run_before(raw, from, mark);
    let after = run_after(raw, to, mark);
    let leading = run_after(raw, from, mark);
    let trailing = run_before(raw, to, mark);
    let outside = holds(before.min(after), width);
    let ends = leading + trailing < to - from && holds(leading, width) && holds(trailing, width);
    Standing { outside, on: outside || ends, opened: holds(before, width), closed: holds(after, width) }
}

/// toggleStretch: the formatting of one stretch, on one line, with text at both its ends: off when it's `on`, else on.
fn toggle_stretch(raw: &str, from: usize, to: usize, mark: &str) -> Toggled {
    let width = mark.len();
    let ch = mark.as_bytes()[0];
    let at = standing(raw, from, to, ch, width);
    let inner = unmarked(raw, from, to, ch, width);
    let marked = inner.len() != to - from;

    // On, its marks right outside: off, with any it holds inside ("**a** and **b**" between its outer marks).
    if at.outside {
        let start = from - width;
        return Toggled { raw: format!("{}{inner}{}", &raw[..start], &raw[to + width..]), start, end: start + inner.len() };
    }
    // On, its marks at its ends: off, every one of them.
    if at.on {
        return Toggled { raw: format!("{}{inner}{}", &raw[..from], &raw[to..]), start: from, end: from + inner.len() };
    }

    let line_start = raw[..from].rfind('\n').map_or(0, |i| i + 1);
    let line_end = raw[to..].find('\n').map_or(raw.len(), |i| to + i);

    // It starts where a formatted stretch does, and ends short of its end or past it.
    if at.opened && !at.closed {
        // Past its end ("bold** plain" of "**bold** plain"): the stretch grows to hold all of it.
        if marked {
            return Toggled { raw: format!("{}{inner}{mark}{}", &raw[..from], &raw[to..]), start: from, end: from + inner.len() };
        }
        // Short of it ("hello" of "**hello world**"): the formatting leaves what's selected, and starts after it.
        if raw[to..line_end].contains(mark) {
            let next = line_end - raw[to..line_end].trim_start().len();
            let rest = if raw[next..].starts_with(mark) { raw[next + width..].to_string() } else { format!("{mark}{}", &raw[next..]) };
            return Toggled { raw: format!("{}{}{rest}", &raw[..from - width], &raw[from..next]), start: from - width, end: to - width };
        }
        return Toggled { raw: format!("{}{mark}{}", &raw[..to], &raw[to..]), start: from, end: to };
    }
    // The same from the other end: it ends where a formatted stretch does.
    if at.closed && !at.opened {
        if marked {
            return Toggled { raw: format!("{}{mark}{inner}{}", &raw[..from], &raw[to..]), start: from + width, end: from + width + inner.len() };
        }
        if raw[line_start..from].contains(mark) {
            let prev = line_start + raw[line_start..from].trim_end().len();
            if raw[..prev].ends_with(mark) {
                return Toggled {
                    raw: format!("{}{}{}", &raw[..prev - width], &raw[prev..to], &raw[to + width..]),
                    start: from - width,
                    end: to - width,
                };
            }
            return Toggled {
                raw: format!("{}{mark}{}{}", &raw[..prev], &raw[prev..to], &raw[to + width..]),
                start: from + width,
                end: to + width,
            };
        }
        return Toggled { raw: format!("{}{mark}{}", &raw[..from], &raw[from..]), start: from + width, end: to + width };
    }

    // Off: on, around all of it, in place of any it held inside.
    Toggled { raw: format!("{}{mark}{inner}{mark}{}", &raw[..from], &raw[to..]), start: from + width, end: from + width + inner.len() }
}

/// stretches: the stretches of a selection that take the marks: one for each of its lines with text, as Markdown reads
/// its marks a line at a time, each without the spaces at its ends, where Markdown wants none inside the marks, and
/// without what starts its line as a quote, a heading or a list's item.
fn stretches(raw: &str, from: usize, to: usize) -> Vec<Range<usize>> {
    let mut found = vec![];
    let mut line_start = raw[..from].rfind('\n').map_or(0, |i| i + 1);
    while line_start <= to {
        let newline = raw[line_start..].find('\n').map(|i| line_start + i);
        let line_end = newline.unwrap_or(raw.len());
        let block = BLOCK_START.find(&raw[line_start..line_end]).map_or(0, |m| m.end());
        let start = from.max(line_start + block);
        let end = to.min(line_end);
        if start < end {
            let text = raw[start..end].trim_start();
            let start = end - text.len();
            let end = start + text.trim_end().len();
            if start < end {
                found.push(start..end);
            }
        }
        match newline {
            Some(n) => line_start = n + 1,
            None => break,
        }
    }
    found
}

/// toggleFormat: the text and the selection after a formatting is asked for over the selection (from `start` to
/// `end`): its marks go around it, or come off when it holds them already, right outside it or at its ends. They hug
/// its text, leaving the spaces at its ends outside, and go around each of its lines, after what starts a quote or a
/// list's item. Over several lines they come off only when every line holds them; else each line that lacks them takes
/// them. With nothing selected the marks go in at the caret, which stays between them, and the same key takes them out
/// again.
pub fn toggle_format(raw: &str, start: usize, end: usize, format: Format) -> Toggled {
    let mark = format.mark();
    let width = mark.len();
    let ch = mark.as_bytes()[0];
    let from = start.min(end).min(raw.len());
    let to = start.max(end).min(raw.len());
    // The box's selection is always between two characters; any other offset leaves the text as it is.
    if !raw.is_char_boundary(from) || !raw.is_char_boundary(to) {
        return Toggled { raw: raw.to_string(), start: from, end: to };
    }

    // A stretch that takes in the marks of one end alone, the others right outside it ("one**" of "**one**", as a
    // line of a selection of several comes), is the text between them.
    let parts: Vec<Range<usize>> = stretches(raw, from, to)
        .into_iter()
        .map(|part| {
            let leading = run_after(raw, part.start, ch);
            let trailing = run_before(raw, part.end, ch);
            if leading + trailing >= part.len() {
                return part;
            }
            if leading == 0 && holds(run_before(raw, part.start, ch).min(trailing), width) {
                return part.start..part.end - trailing;
            }
            if trailing == 0 && holds(leading.min(run_after(raw, part.end, ch)), width) {
                return part.start + leading..part.end;
            }
            part
        })
        .collect();
    // A caret, or nothing but spaces: the marks go around it as it is, or come off from right outside it.
    if parts.is_empty() {
        if holds(run_before(raw, from, ch).min(run_after(raw, to, ch)), width) {
            return Toggled {
                raw: format!("{}{}{}", &raw[..from - width], &raw[from..to], &raw[to + width..]),
                start: from - width,
                end: to - width,
            };
        }
        return Toggled { raw: format!("{}{mark}{}{mark}{}", &raw[..from], &raw[from..to], &raw[to..]), start: from + width, end: to + width };
    }

    // Each line's stretch, the last first, so the places of those before it stay as they were found.
    let all_on = parts.iter().all(|part| standing(raw, part.start, part.end, ch, width).on);
    let mut text = raw.to_string();
    let (mut first, mut last, mut grown) = (from, to, 0isize);
    for (i, part) in parts.iter().enumerate().rev() {
        let keep = !all_on && standing(&text, part.start, part.end, ch, width).on;
        let (start, end) = if keep {
            (part.start, part.end)
        } else {
            let next = toggle_stretch(&text, part.start, part.end, mark);
            if i != parts.len() - 1 {
                grown += next.raw.len() as isize - text.len() as isize;
            }
            text = next.raw;
            (next.start, next.end)
        };
        if i == parts.len() - 1 {
            last = end;
        }
        if i == 0 {
            first = start;
        }
    }
    Toggled { raw: text, start: first, end: last.saturating_add_signed(grown) }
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
    /// A formatting key writes Markdown's marks over the selection (#731): the message box's and a message's edit box's.
    pub formatting: bool,
    /// A message's edit box's own undo history (lib/edit-history.ts), in place of `undo` and `redo`: keep_own_history.
    edits: Option<EditHistory>,
    /// The box takes nothing typed, deleted, formatted, undone or redone (contenteditable false): a message's edit box
    /// while its save waits for its answer (#326). Its text can still be selected and copied.
    pub read_only: bool,
}

impl EventEmitter<MessageBoxEvent> for MessageBox {}

impl MessageBox {
    pub fn new(cx: &mut Context<Self>, placeholder: impl Into<SharedString>) -> Self {
        MessageBox {
            focus_handle: cx.focus_handle().tab_stop(true),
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
            formatting: false,
            edits: None,
            read_only: false,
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
        if self.edits.is_some() {
            self.keep_own_history();
        }
        self.autoscroll = true;
        cx.emit(MessageBoxEvent::Changed);
        cx.notify();
    }

    /// InlineMessageEditor's history (#731): Ctrl+Z goes back through the box's own steps, from what it holds now:
    /// typing, which joins the typing less than 400 ms before it, and each change of its own (a formatting key, a
    /// suggestion picked), with what was selected right before it.
    pub fn keep_own_history(&mut self) {
        self.edits = Some(EditHistory::new(self.step()));
    }

    /// Whether the newest change was typing, after which a message's edit box looks for suggestions at the caret: after
    /// one of its own, an undo or a redo, it closes them (applyFormat's, applySuggestion's and travel's closeSuggestions).
    pub fn typed_last(&self) -> bool {
        self.edits.as_ref().is_none_or(EditHistory::typing)
    }

    fn step(&self) -> EditStep {
        EditStep { raw: self.content.clone(), start: self.selected_range.start, end: self.selected_range.end }
    }

    /// The box's own change (a suggestion picked, a formatting key): one step to undo, from the box right before it.
    fn own_change(&mut self, change: impl FnOnce(&mut Self)) {
        let before = self.step();
        if self.edits.is_none() {
            self.push_undo();
        }
        change(self);
        let after = self.step();
        if let Some(edits) = self.edits.as_mut() {
            edits.changed(before, after);
        }
    }

    /// Replaces a raw range (a suggestion's query) with text, the caret after it, as one undo step.
    pub fn replace_range(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        self.own_change(|this| {
            let range = range.start.min(this.content.len())..range.end.min(this.content.len());
            this.content.replace_range(range.clone(), text);
            let at = range.start + text.len();
            this.selected_range = at..at;
        });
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

    /// The caret at the end of the text, which stays as it is, where focusAndInsert writes: a dead key typed outside the
    /// box leaves it there for the character the system makes of it with the next key (#323).
    pub fn caret_to_end(&mut self, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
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
        display(&self.content, &self.names, true)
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
        if edits_last(true, self.content.is_empty(), self.menu_open) {
            cx.emit(MessageBoxEvent::EditLast);
            return;
        }
        let to = self.vertical(false).unwrap_or(0);
        self.select_to(to, cx);
    }

    /// Alt+Shift+↑ edits the last message from the empty box. Anywhere else it goes on as a key no binding has, as it
    /// did before the box bound it.
    fn alt_shift_up(&mut self, _: &AltShiftUp, _: &mut Window, cx: &mut Context<Self>) {
        if edits_last(true, self.content.is_empty(), self.menu_open) {
            cx.emit(MessageBoxEvent::EditLast);
        } else {
            cx.propagate();
        }
    }

    fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.vertical(true).unwrap_or(self.content.len());
        self.select_to(to, cx);
    }

    /// Where Ctrl+← (`back`) or Ctrl+→ goes from the caret.
    fn word_edge(&self, back: bool) -> usize {
        let at = self.cursor_offset();
        let to = if back { crate::ui::text_input::word_start_before(&self.content, at) } else { crate::ui::text_input::word_end_after(&self.content, at) };
        past_chip(&self.pieces().1, to, back)
    }

    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.word_edge(true), cx);
    }

    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.word_edge(false), cx);
    }

    /// Ctrl+Shift+← and →: the selection grows (or shrinks) to the word's start or end, as a browser field's.
    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.word_edge(true), cx);
    }

    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.word_edge(false), cx);
    }

    fn backspace_word(&mut self, _: &BackspaceWord, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if self.selected_range.is_empty() {
            self.select_to(self.word_edge(true), cx);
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

    /// Ctrl+Home and End (Cmd+↑ and ↓ on macOS): the text's start or end; with Shift, the selection to it. ⌘↑ in the
    /// empty box edits the last message, as ↑ does there.
    fn text_start(&mut self, _: &TextStart, _: &mut Window, cx: &mut Context<Self>) {
        if edits_last(cfg!(target_os = "macos"), self.content.is_empty(), self.menu_open) {
            cx.emit(MessageBoxEvent::EditLast);
            return;
        }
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
        if self.read_only {
            return;
        }
        if self.selected_range.is_empty() {
            self.select_to(self.word_edge(false), cx);
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    /// Ctrl or Cmd with Enter submits a textarea, and saves a message's edit as Enter does, its suggestions open or not
    /// (InlineMessageEditor); the message box leaves it alone.
    fn submit_area(&mut self, _: &SubmitArea, _: &mut Window, cx: &mut Context<Self>) {
        if (self.area || self.edits.is_some()) && self.marked_range.is_none() {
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
            crate::ui::focus::tab(false, window, cx);
        }
    }

    /// Shift+Tab: the menu's pick while one is open, as the source's `e.key === "Tab"` is with Shift held too; else the
    /// focus back to the window's stop before the box, the message list (#338).
    fn shift_tab(&mut self, _: &ShiftTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu_open {
            cx.emit(MessageBoxEvent::MenuKey(MenuKey::Pick));
        } else {
            crate::ui::focus::tab(true, window, cx);
        }
    }

    /// Shift+Enter: one line break at the caret, over the selection; with a menu open it also closes it.
    fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu_open {
            cx.emit(MessageBoxEvent::MenuKey(MenuKey::Close));
        }
        self.replace_text_in_range(None, "\n", window, cx);
    }

    /// ChatInput's and InlineMessageEditor's formatting key (formatKey): Markdown's marks around the selection, in
    /// place of what the key would do, while nothing is being composed.
    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.formatting || self.marked_range.is_some() {
            return;
        }
        if let Some(format) = format_key(&event.keystroke, cfg!(target_os = "macos")) {
            cx.stop_propagation();
            self.apply_format(format, cx);
        }
    }

    /// applyFormat: a formatting's Markdown marks around the selection, or off it (toggle_format): text the person sees
    /// and the message keeps. A step of its own to undo, with what was selected still selected.
    fn apply_format(&mut self, format: Format, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let next = toggle_format(&self.content, self.selected_range.start, self.selected_range.end, format);
        self.own_change(|this| {
            this.content = next.raw;
            this.selected_range = next.start..next.end;
        });
        self.selection_reversed = false;
        self.goal_x = None;
        self.autoscroll = true;
        cx.emit(MessageBoxEvent::Changed);
        cx.notify();
    }

    fn escape(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(if self.menu_open { MessageBoxEvent::MenuKey(MenuKey::Close) } else { MessageBoxEvent::Escape });
    }

    fn undo_step(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if let Some(edits) = self.edits.as_mut() {
            let step = edits.undo();
            self.travel(step, cx);
            return;
        }
        if let Some((text, sel)) = self.undo.pop() {
            self.redo.push((std::mem::replace(&mut self.content, text), self.selected_range.clone()));
            self.selected_range = sel.start.min(self.content.len())..sel.end.min(self.content.len());
            self.autoscroll = true;
            cx.emit(MessageBoxEvent::Changed);
            cx.notify();
        }
    }

    fn redo_step(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if let Some(edits) = self.edits.as_mut() {
            let step = edits.redo();
            self.travel(step, cx);
            return;
        }
        if let Some((text, sel)) = self.redo.pop() {
            self.undo.push((std::mem::replace(&mut self.content, text), self.selected_range.clone()));
            self.selected_range = sel.start.min(self.content.len())..sel.end.min(self.content.len());
            self.autoscroll = true;
            cx.emit(MessageBoxEvent::Changed);
            cx.notify();
        }
    }

    /// travel: the box as it was at a step of its own history, with what was selected in it then.
    fn travel(&mut self, step: Option<EditStep>, cx: &mut Context<Self>) {
        let Some(step) = step else { return };
        self.content = step.raw;
        self.selected_range = step.start.min(self.content.len())..step.end.min(self.content.len());
        self.selection_reversed = false;
        self.marked_range = None;
        self.goal_x = None;
        self.autoscroll = true;
        cx.emit(MessageBoxEvent::Changed);
        cx.notify();
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if self.selected_range.is_empty() {
            self.select_to(self.previous_boundary(self.cursor_offset()), cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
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

    /// ChatInput's takePress (desktop#803): a press round the text, on the room that shows as the field's own, from
    /// what holds the box, whose text has `padding` round it there. Unless something under the press took it first,
    /// the box takes the focus and the caret goes to the place in the text nearest the press (beside a chip, as a press
    /// on the text puts it), or to the text's end for a press under the box. It starts no selection, and nothing over
    /// the box takes the press for a focus of its own (`prevent_default`).
    pub fn take_press(&mut self, position: Point<Pixels>, padding: gpui::Edges<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if window.default_prevented() {
            return;
        }
        window.prevent_default();
        window.focus(&self.focus_handle);
        self.goal_x = None;
        let at = self.last_bounds.and_then(|shown| pressed_point(position, shown.extend(padding), padding));
        let offset = at.map_or(self.content.len(), |p| self.index_for_mouse_position(p));
        self.move_to(offset, cx);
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
        let shown = display(&raw, &self.names, false).0;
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
        if self.read_only {
            return;
        }
        let range = range_utf16.as_ref().map(|r| self.range_from_utf16(r)).or(self.marked_range.clone()).unwrap_or(self.selected_range.clone());
        let range = self.whole_chips(range);
        // Typing one character more joins the step before; anything else (a paste, a deletion of a selection, a line
        // break) is a step of its own.
        let joins = self.marked_range.is_some() || (new_text.chars().count() == 1 && new_text != "\n" && range.is_empty());
        // A message's edit box keeps its own history, which takes the typing below.
        if self.edits.is_none() {
            if !joins || self.undo.is_empty() {
                self.push_undo();
            } else {
                self.redo.clear();
            }
        }
        self.content.replace_range(range.clone(), new_text);
        let at = range.start + new_text.len();
        self.selected_range = at..at;
        self.selection_reversed = false;
        self.marked_range = None;
        self.goal_x = None;
        self.autoscroll = true;
        // A message's edit box: what's typed, a paste, a deletion or a line break, into its own history (handleInput).
        if self.edits.is_some() {
            let step = self.step();
            if let Some(edits) = self.edits.as_mut() {
                edits.typed(step, crate::common::now_ms());
            }
        }
        cx.emit(MessageBoxEvent::Changed);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(&mut self, range_utf16: Option<Range<usize>>, new_text: &str, new_sel: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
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

/// The runs of the shown text: chips in the accent's ink on its tint, an emoji's room unseen, under its picture
/// (BoxElement::paint), one whose picture didn't load in the Twemoji font, and an IME's text underlined.
fn runs_for(shown: &str, pieces: &[Piece], marked: Option<Range<usize>>, base: &gpui::TextStyle, chip_ink: Hsla, chip_bg: Hsla) -> Vec<TextRun> {
    let font = base.font();
    let mut runs: Vec<TextRun> = vec![];
    let mut push = |len: usize, chip: bool, room: bool, emoji: bool, underline: bool| {
        if len == 0 {
            return;
        }
        let mut f = if room { gpui::font(faces::CONTENT) } else { font.clone() };
        if emoji {
            f.family = faces::EMOJI.into();
        }
        if chip {
            f.weight = FontWeight::MEDIUM;
        }
        runs.push(TextRun {
            len,
            font: f,
            color: if chip { chip_ink } else if room { gpui::transparent_black() } else { base.color },
            background_color: chip.then_some(chip_bg),
            underline: underline.then_some(UnderlineStyle { color: Some(base.color), thickness: px(1.), wavy: false }),
            strikethrough: None,
        });
    };
    for p in pieces {
        let room = p.picture.is_some();
        let mut at = p.shown.start;
        for (r, emoji) in twemoji::emoji_graphemes(&shown[p.shown.clone()]) {
            // An IME's composition is underlined: split the piece where it starts and ends.
            let end = at + r.len();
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
                push(w[1] - w[0], p.chip && !room, room, emoji, underline);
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
    /// Each emoji's picture: its room's place from the text's top left, its side and its URL.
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

/// The box's lines at `width`, in the text style of where it's placed (`style`).
fn shape(input: &MessageBox, width: Pixels, style: &TextStyle, window: &mut Window, cx: &App) -> (Layout, Vec<Piece>) {
    let th = theme(cx);
    let (shown, pieces) = input.pieces();
    let marked = input.marked_range.as_ref().map(|r| shown_of(&pieces, r.start)..shown_of(&pieces, r.end));
    let runs = runs_for(&shown, &pieces, marked, style, th.c.accent_text, th.c.accent_tint);
    let font_size = style.font_size.to_pixels(window.rem_size());
    let line_height = style.line_height_in_pixels(window.rem_size());
    let lines: Vec<WrappedLine> = if shown.is_empty() {
        vec![]
    } else {
        window.text_system().shape_text(shown.into(), font_size, &runs, Some(width), None).map(|l| l.into_iter().collect()).unwrap_or_default()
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
    (Layout { lines, starts, line_height }, pieces)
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
        // The text style of where the box is, which the layout's measure doesn't run in: GPUI measures once the whole
        // tree asked for its layout, with no element's text style pushed.
        let text = window.text_style();
        let id = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.unwrap_or(match available.width {
                gpui::AvailableSpace::Definite(w) => w,
                _ => px(600.),
            });
            let b = input.read(cx);
            let (layout, _) = shape(b, width, &text, window, cx);
            let h = layout.height().min(b.max_height).max(text.line_height_in_pixels(window.rem_size()));
            size(width, h)
        });
        (id, ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Prepaint {
        let th = theme(cx).clone();
        let input = self.input.read(cx);
        let (layout, pieces) = shape(input, bounds.size.width, &window.text_style(), window, cx);
        // As big as in a message, and no taller than their line.
        let side = (window.text_style().font_size.to_pixels(window.rem_size()) * twemoji::SIDE).min(layout.line_height);
        let emojis = pieces
            .iter()
            .filter_map(|p| {
                let url = p.picture.clone()?;
                Some((twemoji::drawn_at(layout.position(p.shown.start), layout.position(p.shown.end), px(0.)), side, url))
            })
            .collect();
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
        let (focus_handle, read_only) = (self.input.read(cx).focus_handle.clone(), self.input.read(cx).read_only);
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
            // The emojis' pictures, each over its room, centred on its line. A message being written moves its emojis
            // whatever motion is picked, as the source keeps no picture of its contenteditable still (#399).
            crate::ui::picture::moving_while(true, || {
                for (at, side, url) in prepaint.emojis.drain(..) {
                    let origin = point(bounds.left() + at.x, bounds.top() - scroll + at.y + (layout.line_height - side) / 2.);
                    twemoji::paint_picture(&url, Bounds::new(origin, size(side, side)), window, cx);
                }
            });
            // A box that takes no typing shows no caret, as a text the page can't edit has none.
            if focus_handle.is_focused(window) && !read_only {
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
            // A message's edit box keeps its own history, whose keys are historyKey's.
            .key_context(if self.edits.is_some() { "MessageBox EditBox" } else { "MessageBox" })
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
            .on_action(cx.listener(Self::alt_shift_up))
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
            .on_action(cx.listener(Self::shift_tab))
            .on_action(cx.listener(Self::undo_step))
            .on_action(cx.listener(Self::redo_step))
            .on_key_down(cx.listener(Self::on_key_down))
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
        let (shown, pieces) = display(&raw, &names, true);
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

    // #508: a custom emoji showed as its name, and the keyboard's at their glyph's size. Each is its picture, over a room
    // the caret steps over whole, while a copy says a custom one's name; one nobody knows stays as it's written.
    #[test]
    fn an_emoji_shows_as_its_picture_and_is_copied_as_text() {
        let (oki, gone) = ("01920000-0000-7000-8000-00000000e0e0", "01920000-0000-7000-8000-00000000e0e1");
        let mut names = ChipNames::default();
        names.emojis.insert(oki.into(), "oki".into());
        let raw = format!("a <:{oki}:>🔥 <:{gone}:>");
        let (shown, pieces) = display(&raw, &names, true);
        let room = twemoji::ROOM;
        assert_eq!(shown, format!("a {room}{room} <:{gone}:>"));
        let pictures: Vec<&Piece> = pieces.iter().filter(|p| p.picture.is_some()).collect();
        let urls = [format!("{}/emojis/{oki}", crate::common::host_url()), twemoji::twemoji_url("🔥", false)];
        assert_eq!(pictures.iter().map(|p| p.picture.clone().unwrap()).collect::<Vec<_>>(), urls);
        assert_eq!(pictures.iter().map(|p| &raw[p.raw.clone()]).collect::<Vec<_>>(), [format!("<:{oki}:>"), "🔥".into()]);
        for p in pictures {
            assert!(p.chip && shown[p.shown.clone()] == *room);
            assert_eq!((shown_of(&pieces, p.raw.start), shown_of(&pieces, p.raw.end)), (p.shown.start, p.shown.end));
            assert_eq!((raw_of(&pieces, p.shown.start), raw_of(&pieces, p.shown.end)), (p.raw.start, p.raw.end));
        }
        assert_eq!(display(&raw, &names, false).0, format!("a :oki:🔥 <:{gone}:>"));
        // The box draws with the pictures, and its copy says the names.
        let file = include_str!("message_box.rs");
        let code = &file[..file.find("#[cfg(test)]").unwrap()];
        assert!(code.contains("display(&self.content, &self.names, true)") && code.contains("display(&raw, &self.names, false).0"));
    }

    // #512: Ctrl+← after a mention went inside its ID, beside the chip by the look of it, and the next key replaced it.
    #[test]
    fn a_word_jump_takes_a_chip_whole() {
        use crate::ui::text_input::{word_end_after, word_start_before};
        let id = "01920000-0000-7000-8000-00000000b0b1";
        let raw = format!("hey <@{id}> and <:{id}:>bye");
        let mut names = ChipNames::default();
        names.emojis.insert(id.into(), "oki".into());
        let pieces = display(&raw, &names, true).1;
        let chips: Vec<_> = pieces.iter().filter(|p| p.chip).map(|p| p.raw.clone()).collect();
        let (and, bye) = (raw.find("and").unwrap(), raw.len() - 3);
        let left = |at| past_chip(&pieces, word_start_before(&raw, at), true);
        let right = |at| past_chip(&pieces, word_end_after(&raw, at), false);
        assert_eq!((left(raw.len()), left(bye), left(chips[1].start), left(and), left(chips[0].start)), (bye, chips[1].start, and, chips[0].start, 0));
        assert_eq!((right(0), right(3), right(chips[0].end), right(and + 3), right(bye)), (3, chips[0].end, and + 3, chips[1].end, raw.len()));
    }

    // Unseen where the picture goes, in the face its width is measured in, whatever the box's own is.
    #[test]
    fn an_emojis_room_is_a_transparent_run_in_the_content_face() {
        let base = gpui::TextStyle { font_family: faces::SANS.into(), ..Default::default() };
        let (shown, pieces) = display("a🔥", &ChipNames::default(), true);
        let runs = runs_for(&shown, &pieces, None, &base, gpui::red(), gpui::blue());
        assert_eq!(runs.iter().map(|r| r.len).collect::<Vec<_>>(), [1, twemoji::ROOM.len()]);
        assert_eq!((&runs[1].font, runs[1].color, runs[1].background_color), (&gpui::font(faces::CONTENT), gpui::transparent_black(), None));
        assert!(runs[0].font.family == faces::SANS && runs[0].color == base.color);
    }

    // message-box.test.ts's cases (#731): Ctrl+B drew a web view's own bold in the edit box, which no saved message had,
    // and the message box had no such key. A formatting key writes the Markdown the message keeps, as text.

    /// A key pressed with others held, named as GPUI names them ("ctrl-shift").
    fn key(pressed: &str, held: &str) -> Keystroke {
        let has = |name: &str| held.split('-').any(|h| h == name);
        let modifiers = gpui::Modifiers { control: has("ctrl"), platform: has("cmd"), alt: has("alt"), shift: has("shift"), function: false };
        Keystroke { modifiers, key: pressed.into(), key_char: None }
    }

    fn toggled(raw: &str, start: usize, end: usize) -> Toggled {
        Toggled { raw: raw.into(), start, end }
    }

    #[test]
    fn a_formatting_key_is_b_i_or_u_with_ctrl_or_with_cmd_on_macos_and_x_with_shift_as_well() {
        assert_eq!(format_key(&key("b", "ctrl"), false), Some(Format::Bold));
        assert_eq!(format_key(&key("I", "ctrl"), false), Some(Format::Italic));
        assert_eq!(format_key(&key("u", "cmd"), true), Some(Format::Underline));
        assert_eq!(format_key(&key("X", "ctrl-shift"), false), Some(Format::Strike));
    }

    #[test]
    fn a_formatting_key_is_none_without_the_systems_own_key_with_alt_or_for_another_letter() {
        assert_eq!(format_key(&key("b", ""), false), None);
        assert_eq!(format_key(&key("b", "cmd"), false), None);
        assert_eq!(format_key(&key("b", "ctrl"), true), None);
        assert_eq!(format_key(&key("b", "ctrl-alt"), false), None);
        assert_eq!(format_key(&key("B", "ctrl-shift"), false), None);
        assert_eq!(format_key(&key("x", "ctrl"), false), None);
        assert_eq!(format_key(&key("k", "ctrl"), false), None);
    }

    // The source reads `code` where `key` is no Latin letter. GPUI's `key` is that letter already (macOS's command
    // layout, the US key at its place on Linux, the virtual key on Windows); the layout's own character, when there is
    // one, is `key_char`, which a formatting key doesn't read.
    #[test]
    fn a_formatting_key_on_a_layout_with_no_latin_letters_is_the_key_where_a_latin_one_has_the_letter() {
        let typed = |k: Keystroke, c: &str| Keystroke { key_char: Some(c.into()), ..k };
        assert_eq!(format_key(&typed(key("b", "ctrl"), "и"), false), Some(Format::Bold));
        assert_eq!(format_key(&typed(key("x", "ctrl-shift"), "Ч"), false), Some(Format::Strike));
        // A Latin layout's own letter wins over where its key is (AZERTY's, Dvorak's).
        assert_eq!(format_key(&key("x", "ctrl"), false), None);
        assert_eq!(format_key(&key("1", "ctrl"), false), None);
    }

    #[test]
    fn a_formatting_writes_its_markdown_marks_around_the_selection_and_keeps_it_selected() {
        assert_eq!(toggle_format("hello world", 6, 11, Format::Bold), toggled("hello **world**", 8, 13));
        assert_eq!(toggle_format("hello world", 0, 5, Format::Italic), toggled("*hello* world", 1, 6));
        assert_eq!(toggle_format("a b", 2, 3, Format::Underline), toggled("a __b__", 4, 5));
        assert_eq!(toggle_format("a b", 0, 1, Format::Strike), toggled("~~a~~ b", 2, 3));
    }

    #[test]
    fn a_formatting_takes_a_selection_made_backwards() {
        assert_eq!(toggle_format("hello world", 11, 6, Format::Bold), toggled("hello **world**", 8, 13));
    }

    #[test]
    fn a_formatting_leaves_the_spaces_at_the_selections_ends_outside_the_marks_where_markdown_reads_them() {
        assert_eq!(toggle_format("say hi there", 3, 7, Format::Italic), toggled("say *hi* there", 5, 7));
        // Nothing but spaces: the marks go around them as they are.
        assert_eq!(toggle_format("a  b", 1, 3, Format::Bold), toggled("a**  **b", 3, 5));
    }

    #[test]
    fn a_formatting_with_nothing_selected_puts_the_caret_between_the_marks_and_the_same_key_takes_them_out() {
        let on = toggle_format("hi ", 3, 3, Format::Bold);
        assert_eq!(on, toggled("hi ****", 5, 5));
        assert_eq!(toggle_format(&on.raw, on.start, on.end, Format::Bold), toggled("hi ", 3, 3));
    }

    #[test]
    fn a_formatting_takes_its_marks_off_when_theyre_right_outside_the_selection() {
        assert_eq!(toggle_format("hello **world**", 8, 13, Format::Bold), toggled("hello world", 6, 11));
        assert_eq!(toggle_format("~~a~~ b", 2, 3, Format::Strike), toggled("a b", 0, 1));
    }

    #[test]
    fn a_formatting_takes_its_marks_off_when_the_selection_holds_them_at_its_ends() {
        assert_eq!(toggle_format("hello **world**", 6, 15, Format::Bold), toggled("hello world", 6, 11));
        assert_eq!(toggle_format("*hi* there", 0, 4, Format::Italic), toggled("hi there", 0, 2));
    }

    #[test]
    fn bold_and_italic_share_a_character_and_each_key_takes_only_its_own_marks() {
        // Italic over bold text adds to it; over text that's both, it leaves the bold.
        assert_eq!(toggle_format("**hi**", 2, 4, Format::Italic), toggled("***hi***", 3, 5));
        assert_eq!(toggle_format("***hi***", 3, 5, Format::Italic), toggled("**hi**", 2, 4));
        assert_eq!(toggle_format("***hi***", 3, 5, Format::Bold), toggled("*hi*", 1, 3));
        // Bold over italic text adds to it.
        assert_eq!(toggle_format("*hi*", 1, 3, Format::Bold), toggled("***hi***", 3, 5));
    }

    // Markdown reads its marks a line at a time (chat/markdown.rs): a pair around two lines would show as asterisks.
    #[test]
    fn a_formatting_goes_around_each_line_of_a_selection_of_several_and_comes_off_them_all() {
        let on = toggle_format("one\ntwo", 0, 7, Format::Bold);
        assert_eq!(on, toggled("**one**\n**two**", 2, 13));
        assert_eq!(toggle_format(&on.raw, on.start, on.end, Format::Bold), toggled("one\ntwo", 0, 7));
        // A blank line between them takes none.
        assert_eq!(toggle_format("a\n\nb", 0, 4, Format::Italic).raw, "*a*\n\n*b*");
    }

    #[test]
    fn a_formatting_over_several_lines_some_with_it_already_gives_it_to_those_without() {
        assert_eq!(toggle_format("**one**\ntwo", 0, 11, Format::Bold).raw, "**one**\n**two**");
    }

    #[test]
    fn a_formatting_goes_after_what_starts_a_quote_a_heading_or_a_lists_item() {
        assert_eq!(toggle_format("> quoted", 0, 8, Format::Bold), toggled("> **quoted**", 4, 10));
        assert_eq!(toggle_format("# Title", 0, 7, Format::Italic).raw, "# *Title*");
        assert_eq!(toggle_format("- one\n- two", 0, 11, Format::Strike).raw, "- ~~one~~\n- ~~two~~");
        assert_eq!(toggle_format("1. first", 0, 8, Format::Underline).raw, "1. __first__");
    }

    #[test]
    fn a_formatting_comes_off_every_stretch_a_selection_holds_not_only_its_ends() {
        assert_eq!(toggle_format("**a** and **b**", 0, 15, Format::Bold), toggled("a and b", 0, 7));
        assert_eq!(toggle_format("*a* *b*", 0, 7, Format::Italic).raw, "a b");
        assert_eq!(toggle_format("~~a~~ x ~~b~~", 0, 13, Format::Strike).raw, "a x b");
        assert_eq!(toggle_format("**a** and **b**", 2, 13, Format::Bold), toggled("a and b", 0, 7));
    }

    #[test]
    fn a_formatting_over_the_start_or_the_end_of_a_formatted_stretch_takes_it_from_whats_selected_alone() {
        assert_eq!(toggle_format("**hello world**", 2, 7, Format::Bold), toggled("hello **world**", 0, 5));
        assert_eq!(toggle_format("**hello world**", 8, 13, Format::Bold), toggled("**hello** world", 10, 15));
        assert_eq!(toggle_format("~~abc~~", 2, 3, Format::Strike), toggled("a~~bc~~", 0, 1));
    }

    #[test]
    fn a_formatting_from_inside_a_formatted_stretch_to_past_its_end_grows_it_over_all_thats_selected() {
        assert_eq!(toggle_format("**bold** plain", 2, 14, Format::Bold), toggled("**bold plain**", 2, 12));
        assert_eq!(toggle_format("plain **bold**", 0, 12, Format::Bold), toggled("**plain bold**", 2, 12));
        assert_eq!(toggle_format("**bold** plain", 0, 14, Format::Bold), toggled("**bold plain**", 2, 12));
    }

    #[test]
    fn a_formatting_leaves_an_asterisk_that_is_a_character_of_the_text_not_a_mark() {
        assert_eq!(toggle_format("5 * x * 3", 3, 6, Format::Italic), toggled("5 * *x* * 3", 5, 6));
        assert_eq!(toggle_format("2 * 3 = 6", 0, 9, Format::Italic).raw, "*2 * 3 = 6*");
        assert_eq!(toggle_format("snake_case_name", 0, 15, Format::Underline).raw, "__snake_case_name__");
    }

    #[test]
    fn a_formatting_goes_around_a_mentions_raw_form_as_around_any_text() {
        let raw = "hey <@01a15f8c-0000-7000-8000-0000000000a1>";
        assert_eq!(toggle_format(raw, 4, raw.len(), Format::Bold).raw, "hey **<@01a15f8c-0000-7000-8000-0000000000a1>**");
    }

    // The port's own: its offsets are the raw text's bytes, where the source's are UTF-16 units.
    #[test]
    fn a_formatting_counts_bytes_around_text_that_isnt_ascii() {
        assert_eq!(toggle_format("¿qué tal? 👋", 2, 6, Format::Bold), toggled("¿**qué** tal? 👋", 4, 8));
        assert_eq!(toggle_format("¿**qué** tal? 👋", 4, 8, Format::Bold), toggled("¿qué tal? 👋", 2, 6));
        assert_eq!(toggle_format("👋 hi", 0, 7, Format::Italic), toggled("*👋 hi*", 1, 8));
        // An ideographic space at the selection's end stays outside the marks, as a space does.
        assert_eq!(toggle_format("a\u{3000}", 0, 4, Format::Strike), toggled("~~a~~\u{3000}", 2, 3));
        // An offset inside a character leaves the text as it is.
        assert_eq!(toggle_format("é", 1, 1, Format::Bold), toggled("é", 1, 1));
    }

    // message-box.test.ts's historyKey (#731): a message's edit box undoes with Z, and redoes with Shift as well or with
    // Ctrl Y off macOS; ⌘Y redoes nothing there. The message box keeps ChatInput's keys, ⌘Y among them.
    #[test]
    fn an_undo_or_a_redo_in_a_messages_edit_box_is_z_and_shift_z_and_ctrl_y_off_macos() {
        let keymap = gpui::Keymap::new(bindings());
        let does = |keys: &str, context: &str, action: &dyn gpui::Action| {
            let stack = [gpui::KeyContext::parse(context).expect("a context")];
            keymap.bindings_for_input(&[Keystroke::parse(keys).expect("a keystroke")], &stack).0.iter().any(|b| b.action().partial_eq(action))
        };
        for context in ["MessageBox", "MessageBox EditBox"] {
            assert!(does("secondary-z", context, &Undo));
            assert!(does("secondary-shift-z", context, &Redo));
            assert!(!does("secondary-alt-z", context, &Undo));
        }
        assert!(does("secondary-y", "MessageBox", &Redo));
        assert_eq!(does("secondary-y", "MessageBox EditBox", &Redo), !cfg!(target_os = "macos"));
    }

    // InlineMessageEditor saves an edit with Ctrl or ⌘ and Enter, as with Enter alone (#317): the key a textarea submits
    // with reaches a message's edit box, which it submits too, as the box that keeps its own history.
    #[test]
    fn ctrl_enter_saves_a_messages_edit() {
        let keymap = gpui::Keymap::new(bindings());
        let stack = [gpui::KeyContext::parse("MessageBox EditBox").expect("a context")];
        let found = keymap.bindings_for_input(&[Keystroke::parse("secondary-enter").expect("a keystroke")], &stack).0;
        assert!(found.iter().any(|b| b.action().partial_eq(&SubmitArea)));
        let file = include_str!("message_box.rs").replace("\r\n", "\n");
        let submit = &file[file.find("fn submit_area(").unwrap()..];
        let submit = &submit[..submit.find("\n    }\n").unwrap()];
        assert!(submit.contains("if (self.area || self.edits.is_some()) && self.marked_range.is_none() {"), "{submit}");
    }

    // ChatInput's tryEditLastMessage (#324): ↑ in the empty box edits the user's last message with any modifier but
    // Ctrl, so Shift+↑, Alt+Shift+↑ and macOS's ⌘↑ ask for it as ↑ alone does; with text, or a menu open, they don't,
    // and neither does Ctrl+Home, the text's start off macOS.
    #[test]
    fn shift_up_alt_shift_up_and_cmd_up_on_macos_edit_the_last_message_from_the_empty_box() {
        assert!(edits_last(true, true, false));
        assert!(!edits_last(true, false, false));
        assert!(!edits_last(true, true, true));
        assert!(!edits_last(false, true, false));
        let keymap = gpui::Keymap::new(bindings());
        let stack = [gpui::KeyContext::parse("MessageBox").expect("a context")];
        let does = |keys: &str, action: &dyn gpui::Action| {
            keymap.bindings_for_input(&[Keystroke::parse(keys).expect("a keystroke")], &stack).0.iter().any(|b| b.action().partial_eq(action))
        };
        assert!(does("up", &Up));
        assert!(does("shift-up", &SelectUp));
        assert!(does("alt-shift-up", &AltShiftUp));
        assert_eq!(does("cmd-up", &TextStart), cfg!(target_os = "macos"));
        assert_eq!(does("ctrl-home", &TextStart), !cfg!(target_os = "macos"));
        let file = include_str!("message_box.rs").replace("\r\n", "\n");
        let code = &file[..file.find("#[cfg(test)]").unwrap()];
        let handler = |name: &str| {
            let at = &code[code.find(&format!("    fn {name}(")).unwrap()..];
            at[..at.find("\n    }\n").unwrap()].to_string()
        };
        let edit = "cx.emit(MessageBoxEvent::EditLast);\n            return;\n        }";
        assert!(handler("select_up").contains(&format!("if edits_last(true, self.content.is_empty(), self.menu_open) {{\n            {edit}\n        let to")));
        assert!(handler("text_start").contains(&format!("if edits_last(cfg!(target_os = \"macos\"), self.content.is_empty(), self.menu_open) {{\n            {edit}\n        self.move_to(0, cx);")));
        // Alt+Shift+↑ with text goes on as a key no binding has, as before the box bound it.
        assert!(handler("alt_shift_up").contains("cx.emit(MessageBoxEvent::EditLast);\n        } else {\n            cx.propagate();\n        }"));
        assert!(code.contains(".on_action(cx.listener(Self::alt_shift_up))"));
    }

    // desktop#803: the field has no edge, so a press on the room round the box's text is one on the text. The box of
    // one line, as the field draws it: 48 px tall, 12.4 px over and under its line and 6 px beside it, between the +
    // button and the pickers' button.
    #[test]
    fn a_press_beside_the_boxs_text_goes_to_the_point_of_the_text_nearest_it() {
        let shown = Bounds::from_corners(point(px(100.), px(500.)), point(px(700.), px(548.)));
        let padding = gpui::Edges { top: px(12.4), right: px(6.), bottom: px(12.4), left: px(6.) };
        let press = |x: f32, y: f32| pressed_point(point(px(x), px(y)), shown, padding).map(|p| (f32::from(p.x), f32::from(p.y)));
        let near = |at: Option<(f32, f32)>, x: f32, y: f32| at.is_some_and(|(ax, ay)| (ax - x).abs() < 1e-3 && (ay - y).abs() < 1e-3);
        // Over the box (a thread's box's padding over the field): the first line, where it was pressed along it.
        assert!(near(press(300., 495.), 300., 513.4));
        // Left of it (the bar's padding, the + button's room): the line's start; right of it, its end.
        assert!(near(press(20., 520.), 107., 520.));
        assert!(near(press(760., 530.), 693., 530.));
        // Over and beside it at once: the corner of the text's room; on the box's own padding, 1 px in from its edge.
        assert!(near(press(20., 490.), 107., 513.4));
        assert!(near(press(103., 503.), 107., 513.4));
        // Under the box (the strip under the field, a thread's box's padding under it) is past the text: its end.
        assert_eq!(press(300., 548.), None);
        assert_eq!(press(20., 560.), None);
        // It never leaves the text's room, however far from it.
        assert!(near(press(-5000., -5000.), 107., 513.4));
        assert!(near(press(5000., 547.), 693., 534.6));
    }

    // takePress: a press round the text that nothing under it took is one on the text, which starts no selection and
    // leaves nothing over the box a focus of its own to take; the caret goes where pressedPoint finds, or to the end.
    #[test]
    fn a_press_round_the_text_is_taken_as_one_on_it() {
        let file = include_str!("message_box.rs").replace("\r\n", "\n");
        let code = &file[..file.find("#[cfg(test)]").unwrap()];
        let at = &code[code.find("    pub fn take_press(").unwrap()..];
        let take = &at[..at.find("\n    }\n").unwrap()];
        assert!(take.contains("if window.default_prevented() {\n            return;\n        }\n        window.prevent_default();\n        window.focus(&self.focus_handle);"));
        assert!(take.contains("self.last_bounds.and_then(|shown| pressed_point(position, shown.extend(padding), padding))"));
        assert!(take.contains("at.map_or(self.content.len(), |p| self.index_for_mouse_position(p))"));
        assert!(take.contains("self.move_to(offset, cx);"));
        assert!(!take.contains("is_selecting"));
    }
}
