//! lib/markdown.ts for GPUI: a message's text as blocks (fenced code, headings, `-#` subtext, quotes, lists, lines)
//! whose inline text is runs: inline code, backslash escapes, markdown and bare links, the emphasis rules in the
//! source's order (`***`, `**`, `*`, `__`, `_`, `~~`, `||`), then `<@id>`, `<#id>` and `<:id:>`. A run is a style over
//! a piece of the text, which GPUI draws with TextRun.
use std::collections::HashMap;

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Div, FontStyle, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, Point, SharedString,
    StatefulInteractiveElement, StrikethroughStyle, Styled, StyledText, TextRun, UnderlineStyle, Window, div, px, relative,
};

use gpui::prelude::FluentBuilder as _;

use crate::theme::{Theme, faces};

pub const BOLD: u32 = 1;
pub const ITALIC: u32 = 2;
pub const UNDERLINE: u32 = 4;
pub const STRIKE: u32 = 8;
pub const SPOILER: u32 = 16;
pub const CODE: u32 = 32;
pub const MENTION: u32 = 64;
pub const ROOM: u32 = 128;
pub const UNKNOWN: u32 = 256;
pub const LINK: u32 = 512;
/// A search's word in a result (::highlight(search-hit)).
pub const HIT: u32 = 1024;
/// A custom emoji drawn as its picture: its data is its ID, and its text a space, which says nothing in a notification.
pub const CUSTOM: u32 = 2048;
/// MessageText's note after a message's text: its text is the room it takes at the end of the last line (note_room),
/// unseen, its data the note, drawn over that room (note_layer).
pub const NOTE: u32 = 4096;
/// A markdown link's text (`[text](url)`, msg-link), which LINK marks too: what app.css underlines at rest, where a bare
/// link (msg-bare-link) isn't.
pub const MD_LINK: u32 = 8192;
/// One of Duvet's own links, drawn as MessageText takes their clicks (LinkDrawing's duvet, #441): its data is the link
/// as card_link reads it. An invite's or a bot's is a button with the link's text (msg-duvet-link).
pub const DUVET: u32 = 1 << 14;
/// A message's link drawn as a chip of its room (DUVET too): its `#`, the room, its chevron.
pub const CHIP: u32 = 1 << 15;
/// A chip's `#` or chevron, in the second ink (CHIP too).
pub const CHIP_MARK: u32 = 1 << 16;

/// A chip's `#` before its room and its chevron after it, with the room its padding (`px-1.5`) and its gaps (`gap-1`)
/// take: three-per-em spaces, 5.3 px at 16 px.
const CHIP_HEAD: &str = "\u{2004}#\u{2004}";
const CHIP_TAIL: &str = "\u{2004}\u{203A}\u{2004}";

/// The note's type, 11 px in the interface's face (`font-sans text-[11px]`), 4 px after the text (`ml-1`), at 60% of the
/// text's ink (`opacity-60`).
const NOTE_SIZE: f32 = 11.;
const NOTE_MARGIN: f32 = 4.;
const NOTE_SHARE: f32 = 0.6;

/// The room an emoji takes in a message of emojis alone: an em space of Roboto's, 41 px at 40 px (JUMBO_EMOJI's 40 px
/// emojis). In any other line it takes twemoji::ROOM.
const LARGE_ROOM: &str = "\u{2003}";


/// A piece of inline text and its style; `atomic` pieces (code, mentions, links) aren't read for markers again.
#[derive(Clone, Debug, PartialEq)]
pub struct Seg {
    pub text: String,
    pub style: u32,
    pub atomic: bool,
    /// A link's URL, a mention's user ID, a room mention's room ID.
    pub data: Option<String>,
    /// A known member's mention's name colour, where the text takes them (inline_named, renderMarkdown's
    /// mentionStyles): an inline style, which wins over the tone's ink.
    pub name_color: Option<gpui::Hsla>,
}

impl Seg {
    fn plain(text: impl Into<String>, style: u32) -> Self {
        Seg { text: text.into(), style, atomic: false, data: None, name_color: None }
    }
    fn atom(text: impl Into<String>, style: u32, data: Option<String>) -> Self {
        Seg { text: text.into(), style, atomic: true, data, name_color: None }
    }
}

/// What a message's text sits on, which some of its pieces take their look from (`messageTextClass`,
/// lib/message-styles.ts, and the `--mention-ink` that lib/prism.ts sets).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// The page, a card or someone else's bubble (MESSAGE_TEXT_PLAIN): previews, a bio, embeds and components too.
    Page,
    /// One's own bubble, on the azure (MESSAGE_TEXT_OWN): its pieces take the bubble's ink.
    Own,
    /// A lit bubble (PRISM_BUBBLE) or a flat row under its wash (PRISM_WASH): the page's, its mentions in the violet that
    /// holds on that light (--duvet-mention-lit).
    Lit,
    /// A text drawn without the message text's classes (an interaction modal's, a notice's, a code theme's preview):
    /// app.css's look alone, a mention its chip.
    Bare,
}

/// What a click in the text lands on: a bare or markdown link (http or https), a member's mention, a room's mention, one
/// of Duvet's own links (its chip or button). A right-click also lands on a custom emoji (by its ID) and a code block
/// (its code), which take no click.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Link(String),
    User(String),
    Room(String),
    Emoji(String),
    Code(String),
    Duvet(crate::chat::duvet_links::DuvetLink),
}

/// What the view does with a click on a target, at the pointer's place: MessageText's handlers (a link opens in the
/// browser, a mention the member's profile beside its chip, a room mention the room).
pub type OnClick = Rc<dyn Fn(&Target, Point<Pixels>, &mut Window, &mut App)>;

/// What the text's IDs read as: members' names, rooms' names, custom emojis' names.
#[derive(Default, Clone)]
pub struct Names {
    pub users: HashMap<String, String>,
    pub rooms: HashMap<String, String>,
    pub emojis: HashMap<String, String>,
    /// Each member's name colour by user ID (members::name_color, the source's nameColors), which their mentions take in
    /// a message's text: MessageList passes them (mentionStyles), and nothing else does.
    pub colors: HashMap<String, gpui::Hsla>,
    /// A search's words, folded, which a result's text marks where they start a word.
    pub hits: Vec<String>,
    /// Clicks on links and mentions; without it the text is inert (a preview's notification text, a bio's names).
    pub on_click: Option<OnClick>,
    /// Right-clicks on what the text draws: its links (DefaultContextMenu's Open link and Copy link), its mentions, its
    /// custom emojis and its code blocks (their own menus, #445). The handler stops the right-click where it opens a menu.
    pub on_menu: Option<OnClick>,
    /// A bio's mentions take no pointer (ProfileBio's `[&_.msg-mention]:pointer-events-none`): they read their names
    /// but carry no ID, so no hand, hover or click lands on them, while the text's links keep theirs.
    pub inert_mentions: bool,
    /// LinkDrawing's duvet: a message's text (MessageText, in the chat and the previews) draws Duvet's own links as a
    /// message's chip and an invite's button. Without it those links are links, as in any other text.
    pub duvet: bool,
}

impl Names {
    /// The same names, with no clicks or menus of their own: a text that only reads them, as the reply bar's line (its
    /// bar has its own menu, and the source's bar hands its text's clicks to nothing).
    pub fn read_only(&self) -> Names {
        Names { users: self.users.clone(), rooms: self.rooms.clone(), emojis: self.emojis.clone(), colors: Default::default(), hits: vec![], on_click: None, on_menu: None, inert_mentions: false, duvet: false }
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// ESCAPE's characters: ASCII punctuation but `<`.
fn escapable(c: char) -> bool {
    c.is_ascii_punctuation() && c != '<'
}

/// Finds the first pair `open … close` in `s` from `from`, its inner text non-empty, as the rule's regex finds it.
fn find_pair(s: &str, delim: &str, rule: Rule) -> Option<(usize, usize, usize)> {
    let mut start = 0;
    while let Some(off) = s[start..].find(delim) {
        let open = start + off;
        let inner_start = open + delim.len();
        let ok_open = match rule {
            // `*x*`: the inner text starts and ends with a non-space that isn't *.
            Rule::Star => s[inner_start..].chars().next().is_some_and(|c| !c.is_whitespace() && c != '*'),
            // `_x_` isn't inside a word.
            Rule::Under => s[..open].chars().next_back().is_none_or(|c| !is_word(c)) && s[inner_start..].chars().next().is_some_and(|c| !c.is_whitespace() && c != '_'),
            Rule::Plain => true,
        };
        if ok_open {
            let mut search = inner_start + if matches!(rule, Rule::Plain) { 1.min(s.len() - inner_start) } else { 0 };
            while let Some(off2) = s.get(search..).and_then(|r| r.find(delim)) {
                let close = search + off2;
                let inner = &s[inner_start..close];
                let ok_close = !inner.is_empty()
                    && match rule {
                        Rule::Star => !inner.contains('*') && inner.chars().next_back().is_some_and(|c| !c.is_whitespace()),
                        Rule::Under => {
                            !inner.contains('_') && inner.chars().next_back().is_some_and(|c| !c.is_whitespace()) && s[close + delim.len()..].chars().next().is_none_or(|c| !is_word(c))
                        }
                        Rule::Plain => true,
                    };
                if ok_close {
                    return Some((open, close, delim.len()));
                }
                if !matches!(rule, Rule::Plain) {
                    break;
                }
                search = close + 1;
            }
        }
        start = open + delim.len().max(1);
    }
    None
}

#[derive(Clone, Copy)]
enum Rule {
    Plain,
    Star,
    Under,
}

/// The EMPHASIS rules, in their order, over the segments that aren't atomic.
fn emphasize(segs: Vec<Seg>) -> Vec<Seg> {
    let rules: [(&str, u32, Rule); 7] =
        [("***", BOLD | ITALIC, Rule::Plain), ("**", BOLD, Rule::Plain), ("*", ITALIC, Rule::Star), ("__", UNDERLINE, Rule::Plain), ("_", ITALIC, Rule::Under), ("~~", STRIKE, Rule::Plain), ("||", SPOILER, Rule::Plain)];
    let mut segs = segs;
    for (delim, flag, rule) in rules {
        let mut out = vec![];
        for seg in segs {
            if seg.atomic {
                out.push(seg);
                continue;
            }
            let mut rest = seg.text.as_str();
            loop {
                match find_pair(rest, delim, rule) {
                    Some((open, close, len)) => {
                        if open > 0 {
                            out.push(Seg::plain(&rest[..open], seg.style));
                        }
                        out.push(Seg::plain(&rest[open + len..close], seg.style | flag));
                        rest = &rest[close + len..];
                    }
                    None => {
                        if !rest.is_empty() {
                            out.push(Seg::plain(rest, seg.style));
                        }
                        break;
                    }
                }
            }
        }
        segs = out;
    }
    segs
}

/// `<@id>`, `<#id>` and `<:id:>`, in one pass over the non-atomic text.
fn mentions(segs: Vec<Seg>, names: &Names) -> Vec<Seg> {
    let mut out = vec![];
    for seg in segs {
        if seg.atomic {
            out.push(seg);
            continue;
        }
        let s = seg.text.as_str();
        let mut at = 0;
        let mut i = 0;
        let bytes = s.as_bytes();
        while i < bytes.len() {
            if bytes[i] == b'<' {
                if let Some(end) = s[i..].find('>') {
                    let inner = &s[i + 1..i + end];
                    let hexish = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
                    let piece = if let Some(id) = inner.strip_prefix('@').filter(|t| hexish(t)) {
                        let known = names.users.get(id).filter(|_| crate::common::is_uuid(id));
                        let name = known.cloned().unwrap_or_else(|| id.chars().take(8).collect());
                        Some(Seg::atom(format!("@{name}"), seg.style | MENTION | if known.is_some() { 0 } else { UNKNOWN }, known.filter(|_| !names.inert_mentions).map(|_| id.to_string())))
                    } else if let Some(id) = inner.strip_prefix('#').filter(|t| hexish(t)) {
                        match names.rooms.get(id) {
                            Some(n) => Some(Seg::atom(format!("#{n}"), seg.style | ROOM, Some(id.to_string()))),
                            None => Some(Seg::atom(format!("#{}", crate::i18n::t("chat_room_unknown")), seg.style | ROOM | UNKNOWN, None)),
                        }
                    } else if let Some(id) = inner.strip_prefix(':').and_then(|t| t.strip_suffix(':')).filter(|t| hexish(t)) {
                        // Drawn from the API's /emojis/{id}, a Space's the reader isn't in too; one whose picture
                        // didn't load reads as its name, `:emoji:` when the reader's Spaces don't have it.
                        if crate::common::is_uuid(id) && !crate::ui::twemoji::failed(&format!("{}/emojis/{id}", crate::common::host_url())) {
                            Some(Seg::atom(" ", seg.style | CUSTOM, Some(id.to_string())))
                        } else {
                            let name = names.emojis.get(id).cloned().unwrap_or_else(|| crate::i18n::t("chat_emoji_unknown"));
                            Some(Seg::atom(format!(":{name}:"), seg.style, Some(id.to_string())))
                        }
                    } else {
                        None
                    };
                    if let Some(p) = piece {
                        if i > at {
                            out.push(Seg::plain(&s[at..i], seg.style));
                        }
                        out.push(p);
                        i += end + 1;
                        at = i;
                        continue;
                    }
                }
            }
            i += 1;
        }
        if at < s.len() {
            out.push(Seg::plain(&s[at..], seg.style));
        }
    }
    out
}

/// A bare link's end, as the mobile app reads one: up to a space, `<` or `>`; a `(…)` only whole, without the `.,;:!?`
/// or `]}"'` at its end.
fn bare_link_end(s: &str) -> usize {
    let mut end = s.find(|c: char| c.is_whitespace() || c == '<' || c == '>').unwrap_or(s.len());
    loop {
        let link = &s[..end];
        let last = link.chars().next_back();
        match last {
            Some(c) if ".,;:!?]}\"'".contains(c) => end -= c.len_utf8(),
            Some(')') if link.matches('(').count() < link.matches(')').count() => end -= 1,
            _ => break,
        }
    }
    end
}

/// The inline reading of a line: code, escapes, markdown links, bare links, emphasis, then mentions.
pub fn inline(line: &str, names: &Names) -> Vec<Seg> {
    let segs = inline_raw(line, names);
    if names.hits.is_empty() { segs } else { mark_hits(segs, &names.hits) }
}

/// inline as renderMarkdown reads a message's text, with mentionStyles: each known member's mention in their name's
/// colour, where the names have one; and with its LinkDrawing, Duvet's own links as their chips and buttons, where the
/// names draw them (MessageText's). renderMarkdownLine (render_line, render_lines) takes neither.
fn inline_named(line: &str, names: &Names) -> Vec<Seg> {
    let mut segs = inline_raw(line, names);
    if names.duvet {
        segs = duvet_links(segs, &names.rooms);
    }
    if !names.hits.is_empty() {
        segs = mark_hits(segs, &names.hits);
    }
    for s in segs.iter_mut().filter(|s| s.style & MENTION != 0) {
        s.name_color = s.data.as_ref().and_then(|id| names.colors.get(id)).copied();
    }
    segs
}

/// linkHtml with duvet: a bare link that's one of Duvet's own, read as card_link reads it (as its card reads it), drawn
/// as MessageText takes its click: a message's as a chip of its room, as the rooms the reader can view name it (else
/// `#unknown`, and "Direct message" for a conversation's), an invite's or a bot's as a button with the link. What follows
/// the card's link in the bare link is text. A markdown link stays one.
fn duvet_links(segs: Vec<Seg>, rooms: &HashMap<String, String>) -> Vec<Seg> {
    use crate::chat::duvet_links::{DuvetLink, card_link, parse_duvet_link};
    let mut out = Vec::with_capacity(segs.len());
    for seg in segs {
        let bare = seg.style & LINK != 0 && seg.style & MD_LINK == 0;
        let Some((url, card, link)) = seg.data.as_deref().filter(|_| bare).and_then(|url| {
            let card = card_link(url);
            Some((url.to_string(), card.to_string(), parse_duvet_link(card)?))
        }) else {
            out.push(seg);
            continue;
        };
        let style = seg.style & !LINK | DUVET;
        match &link {
            DuvetLink::Message(m) => {
                let room = match &m.conversation {
                    Some(_) => crate::i18n::t("chat_link_direct_message"),
                    None => rooms.get(&m.room).cloned().unwrap_or_else(|| crate::i18n::t("chat_room_unknown")),
                };
                out.push(Seg::atom(CHIP_HEAD, style | CHIP | CHIP_MARK, Some(card.clone())));
                out.push(Seg::atom(room, style | CHIP, Some(card.clone())));
                out.push(Seg::atom(CHIP_TAIL, style | CHIP | CHIP_MARK, Some(card.clone())));
            }
            _ => out.push(Seg::atom(card.clone(), style, Some(card.clone()))),
        }
        if card.len() < url.len() {
            out.push(Seg::atom(&url[card.len()..], seg.style & !LINK, None));
        }
    }
    out
}

/// fold: a character lower-cased and stripped of its accents, one for one, as the API's search_fold.
pub fn fold_char(c: char) -> char {
    use unicode_normalization::UnicodeNormalization;
    let base = c.nfd().next().unwrap_or(c);
    let mut lower = base.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(l), None) => l,
        _ => c,
    }
}

/// The search's words where they start a word, through its end (a one-letter word only alone), as HIT.
pub fn mark_hits(segs: Vec<Seg>, hits: &[String]) -> Vec<Seg> {
    let alnum = |c: char| c.is_alphanumeric();
    let mut out = vec![];
    for seg in segs {
        if seg.style & (CODE | MENTION | ROOM | CHIP) != 0 {
            out.push(seg);
            continue;
        }
        let chars: Vec<(usize, char)> = seg.text.char_indices().collect();
        let folded: Vec<char> = chars.iter().map(|(_, c)| fold_char(*c)).collect();
        let mut marks: Vec<(usize, usize)> = vec![];
        let mut k = 0;
        while k < chars.len() {
            let starts_word = alnum(folded[k]) && (k == 0 || !alnum(folded[k - 1]));
            let mut hit_end = None;
            if starts_word {
                for w in hits {
                    let wc: Vec<char> = w.chars().collect();
                    if folded[k..].starts_with(&wc) {
                        let mut e = k + wc.len();
                        if wc.len() > 1 {
                            while e < chars.len() && alnum(folded[e]) {
                                e += 1;
                            }
                        } else if e < chars.len() && alnum(folded[e]) {
                            continue;
                        }
                        hit_end = Some(hit_end.map_or(e, |h: usize| h.max(e)));
                    }
                }
            }
            match hit_end {
                Some(e) => {
                    marks.push((k, e));
                    k = e;
                }
                None => k += 1,
            }
        }
        if marks.is_empty() {
            out.push(seg);
            continue;
        }
        let byte = |i: usize| chars.get(i).map(|c| c.0).unwrap_or(seg.text.len());
        let mut at = 0;
        for (a, b) in marks {
            if a > at {
                out.push(Seg { text: seg.text[byte(at)..byte(a)].to_string(), ..seg.clone() });
            }
            out.push(Seg { text: seg.text[byte(a)..byte(b)].to_string(), style: seg.style | HIT, ..seg.clone() });
            at = b;
        }
        if at < chars.len() {
            out.push(Seg { text: seg.text[byte(at)..].to_string(), ..seg.clone() });
        }
    }
    out
}

fn inline_raw(line: &str, names: &Names) -> Vec<Seg> {
    let mut segs: Vec<Seg> = vec![];
    let mut buf = String::new();
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut k = 0;
    let flush = |buf: &mut String, segs: &mut Vec<Seg>| {
        if !buf.is_empty() {
            segs.push(Seg::plain(std::mem::take(buf), 0));
        }
    };
    while k < chars.len() {
        let (i, c) = chars[k];
        // An odd run of backslashes before a backtick or punctuation escapes it.
        if c == '\\' {
            if let Some(&(_, next)) = chars.get(k + 1) {
                if escapable(next) {
                    flush(&mut buf, &mut segs);
                    segs.push(Seg::atom(next.to_string(), 0, None));
                    k += 2;
                    continue;
                }
            }
        }
        if c == '`' {
            if let Some(end) = line[i + 1..].find('`') {
                let code = &line[i + 1..i + 1 + end];
                if !code.is_empty() && !code.contains('\n') {
                    flush(&mut buf, &mut segs);
                    segs.push(Seg::atom(code, CODE, None));
                    let stop = i + 1 + end + 1;
                    while k < chars.len() && chars[k].0 < stop {
                        k += 1;
                    }
                    continue;
                }
            }
        }
        if c == '[' {
            if let Some(close) = line[i..].find("](") {
                let text = &line[i + 1..i + close];
                let rest = &line[i + close + 2..];
                if !text.contains(']') && !text.is_empty() && (rest.starts_with("http://") || rest.starts_with("https://")) {
                    if let Some(paren) = rest.find(')') {
                        let url = &rest[..paren];
                        if !url.contains(char::is_whitespace) {
                            flush(&mut buf, &mut segs);
                            for mut s in emphasize(vec![Seg::plain(text, 0)]) {
                                s.style |= LINK | MD_LINK;
                                s.atomic = true;
                                s.data = Some(url.to_string());
                                segs.push(s);
                            }
                            let stop = i + close + 2 + paren + 1;
                            while k < chars.len() && chars[k].0 < stop {
                                k += 1;
                            }
                            continue;
                        }
                    }
                }
            }
        }
        if (c == 'h' && (line[i..].starts_with("http://") || line[i..].starts_with("https://"))) && !line[..i].ends_with("](") {
            let end = bare_link_end(&line[i..]);
            if end > "https://".len().min(end) && end > 8 {
                flush(&mut buf, &mut segs);
                let url = &line[i..i + end];
                segs.push(Seg::atom(url, LINK, Some(url.to_string())));
                let stop = i + end;
                while k < chars.len() && chars[k].0 < stop {
                    k += 1;
                }
                continue;
            }
        }
        buf.push(c);
        k += 1;
    }
    flush(&mut buf, &mut segs);
    mentions(emphasize(segs), names)
}

/// Whether a character is drawn from Twemoji, as the source's `unicode-range` gives it the emoji (those Roboto has, as
/// © ® ™ and the arrows, stay Roboto's, as the browser draws them from the first face that has them).
pub fn is_emoji_char(c: char) -> bool {
    matches!(c as u32,
        0x203C | 0x2049 | 0x231A..=0x231B | 0x2328 | 0x23CF | 0x23E9..=0x23F3 | 0x23F8..=0x23FA | 0x24C2 | 0x25AA..=0x25AB
        | 0x25B6 | 0x25C0 | 0x25FB..=0x25FE | 0x2600..=0x27BF | 0x2934..=0x2935 | 0x2B05..=0x2B07 | 0x2B1B..=0x2B1C
        | 0x2B50 | 0x2B55 | 0x3030 | 0x303D | 0x3297 | 0x3299 | 0xFE0F | 0x200D | 0x1F000..=0x1FAFF | 0xE0020..=0xE007F)
}

/// largeEmojis: a text of nothing but emojis (custom ones `<:id:>` too) and spaces, five at most, which shows them large.
pub fn large_emojis(text: &str) -> bool {
    use unicode_segmentation::UnicodeSegmentation;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut count = 0;
    let mut rest = trimmed;
    let mut plain = String::new();
    // The custom ones first: `<:` and a UUID's characters up to `:>`.
    while let Some(i) = rest.find("<:") {
        plain.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        match after.find(":>") {
            Some(j) if j > 0 && after[..j].chars().all(|c| c.is_ascii_hexdigit() || c == '-') => {
                count += 1;
                rest = &after[j + 2..];
            }
            _ => {
                plain.push_str("<:");
                rest = after;
            }
        }
    }
    plain.push_str(rest);
    for g in plain.graphemes(true) {
        if g.chars().all(char::is_whitespace) {
            continue;
        }
        let emoji = crate::ui::twemoji::is_emoji(g);
        if !emoji {
            return false;
        }
        count += 1;
    }
    count > 0 && count <= 5
}

/// A text cut where emoji start and stop: (piece, is emoji).
pub fn emoji_pieces(text: &str) -> Vec<(&str, bool)> {
    let mut out = vec![];
    let mut start = 0;
    let mut current: Option<bool> = None;
    for (i, c) in text.char_indices() {
        let e = is_emoji_char(c);
        match current {
            Some(was) if was != e => {
                out.push((&text[start..i], was));
                start = i;
                current = Some(e);
            }
            None => current = Some(e),
            _ => {}
        }
    }
    if let Some(was) = current {
        out.push((&text[start..], was));
    }
    out
}

/// How a piece looks under the pointer, as MessageText's rules have it: a link, and a known member's mention, underlined
/// in their ink (`[&_.msg-link:hover]:underline`, `[&_.msg-bare-link:hover]:underline`,
/// `[&_.msg-mention[data-user-id]:hover]:underline`); a room's mention on the accent at 26% (`.msg-room-mention:hover`),
/// as a mention's chip is without the message text's classes (app.css's `.msg-mention[data-user-id]:hover`); a spoiler
/// as it shows its text (`.msg-spoiler:hover`, #371), its runs then.
#[derive(Clone, Debug, PartialEq)]
enum Hover {
    Underline(gpui::Hsla),
    Fill(gpui::Hsla),
    Show(Vec<TextRun>),
}

/// A piece's hover, by its style, the tone it sits on and its ink at rest, which its line takes (currentColor): none
/// for a mention nobody knows or a room the reader can't view, which open nothing, nor for what a spoiler hides; nor in
/// one's own bubble for a link, always underlined there, or a room's mention, whose white wins over app.css's hover
/// (MESSAGE_TEXT_OWN's utilities); nor, without the message text's classes, for a markdown link, always underlined there.
/// One of Duvet's own links shows its hover in every tone: a message's chip on the ink at 15% (hover:bg-duvet-ink/15),
/// an invite's button underlined (msg-duvet-link takes none of a link's rules).
fn hover_of(style: u32, tone: Tone, ink: gpui::Hsla, th: &Theme) -> Option<Hover> {
    if style & (UNKNOWN | SPOILER) != 0 || tone == Tone::Own && style & (LINK | ROOM) != 0 || tone == Tone::Bare && style & MD_LINK != 0 {
        None
    } else if style & CHIP != 0 {
        Some(Hover::Fill(crate::theme::mix_alpha(th.c.ink, 0.15)))
    } else if style & (LINK | DUVET) != 0 || style & MENTION != 0 && tone != Tone::Bare {
        Some(Hover::Underline(ink))
    } else if style & (MENTION | ROOM) != 0 {
        Some(Hover::Fill(crate::theme::mix_alpha(th.c.accent, 0.26)))
    } else {
        None
    }
}

/// A spoiler's fill (#371): MESSAGE_TEXT's --spoiler-fill, hiding or showing its text (the field on the page and on
/// Prism's light, white at 16% in one's own bubble), or without the message text's classes app.css's second ink, at 30%
/// hiding it and 20% showing it. The specks that drift over it while hidden aren't drawn.
fn spoiler_fill(tone: Tone, shown: bool, th: &Theme) -> gpui::Hsla {
    match tone {
        Tone::Page | Tone::Lit => th.c.field,
        Tone::Own => crate::theme::mix_alpha(gpui::white(), 0.16),
        Tone::Bare => crate::theme::mix_alpha(th.c.ink2, if shown { 0.2 } else { 0.3 }),
    }
}

/// The runs with the piece at `range` lit: its line under what of it is text (a browser draws none under an emoji's
/// picture), its deeper fill, or a spoiler's runs as it shows its text.
fn lit_runs(runs: &[TextRun], range: &Range<usize>, hover: &Hover) -> Vec<TextRun> {
    let mut at = 0;
    let shown: &[TextRun] = match hover {
        Hover::Show(shown) => shown.as_slice(),
        _ => &[],
    };
    let mut shown = shown.iter();
    runs.iter()
        .map(|run| {
            let mut lit = run.clone();
            if range.contains(&at) {
                match hover {
                    Hover::Underline(color) if run.color.a > 0. => lit.underline = Some(UnderlineStyle { thickness: px(1.), color: Some(*color), wavy: false }),
                    Hover::Underline(_) => {}
                    Hover::Fill(fill) => lit.background_color = Some(*fill),
                    Hover::Show(_) => lit = shown.next().cloned().unwrap_or(lit),
                }
            }
            at += run.len;
            lit
        })
        .collect()
}

/// The runs of a line's segments, on the content font at `size`, on `tone`: the text, what its clicks land on, the
/// pictures drawn over it, where its custom emojis are (by their IDs), which only a right-click lands on, and, when some
/// of its pieces show a hover, its runs and those pieces.
#[allow(clippy::type_complexity)]
fn styled(segs: &[Seg], size: f32, base_weight: FontWeight, ink: gpui::Hsla, tone: Tone, th: &Theme) -> (StyledText, Vec<(Range<usize>, Target)>, Vec<(Range<usize>, String)>, Vec<(Range<usize>, Target)>, Option<(Vec<TextRun>, Vec<(Range<usize>, Hover)>)>) {
    let mut text = String::new();
    let mut runs = vec![];
    let mut targets = vec![];
    let mut pieces: Vec<(Range<usize>, Hover)> = vec![];
    let mut customs = vec![];
    let mut emojis = vec![];
    for s in segs {
        if s.text.is_empty() {
            continue;
        }
        if s.style & NOTE != 0 {
            // The note's room: the text's face, unseen, under the note drawn over it.
            text.push_str(&s.text);
            runs.push(TextRun { len: s.text.len(), font: gpui::font(faces::CONTENT), color: gpui::transparent_black(), background_color: None, underline: None, strikethrough: None });
            continue;
        }
        let room = if size >= 40. { LARGE_ROOM } else { crate::ui::twemoji::ROOM };
        if s.style & CUSTOM != 0 {
            let start = text.len();
            text.push_str(room);
            let id = s.data.clone().unwrap_or_default();
            emojis.push((start..text.len(), Target::Emoji(id.clone())));
            customs.push((start..text.len(), format!("{}/emojis/{id}", crate::common::host_url())));
            runs.push(TextRun { len: room.len(), font: gpui::font(faces::CONTENT), color: gpui::transparent_black(), background_color: None, underline: None, strikethrough: None });
            continue;
        }
        let start = text.len();
        let code = s.style & CODE != 0;
        // In one's own bubble, on the azure, the fills are washes of white and links and chips take the bubble's ink
        // (MESSAGE_TEXT_OWN).
        let own = tone == Tone::Own;
        // A member's mention is their name in bold with no fill (MESSAGE_TEXT's .msg-mention), whether or not anyone
        // knows them; without the message text's classes it stays app.css's chip, at 500 as a room's mention is.
        let mention = s.style & MENTION != 0 && tone != Tone::Bare;
        let mut font = gpui::font(if code { faces::MONO } else { faces::CONTENT });
        font.weight = if s.style & BOLD != 0 || mention { FontWeight::BOLD } else if s.style & (MENTION | ROOM) != 0 { FontWeight::MEDIUM } else { base_weight };
        font.style = if s.style & ITALIC != 0 { FontStyle::Italic } else { FontStyle::Normal };
        let mut color = ink;
        let mut background = None;
        if code {
            // A small filled box: the field, white at 18% in one's own bubble, or app.css's sunk fill in the first ink
            // without the message text's classes, whose 1 px line, corners and padding a text run can't draw.
            background = Some(match tone {
                Tone::Page | Tone::Lit => th.c.field,
                Tone::Own => crate::theme::mix_alpha(gpui::white(), 0.18),
                Tone::Bare => th.c.sunk,
            });
            if tone == Tone::Bare {
                color = th.c.ink;
            }
        }
        if mention {
            // Their name's colour where the message list gives one, else the tone's --mention-ink: the violet on the
            // page, the bubble's own ink in one's own (which the list gives no name colours), the lit violet on Prism's
            // light.
            color = match tone {
                Tone::Own => ink,
                Tone::Lit => s.name_color.unwrap_or(th.c.mention_lit),
                Tone::Page | Tone::Bare => s.name_color.unwrap_or(th.c.chosen_ink),
            };
        } else if s.style & ROOM != 0 && own {
            // A room's mention, known or not, on white at 20% in the bubble's ink.
            background = Some(crate::theme::mix_alpha(gpui::white(), 0.2));
        } else if s.style & (MENTION | ROOM) != 0 {
            if s.style & UNKNOWN != 0 && s.style & ROOM != 0 {
                color = th.c.ink2;
                background = Some(crate::theme::mix_alpha(th.c.ink2, 0.15));
            } else {
                color = th.c.accent_text;
                background = Some(th.c.accent_tint);
            }
        }
        if s.style & LINK != 0 && !own {
            color = th.c.accent_text;
        }
        if s.style & DUVET != 0 {
            // One of Duvet's own links, in the ink (text-duvet-ink), or the bubble's in one's own (text-inherit); a
            // message's chip on the ink at 10% (bg-duvet-ink/10), its room at 500 between its `#` and its chevron in
            // the second ink. shortcut: a run draws neither the chip's line, corners and 12 px type nor its title (its
            // Space and room, which its card under the text shows); draw the chip as an element of its own if they
            // ever matter.
            color = if s.style & CHIP_MARK != 0 { th.c.ink2 } else if own { ink } else { th.c.ink };
            if s.style & CHIP != 0 {
                background = Some(crate::theme::mix_alpha(th.c.ink, 0.1));
                if s.style & CHIP_MARK == 0 {
                    font.weight = FontWeight::MEDIUM;
                }
            }
        }
        // Its hover's line is in its ink at rest: a search's mark and a spoiler don't change what currentColor is.
        let hover = hover_of(s.style, tone, color, th);
        if s.style & HIT != 0 {
            background = Some(th.c.mark);
            color = th.c.ink;
        }
        // A spoiler hides its text on its fill, and under the pointer shows it in its pieces' own inks, on their own
        // fills or else on its own (#371).
        let shows = (s.style & SPOILER != 0).then(|| (color, background.unwrap_or(spoiler_fill(tone, true, th))));
        if s.style & SPOILER != 0 {
            background = Some(spoiler_fill(tone, false, th));
            color = gpui::transparent_black();
        }
        // Links are the accent's ink, underlined only under the pointer (MESSAGE_TEXT_PLAIN); in one's own bubble, the
        // bubble's ink, always underlined; without the message text's classes a markdown link is underlined at rest
        // (app.css's .msg-link), a bare one not.
        let lined = own && s.style & LINK != 0 || tone == Tone::Bare && s.style & MD_LINK != 0;
        let underline = (s.style & UNDERLINE != 0 || lined).then(|| UnderlineStyle { thickness: px(1.), color: Some(color), wavy: false });
        let strikethrough = (s.style & STRIKE != 0).then(|| StrikethroughStyle { thickness: px(1.), color: Some(color) });
        // Emojis are Twemoji's pictures (renderEmoji), over the room the text leaves them; in code, under a spoiler,
        // or when the picture didn't load, the Twemoji font's glyph, in a run of its own (GPUI's Linux text system
        // takes no fallback family per run).
        let pictures = !code && s.style & SPOILER == 0;
        let mut shown = vec![];
        for (r, emoji) in crate::ui::twemoji::emoji_graphemes(&s.text) {
            let piece = &s.text[r];
            let url = crate::ui::twemoji::twemoji_url(piece, size >= 40.);
            if emoji && pictures && !crate::ui::twemoji::failed(&url) {
                let at = text.len();
                text.push_str(room);
                customs.push((at..text.len(), url));
                runs.push(TextRun { len: room.len(), font: gpui::font(faces::CONTENT), color: gpui::transparent_black(), background_color: background, underline, strikethrough });
                continue;
            }
            text.push_str(piece);
            let f = if emoji { gpui::font(faces::EMOJI) } else { font.clone() };
            let run = TextRun { len: piece.len(), font: f, color, background_color: background, underline, strikethrough };
            if let Some((shown_ink, shown_fill)) = shows {
                let lines = (underline.map(|u| UnderlineStyle { color: Some(shown_ink), ..u }), strikethrough.map(|t| StrikethroughStyle { color: Some(shown_ink), ..t }));
                shown.push(TextRun { color: shown_ink, background_color: Some(shown_fill), underline: lines.0, strikethrough: lines.1, ..run.clone() });
            }
            runs.push(run);
        }
        if s.style & SPOILER != 0 {
            // A spoiler's segments (its mentions, a search's word in it) are one piece, as its one span is.
            // shortcut: a custom emoji in a spoiler splits it into two pieces; join them if that ever shows.
            match pieces.last_mut() {
                Some((r, Hover::Show(all))) if r.end == start => {
                    r.end = text.len();
                    all.extend(shown);
                }
                _ => pieces.push((start..text.len(), Hover::Show(shown))),
            }
        }
        if let Some(target) = target_of(s) {
            if let Some(hover) = hover {
                // A link's segments (its emphasis, a search's word in it) are one piece, as its one <a> is.
                // shortcut: two links to one URL that touch are one piece too; tell them apart if that ever shows.
                let joins = targets.last().is_some_and(|(r, t): &(Range<usize>, Target)| r.end == start && *t == target);
                match pieces.last_mut() {
                    Some((r, _)) if joins && r.end == start => r.end = text.len(),
                    _ => pieces.push((start..text.len(), hover)),
                }
            }
            targets.push((start..text.len(), target));
        }
    }
    let lit = (!pieces.is_empty()).then(|| (runs.clone(), pieces));
    (StyledText::new(SharedString::from(text)).with_runs(runs), targets, customs, emojis, lit)
}

/// The emojis' pictures (Twemoji's, and custom ones from /emojis/{id}) over the room the text left them, where its
/// layout put that room: centred on their line, `side` px square, an animated one's frames in turn. With motion
/// reduced, an animated one keeps its first frame but while the pointer is on the text, what holds them (#399).
fn custom_emojis_layer(layout: gpui::TextLayout, customs: Vec<(Range<usize>, String)>, side: f32) -> impl IntoElement {
    gpui::canvas(
        |bounds, window, _| crate::motion::reduced().then(|| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal)),
        move |_, text, window, cx| {
            let line_height = layout.line_height();
            let moving = crate::ui::focus::keyed_focus_in() || text.as_ref().is_some_and(|text| crate::ui::picture::pointed_at(text, window));
            crate::ui::picture::moving_while(moving, || {
                for (range, url) in &customs {
                    let (Some(start), Some(end)) = (layout.position_for_index(range.start), layout.position_for_index(range.end)) else { continue };
                    let at = crate::ui::twemoji::drawn_at(start, end, layout.bounds().left());
                    let origin = gpui::point(at.x, at.y + (line_height - px(side)) / 2.);
                    crate::ui::twemoji::paint_picture(url, gpui::Bounds::new(origin, gpui::size(px(side), px(side))), window, cx);
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The room a note takes at the end of the text's last line, in the text's face at `size`: a space, where the line may
/// break before the note, then one word of apostrophes as wide as the note and its margin, so the note goes onto the next
/// line whole. The widths are the characters' advances; one Inter hasn't (Han, Hangul, Thai) counts as an em, about
/// what those take.
fn note_room(note: &str, size: f32, cx: &App) -> String {
    let ts = cx.text_system();
    let (sans, content) = (ts.resolve_font(&gpui::font(faces::SANS)), ts.resolve_font(&gpui::font(faces::CONTENT)));
    let width: f32 = note.chars().map(|c| ts.advance(sans, px(NOTE_SIZE), c).map(|a| f32::from(a.width)).unwrap_or(NOTE_SIZE)).sum();
    let step = ts.advance(content, px(size), '\'').map(|a| f32::from(a.width)).unwrap_or(size * 0.2).max(0.5);
    format!(" {}", "'".repeat(((width + NOTE_MARGIN) / step).ceil() as usize))
}

/// The note drawn over the room at the end of the text (`room` bytes, its space first): from where the room's word
/// starts, which is the line's start when the note went onto a line of its own, and on the line's baseline, as an
/// inline span sits.
fn note_layer(layout: gpui::TextLayout, room: usize, note: String, ink: gpui::Hsla) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |_, _, window, cx| {
            let end = layout.len();
            let (Some(at), Some(line)) = (layout.position_for_index(end), layout.line_layout_for_index(end)) else { return };
            let l = &line.unwrapped_layout;
            // The room's word, as laid out, ends where the text does.
            let word = l.x_for_index(end) - l.x_for_index(end + 1 - room);
            let baseline = at.y + (layout.line_height() - l.ascent - l.descent) / 2. + l.ascent;
            let run = TextRun { len: note.len(), font: gpui::font(faces::SANS), color: crate::theme::mix_alpha(ink, NOTE_SHARE), background_color: None, underline: None, strikethrough: None };
            let shaped = window.text_system().shape_line(SharedString::from(note.clone()), px(NOTE_SIZE), &[run], None);
            if let Err(err) = shaped.paint(gpui::point(at.x - word + px(NOTE_MARGIN), baseline - shaped.ascent), shaped.ascent + shaped.descent, window, cx) {
                eprintln!("message note: {err:#}");
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The note on a line of its own, where the text ends in a block (code, a list, a quote, a heading, subtext), as the
/// source's span after a block element.
fn note_line(note: &str, ink: gpui::Hsla) -> AnyElement {
    div().ml(px(NOTE_MARGIN)).font_family(faces::SANS).text_size(px(NOTE_SIZE)).text_color(crate::theme::mix_alpha(ink, NOTE_SHARE)).child(note.to_string()).into_any_element()
}

/// What a click on a piece of text opens: an http(s) link (a `duvet://` one is text), a known member's mention (one
/// nobody knows is a name with no pointer), a room the reader can view (`#unknown` opens nothing), one of Duvet's own
/// links by what it names.
fn target_of(s: &Seg) -> Option<Target> {
    let data = s.data.clone()?;
    if s.style & DUVET != 0 {
        return crate::chat::duvet_links::parse_duvet_link(&data).map(Target::Duvet);
    }
    if s.style & LINK != 0 {
        return (data.starts_with("http://") || data.starts_with("https://")).then_some(Target::Link(data));
    }
    if s.style & UNKNOWN != 0 {
        return None;
    }
    if s.style & MENTION != 0 {
        return Some(Target::User(data));
    }
    if s.style & ROOM != 0 {
        return Some(Target::Room(data));
    }
    None
}

/// The drawn text, on `tone`, its links and mentions taking clicks when the view hands it a handler, and right-clicks
/// with its custom emojis when it hands one for them; its spoilers show their text under the pointer.
#[allow(clippy::too_many_arguments)]
fn text_el(segs: &[Seg], size: f32, base_weight: FontWeight, ink: gpui::Hsla, tone: Tone, th: &Theme, names: &Names, key: usize) -> AnyElement {
    let (text, targets, customs, emojis, lit) = styled(segs, size, base_weight, ink, tone, th);
    let layout = text.layout().clone();
    // A text with custom emojis draws their pictures over it, from its own layout, and one with a note at its end the
    // note over the room it left it.
    let mut layers: Vec<AnyElement> = vec![];
    if !customs.is_empty() {
        layers.push(custom_emojis_layer(layout.clone(), customs, if size >= 40. { 40. } else { size * crate::ui::twemoji::SIDE }).into_any_element());
    }
    if let Some((room, note)) = segs.last().filter(|s| s.style & NOTE != 0).and_then(|s| Some((s.text.len(), s.data.clone()?))) {
        layers.push(note_layer(layout.clone(), room, note, ink).into_any_element());
    }
    // The text's own ID, which its click's box and its hover's state go by.
    let id = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        segs.iter().for_each(|s| s.text.hash(&mut h));
        SharedString::from(format!("md-{key}-{:x}", h.finish()))
    };
    // The piece under the pointer shows its hover: a link's or a mention's where they take clicks, a spoiler's anywhere.
    let lit = lit.map(|(runs, pieces)| (runs, pieces.into_iter().filter(|(_, hover)| names.on_click.is_some() || matches!(hover, Hover::Show(_))).collect::<Vec<_>>()));
    let text = match lit.filter(|(_, pieces)| !pieces.is_empty()) {
        Some((runs, pieces)) => HoverText { id: id.clone(), text, runs, pieces: Rc::new(pieces) }.into_any_element(),
        None => text.into_any_element(),
    };
    let text = if layers.is_empty() { text.into_any_element() } else { div().relative().child(text).children(layers).into_any_element() };
    let menus = names.on_menu.is_some() && !emojis.is_empty();
    match (&names.on_click, targets.is_empty() && !menus) {
        (Some(on_click), false) => {
            let on_click = on_click.clone();
            // A div takes the click and the text's own layout says where it landed: GPUI's InteractiveText keeps the
            // press in element state that a message list's rows don't carry from one frame to the next.
            let (hover_layout, ranges): (gpui::TextLayout, Vec<Range<usize>>) = (layout.clone(), targets.iter().map(|(r, _)| r.clone()).collect());
            div()
                .id(id)
                .relative()
                // The pointer's hand over a link or a mention alone, as their CSS's cursor: pointer.
                .child(
                    gpui::canvas(
                        |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
                        move |_, hitbox, window, _| {
                            if let Ok(ix) = hover_layout.index_for_position(window.mouse_position()) {
                                if ranges.iter().any(|r| r.contains(&ix)) {
                                    window.set_cursor_style(gpui::CursorStyle::PointingHand, &hitbox);
                                }
                            }
                        },
                    )
                    .absolute()
                    .size_full(),
                )
                // What a right-click lands on goes to the view's menus, which stop it where they open one.
                .when_some(names.on_menu.clone(), |d, on_menu| {
                    let (layout, parts) = (layout.clone(), targets.iter().chain(emojis.iter()).cloned().collect::<Vec<_>>());
                    d.on_mouse_down(gpui::MouseButton::Right, move |ev, window, cx| {
                        let Ok(ix) = layout.index_for_position(ev.position) else { return };
                        if let Some((_, target)) = parts.iter().find(|(r, _)| r.contains(&ix)) {
                            on_menu(target, ev.position, window, cx);
                        }
                    })
                })
                .on_click(move |ev, window, cx| {
                    let at = ev.position();
                    let Ok(ix) = layout.index_for_position(at) else { return };
                    if let Some((_, target)) = targets.iter().find(|(r, _)| r.contains(&ix)) {
                        cx.stop_propagation();
                        on_click(target, at, window, cx);
                    }
                })
                .child(text)
                .into_any_element()
        }
        _ => text.into_any_element(),
    }
}

/// A text whose piece under the pointer shows its hover (#302). GPUI lays text out, in its runs, before it knows where
/// the pointer is, so the piece under it is kept from frame to frame, and a move onto another piece, or off one, draws
/// the text's view again with that piece's runs lit, once per change. No text is shaped again: GPUI's line cache keys
/// on the runs' fonts, not on their lines and fills.
struct HoverText {
    /// The text's own ID, which keeps its piece under the pointer apart from its siblings'.
    id: SharedString,
    text: StyledText,
    /// The text's runs at rest, which the lit piece's are made from.
    runs: Vec<TextRun>,
    pieces: Rc<Vec<(Range<usize>, Hover)>>,
}

/// The piece of a HoverText under the pointer, kept across frames.
#[derive(Default)]
struct UnderPointer(Rc<std::cell::Cell<Option<usize>>>);

fn under_pointer(id: &gpui::GlobalElementId, window: &mut Window) -> Rc<std::cell::Cell<Option<usize>>> {
    window.with_element_state(id, |state: Option<UnderPointer>, _| {
        let state = state.unwrap_or_default();
        (state.0.clone(), state)
    })
}

/// Which of the pieces the pointer is on, when it's on the text.
fn piece_under(hitbox: &gpui::Hitbox, layout: &gpui::TextLayout, pieces: &[(Range<usize>, Hover)], window: &Window) -> Option<usize> {
    if !hitbox.is_hovered(window) {
        return None;
    }
    let ix = layout.index_for_position(window.mouse_position()).ok()?;
    pieces.iter().position(|(r, _)| r.contains(&ix))
}

impl gpui::Element for HoverText {
    type RequestLayoutState = ();
    type PrepaintState = gpui::Hitbox;

    fn id(&self) -> Option<gpui::ElementId> {
        Some(self.id.clone().into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, id: Option<&gpui::GlobalElementId>, inspector_id: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (gpui::LayoutId, ()) {
        if let Some((range, hover)) = id.and_then(|id| under_pointer(id, window).get()).and_then(|i| self.pieces.get(i)) {
            let runs = lit_runs(&self.runs, range, hover);
            self.text = std::mem::replace(&mut self.text, StyledText::new("")).with_runs(runs);
        }
        gpui::Element::request_layout(&mut self.text, None, inspector_id, window, cx)
    }

    fn prepaint(&mut self, _: Option<&gpui::GlobalElementId>, inspector_id: Option<&gpui::InspectorElementId>, bounds: gpui::Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> gpui::Hitbox {
        gpui::Element::prepaint(&mut self.text, None, inspector_id, bounds, &mut (), window, cx);
        window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal)
    }

    fn paint(&mut self, id: Option<&gpui::GlobalElementId>, inspector_id: Option<&gpui::InspectorElementId>, bounds: gpui::Bounds<Pixels>, _: &mut (), hitbox: &mut gpui::Hitbox, window: &mut Window, cx: &mut App) {
        if let Some(id) = id {
            let lit = under_pointer(id, window);
            let (hitbox, layout, pieces) = (hitbox.clone(), self.text.layout().clone(), self.pieces.clone());
            // Laid out for a pointer that has moved since, or with the text moved under it: the next frame is right.
            let now = piece_under(&hitbox, &layout, &pieces, window);
            if now != lit.get() {
                lit.set(now);
                window.request_animation_frame();
            }
            let view = window.current_view();
            window.on_mouse_event(move |_: &gpui::MouseMoveEvent, phase, window, cx| {
                if phase != gpui::DispatchPhase::Capture {
                    return;
                }
                let now = piece_under(&hitbox, &layout, &pieces, window);
                if now != lit.get() {
                    lit.set(now);
                    cx.notify(view);
                }
            });
        }
        gpui::Element::paint(&mut self.text, None, inspector_id, bounds, &mut (), &mut (), window, cx);
    }
}

impl IntoElement for HoverText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

/// A block of the message.
enum Block {
    Code(Option<String>, String),
    Heading(u8, String),
    Subtext(String),
    Quote(String),
    List(bool, Vec<(usize, String)>),
    Line(String),
}

fn blocks(input: &str) -> Vec<Block> {
    let mut out = vec![];
    let mut rest = input;
    let mut text = String::new();
    // Fenced code blocks come out first, whole.
    while let Some(open) = rest.find("```") {
        let escaped = rest[..open].chars().rev().take_while(|c| *c == '\\').count() % 2 == 1;
        let after = &rest[open + 3..];
        match after.find("```") {
            Some(close) if !escaped => {
                text.push_str(&rest[..open]);
                let body = &after[..close];
                let (lang, code) = match body.find('\n') {
                    Some(nl) if body[..nl].chars().all(|c| c.is_alphanumeric() || "+#-".contains(c)) => (Some(body[..nl].to_string()).filter(|l| !l.is_empty()), &body[nl + 1..]),
                    _ => (None, body),
                };
                // The block stands on its own line: the line break before it ends the text, it adds no empty line.
                let before = std::mem::take(&mut text);
                out.extend(line_blocks(before.strip_suffix('\n').unwrap_or(&before)));
                out.push(Block::Code(lang, code.strip_suffix('\n').unwrap_or(code).to_string()));
                rest = &after[close + 3..];
                if let Some(r) = rest.strip_prefix('\n') {
                    rest = r;
                }
            }
            _ => {
                text.push_str(&rest[..open + 3]);
                rest = after;
            }
        }
    }
    text.push_str(rest);
    out.extend(line_blocks(&text));
    out
}

fn list_item(line: &str) -> Option<(bool, usize, String)> {
    let indent = line.len() - line.trim_start().len();
    let t = line.trim_start();
    if let Some(r) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
        return Some((false, indent, r.trim_start().to_string()));
    }
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 {
        let after = &t[digits..];
        if let Some(r) = after.strip_prefix(". ").or_else(|| after.strip_prefix(") ")) {
            return Some((true, indent, r.trim_start().to_string()));
        }
    }
    None
}

fn line_blocks(text: &str) -> Vec<Block> {
    if text.is_empty() {
        return vec![];
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = vec![];
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if let Some((ordered, _, _)) = list_item(line) {
            let mut items = vec![];
            while let Some((o, indent, item)) = lines.get(i).and_then(|l| list_item(l)) {
                if o != ordered && items.is_empty() {
                    break;
                }
                items.push((indent, item));
                i += 1;
            }
            out.push(Block::List(ordered, items));
            continue;
        }
        out.push(if let Some(r) = line.strip_prefix("### ") {
            Block::Heading(3, r.into())
        } else if let Some(r) = line.strip_prefix("## ") {
            Block::Heading(2, r.into())
        } else if let Some(r) = line.strip_prefix("# ") {
            Block::Heading(1, r.into())
        } else if let Some(r) = line.strip_prefix("-# ") {
            Block::Subtext(r.into())
        } else if let Some(r) = line.strip_prefix(">>> ").or_else(|| line.strip_prefix("> ")) {
            Block::Quote(r.into())
        } else {
            Block::Line(line.into())
        });
        i += 1;
    }
    out
}

/// noticeText: a notification's plain text, as renderMarkdownLine reads the message, each spoiler as ▮▮▮ so it hides
/// what the message hides, its whitespace collapsed; None for none.
pub fn notice_text(content: &str, names: &Names) -> Option<String> {
    let mut out = String::new();
    let mut in_spoiler = false;
    for seg in inline(&line_text(content), names) {
        let spoiler = seg.style & SPOILER != 0;
        if spoiler && !in_spoiler {
            out.push_str("▮▮▮");
        }
        in_spoiler = spoiler;
        if !spoiler {
            out.push_str(&seg.text);
        }
    }
    let text = out.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

/// renderMarkdown: the message's text drawn, at the content's 16 px.
/// renderMarkdownLine's text: a code block as inline code on one line (its whitespace collapsed), each line without
/// its block marker (a heading's, subtext's, a quote's, a list's), the lines joined with spaces.
pub fn line_text(content: &str) -> String {
    let mut out = String::new();
    let mut rest = content;
    while let Some(start) = rest.find("```") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 3..];
        let Some(end) = after.find("```") else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let block = &after[..end];
        // A first line of one word is the block's language.
        let code = match block.split_once('\n') {
            Some((lang, code)) if !lang.trim().contains(char::is_whitespace) => code,
            _ => block,
        };
        let code = code.split_whitespace().collect::<Vec<_>>().join(" ");
        if !code.is_empty() {
            out.push('`');
            out.push_str(&code.replace('`', "'"));
            out.push('`');
        }
        rest = &after[end + 3..];
    }
    out.push_str(rest);
    out.split('\n').map(strip_block_marker).collect::<Vec<_>>().join(" ")
}

fn strip_block_marker(line: &str) -> &str {
    for marker in ["# ", "## ", "### ", "-# ", ">>> ", "> "] {
        if let Some(rest) = line.strip_prefix(marker) {
            return rest;
        }
    }
    let trimmed = line.trim_start();
    if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
        return rest.trim_start();
    }
    let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 {
        let after = &trimmed[digits..];
        if let Some(rest) = after.strip_prefix(". ").or_else(|| after.strip_prefix(") ")) {
            return rest.trim_start();
        }
    }
    line
}

/// renderMarkdownLine: a text on one line (a reply's quote), its inline markdown, mentions, rooms and emojis drawn,
/// cut with an ellipsis where it doesn't fit. It takes no name colours, as renderMarkdownLine takes no mentionStyles.
pub fn render_line(content: &str, names: &Names, size: f32, ink: gpui::Hsla, tone: Tone, th: &Theme, key: usize) -> AnyElement {
    div().min_w_0().truncate().child(text_el(&inline(&line_text(content), names), size, FontWeight::NORMAL, ink, tone, th, names, key)).into_any_element()
}

/// The same text on `lines` lines at most (a notice's two, line-clamp-2), wrapping, then cut with an ellipsis.
#[allow(clippy::too_many_arguments)]
pub fn render_lines(content: &str, names: &Names, size: f32, ink: gpui::Hsla, tone: Tone, th: &Theme, key: usize, lines: usize) -> AnyElement {
    div().min_w_0().line_clamp(lines).text_ellipsis().child(text_el(&inline(&line_text(content), names), size, FontWeight::NORMAL, ink, tone, th, names, key)).into_any_element()
}

/// CustomStatus (desktop#694): a user's custom status, its emoji then its text, the text's own emojis drawn and nothing
/// else read of it (renderEmoji, no markdown). A Unicode emoji draws as its Twemoji; a custom one from the API's
/// /emojis/{id} (the user's Spaces' and any other's), and once its picture is gone it goes beside a text, and a status
/// that is the emoji alone reads `:name:` (`:emoji:` without a name), not an empty line (desktop#694's fixes). One line
/// cut with an ellipsis, or wrapping. None without a status.
#[allow(clippy::too_many_arguments)]
pub fn custom_status(text: Option<&str>, emoji: Option<&str>, emojis: &HashMap<String, String>, size: f32, ink: gpui::Hsla, th: &Theme, key: usize, one_line: bool) -> Option<AnyElement> {
    custom_status_at(text, emoji, emojis, size, FontWeight::NORMAL, ink, th, key, one_line)
}

/// customStatusLabel (lib/custom-status.ts): a status said whole, as a profile's thought has it in its tooltip where
/// its line is cut: its emoji as the character or as `:name:`, then its text. A custom emoji of a Space the user isn't
/// in has no name to say.
pub fn custom_status_label(text: Option<&str>, emoji: Option<&str>, emojis: &HashMap<String, String>) -> String {
    let said = match emoji.filter(|e| !e.is_empty()) {
        Some(id) if crate::common::is_uuid(id) => emojis.get(id).map(|name| format!(":{name}:")).unwrap_or_default(),
        Some(unicode) => unicode.to_string(),
        None => String::new(),
    };
    [said.as_str(), text.unwrap_or("")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
}

/// StatusEmoji after a name (desktop#845): a custom status's emoji after a person's name and their tags, at the name's
/// text size and kept while the name is cut, the whole status in its tooltip (after_name_label). A Unicode emoji draws
/// as its Twemoji; a custom one from the API's /emojis/{id}, and once its picture is gone it goes, as its tooltip is the
/// status and no name. None without an emoji.
pub fn status_emoji_after_name(id: impl Into<gpui::ElementId>, text: Option<&str>, emoji: Option<&str>, emojis: &HashMap<String, String>, size: f32) -> Option<gpui::Stateful<Div>> {
    let emoji = emoji.filter(|e| !e.is_empty())?;
    let face = if crate::common::is_uuid(emoji) {
        let url = format!("{}/emojis/{emoji}", crate::common::host_url());
        if crate::ui::twemoji::failed(&url) {
            return None;
        }
        crate::ui::picture::picture(url, size, size, gpui::ObjectFit::Contain).size(px(size)).flex_none().into_any_element()
    } else {
        crate::ui::twemoji::emoji_element(emoji, size)
    };
    Some(div().id(id).flex_none().size(px(size)).child(face).tooltip(crate::ui::tooltip::tip(after_name_label(text, Some(emoji), emojis), None)))
}

/// What an emoji after a name says in its tooltip: the whole status (customStatusLabel). An emoji of a Space the user
/// isn't in has no name in it, so alone it says `:emoji:`.
pub fn after_name_label(text: Option<&str>, emoji: Option<&str>, emojis: &HashMap<String, String>) -> String {
    match custom_status_label(text, emoji, emojis) {
        said if said.is_empty() => format!(":{}:", crate::i18n::t("chat_emoji_unknown")),
        said => said,
    }
}

/// custom_status in `weight`: a profile's thought says it in the frames' medium (desktop#844).
#[allow(clippy::too_many_arguments)]
pub fn custom_status_at(text: Option<&str>, emoji: Option<&str>, emojis: &HashMap<String, String>, size: f32, weight: FontWeight, ink: gpui::Hsla, th: &Theme, key: usize, one_line: bool) -> Option<AnyElement> {
    let text = text.filter(|t| !t.is_empty());
    let emoji = emoji.filter(|e| !e.is_empty());
    if text.is_none() && emoji.is_none() {
        return None;
    }
    // The emoji: a custom one by its ID, gone once its picture failed beside a text, read as `:name:` alone.
    enum Face {
        Custom(String),
        Unicode(String),
        Named(String),
    }
    let face = match emoji {
        Some(id) if crate::common::is_uuid(id) => {
            if !crate::ui::twemoji::failed(&format!("{}/emojis/{id}", crate::common::host_url())) {
                Some(Face::Custom(id.to_string()))
            } else if text.is_none() {
                Some(Face::Named(format!(":{}:", emojis.get(id).cloned().unwrap_or_else(|| crate::i18n::t("chat_emoji_unknown")))))
            } else {
                None
            }
        }
        Some(unicode) => Some(Face::Unicode(unicode.to_string())),
        None => None,
    };
    let names = Names { emojis: emojis.clone(), ..Default::default() };
    let at = div().min_w_0().text_size(px(size)).font_weight(weight).text_color(ink).font_family(faces::SANS);
    if one_line {
        // The emoji beside the text, which is clamped to one line: inside a clamped line GPUI breaks right after an
        // emoji, and the line kept would be the emoji alone. Not a no-wrap ellipsis either: GPUI measures that before
        // the row has a width, and clips it there.
        let side = size * crate::ui::twemoji::SIDE;
        let picture = |face: &Face| -> AnyElement {
            match face {
                Face::Custom(id) => crate::ui::picture::picture(format!("{}/emojis/{id}", crate::common::host_url()), side, side, gpui::ObjectFit::Contain).size(px(side)).flex_none().into_any_element(),
                Face::Unicode(e) => crate::ui::twemoji::emoji_element(e, side),
                Face::Named(n) => div().flex_none().child(n.clone()).into_any_element(),
            }
        };
        // The whole width for a text, which takes what the emoji leaves; an emoji alone keeps its own, so the box it's in
        // can centre it (the status editor's tile, #442).
        let mut row = at.when(text.is_some(), |d| d.w_full()).flex().items_center().gap(px(4.));
        if let Some(face) = &face {
            row = row.child(picture(face));
        }
        if let Some(text) = text {
            let line = text_el(&[Seg::plain(text, 0)], size, weight, ink, Tone::Bare, th, &names, key);
            row = row.child(div().min_w_0().flex_1().overflow_hidden().line_clamp(1).text_ellipsis().child(line));
        }
        return Some(row.into_any_element());
    }
    let mut segs = vec![];
    match &face {
        Some(Face::Custom(id)) => segs.push(Seg::atom(" ", CUSTOM, Some(id.clone()))),
        Some(Face::Unicode(e)) => segs.push(Seg::plain(e.clone(), 0)),
        Some(Face::Named(n)) => segs.push(Seg::plain(n.clone(), 0)),
        None => {}
    }
    if let Some(text) = text {
        if !segs.is_empty() {
            segs.push(Seg::plain(" ", 0));
        }
        segs.push(Seg::plain(text, 0));
    }
    Some(at.child(text_el(&segs, size, weight, ink, Tone::Bare, th, &names, key)).into_any_element())
}

/// When each code block's Copy last copied (by its code's hash): its check shows for 1.5 s.
fn copied_blocks() -> &'static std::sync::Mutex<HashMap<u64, std::time::Instant>> {
    static COPIED: std::sync::OnceLock<std::sync::Mutex<HashMap<u64, std::time::Instant>>> = std::sync::OnceLock::new();
    COPIED.get_or_init(Default::default)
}

/// A code block (msg-code-block, with message-styles' look): the code's own fill, radius 10, 12.5 px; each line with
/// its number (msg-ln: 10 px, ink2 at 70%, right-aligned in 2rem with 0.75rem each side); its language in small
/// capitals in the corner (msg-code-lang); and a Copy button (msg-code-copy) that shows under the pointer and, once
/// clicked, a check for 1.5 s. Lines don't wrap: a long one scrolls the block sideways. A right-click on it goes to the
/// view's menus (Copy code, #445), with its code.
fn code_block(lang: Option<&str>, code: &str, on_menu: Option<OnClick>, th: &Theme) -> AnyElement {
    let dark = th.mode == crate::theme::Mode::Dark;
    let runs = lang.and_then(|l| crate::chat::highlight::highlight(code, l, dark));
    let mut h = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&(code, lang), &mut h);
    let key = std::hash::Hasher::finish(&h);
    let group = SharedString::from(format!("code-{key:x}"));
    let line_h = px(12.5 * 1.5);
    let number_ink = crate::theme::mix_alpha(th.c.ink2, 0.7);
    let mut lines = div().flex().flex_col().py(px(8.)).pr(px(56.));
    let mut at = 0;
    for (i, line) in code.split('\n').enumerate() {
        let range = at..at + line.len();
        at = range.end + 1;
        let text: AnyElement = if line.is_empty() {
            "\u{200b}".into_any_element()
        } else {
            match runs.as_ref() {
                Some(runs) => {
                    let highlights: Vec<_> = runs
                        .iter()
                        .filter_map(|r| {
                            let start = r.range.start.max(range.start);
                            let end = r.range.end.min(range.end);
                            (start < end).then(|| (start - range.start..end - range.start, r.style()))
                        })
                        .collect();
                    StyledText::new(line.to_string()).with_highlights(highlights).into_any_element()
                }
                None => line.to_string().into_any_element(),
            }
        };
        lines = lines.child(
            div()
                .flex()
                .items_baseline()
                .h(line_h)
                .whitespace_nowrap()
                .child(div().flex_none().min_w(px(32.)).px(px(12.)).mr(px(12.)).text_right().text_size(px(10.)).text_color(number_ink).child((i + 1).to_string()))
                .child(div().flex_none().child(text)),
        );
    }
    let copied = copied_blocks().lock().ok().and_then(|c| c.get(&key).copied()).is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(1500));
    let code_text = code.to_string();
    let hover_bg = th.c.sunk;
    let copy = div()
        .id(SharedString::from(format!("code-copy-{key:x}")))
        .absolute()
        .top(px(6.))
        .right(px(6.))
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .bg(th.c.card)
        .shadow(th.shadow.raised.clone())
        .cursor_pointer()
        .opacity(0.)
        .group_hover(group.clone(), |s| s.opacity(1.))
        .hover(move |s| s.bg(hover_bg))
        .tooltip(crate::ui::tooltip::tip(crate::i18n::t("chat_code_copy"), None))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(code_text.clone()));
            if let Ok(mut c) = copied_blocks().lock() {
                c.insert(key, std::time::Instant::now());
            }
            cx.refresh_windows();
            cx.spawn(async move |cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                let _ = cx.update(|cx| cx.refresh_windows());
            })
            .detach();
        })
        .child(if copied { crate::ui::lucide("check", 14., th.c.alive_text) } else { crate::ui::lucide("copy", 14., th.c.ink2) });
    div()
        .id(SharedString::from(format!("code-{key:x}")))
        .group(group)
        .relative()
        .mt(px(4.))
        .mb(px(2.))
        .max_w_full()
        .rounded(px(10.))
        .bg(th.c.code_bg)
        .font_family(faces::MONO)
        .text_size(px(12.5))
        .line_height(relative(1.5))
        .text_color(th.c.ink)
        .min_w_0()
        .when_some(on_menu, |d, on_menu| {
            let code = code.to_string();
            d.on_mouse_down(gpui::MouseButton::Right, move |ev, window, cx| on_menu(&Target::Code(code.clone()), ev.position, window, cx))
        })
        .child(div().id(SharedString::from(format!("code-scroll-{key:x}"))).w_full().overflow_x_scroll().child(lines))
        .children(lang.filter(|l| !l.is_empty()).map(|l| {
            // Small capitals, 0.06em apart: a hair space between the letters.
            div()
                .absolute()
                .top(px(6.))
                .right(px(10.))
                .font_family(faces::SANS)
                .text_size(px(10.))
                .line_height(relative(1.2))
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.c.ink2)
                .child(l.to_uppercase().chars().map(|c| c.to_string()).collect::<Vec<_>>().join("\u{200a}"))
        }))
        .child(copy)
        .into_any_element()
}

/// A message's text at another base size and colour (an embed's 13 px description, a text display's 15 px), on `tone`,
/// its headings and subtext sized from it in em, as the source's CSS has them.
pub fn render_at(content: &str, names: &Names, base: f32, ink: gpui::Hsla, tone: Tone, th: &Theme) -> AnyElement {
    render_blocks(content, names, base, ink, tone, th, None)
}

/// render_at with MessageText's bracketed note after the text (`media_edited_marker`): inline after its last line when
/// that's a line of text, as the source's span after the text, else on a line of its own below.
#[allow(clippy::too_many_arguments)]
pub fn render_noted(content: &str, names: &Names, base: f32, ink: gpui::Hsla, tone: Tone, th: &Theme, note: Option<String>, cx: &App) -> AnyElement {
    let note = note.map(|note| {
        let room = note_room(&note, base, cx);
        (note, room)
    });
    render_blocks(content, names, base, ink, tone, th, note)
}

/// `-#` subtext's ink and opacity (#366): app.css's second ink, or in one's own bubble the bubble's ink at 75%
/// (MESSAGE_TEXT_OWN's text-inherit and opacity-75), which fades its emojis' pictures with it.
fn subtext_look(tone: Tone, ink: gpui::Hsla, th: &Theme) -> (gpui::Hsla, f32) {
    if tone == Tone::Own { (ink, 0.75) } else { (th.c.ink2, 1.) }
}

/// A quote's fill (#365): MESSAGE_TEXT's quote is a filled block with no bar, whose utilities win over app.css's, on the
/// field (MESSAGE_TEXT_PLAIN) or on white at 16% in one's own bubble (MESSAGE_TEXT_OWN). Without the message text's
/// classes it keeps app.css's bar (None).
fn quote_fill(tone: Tone, th: &Theme) -> Option<gpui::Hsla> {
    match tone {
        Tone::Page | Tone::Lit => Some(th.c.field),
        Tone::Own => Some(crate::theme::mix_alpha(gpui::white(), 0.16)),
        Tone::Bare => None,
    }
}

/// Whether the note goes inline after the text: when its last block is a line of text, which the source's span follows;
/// after a block element (code, a list, a quote, a heading, subtext) it starts a line of its own.
fn note_inline(all: &[Block]) -> bool {
    matches!(all.last(), Some(Block::Line(text)) if !text.is_empty())
}

/// The blocks, on `tone`, their mentions in the names' colours (inline_named), and the note with the room it takes
/// (note_room), if any.
fn render_blocks(content: &str, names: &Names, base: f32, ink: gpui::Hsla, tone: Tone, th: &Theme, mut note: Option<(String, String)>) -> AnyElement {
    let mut col: Div = div().flex().flex_col().max_w_full().min_w_0();
    let all = blocks(content);
    let last = all.len().saturating_sub(1);
    let mut inline_note = if note_inline(&all) { note.take() } else { None };
    for (n, b) in all.into_iter().enumerate() {
        col = col.child(match b {
            Block::Code(lang, code) => code_block(lang.as_deref(), &code, names.on_menu.clone(), th),
            Block::Heading(level, text) => {
                let size = base
                    * match level {
                        1 => 1.5,
                        2 => 1.25,
                        _ => 1.05,
                    };
                div().text_size(px(size)).line_height(relative(1.2)).child(text_el(&inline_named(&text, names), size, FontWeight::BOLD, ink, tone, th, names, n)).into_any_element()
            }
            Block::Subtext(text) => {
                let (subtext_ink, opacity) = subtext_look(tone, ink, th);
                div().text_size(px(base * 0.75)).opacity(opacity).child(text_el(&inline_named(&text, names), base * 0.75, FontWeight::NORMAL, subtext_ink, tone, th, names, n)).into_any_element()
            }
            Block::Quote(text) => {
                let quoted = text_el(&inline_named(&text, names), base, FontWeight::NORMAL, ink, tone, th, names, n);
                match quote_fill(tone, th) {
                    // Radius 10, 10 px across and 6 px down inside, 2 px above and below, in the text's ink.
                    Some(fill) => div().my(px(2.)).rounded(px(10.)).px(px(10.)).py(px(6.)).bg(fill).child(quoted).into_any_element(),
                    // app.css's: 4 px of the second ink at 50% down its left, the text 0.65 of its size in.
                    None => div().border_l_4().border_color(crate::theme::mix_alpha(th.c.ink2, 0.5)).pl(px(base * 0.65)).child(quoted).into_any_element(),
                }
            }
            Block::List(ordered, items) => {
                let mut l = div().my(px(4.)).flex().flex_col();
                for (i, (indent, item)) in items.iter().enumerate() {
                    let mark = if ordered { format!("{}.", i + 1) } else { "•".into() };
                    l = l.child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .pl(px(8. + *indent as f32 * 8.))
                            .child(div().flex_none().min_w(px(14.)).child(mark))
                            .child(div().min_w_0().flex_1().child(text_el(&inline_named(item, names), base, FontWeight::NORMAL, ink, tone, th, names, n * 1000 + i))),
                    );
                }
                l.into_any_element()
            }
            Block::Line(text) => {
                if text.is_empty() {
                    div().h(px(base * 1.25)).into_any_element()
                } else {
                    let mut segs = inline_named(&text, names);
                    if n == last {
                        if let Some((note, room)) = inline_note.take() {
                            segs.push(Seg::atom(room, NOTE, Some(note)));
                        }
                    }
                    div().child(text_el(&segs, base, FontWeight::NORMAL, ink, tone, th, names, n)).into_any_element()
                }
            }
        });
    }
    col.children(note.map(|(note, _)| note_line(&note, ink))).into_any_element()
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_notifications_text_hides_its_spoilers() {
        let names = Names::default();
        assert_eq!(notice_text("look ||secret|| **now**", &names).as_deref(), Some("look ▮▮▮ now"));
        assert_eq!(notice_text("# Title\n> quoted", &names).as_deref(), Some("Title quoted"));
        assert_eq!(notice_text("   ", &names), None);
    }

    use super::*;

    // desktop#844: a status said whole, as a profile's thought has it in its tooltip: its emoji as the character or by
    // its name, then its text; a custom emoji the user's Spaces don't have says nothing.
    #[test]
    fn a_custom_status_is_said_whole() {
        let party = "0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";
        let names = HashMap::from([(party.to_string(), "party".to_string())]);
        assert_eq!(custom_status_label(Some("Out for lunch"), Some("🍕"), &names), "🍕 Out for lunch");
        assert_eq!(custom_status_label(Some("Out"), Some(party), &names), ":party: Out");
        assert_eq!(custom_status_label(Some("Out"), Some("0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5c"), &names), "Out");
        assert_eq!(custom_status_label(None, Some("🍕"), &names), "🍕");
        assert_eq!(custom_status_label(Some(""), Some(""), &names), "");
    }

    // desktop#845: an emoji after a name says the whole status in its tooltip; an emoji of a Space the user isn't in,
    // which has no name to say, says `:emoji:` alone.
    #[test]
    fn an_emoji_after_a_name_says_the_whole_status() {
        let party = "0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";
        let elsewhere = "0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5c";
        let names = HashMap::from([(party.to_string(), "party".to_string())]);
        assert_eq!(after_name_label(Some("Away"), Some("🌴"), &names), "🌴 Away");
        assert_eq!(after_name_label(None, Some("🌴"), &names), "🌴");
        assert_eq!(after_name_label(Some("Party"), Some(party), &names), ":party: Party");
        assert_eq!(after_name_label(Some("Away"), Some(elsewhere), &names), "Away");
        assert_eq!(after_name_label(None, Some(elsewhere), &names), ":emoji:");
        // Kept while the name is cut, at the size it's given, and gone once a custom one's picture is.
        let src = include_str!("markdown.rs").replace("\r\n", "\n");
        let fun = &src[src.find("pub fn status_emoji_after_name").unwrap()..src.find("pub fn after_name_label").unwrap()];
        assert!(fun.contains("let emoji = emoji.filter(|e| !e.is_empty())?;"));
        assert!(fun.contains("if crate::ui::twemoji::failed(&url) {\n            return None;"));
        assert!(fun.contains("div().id(id).flex_none().size(px(size)).child(face).tooltip("));
    }

    #[test]
    fn a_quote_is_one_line_of_inline_text() {
        assert_eq!(line_text("# Title\n> quoted\n- item\n2. second"), "Title quoted item second");
        assert_eq!(line_text("see ```rust\nfn main() {\n    x();\n}``` ok"), "see `fn main() { x(); }` ok");
        assert_eq!(line_text("-# small\nplain"), "small plain");
        assert_eq!(line_text("**bold** and <@abc>"), "**bold** and <@abc>");
        assert_eq!(line_text("```unclosed"), "```unclosed");
    }

    #[test]
    fn only_a_few_emojis_show_large() {
        assert!(large_emojis("😀"));
        assert!(large_emojis(" 👍🏽 🇫🇷 1️⃣ "));
        assert!(large_emojis("<:0190a1b2-0000-7000-8000-000000000001:>😀"));
        assert!(!large_emojis("😀😀😀😀😀😀"));
        assert!(!large_emojis("hi 😀"));
        assert!(!large_emojis(""));
        assert!(!large_emojis("<:nope:>"));
    }

    fn flat(segs: &[Seg]) -> Vec<(String, u32)> {
        segs.iter().map(|s| (s.text.clone(), s.style)).collect()
    }

    #[test]
    fn search_hits_mark_word_starts() {
        let n = Names { hits: vec!["gate".into(), "a".into()], ..Default::default() };
        let segs = inline("Live from the Gateway: a gatekeeper, not agate", &n);
        let hits: Vec<String> = segs.iter().filter(|s| s.style & HIT != 0).map(|s| s.text.clone()).collect();
        assert_eq!(hits, vec!["Gateway", "a", "gatekeeper"]);
    }

    #[test]
    fn emphasis_follows_the_rules_in_order() {
        let n = Names::default();
        assert_eq!(flat(&inline("a **b** c", &n)), vec![("a ".into(), 0), ("b".into(), BOLD), (" c".into(), 0)]);
        assert_eq!(flat(&inline("***x***", &n)), vec![("x".into(), BOLD | ITALIC)]);
        assert_eq!(flat(&inline("snake_case_name", &n)), vec![("snake_case_name".into(), 0)]);
        assert_eq!(flat(&inline("_it_ and ~~gone~~ ||secret||", &n))[0], ("it".into(), ITALIC));
        assert_eq!(flat(&inline("a * b * c", &n)), vec![("a * b * c".into(), 0)]);
    }

    #[test]
    fn code_escapes_links_and_mentions() {
        let mut n = Names::default();
        n.users.insert("01920000-0000-7000-8000-00000000a11c".into(), "alice".into());
        let segs = inline("`**x**` \\*y\\* see https://a.example/x. <@01920000-0000-7000-8000-00000000a11c>", &n);
        assert_eq!(segs[0], Seg::atom("**x**", CODE, None));
        assert!(segs.iter().any(|s| s.text == "https://a.example/x" && s.style & LINK != 0));
        assert!(segs.iter().any(|s| s.text == "@alice" && s.style & MENTION != 0));
        assert!(!segs.iter().any(|s| s.style & ITALIC != 0));
    }

    /// The piece under the pointer shows its hover as MessageText's rules have it (#302): a link, and a known member's
    /// mention, underlined in their ink; a room's mention on the accent at 26%; a mention nobody knows, a room the reader
    /// can't view and what a spoiler hides, nothing. A markdown link is one piece whatever its emphasis, and lighting a
    /// piece changes its own runs alone. A bio's mentions take no pointer at all, and its links keep theirs.
    #[test]
    fn the_piece_under_the_pointer_shows_its_hover() {
        let th = Theme::new(crate::theme::Mode::Dark);
        let (line, deeper) = (Hover::Underline(th.c.accent_text), Hover::Fill(crate::theme::mix_alpha(th.c.accent, 0.26)));
        assert_eq!(hover_of(LINK, Tone::Page, th.c.accent_text, &th), Some(line.clone()));
        assert_eq!(hover_of(LINK | BOLD, Tone::Page, th.c.accent_text, &th), Some(line.clone()));
        assert_eq!(hover_of(MENTION, Tone::Page, th.c.accent_text, &th), Some(line.clone()));
        assert_eq!(hover_of(ROOM, Tone::Page, th.c.accent_text, &th), Some(deeper.clone()));
        for style in [MENTION | UNKNOWN, ROOM | UNKNOWN, LINK | SPOILER, BOLD, CODE] {
            assert_eq!(hover_of(style, Tone::Page, th.c.ink, &th), None, "{style}");
        }
        let (ana, news) = ("01920000-0000-7000-8000-00000000a11c", "01920000-0000-7000-8000-0000000000aa");
        let names = Names { users: [(ana.to_string(), "ana".to_string())].into(), rooms: [(news.to_string(), "news".to_string())].into(), ..Default::default() };
        let segs = inline(&format!("[**see** it](https://a.example) <@{ana}> <#{news}> <@01920000-0000-7000-8000-00000000b0b0> <#01920000-0000-7000-8000-0000000000bb>"), &names);
        let text: String = segs.iter().map(|s| s.text.as_str()).collect();
        let at = |piece: &str| text.find(piece).map(|i| i..i + piece.len()).unwrap();
        let (_, _, _, _, lit) = styled(&segs, 16., FontWeight::NORMAL, th.c.ink, Tone::Page, &th);
        let (runs, pieces) = lit.expect("the text has pieces that take a click");
        assert_eq!(pieces, [(at("see it"), line), (at("@ana"), Hover::Underline(th.c.chosen_ink)), (at("#news"), deeper)]);
        let starts: Vec<usize> = runs
            .iter()
            .scan(0, |offset, r| {
                let start = *offset;
                *offset += r.len;
                Some(start)
            })
            .collect();
        for (range, hover) in &pieces {
            let lit = lit_runs(&runs, range, hover);
            for ((was, now), start) in runs.iter().zip(&lit).zip(&starts) {
                match hover {
                    _ if !range.contains(start) => assert_eq!(was, now),
                    Hover::Underline(color) => assert_eq!(now, &TextRun { underline: Some(UnderlineStyle { thickness: px(1.), color: Some(*color), wavy: false }), ..was.clone() }),
                    Hover::Fill(fill) => assert_eq!(now, &TextRun { background_color: Some(*fill), ..was.clone() }),
                    Hover::Show(_) => unreachable!("the text has no spoiler"),
                }
            }
        }
        assert!(styled(&inline("just **text**", &names), 16., FontWeight::NORMAL, th.c.ink, Tone::Page, &th).4.is_none());
        // text_el draws the text through HoverText where its pieces take clicks.
        let file = include_str!("markdown.rs").replace("\r\n", "\n");
        let code = &file[..file.find("#[cfg(test)]").unwrap()];
        assert!(code.contains("Some((runs, pieces)) => HoverText { id: id.clone(), text, runs, pieces: Rc::new(pieces) }.into_any_element(),"));
        // A bio's mentions read their names with no ID (ProfileBio's [&_.msg-mention]:pointer-events-none): no click lands
        // on them, and the hand and the hover go only where one does.
        let bio = Names { users: names.users.clone(), inert_mentions: true, ..Default::default() };
        let segs = inline(&format!("<@{ana}> https://a.example"), &bio);
        assert!(segs.iter().any(|s| s.text == "@ana" && s.style == MENTION && s.data.is_none()));
        assert_eq!(segs.iter().filter_map(target_of).collect::<Vec<_>>(), [Target::Link("https://a.example".into())]);
        assert!(include_str!("profile.rs").replace("\r\n", "\n").contains("on_menu: Some(crate::chat::default_menu::link_menu(cx.entity().downgrade())),\n                inert_mentions: true,"));
    }

    /// A member's mention is their name in bold with no fill (#364), in their name's colour where the message list gives
    /// one, else in its tone's --mention-ink: the violet on the page, the bubble's own ink in one's own (which the list
    /// gives no name colours), the lit violet in a lit bubble or under a flat row's wash. One nobody knows looks the same
    /// and opens nothing. Under the pointer its line is in its ink. Without the message text's classes (an interaction
    /// modal's text, a notice's) it stays app.css's chip, and a reply's quote (renderMarkdownLine) takes no name colours.
    #[test]
    fn a_members_mention_is_their_name_in_bold_in_its_tones_ink() {
        let th = Theme::new(crate::theme::Mode::Light);
        let (ana, bob) = ("01920000-0000-7000-8000-00000000a11c", "01920000-0000-7000-8000-00000000b0b0");
        let red: gpui::Hsla = gpui::rgb(0xe03131).into();
        let names = Names { users: [(ana.to_string(), "ana".to_string()), (bob.to_string(), "bob".to_string())].into(), colors: [(ana.to_string(), red)].into(), ..Default::default() };
        let line = format!("<@{ana}> <@{bob}> <@01920000-0000-7000-8000-00000000cafe>");
        let named = inline_named(&line, &names);
        assert_eq!(named.iter().filter(|s| s.style & MENTION != 0).map(|s| s.name_color).collect::<Vec<_>>(), [Some(red), None, None]);
        assert!(inline(&line, &names).iter().all(|s| s.name_color.is_none()));
        let text: String = named.iter().map(|s| s.text.as_str()).collect();
        let at = |piece: &str| text.find(piece).map(|i| i..i + piece.len()).unwrap();
        let white = gpui::white();
        let deeper = Hover::Fill(crate::theme::mix_alpha(th.c.accent, 0.26));
        // Each tone: the three mentions' inks (Ana's, Bob's, the unknown one's), and Ana's and Bob's hovers.
        for (tone, inks) in [(Tone::Page, [red, th.c.chosen_ink, th.c.chosen_ink]), (Tone::Lit, [red, th.c.mention_lit, th.c.mention_lit]), (Tone::Own, [white; 3])] {
            let (runs, pieces) = styled(&named, 16., FontWeight::NORMAL, white, tone, &th).4.expect("known mentions show a hover");
            let mentions = [&runs[0], &runs[2], &runs[4]];
            assert_eq!(mentions.map(|r| r.color), inks, "{tone:?}");
            assert!(mentions.iter().all(|r| r.font.weight == FontWeight::BOLD && r.background_color.is_none()), "{tone:?}");
            assert_eq!(pieces, [(at("@ana"), Hover::Underline(inks[0])), (at("@bob"), Hover::Underline(inks[1]))], "{tone:?}");
        }
        let (runs, pieces) = styled(&named, 16., FontWeight::NORMAL, white, Tone::Bare, &th).4.expect("known mentions show a hover");
        assert!([&runs[0], &runs[2], &runs[4]].iter().all(|r| r.color == th.c.accent_text && r.background_color == Some(th.c.accent_tint) && r.font.weight == FontWeight::MEDIUM));
        assert_eq!(pieces, [(at("@ana"), deeper.clone()), (at("@bob"), deeper)]);
        // The message list alone gives the name colours, and each text its tone; render_line and render_lines read none.
        let code = |s: &str| {
            let s = s.replace("\r\n", "\n");
            s[..s.find("#[cfg(test)]").unwrap()].to_string()
        };
        assert_eq!(code(include_str!("markdown.rs")).matches("text_el(&inline(&line_text(content), names), size, FontWeight::NORMAL, ink, tone, th, names, key)").count(), 2);
        let view = code(include_str!("view.rs"));
        assert!(view.contains("colors: members.iter().filter_map(|m| Some((m.user_id.clone(), crate::chat::members::name_color(m)?))).collect(),"));
        assert!(view.contains("let tone = if own { Tone::Own } else if lit { Tone::Lit } else { Tone::Page };"));
        assert!(view.contains("render_noted(&content, names, 16., ink, tone, th, edited, cx)"));
        assert!(view.contains(", flat_tone(row), th, edited, cx)"));
        assert!(view.contains("reference_line(r, names, flat_tone(row), th)") && view.contains("reference_line(r, names, Tone::Page, th)"));
        // A flat row's tone is lit where its wash is.
        assert!(view.contains("if row.mention.is_some() && !row.failed && !row.highlighted { Tone::Lit } else { Tone::Page }"));
        assert!(view.contains(".when(row.mention.is_some() && !row.failed && !row.highlighted, |d| d.bg(mention_wash(th)))"));
        assert!(code(include_str!("interaction_modal.rs")).contains("&md, 13.5, th.c.ink, crate::chat::markdown::Tone::Bare, &th)"));
        assert!(code(include_str!("../shell/notices.rs")).contains("render_lines(&notice.text, &names, 13.5, th.c.ink, crate::chat::markdown::Tone::Bare, th, i, 2)"));
    }

    /// A quote is MESSAGE_TEXT's filled block with no bar (#365): on the field on the page, in someone else's bubble and
    /// on Prism's light, on white at 16% in one's own bubble, with radius 10, 10 px across and 6 px down inside and 2 px
    /// above and below. Without the message text's classes (an interaction modal's text) it keeps app.css's bar.
    #[test]
    fn a_quote_is_a_filled_block_with_no_bar() {
        let th = Theme::new(crate::theme::Mode::Dark);
        assert_eq!(quote_fill(Tone::Page, &th), Some(th.c.field));
        assert_eq!(quote_fill(Tone::Lit, &th), Some(th.c.field));
        assert_eq!(quote_fill(Tone::Own, &th), Some(crate::theme::mix_alpha(gpui::white(), 0.16)));
        assert_eq!(quote_fill(Tone::Bare, &th), None);
        assert!(matches!(&blocks("> quoted")[..], [Block::Quote(t)] if t == "quoted"));
        let file = include_str!("markdown.rs").replace("\r\n", "\n");
        let code = &file[..file.find("#[cfg(test)]").unwrap()];
        assert!(code.contains("match quote_fill(tone, th) {"));
        assert!(code.contains("Some(fill) => div().my(px(2.)).rounded(px(10.)).px(px(10.)).py(px(6.)).bg(fill).child(quoted).into_any_element(),"));
        assert_eq!(code.matches(".border_l_4()").count(), 1, "the bar is app.css's alone");
    }

    /// In one's own bubble a message's pieces take its tone (#366, MESSAGE_TEXT_OWN): inline code on white at 18%, a link
    /// in the bubble's ink and always underlined, a room's mention, known or not, on white at 20% in that ink, a spoiler
    /// on white at 16%, `-#` subtext in the bubble's ink at 75%; under the pointer a link and a room change nothing more.
    /// On the page they keep its look.
    #[test]
    fn in_ones_own_bubble_code_links_rooms_spoilers_and_subtext_take_its_ink() {
        let th = Theme::new(crate::theme::Mode::Light);
        let white = gpui::white();
        let wash = |share: f32| crate::theme::mix_alpha(white, share);
        let (ana, news) = ("01920000-0000-7000-8000-00000000a11c", "01920000-0000-7000-8000-0000000000aa");
        let names = Names { users: [(ana.to_string(), "ana".to_string())].into(), rooms: [(news.to_string(), "news".to_string())].into(), ..Default::default() };
        let segs = inline(&format!("`code` https://a.example <#{news}> <#01920000-0000-7000-8000-0000000000bb> ||hidden|| <@{ana}>"), &names);
        let at = |style: u32| segs.iter().position(|s| s.style & style == style).unwrap();
        let (code, link, room, unknown, spoiler, mention) = (at(CODE), at(LINK), at(ROOM), at(ROOM | UNKNOWN), at(SPOILER), at(MENTION));
        let range = |i: usize| {
            let start: usize = segs[..i].iter().map(|s| s.text.len()).sum();
            start..start + segs[i].text.len()
        };
        let (runs, pieces) = styled(&segs, 16., FontWeight::NORMAL, white, Tone::Own, &th).4.expect("the mention shows a hover");
        assert_eq!(runs.len(), segs.len());
        assert_eq!((runs[code].color, runs[code].background_color), (white, Some(wash(0.18))));
        assert_eq!((runs[link].color, runs[link].underline), (white, Some(UnderlineStyle { thickness: px(1.), color: Some(white), wavy: false })));
        for i in [room, unknown] {
            assert_eq!((runs[i].color, runs[i].background_color), (white, Some(wash(0.2))));
        }
        assert_eq!(runs[spoiler].background_color, Some(wash(0.16)));
        assert_eq!(pieces[1..], [(range(mention), Hover::Underline(white))]);
        assert!(matches!(&pieces[0], (r, Hover::Show(_)) if *r == range(spoiler)));
        let (runs, pieces) = styled(&segs, 16., FontWeight::NORMAL, th.c.ink, Tone::Page, &th).4.expect("pieces show a hover");
        assert_eq!(runs[code].background_color, Some(th.c.field));
        assert_eq!((runs[link].color, runs[link].underline), (th.c.accent_text, None));
        assert_eq!((runs[room].color, runs[room].background_color), (th.c.accent_text, Some(th.c.accent_tint)));
        assert_eq!(runs[spoiler].background_color, Some(th.c.field));
        assert_eq!(pieces.iter().map(|(r, _)| r.clone()).collect::<Vec<_>>(), [range(link), range(room), range(spoiler), range(mention)]);
        assert_eq!(subtext_look(Tone::Own, white, &th), (white, 0.75));
        for tone in [Tone::Page, Tone::Lit, Tone::Bare] {
            assert_eq!(subtext_look(tone, th.c.ink, &th), (th.c.ink2, 1.), "{tone:?}");
        }
        let file = include_str!("markdown.rs").replace("\r\n", "\n");
        let code = &file[..file.find("#[cfg(test)]").unwrap()];
        assert!(code.contains(".opacity(opacity).child(text_el(&inline_named(&text, names), base * 0.75, FontWeight::NORMAL, subtext_ink, tone, th, names, n))"));
    }

    /// A spoiler hides its text on its fill and shows it while the pointer is on it (#371), in a text whose links and
    /// mentions take no clicks too. The whole spoiler is one piece, shown in its pieces' own inks; its fill is
    /// MESSAGE_TEXT's --spoiler-fill hidden and shown (the field on the page and on Prism's light, white at 16% in one's
    /// own bubble), or without the message text's classes app.css's second ink, 30% hidden and 20% shown. The specks that
    /// drift over a hidden spoiler (animate-specks, lib/spoiler-specks.ts) are out of scope: its fill shows without them.
    #[test]
    fn a_spoiler_shows_its_text_on_its_fill_under_the_pointer() {
        let th = Theme::new(crate::theme::Mode::Light);
        let white = gpui::white();
        let ana = "01920000-0000-7000-8000-00000000a11c";
        let names = Names { users: [(ana.to_string(), "ana".to_string())].into(), ..Default::default() };
        let segs = inline(&format!("look ||a <@{ana}> b|| now"), &names);
        let text: String = segs.iter().map(|s| s.text.as_str()).collect();
        let spoiler = text.find("a @ana b").map(|i| i..i + "a @ana b".len()).unwrap();
        let mention = text.find("@ana").unwrap();
        let (own_fill, ink2) = (crate::theme::mix_alpha(white, 0.16), |share| crate::theme::mix_alpha(th.c.ink2, share));
        // Each tone: the text's ink, the spoiler's fill hidden and shown, and its mention's ink and fill shown.
        for (tone, ink, hidden, shown, mention_look) in [
            (Tone::Page, th.c.ink, th.c.field, th.c.field, (th.c.chosen_ink, th.c.field)),
            (Tone::Lit, th.c.ink, th.c.field, th.c.field, (th.c.mention_lit, th.c.field)),
            (Tone::Own, white, own_fill, own_fill, (white, own_fill)),
            (Tone::Bare, th.c.ink, ink2(0.3), ink2(0.2), (th.c.accent_text, th.c.accent_tint)),
        ] {
            let (runs, pieces) = styled(&segs, 16., FontWeight::NORMAL, ink, tone, &th).4.expect("the spoiler shows its text");
            assert_eq!(pieces.iter().map(|(r, _)| r.clone()).collect::<Vec<_>>(), [spoiler.clone()], "{tone:?}");
            let lit = lit_runs(&runs, &pieces[0].0, &pieces[0].1);
            let mut start = 0;
            for (was, now) in runs.iter().zip(&lit) {
                if !spoiler.contains(&start) {
                    assert_eq!(was, now, "{tone:?}");
                } else {
                    assert_eq!((was.color, was.background_color), (gpui::transparent_black(), Some(hidden)), "{tone:?}");
                    let look = if start == mention { mention_look } else { (ink, shown) };
                    assert_eq!((now.color, now.background_color), (look.0, Some(look.1)), "{tone:?}");
                }
                start += was.len;
            }
        }
        let file = include_str!("markdown.rs").replace("\r\n", "\n");
        let code = &file[..file.find("#[cfg(test)]").unwrap()];
        assert!(code.contains("names.on_click.is_some() || matches!(hover, Hover::Show(_))"));
    }

    /// A failed flat row's text is in the danger's ink, as MessageList's flat rows have it (`isFailed ?
    /// 'text-duvet-danger'`) and a failed bubble already does (#372): a text's runs take the ink render_noted is handed,
    /// which the colour of the box around them doesn't reach.
    #[test]
    fn a_failed_flat_rows_text_is_in_the_dangers_ink() {
        let file = include_str!("view.rs").replace("\r\n", "\n");
        let view = &file[..file.find("#[cfg(test)]").unwrap()];
        let flat = &view[view.find("// The column's width, 760 px at most").unwrap()..];
        let ink = "if row.failed { th.c.danger } else { th.c.ink }";
        let flat = &flat[..flat.find("row,").unwrap()];
        assert!(flat.contains(&format!(".text_color({ink})")));
        assert!(flat.contains(&format!("render_noted(&content, names, 16., {ink}, flat_tone(row), th, edited, cx)")));
    }

    /// Without the message text's classes (an interaction modal's text, a mention notice's, the code theme's preview)
    /// inline code and a markdown link take app.css's look (#373): the code on the sunk fill in the first ink, whose 1 px
    /// line, 3 px corners, padding and 0.85em a text run can't draw, and a markdown link underlined at rest, with nothing
    /// more under the pointer, where a bare one isn't. A message's text keeps MESSAGE_TEXT's look.
    #[test]
    fn without_the_message_texts_classes_code_and_markdown_links_take_app_css_look() {
        let th = Theme::new(crate::theme::Mode::Dark);
        let segs = inline("`code` [docs](https://a.example/docs) https://a.example", &Names::default());
        let at = |style: u32| segs.iter().position(|s| s.style & style == style).unwrap();
        let (code, marked) = (at(CODE), at(LINK | MD_LINK));
        let bare = segs.iter().position(|s| s.style & LINK != 0 && s.style & MD_LINK == 0).unwrap();
        let line = |color| Some(UnderlineStyle { thickness: px(1.), color: Some(color), wavy: false });
        let (runs, pieces) = styled(&segs, 13.5, FontWeight::NORMAL, th.c.ink2, Tone::Bare, &th).4.expect("the bare link shows a hover");
        assert_eq!(runs.len(), segs.len());
        assert_eq!((runs[code].color, runs[code].background_color), (th.c.ink, Some(th.c.sunk)));
        assert_eq!((runs[marked].color, runs[marked].underline), (th.c.accent_text, line(th.c.accent_text)));
        assert_eq!(runs[bare].underline, None);
        assert_eq!(pieces.iter().map(|(r, _)| r.start).collect::<Vec<_>>(), [segs[..bare].iter().map(|s| s.text.len()).sum::<usize>()]);
        let (runs, pieces) = styled(&segs, 16., FontWeight::NORMAL, th.c.ink2, Tone::Page, &th).4.expect("the links show a hover");
        assert_eq!((runs[code].color, runs[code].background_color), (th.c.ink2, Some(th.c.field)));
        assert_eq!(runs[marked].underline, None);
        assert_eq!(pieces.len(), 2);
    }

    // MessageText's LinkDrawing (#441): in a message's text one of Duvet's own links is drawn as MessageText takes its
    // click, a message's as a chip of its room (its `#` and chevron in the second ink, the room at 500 in the ink, on the
    // ink at 10%, at 15% under the pointer) and an invite's as a button of its link in the ink, underlined under the
    // pointer; in one's own bubble, in the bubble's ink. Each opens what it names. What follows the card's link in the
    // bare link is text; a text that draws none (a bio, a notice, a line) keeps them links, and a search marks no chip.
    #[test]
    fn duvets_own_links_are_a_rooms_chip_or_a_button_in_a_messages_text() {
        use crate::chat::duvet_links::{DuvetLink, parse_duvet_link};
        let th = Theme::new(crate::theme::Mode::Dark);
        let (space, room, message) = ("01920000-0000-7000-8000-000000000001", "01920000-0000-7000-8000-000000000002", "01920000-0000-7000-8000-000000000003");
        let chip = format!("https://duvet.chat/channels/{space}/{room}/{message}");
        let invite = "https://duvet.chat/invite/abc";
        let text = format!("see {chip} and {invite}(x)");
        let names = Names { rooms: [(room.to_string(), "news".to_string())].into(), duvet: true, ..Default::default() };
        let segs = inline_named(&text, &names);
        let want: Vec<(String, u32)> = [("see ", 0), (CHIP_HEAD, DUVET | CHIP | CHIP_MARK), ("news", DUVET | CHIP), (CHIP_TAIL, DUVET | CHIP | CHIP_MARK), (" and ", 0), (invite, DUVET), ("(x)", 0)].map(|(s, style)| (s.to_string(), style)).into();
        assert_eq!(flat(&segs), want);
        assert!(segs[1..4].iter().all(|s| s.data.as_deref() == Some(chip.as_str())) && segs[5].data.as_deref() == Some(invite) && segs[6].data.is_none());
        let (_, targets, _, _, hovers) = styled(&segs, 16., FontWeight::NORMAL, th.c.ink2, Tone::Page, &th);
        let (runs, pieces) = hovers.expect("the links show a hover");
        let (dim, fill) = (crate::theme::mix_alpha(th.c.ink, 0.1), crate::theme::mix_alpha(th.c.ink, 0.15));
        assert_eq!((runs[1].color, runs[1].background_color, runs[3].color), (th.c.ink2, Some(dim), th.c.ink2));
        assert_eq!((runs[2].color, runs[2].font.weight, runs[2].background_color), (th.c.ink, FontWeight::MEDIUM, Some(dim)));
        assert_eq!((runs[5].color, runs[5].background_color, runs[5].underline, runs[6].color), (th.c.ink, None, None, th.c.ink2));
        let at = |i: usize| segs[..i].iter().map(|s| s.text.len()).sum::<usize>();
        assert_eq!(pieces, [(at(1)..at(4), Hover::Fill(fill)), (at(5)..at(6), Hover::Underline(th.c.ink))]);
        let opened: Vec<Target> = targets.into_iter().map(|(_, t)| t).collect();
        let (chip_link, invite_link) = (parse_duvet_link(&chip).unwrap(), DuvetLink::Invite("abc".into()));
        assert_eq!(opened, [Target::Duvet(chip_link.clone()), Target::Duvet(chip_link.clone()), Target::Duvet(chip_link), Target::Duvet(invite_link)]);
        let bubble = th.c.on_accent;
        let (runs, _) = styled(&segs, 16., FontWeight::NORMAL, bubble, Tone::Own, &th).4.expect("the links show a hover");
        assert_eq!((runs[1].color, runs[2].color, runs[5].color), (th.c.ink2, bubble, bubble));
        // A conversation's message reads "Direct message"; a room the reader can't view, "unknown".
        let elsewhere = format!("https://duvet.chat/channels/{space}/{message}/{room} https://duvet.chat/conversations/{space}/{message}");
        let words: Vec<String> = inline_named(&elsewhere, &names).into_iter().filter(|s| s.style & CHIP_MARK == 0 && s.style & CHIP != 0).map(|s| s.text).collect();
        assert_eq!(words, [crate::i18n::t("chat_room_unknown"), crate::i18n::t("chat_link_direct_message")]);
        // Without MessageText's drawing, and in renderMarkdownLine's reading, they stay links.
        let links = Names { duvet: false, ..names.clone() };
        assert!(inline_named(&text, &links).iter().any(|s| s.style == LINK && s.data.as_deref() == Some(chip.as_str())));
        assert!(inline(&text, &names).iter().all(|s| s.style & DUVET == 0));
        assert_eq!(notice_text(&text, &names).as_deref(), Some(text.as_str()));
        let search = Names { hits: vec!["news".into()], ..names.clone() };
        assert!(inline_named(&text, &search).iter().all(|s| s.style & HIT == 0));
    }

    #[test]
    fn emoji_get_runs_of_their_own() {
        assert_eq!(emoji_pieces("so far 👀!"), vec![("so far ", false), ("👀", true), ("!", false)]);
        assert_eq!(emoji_pieces("❤️‍🔥"), vec![("❤️‍🔥", true)]);
    }

    #[test]
    fn blocks_split_code_lists_and_headings() {
        let b = blocks("# Title\n- a\n- b\n```rs\nfn x() {}\n```\nend");
        assert!(matches!(b[0], Block::Heading(1, _)));
        assert!(matches!(&b[1], Block::List(false, items) if items.len() == 2));
        assert!(matches!(&b[2], Block::Code(Some(l), c) if l == "rs" && c == "fn x() {}"));
        assert!(matches!(&b[3], Block::Line(t) if t == "end"));
    }

    // #511: each emoji's picture goes on the line its room is on, the line's first one too.
    #[test]
    fn an_emojis_picture_goes_where_the_line_puts_its_room() {
        let th = Theme::new(crate::theme::Mode::Dark);
        let room = crate::ui::twemoji::ROOM.len();
        let segs = [Seg::plain("a🔥", 0), Seg::atom(" ", CUSTOM, Some("0190a1b2-0000-7000-8000-000000000001".into()))];
        let customs = styled(&segs, 16., FontWeight::NORMAL, th.c.ink, Tone::Page, &th).2;
        assert_eq!(customs.iter().map(|(r, _)| r.clone()).collect::<Vec<_>>(), [1..1 + room, 1 + room..1 + 2 * room]);
        let file = include_str!("markdown.rs").replace("\r\n", "\n");
        let layer = &file[file.find("fn custom_emojis_layer(").unwrap()..file.find("fn note_room(").unwrap()];
        assert!(layer.contains("let at = crate::ui::twemoji::drawn_at(start, end, layout.bounds().left());\n                    let origin = gpui::point(at.x, "));
    }

    // MessageText's note (#335) goes inline after a line of text, where the source's span after the text sits on its
    // last line; after a block element (code, a list, a quote, a heading, subtext) it starts a line of its own.
    #[test]
    fn a_note_follows_a_line_of_text_and_starts_its_own_line_after_a_block() {
        assert!(note_inline(&blocks("hello")));
        assert!(note_inline(&blocks("# Title\nafter it")));
        assert!(note_inline(&blocks("```\ncode\n```\nafter it")));
        for text in ["```\ncode\n```", "- a\n- b", "> quoted", "# Title", "-# small", ""] {
            assert!(!note_inline(&blocks(text)), "{text:?}");
        }
        // Its room is the last line's last piece, unseen, the note its data, which text_el draws over it.
        let file = include_str!("markdown.rs").replace("\r\n", "\n");
        let code = &file[..file.find("#[cfg(test)]").unwrap()];
        assert!(code.contains("if let Some((note, room)) = inline_note.take() {\n                            segs.push(Seg::atom(room, NOTE, Some(note)));"));
        assert!(code.contains("runs.push(TextRun { len: s.text.len(), font: gpui::font(faces::CONTENT), color: gpui::transparent_black(), background_color: None, underline: None, strikethrough: None });"));
        assert!(code.contains("layers.push(note_layer(layout.clone(), room, note, ink).into_any_element());"));
        assert!(code.contains("col.children(note.map(|(note, _)| note_line(&note, ink))).into_any_element()"));
    }

    /// A one-line status takes its line's whole width only with a text, which takes what the emoji leaves: an emoji
    /// alone keeps its own width, so the status editor's 38 px tile, which centres what it holds, centres it (#442).
    #[test]
    fn a_one_line_status_of_an_emoji_alone_keeps_its_own_width() {
        let file = include_str!("markdown.rs").replace("\r\n", "\n");
        let code = &file[..file.find("#[cfg(test)]").unwrap()];
        let at = &code[code.find("pub fn custom_status_at(").unwrap()..];
        let one_line = &at[at.find("if one_line {").unwrap()..];
        assert!(one_line.contains("let mut row = at.when(text.is_some(), |d| d.w_full()).flex().items_center().gap(px(4.));"));
        let menu = include_str!("../shell/status_menu.rs").replace("\r\n", "\n");
        assert!(menu.contains("custom_status(None, emoji.as_deref(), &names, 17., th.c.ink, &th, 0, true)"));
        assert!(menu.contains(".id(\"status-emoji\")\n                    .size(px(38.))\n                    .flex()\n                    .items_center()\n                    .justify_center()"));
    }
}
