//! MessageSearch: the search box of a pane's bar and the popover under it (its suggestions for the word being typed,
//! then the results), with lib/search.ts' parseSearch and the API's search route.
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, AppContext, Bounds, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder, px,
};
use serde_json::{Value, json};
use std::collections::HashMap;

use crate::chat::markdown::Names;
use crate::chat::model::GatewayMessage;
use crate::i18n::{t, tv};
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{radius, theme};
use crate::ui::{self, avatar::avatar, focus::FocusStop, text_input::{InputEvent, TextInput}};

/// What has: takes.
pub const SEARCH_HAS: [&str; 7] = ["link", "embed", "file", "image", "video", "sound", "sticker"];
const FILTERS: [(&str, &str); 8] = [
    ("from", "chat_search_filter_from"),
    ("mentions", "chat_search_filter_mentions"),
    ("in", "chat_search_filter_in"),
    ("has", "chat_search_filter_has"),
    ("pinned", "chat_search_filter_pinned"),
    ("before", "chat_search_filter_before"),
    ("after", "chat_search_filter_after"),
    ("during", "chat_search_filter_during"),
];

/// A message search: each list's values are alternatives; different filters must all match.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Search {
    pub query: String,
    pub author_ids: Vec<String>,
    pub mentions: Vec<String>,
    pub room_ids: Vec<String>,
    pub has: Vec<String>,
    pub pinned: Option<bool>,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// Whether a search's text has words: a letter or a digit.
fn has_words(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

/// deviceSearchOf: what a search box's search takes to this device's core (its words, authors, mentions, dates and kinds
/// of files), as the core's `search` command; None when it needs what only the API knows (pinned:, has:sticker), names
/// only kinds of files the device can't tell (link, embed), or has nothing to search for.
pub fn device_search_of(search: &Search) -> Option<serde_json::Map<String, Value>> {
    let kinds: Vec<&str> = search.has.iter().filter_map(|h| match h.as_str() {
        "image" => Some("image"),
        "video" => Some("video"),
        "sound" => Some("audio"),
        "file" => Some("file"),
        _ => None,
    }).collect();
    if search.pinned.is_some() || search.has.iter().any(|h| h == "sticker") || (!search.has.is_empty() && kinds.is_empty()) {
        return None;
    }
    let mut found = serde_json::Map::new();
    if has_words(&search.query) {
        found.insert("text".into(), json!(search.query));
    }
    if !search.author_ids.is_empty() {
        found.insert("from".into(), json!(search.author_ids));
    }
    if !search.mentions.is_empty() {
        found.insert("mentions".into(), json!(search.mentions));
    }
    if let Some(a) = search.after.as_deref().and_then(crate::i18n::parse_rfc3339) {
        found.insert("after".into(), json!(a * 1000));
    }
    if let Some(b) = search.before.as_deref().and_then(crate::i18n::parse_rfc3339) {
        found.insert("before".into(), json!(b * 1000));
    }
    if !kinds.is_empty() {
        found.insert("has".into(), json!(kinds));
    }
    (!found.is_empty()).then_some(found)
}

/// apiTakes: whether the API's search of a conversation takes it: never words, and of has: only file and sticker.
pub fn api_takes(search: &Search) -> bool {
    !has_words(&search.query) && search.has.iter().all(|h| h == "file" || h == "sticker")
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.*".contains(&b) { (b as char).to_string() } else if b == b' ' { "+".into() } else { format!("%{b:02X}") }).collect()
}

impl Search {
    /// messageSearchParams: each list's values repeat its key.
    pub fn params(&self, cursor: Option<&str>) -> String {
        let mut p: Vec<String> = vec![];
        if !self.query.is_empty() {
            p.push(format!("query={}", enc(&self.query)));
        }
        p.extend(self.author_ids.iter().map(|id| format!("author_id={id}")));
        p.extend(self.mentions.iter().map(|id| format!("mentions={id}")));
        p.extend(self.room_ids.iter().map(|id| format!("room_id={id}")));
        p.extend(self.has.iter().map(|v| format!("has={v}")));
        if let Some(pinned) = self.pinned {
            p.push(format!("pinned={pinned}"));
        }
        if let Some(b) = &self.before {
            p.push(format!("before={}", enc(b)));
        }
        if let Some(a) = &self.after {
            p.push(format!("after={}", enc(a)));
        }
        if let Some(c) = cursor {
            p.push(format!("cursor={c}"));
        }
        p.join("&")
    }
}

/// roomSlug: a room's name as in:'s value, without spaces.
pub fn room_slug(name: &str) -> String {
    name.to_lowercase().split_whitespace().collect::<Vec<_>>().join("-")
}

/// isoDay: a local day as the search's dates are written.
pub fn iso_day((y, m, d): (i32, u32, u32)) -> String {
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn today() -> (i32, u32, u32) {
    crate::i18n::local_date((crate::common::now_ms() / 1000) as i64)
}

fn parse_day(v: &str) -> Option<(i32, u32, u32)> {
    let mut it = v.split('-');
    let (y, m, d) = (it.next()?, it.next()?, it.next()?);
    if it.next().is_some() || y.len() != 4 || !(1..=2).contains(&m.len()) || !(1..=2).contains(&d.len()) {
        return None;
    }
    let (y, m, d): (i32, u32, u32) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    let dim = [31, if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    (m >= 1 && m <= 12 && d >= 1 && d <= dim[m as usize - 1]).then_some((y, m, d))
}

/// A member as the search names them: their ID, their shown name and their account's name.
#[derive(Clone, Debug)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub username: String,
    pub avatar: Option<String>,
}

/// parseSearch: the box's text as a search, or why it isn't one. Dates narrow each other: the latest start and the
/// earliest end count; a day's bounds are its local midnights.
pub fn parse_search(text: &str, members: &[Person], rooms: &[(String, String)], now: (i32, u32, u32), midnight: impl Fn((i32, u32, u32)) -> i64) -> Result<Search, String> {
    let mut search = Search::default();
    let mut words = vec![];
    let (mut after, mut before): (Option<i64>, Option<i64>) = (None, None);
    for part in text.split_whitespace() {
        let lower = part.to_lowercase();
        let Some((key, value)) = FILTERS.iter().find_map(|(k, _)| lower.strip_prefix(&format!("{k}:")).map(|v| (*k, v.to_string()))) else {
            words.push(part.to_string());
            continue;
        };
        if value.is_empty() {
            continue;
        }
        let original = &part[key.len() + 1..];
        match key {
            "from" | "mentions" => {
                let m = members.iter().find(|u| u.username.to_lowercase() == value).or_else(|| members.iter().find(|u| u.name.to_lowercase() == value));
                let Some(m) = m else { return Err(tv("chat_search_no_member", &[("name", original.to_string().into())])) };
                if key == "from" { search.author_ids.push(m.id.clone()) } else { search.mentions.push(m.id.clone()) }
            }
            "in" => {
                let Some(r) = rooms.iter().find(|r| room_slug(&r.1) == value) else { return Err(tv("chat_search_no_room", &[("name", original.to_string().into())])) };
                search.room_ids.push(r.0.clone());
            }
            "has" => {
                if !SEARCH_HAS.contains(&value.as_str()) {
                    return Err(tv("chat_search_has_takes", &[("values", SEARCH_HAS.join(", ").into())]));
                }
                search.has.push(value);
            }
            "pinned" => match value.as_str() {
                "true" => search.pinned = Some(true),
                "false" => search.pinned = Some(false),
                _ => return Err(t("chat_search_pinned_takes")),
            },
            _ => {
                let Some(day) = parse_day(&value) else {
                    return Err(tv("chat_search_date_takes", &[("filter", key.to_string().into()), ("example", iso_day(now).into())]));
                };
                let start = midnight(day);
                let next = midnight_after(day, &midnight);
                let (s, e) = match key {
                    "before" => (None, Some(start)),
                    "after" => (Some(next), None),
                    _ => (Some(start), Some(next)),
                };
                if let Some(s) = s {
                    after = Some(after.map_or(s, |a| a.max(s)));
                }
                if let Some(e) = e {
                    before = Some(before.map_or(e, |b| b.min(e)));
                }
            }
        }
    }
    search.after = after.map(crate::i18n::iso_utc);
    search.before = before.map(crate::i18n::iso_utc);
    search.query = words.join(" ");
    Ok(search)
}

/// The next day's midnight (nextDay), through the calendar, whatever the day's length.
fn midnight_after((y, m, d): (i32, u32, u32), midnight: &impl Fn((i32, u32, u32)) -> i64) -> i64 {
    let dim = [31, if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let next = if d < dim[m as usize - 1] { (y, m, d + 1) } else if m < 12 { (y, m + 1, 1) } else { (y + 1, 1, 1) };
    midnight(next)
}

/// A suggestion for the word the caret is in: what shows, its detail, what it puts in the word's place.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub key: String,
    pub label: String,
    pub detail: Option<String>,
    pub insert: String,
    pub avatar: Option<Option<String>>,
}

/// The word the caret is in: where it starts, and its text up to the caret.
pub fn token(text: &str, caret: usize) -> (usize, String) {
    let before = &text[..caret.min(text.len())];
    let start = before.rfind(char::is_whitespace).map(|i| i + before[i..].chars().next().map_or(1, char::len_utf8)).unwrap_or(0);
    (start, before[start..].to_string())
}

/// The suggestions for the word: the filters it starts, or a filter's values.
pub fn suggestions(word: &str, members: &[Person], rooms: &[(String, String)], with_in: bool, today: &str) -> Vec<Suggestion> {
    let Some((key, value)) = word.split_once(':').filter(|(k, v)| !k.is_empty() && k.chars().all(|c| c.is_alphanumeric() || c == '_') && !v.contains(char::is_whitespace)) else {
        let typed = word.to_lowercase();
        return FILTERS
            .iter()
            .filter(|(k, _)| (with_in || *k != "in") && k.starts_with(&typed))
            .map(|(k, d)| Suggestion { key: k.to_string(), label: format!("{k}:"), detail: Some(tv(d, &[("date", today.to_string().into())])), insert: format!("{k}:"), avatar: None })
            .collect();
    };
    let (key, value) = (key.to_lowercase(), value.to_lowercase());
    match key.as_str() {
        "from" | "mentions" => members
            .iter()
            .filter(|u| u.username.to_lowercase().starts_with(&value) || u.name.to_lowercase().starts_with(&value))
            .take(8)
            .map(|u| Suggestion { key: u.id.clone(), label: u.name.clone(), detail: (u.username != u.name).then(|| u.username.clone()), insert: format!("{key}:{} ", u.username), avatar: Some(u.avatar.clone()) })
            .collect(),
        "in" => rooms.iter().filter(|r| room_slug(&r.1).starts_with(&value)).take(8).map(|r| Suggestion { key: r.0.clone(), label: format!("#{}", r.1), detail: None, insert: format!("in:{} ", room_slug(&r.1)), avatar: None }).collect(),
        "pinned" => ["true", "false"].iter().filter(|v| v.starts_with(&value)).map(|v| Suggestion { key: v.to_string(), label: v.to_string(), detail: None, insert: format!("pinned:{v} "), avatar: None }).collect(),
        "has" => SEARCH_HAS.iter().filter(|v| v.starts_with(&value)).map(|v| Suggestion { key: v.to_string(), label: v.to_string(), detail: None, insert: format!("has:{v} "), avatar: None }).collect(),
        "before" | "after" | "during" if today.starts_with(&value) => vec![Suggestion { key: today.to_string(), label: today.to_string(), detail: Some(t("chat_search_today")), insert: format!("{key}:{today} "), avatar: None }],
        _ => vec![],
    }
}

/// The search words a result marks: letters and digits, folded.
pub fn hit_words(query: &str) -> Vec<String> {
    query.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| w.chars().map(crate::chat::markdown::fold_char).collect()).collect()
}

/// A pane's search box and what it found.
pub struct SearchBox {
    pub input: Entity<TextInput>,
    pub space: String,
    pub focused: bool,
    /// Escape and Enter hide the suggestions until the next keystroke.
    pub dismissed: bool,
    pub selected: Option<usize>,
    pub open: bool,
    /// The results put away without being forgotten (a press outside, a jump).
    pub hidden: bool,
    pub loading: bool,
    pub failure: Option<String>,
    pub search: Option<Search>,
    pub results: Vec<GatewayMessage>,
    pub total: u64,
    pub request: u64,
    /// The box's bounds at the last frame, for the popover under it.
    pub bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The Space each result found everywhere is in (the Friends bar's box searches every Space).
    pub found_in: std::collections::HashMap<String, String>,
}

/// popoverOpen: whether the popover under a box shows, with its suggestions for the word being typed or its results not
/// put away. It's a dialog (`role="dialog"`), which the shell's keys wait for.
fn popover_open(suggestions: usize, open: bool, hidden: bool) -> bool {
    suggestions > 0 || (open && !hidden)
}

/// EVERYWHERE_RESULTS: how many messages the search everywhere shows, the newest.
pub const EVERYWHERE_RESULTS: usize = 20;

/// The Friends bar's box: no Space of its own, it searches them all (MessageSearch's `everywhere`).
pub const EVERYWHERE: &str = "";

fn people(space: &crate::model::Space, st: &crate::store::state::State) -> Vec<Person> {
    crate::chat::members::space_members(space, st).into_iter().map(|m| Person { id: m.user_id, name: m.name, username: m.username, avatar: m.avatar }).collect()
}

fn conversation_people(conv: &crate::model::Conversation) -> Vec<Person> {
    conv.members.iter().map(|m| Person { id: m.user_id.clone(), name: m.user.alias.clone().unwrap_or_else(|| m.user.username.clone()), username: m.user.username.clone(), avatar: m.user.avatar.clone() }).collect()
}

fn text_rooms(space: &crate::model::Space) -> Vec<(String, String)> {
    space.rooms.iter().filter(|r| r.kind == crate::model::ROOM_TEXT && crate::permissions::can_view_room(space, r)).map(|r| (r.id.clone(), r.name.clone())).collect()
}

impl AppView {
    fn search_box(&mut self, leaf: &str, space: &str, window: &mut Window, cx: &mut Context<Self>) -> &mut SearchBox {
        if !self.searches.contains_key(leaf) {
            let input = cx.new(|cx| {
                let mut i = TextInput::new(cx, if space == EVERYWHERE { t("chat_search_everywhere_placeholder") } else { t("chat_search_placeholder") });
                i.filter_marks = true;
                i
            });
            let key = leaf.to_string();
            cx.subscribe_in(&input, window, move |this, _, ev: &InputEvent, _, cx| {
                let Some(b) = this.searches.get_mut(&key) else { return };
                match ev {
                    InputEvent::Changed => {
                        b.dismissed = false;
                        b.selected = None;
                    }
                    InputEvent::Focused => {
                        b.focused = true;
                        b.hidden = false;
                    }
                    InputEvent::Blurred => {
                        b.focused = false;
                        b.dismissed = false;
                    }
                    InputEvent::Submitted => {
                        let picked = b.selected;
                        let k = key.clone();
                        if picked.is_some() {
                            this.apply_search_suggestion(&k, picked, cx);
                        } else {
                            b.dismissed = true;
                            this.run_search(&k, false, cx);
                        }
                    }
                }
                cx.notify();
            })
            .detach();
            self.searches.insert(
                leaf.to_string(),
                SearchBox { input, space: space.to_string(), focused: false, dismissed: false, selected: None, open: false, hidden: false, loading: false, failure: None, search: None, results: vec![], total: 0, request: 0, bounds: Rc::new(Cell::new(None)), found_in: Default::default() },
            );
        }
        let b = self.searches.get_mut(leaf).expect("just made");
        b.space = space.to_string();
        b
    }

    fn current_suggestions(&self, leaf: &str, cx: &gpui::App) -> Vec<Suggestion> {
        let Some(b) = self.searches.get(leaf) else { return vec![] };
        if !b.focused || b.dismissed {
            return vec![];
        }
        let st = &store(cx).read(cx).state;
        let input = b.input.read(cx);
        let (_, word) = token(input.text(), input.caret());
        // Everywhere, from:, mentions: and in: aren't offered: they search a Space or a chat.
        if b.space == EVERYWHERE {
            return suggestions(&word, &[], &[], false, &iso_day(today())).into_iter().filter(|s| s.label != "from:" && s.label != "mentions:").collect();
        }
        if let Some(conv) = st.conversations.iter().find(|c| c.id == b.space) {
            return suggestions(&word, &conversation_people(conv), &[], true, &iso_day(today()));
        }
        let Some(space) = st.space(&b.space) else { return vec![] };
        suggestions(&word, &people(space, st), &text_rooms(space), true, &iso_day(today()))
    }

    /// apply: the suggestion in place of the word the caret is in.
    fn apply_search_suggestion(&mut self, leaf: &str, index: Option<usize>, cx: &mut Context<Self>) {
        let list = self.current_suggestions(leaf, cx);
        let Some(s) = list.get(index.unwrap_or(0)).cloned() else { return };
        let Some(b) = self.searches.get_mut(leaf) else { return };
        let input = b.input.clone();
        let (text, caret) = { let i = input.read(cx); (i.text().to_string(), i.caret()) };
        let (start, _) = token(&text, caret);
        let rest_from = caret + text[caret..].find(char::is_whitespace).unwrap_or(text.len() - caret);
        let mut rest = text[rest_from..].to_string();
        if s.insert.ends_with(' ') && rest.starts_with(' ') {
            rest.remove(0);
        }
        let next = format!("{}{}{}", &text[..start], s.insert, rest);
        let at = start + s.insert.len();
        b.selected = None;
        input.update(cx, |i, cx| i.set_text_at(next, at, cx));
        cx.notify();
    }

    /// run: the box's text read as a search, then a page of the Space's results (more: the next one).
    fn run_search(&mut self, leaf: &str, more: bool, cx: &mut Context<Self>) {
        let st = store(cx).read(cx).state.clone();
        if self.searches.get(leaf).is_some_and(|b| b.space == EVERYWHERE) {
            self.run_search_everywhere(leaf, cx);
            return;
        }
        if self.searches.get(leaf).is_some_and(|b| st.conversations.iter().any(|c| c.id == b.space)) {
            self.run_conversation_search(leaf, more, cx);
            return;
        }
        let Some(b) = self.searches.get_mut(leaf) else { return };
        let Some(space) = st.space(&b.space).cloned() else { return };
        if !more {
            let text = b.input.read(cx).text().to_string();
            if text.trim().is_empty() {
                Self::close_search_box(b);
                cx.notify();
                return;
            }
            b.open = true;
            b.hidden = false;
            b.results.clear();
            b.total = 0;
            match parse_search(&text, &people(&space, &st), &text_rooms(&space), today(), |(y, m, d)| crate::i18n::local_midnight(y, m, d)) {
                Ok(s) => b.search = Some(s),
                Err(e) => {
                    b.loading = false;
                    b.failure = Some(e);
                    b.search = None;
                    b.request += 1;
                    cx.notify();
                    return;
                }
            }
        }
        let Some(search) = b.search.clone() else { return };
        let cursor = if more { b.results.last().map(|m| m.id.clone()) } else { None };
        b.request += 1;
        let id = b.request;
        b.loading = true;
        b.failure = None;
        cx.notify();
        let path = format!("/api/spaces/{}/messages/search?{}", space.id, search.params(cursor.as_deref()));
        let leaf = leaf.to_string();
        cx.spawn(async move |this, cx| {
            let got = cx.background_spawn(async move { crate::api::request("GET", &path, None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(b) = this.searches.get_mut(&leaf).filter(|b| b.request == id) else { return };
                b.loading = false;
                match got {
                    Ok(v) => {
                        b.total = v["total_results"].as_u64().unwrap_or(0);
                        let page: Vec<GatewayMessage> = serde_json::from_value(v.get("messages").cloned().unwrap_or(Value::Null)).unwrap_or_default();
                        if more { b.results.extend(page) } else { b.results = page }
                    }
                    Err(e) => b.failure = Some(crate::api::api_error(&e, &t("chat_search_failed"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// searchEverywhere: each Space's search at once, the 20 newest found shown, newest first, against the sources'
    /// totals. A Space that fails leaves its messages out; all failing is a failure. Its conversations' part searches
    /// the device's E2E database, which this platform gets in phase 8: until then none is searched, as the source's app
    /// without an engine searches none.
    fn run_search_everywhere(&mut self, leaf: &str, cx: &mut Context<Self>) {
        let st = store(cx).read(cx).state.clone();
        let Some(b) = self.searches.get_mut(leaf) else { return };
        let text = b.input.read(cx).text().to_string();
        if text.trim().is_empty() {
            Self::close_search_box(b);
            cx.notify();
            return;
        }
        b.open = true;
        b.hidden = false;
        b.results.clear();
        b.found_in.clear();
        b.total = 0;
        b.request += 1;
        let id = b.request;
        // from:, mentions: and in: search a Space or a chat: typed here, they say so.
        let filtered = text.split_whitespace().any(|w| {
            let w = w.to_lowercase();
            ["from:", "mentions:", "in:"].iter().any(|k| w.starts_with(k) && w.len() > k.len())
        });
        let search = if filtered { Err(t("chat_search_everywhere_filters")) } else { parse_search(&text, &[], &[], today(), |(y, m, d)| crate::i18n::local_midnight(y, m, d)) };
        let search = match search {
            Ok(s) => s,
            Err(e) => {
                b.loading = false;
                b.failure = Some(e);
                b.search = None;
                cx.notify();
                return;
            }
        };
        b.search = Some(search.clone());
        b.loading = true;
        b.failure = None;
        cx.notify();
        let spaces: Vec<String> = st.spaces.iter().map(|s| s.id.clone()).collect();
        let params = search.params(None);
        let leaf = leaf.to_string();
        // The conversations' part: one search of this device's database, when its search takes the device.
        let on_device = device_search_of(&search).filter(|_| crate::e2e::app::state().name() == "ready" && !st.conversations.is_empty());
        let conversations = st.conversations.clone();
        let stickers = loaded_stickers(&st);
        cx.spawn(async move |this, cx| {
            let device = match on_device {
                Some(mut cmd) => {
                    cmd.insert("limit".into(), json!(EVERYWHERE_RESULTS));
                    cx.background_spawn(async move {
                        let found = crate::e2e::app::search_device(Value::Object(cmd)).ok()?;
                        let total = found.get("total").and_then(Value::as_u64).unwrap_or(0);
                        let rows = found.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
                        let found: Vec<(GatewayMessage, String)> = rows
                            .iter()
                            .filter_map(|r| {
                                let conv = r.get("conversation_id").and_then(Value::as_str)?;
                                let members = conversations.iter().find(|c| c.id == conv).map(|c| c.members.clone()).unwrap_or_default();
                                found_row(r, conv, &members, &stickers).map(|m| (m, conv.to_string()))
                            })
                            .collect();
                        Some((total, found))
                    })
                    .await
                }
                None => None,
            };
            let answers = cx
                .background_spawn(async move {
                    let handles: Vec<_> = spaces
                        .into_iter()
                        .map(|sp| {
                            let path = format!("/api/spaces/{sp}/messages/search?{params}");
                            std::thread::spawn(move || (sp, crate::api::request("GET", &path, None, crate::api::ANSWER_MS)))
                        })
                        .collect();
                    handles.into_iter().filter_map(|h| h.join().ok()).collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(b) = this.searches.get_mut(&leaf).filter(|b| b.request == id) else { return };
                b.loading = false;
                let mut found: Vec<(GatewayMessage, String)> = vec![];
                let (mut total, mut answered, mut failure) = (0u64, 0usize, None);
                for (sp, got) in answers {
                    match got {
                        Ok(v) => {
                            answered += 1;
                            total += v["total_results"].as_u64().unwrap_or(0);
                            let page: Vec<GatewayMessage> = serde_json::from_value(v.get("messages").cloned().unwrap_or(Value::Null)).unwrap_or_default();
                            found.extend(page.into_iter().map(|m| (m, sp.clone())));
                        }
                        Err(e) => failure = Some(crate::api::api_error(&e, &t("chat_search_failed"))),
                    }
                }
                if let Some((t, from_device)) = device {
                    answered += 1;
                    total += t;
                    found.extend(from_device);
                }
                if answered == 0 && failure.is_some() {
                    b.failure = failure;
                } else {
                    found.sort_by(|a, b| b.0.created_at.cmp(&a.0.created_at));
                    found.truncate(EVERYWHERE_RESULTS);
                    b.found_in = found.iter().map(|(m, sp)| (m.id.clone(), sp.clone())).collect();
                    b.results = found.into_iter().map(|(m, _)| m).collect();
                    b.total = total;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// searchConversation (decision 42): its words, from:, mentions:, dates and has: on this device, which holds its
    /// messages' text; pinned: and has:sticker through the API's search, without words, each message's text the
    /// device's. What needs both is refused, saying so.
    fn run_conversation_search(&mut self, leaf: &str, more: bool, cx: &mut Context<Self>) {
        let st = store(cx).read(cx).state.clone();
        let Some(b) = self.searches.get_mut(leaf) else { return };
        let Some(conv) = st.conversations.iter().find(|c| c.id == b.space).cloned() else { return };
        if !more {
            let text = b.input.read(cx).text().to_string();
            if text.trim().is_empty() {
                Self::close_search_box(b);
                cx.notify();
                return;
            }
            b.open = true;
            b.hidden = false;
            b.results.clear();
            b.total = 0;
            match parse_search(&text, &conversation_people(&conv), &[], today(), |(y, m, d)| crate::i18n::local_midnight(y, m, d)) {
                Ok(s) => b.search = Some(s),
                Err(e) => {
                    b.loading = false;
                    b.failure = Some(e);
                    b.search = None;
                    b.request += 1;
                    cx.notify();
                    return;
                }
            }
        }
        let Some(search) = b.search.clone() else { return };
        let on_device = device_search_of(&search);
        if on_device.is_none() && !api_takes(&search) {
            b.loading = false;
            b.failure = Some(t("e2e_search_split"));
            cx.notify();
            return;
        }
        let offset = if more { b.results.len() } else { 0 };
        let cursor = if more { b.results.last().map(|m| m.id.clone()) } else { None };
        b.request += 1;
        let id = b.request;
        b.loading = true;
        b.failure = None;
        cx.notify();
        let leaf = leaf.to_string();
        let members = conv.members.clone();
        let conv_id = conv.id.clone();
        let stickers = loaded_stickers(&st);
        cx.spawn(async move |this, cx| {
            let got: Result<(u64, Vec<GatewayMessage>), String> = cx
                .background_spawn(async move {
                    match on_device {
                        Some(mut cmd) => {
                            cmd.insert("conversation_id".into(), json!(conv_id));
                            cmd.insert("limit".into(), json!(25));
                            cmd.insert("offset".into(), json!(offset));
                            let found = crate::e2e::app::search_device(Value::Object(cmd))?;
                            let total = found.get("total").and_then(Value::as_u64).unwrap_or(0);
                            let rows = found.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
                            Ok((total, rows.iter().filter_map(|r| found_row(r, &conv_id, &members, &stickers)).collect()))
                        }
                        None => {
                            let path = format!("/api/users/@me/conversations/{conv_id}/messages/search?{}", Search { query: String::new(), ..search }.params(cursor.as_deref()));
                            let v = crate::api::request("GET", &path, None, crate::api::ANSWER_MS).map_err(|e| crate::api::api_error(&e, &t("chat_search_failed")))?;
                            let total = v["total_results"].as_u64().unwrap_or(0);
                            let mut page: Vec<GatewayMessage> = serde_json::from_value(v.get("messages").cloned().unwrap_or(Value::Null)).unwrap_or_default();
                            // Each message's text is this device's.
                            for m in page.iter_mut() {
                                m.room_id = Some(conv_id.clone());
                                let author = m.author();
                                m.content = crate::e2e::content::shown_row(&conv_id, &m.id, &author).and_then(|r| r.get("text").and_then(Value::as_str).map(str::to_string));
                            }
                            Ok((total, page))
                        }
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(b) = this.searches.get_mut(&leaf).filter(|b| b.request == id) else { return };
                b.loading = false;
                match got {
                    Ok((total, page)) => {
                        b.total = total;
                        if more { b.results.extend(page) } else { b.results = page }
                    }
                    Err(e) => b.failure = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn close_search_box(b: &mut SearchBox) {
        b.open = false;
        b.hidden = false;
        b.loading = false;
        b.failure = None;
        b.results.clear();
        b.found_in.clear();
        b.total = 0;
        b.search = None;
        b.request += 1;
    }

    /// The box in the pane's bar: 192 px, 256 while focused or open; in a narrow pane its icon until focused. The Friends
    /// page's gives its room to the rest of its bar before any other part does, and keeps 144 px to type in (#514).
    pub(crate) fn search_field(&mut self, leaf: &str, space: &str, narrow: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let b = self.search_box(leaf, space, window, cx);
        let (input, focused, open, bounds) = (b.input.clone(), b.focused, b.open, b.bounds.clone());
        let has_text = !input.read(cx).text().is_empty();
        let width = if open { 256. } else if has_text { 192. } else if focused { if narrow { 176. } else { 256. } } else if narrow { 30. } else { 192. };
        let n = self.current_suggestions(leaf, cx).len();
        let (k1, k2) = (leaf.to_string(), leaf.to_string());
        let handle = gpui::Focusable::focus_handle(input.read(cx), cx);
        // Its border is transparent, the field's fill under it, until the focus turns it to the accent inside a 2 px tint:
        // what's inside is placed 1 px closer than it shows, from inside the border (#800).
        div()
            .id(SharedString::from(format!("search-{leaf}")))
            .relative()
            .mx(px(4.))
            .w(px(width))
            .h(px(30.))
            .flex_none()
            .when(space == EVERYWHERE, |mut d| {
                d.style().flex_shrink = Some(999.);
                d.min_w(px(width.min(144.)))
            })
            .flex()
            .items_center()
            .overflow_hidden()
            .rounded(radius::TILE)
            .bg(if focused { th.c.card } else { th.c.field })
            .border_1()
            .border_color(if focused { th.c.accent } else { gpui::transparent_black() })
            .when(focused, |d| d.child(ui::ring(2., th.c.accent_tint, radius::TILE).inset(px(-3.))))
            // The box's whole place, its border too, which its panel goes by.
            .child(canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {}).absolute().inset(px(-1.)))
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                window.focus(&handle);
                cx.stop_propagation();
            })
            .on_key_down(cx.listener(move |this, ev: &gpui::KeyDownEvent, window, cx| {
                let key = ev.keystroke.key.as_str();
                let n = this.current_suggestions(&k1, cx).len();
                let Some(b) = this.searches.get_mut(&k1) else { return };
                match key {
                    "down" | "up" if n > 0 => {
                        b.selected = Some(match (b.selected, key) {
                            (None, "down") => 0,
                            (None, _) => n - 1,
                            (Some(i), "down") => (i + 1) % n,
                            (Some(i), _) => (i + n - 1) % n,
                        });
                        cx.stop_propagation();
                    }
                    "tab" if n > 0 => {
                        let pick = b.selected;
                        this.apply_search_suggestion(&k1, Some(pick.unwrap_or(0)), cx);
                        cx.stop_propagation();
                    }
                    "escape" => {
                        if n > 0 {
                            b.dismissed = true;
                        } else {
                            Self::close_search_box(b);
                            window.blur();
                        }
                        cx.stop_propagation();
                    }
                    _ => {}
                }
                cx.notify();
            }))
            .child(div().absolute().left(px(7.)).child(ui::lucide("search", 14., th.c.ink2)))
            .child(div().pl(px(31.)).pr(px(27.)).w_full().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(input))
            .when(has_text, |d| {
                d.child(
                    div()
                        .id(SharedString::from(format!("search-clear-{k2}")))
                        .absolute()
                        .right(px(5.))
                        .size(px(20.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(b) = this.searches.get_mut(&k2) {
                                let input = b.input.clone();
                                Self::close_search_box(b);
                                input.update(cx, |i, cx| i.set_text("", cx));
                                gpui::Focusable::focus_handle(input.read(cx), cx).focus(window);
                            }
                            cx.notify();
                        }))
                        .child(ui::lucide("x", 14., th.c.ink2))
                        .focus_stop(px(6.), None),
                )
            })
            .tooltip(ui::tooltip::tip(t("chat_search_label"), None))
            .when(n == usize::MAX, |d| d)
            .into_any_element()
    }

    /// The popovers under the boxes: suggestions, then the results.
    /// A result's click: the results step aside for the chat the message is in, which opens (from the Friends view,
    /// onOpenMessage leaves it for the room: openMentioned), and the list jumps to it.
    fn open_search_result(&mut self, leaf: &str, conversation: Option<String>, space: &str, room: &str, id: &str, cx: &mut Context<Self>) {
        let everywhere = self.searches.get(leaf).is_some_and(|b| b.space == EVERYWHERE);
        if let Some(b) = self.searches.get_mut(leaf) {
            b.hidden = true;
        }
        if let Some(conv) = &conversation {
            self.open_conversation(conv, crate::shell::pane::OpenHow::Here, cx);
        } else if everywhere {
            self.open_room(space, room, crate::shell::pane::OpenHow::Here, cx);
        }
        let (r, id) = (room.to_string(), id.to_string());
        store(cx).update(cx, |s, cx| s.jump_to(&r, &id, cx));
        cx.notify();
    }

    pub(crate) fn search_views(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let leaves: Vec<String> = self.searches.keys().cloned().collect();
        leaves.into_iter().filter_map(|leaf| self.search_view(&leaf, window, cx)).collect()
    }

    /// Whether a box's popover shows, in a pane's bar or the Friends view's: a dialog, which the shell's keys wait for.
    pub(crate) fn search_panel_open(&self, cx: &gpui::App) -> bool {
        self.searches.iter().any(|(leaf, b)| popover_open(self.current_suggestions(leaf, cx).len(), b.open, b.hidden))
    }

    fn search_view(&mut self, leaf: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let suggestions = self.current_suggestions(leaf, cx);
        let b = self.searches.get(leaf)?;
        let showing = b.open && !b.hidden;
        if !popover_open(suggestions.len(), b.open, b.hidden) {
            return None;
        }
        let bounds = b.bounds.get()?;
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let space = st.space(&b.space).cloned();
        let entity = cx.entity().downgrade();
        let seen = crate::chat::embeds::Seen::of(self);
        let mut panel = div()
            .id(SharedString::from(format!("search-panel-{leaf}")))
            .absolute()
            .occlude()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(18.))
            // FLOATING_CARD (#808), its edge a border inside its box: what's in it takes 1 px less padding (#800).
            .bg(th.c.card)
            .shadow(th.shadow.float.clone())
            .border_1()
            .border_color(th.c.line);
        if !suggestions.is_empty() {
            let mut list = div().flex_none().flex().flex_col().gap(px(2.)).px(px(5.)).pt(px(5.)).when(showing, |d| d.border_b_1().border_color(th.c.line).pb(px(6.))).when(!showing, |d| d.pb(px(5.)));
            for (i, s) in suggestions.iter().enumerate() {
                let lit = b.selected == Some(i);
                let hover = th.c.hover;
                let k = leaf.to_string();
                list = list.child(
                    div()
                        .id(SharedString::from(format!("ssug-{leaf}-{i}")))
                        .min_h(px(32.))
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(radius::TILE)
                        .text_size(px(12.5))
                        .cursor_pointer()
                        .when(lit, |d| d.bg(th.c.accent_tint))
                        .when(!lit, |d| d.hover(move |st| st.bg(hover)))
                        .on_mouse_down(gpui::MouseButton::Left, |_, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(move |this, _, _, cx| this.apply_search_suggestion(&k, Some(i), cx)))
                        .children(s.avatar.clone().map(|a| avatar(SharedString::from(format!("ssug-av-{}", s.key)), a, &s.label, 22.)))
                        .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(s.label.clone()))
                        .children(s.detail.clone().map(|d| div().truncate().text_color(th.c.ink2).child(d))),
                );
            }
            panel = panel.child(list);
        }
        if showing {
            let head = if b.failure.is_some() && b.search.is_none() {
                t("chat_search_title")
            } else if b.failure.is_some() {
                t("chat_search_title")
            } else if b.loading && b.results.is_empty() {
                t("chat_search_searching")
            } else {
                let over = b.total >= 1000;
                // The search everywhere shows the newest only: "20 of N results".
                let some = b.space == EVERYWHERE && (b.results.len() as u64) < b.total;
                let key = match (some, over) {
                    (true, true) => "chat_search_results_some_over",
                    (true, false) => "chat_search_results_some",
                    (false, true) => "chat_search_results_over",
                    (false, false) => "chat_search_results",
                };
                tv(key, &[("shown", b.results.len().into()), ("count", b.total.min(1000).into())])
            };
            let k = leaf.to_string();
            panel = panel.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    // Under the suggestions' line, as before; at the panel's top, 1 px less inside its border.
                    .pt(px(if suggestions.is_empty() { 9. } else { 10. }))
                    .pr(px(7.))
                    .pb(px(4.))
                    .pl(px(13.))
                    .child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(head))
                    .child(ui::icon_button(SharedString::from(format!("search-close-{leaf}")), "x", ui::Size::Sm, false, false, {
                        let e = entity.clone();
                        move |_, _, cx| {
                            let _ = e.update(cx, |this, cx| {
                                if let Some(b) = this.searches.get_mut(&k) {
                                    Self::close_search_box(b);
                                }
                                cx.notify();
                            });
                        }
                    }, cx)),
            );
            let everywhere = b.space == EVERYWHERE;
            // Everywhere, the people mentioned are named as the app knows them: every Space's users, the conversations'
            // members, the friends and the user.
            let everyone: std::collections::HashMap<String, String> = if everywhere {
                let me = st.me().map(str::to_string);
                st.spaces
                    .iter()
                    .flat_map(|s| s.users.iter().map(|u| (u.id.clone(), u.name().to_string())))
                    .chain(st.conversations.iter().flat_map(|c| c.members.iter().map(|m| (m.user_id.clone(), m.user.alias.clone().unwrap_or_else(|| m.user.username.clone())))))
                    .chain(st.friends.iter().map(|f| {
                        let u = f.other(me.as_deref());
                        (u.id.clone(), u.name().to_string())
                    }))
                    .chain(st.current_user.iter().map(|u| (u.id.clone(), u.name().to_string())))
                    .collect()
            } else {
                Default::default()
            };
            // A conversation's search: its members name its mentions, and its results say no room.
            let conv_here = st.conversations.iter().find(|c| c.id == b.space).cloned();
            let names = Names {
                users: if everywhere {
                    everyone
                } else if let Some(c) = &conv_here {
                    c.members.iter().map(|m| (m.user_id.clone(), m.user.alias.clone().unwrap_or_else(|| m.user.username.clone()))).collect()
                } else {
                    space.as_ref().map(|s| crate::chat::members::space_members(s, &st).into_iter().map(|m| (m.user_id, m.name)).collect()).unwrap_or_default()
                },
                rooms: st.spaces.iter().flat_map(|sp| crate::permissions::mentionable_rooms(sp).into_iter().map(|r| (r.id.clone(), r.name.clone())).collect::<Vec<_>>()).collect(),
                emojis: crate::chat::emoji_data::custom_emojis(&st).into_iter().map(|e| (e.id, e.name)).collect(),
                colors: Default::default(),
                hits: b.search.as_ref().map(|s| hit_words(&s.query)).unwrap_or_default(),
                on_click: Some(crate::chat::view::text_clicks(space.as_ref().map(|s| s.id.clone()), cx.entity().downgrade())),
                // Everywhere, a part's menu goes by no Space or conversation, as its members are everyone's.
                on_menu: Some(crate::chat::context_menus::part_menu(
                    cx.entity().downgrade(),
                    crate::chat::context_menus::PartsOf { space: if everywhere { None } else { space.as_ref().map(|s| s.id.clone()) }, mention_room: None, conversation: if everywhere { None } else { conv_here.as_ref().map(|c| c.id.clone()) } },
                )),
                inert_mentions: false,
                duvet: true,
            };
            let mut results = div().id(SharedString::from(format!("search-results-{leaf}"))).flex_1().min_h_0().flex().flex_col().gap(px(2.)).overflow_y_scroll().px(px(5.)).pb(px(7.));
            if let Some(f) = &b.failure {
                results = results.child(div().px(px(8.)).py(px(32.)).text_center().text_size(px(12.)).text_color(th.c.danger).child(f.clone()));
            } else if !b.loading && b.results.is_empty() {
                results = results.child(div().px(px(8.)).py(px(32.)).text_center().text_size(px(12.)).text_color(th.c.ink2).child(t("chat_search_no_results")));
            }
            for m in &b.results {
                let room_id = m.room_id.clone().unwrap_or_default();
                // Everywhere, a result says where it is: its room and Space (whereOf).
                let result_space = if everywhere { b.found_in.get(&m.id).and_then(|id| st.space(id)).cloned() } else { space.clone() };
                let room_name = result_space.as_ref().and_then(|s| s.rooms.iter().find(|r| r.id == room_id)).map(|r| r.name.clone()).unwrap_or_else(|| t("chat_search_room_unknown"));
                // A conversation's result says the conversation's title (whereOf).
                let found_conv = if everywhere { b.found_in.get(&m.id).and_then(|id| st.conversations.iter().find(|c| &c.id == id)).cloned() } else { None };
                let room_name = match &found_conv {
                    Some(c) => crate::shell::pane::conversation_title(c, st.me()),
                    None if everywhere => format!("{room_name} · {}", result_space.as_ref().map(|s| s.name.clone()).unwrap_or_else(|| t("chat_search_space_unknown"))),
                    None => room_name,
                };
                let conv_target = found_conv.as_ref().map(|c| c.id.clone());
                let is_conv = conv_target.is_some();
                let found_space = result_space.as_ref().map(|s| s.id.clone()).unwrap_or_default();
                let hover = th.c.hover;
                let (k, r, id) = (leaf.to_string(), room_id.clone(), m.id.clone());
                // Its menu (#445): Jump to message, as its click, Copy message link and Copy text; its text's parts have
                // their own. A result's message is a room's in its Space, or a conversation's (linkOf).
                let menu = {
                    let (k, r, id, conv_target, found_space, text) = (k.clone(), r.clone(), id.clone(), conv_target.clone(), found_space.clone(), m.text());
                    let in_conversation = conv_target.is_some() || conv_here.is_some();
                    crate::chat::context_menus::on_right_click(cx.entity().downgrade(), move |_, _, _| {
                        use crate::chat::context_menus::{Item, message_in, message_link_url};
                        let link = message_in(if in_conversation { "" } else { &found_space }, &r, &id);
                        let (k, r, id, conv_target, found_space) = (k.clone(), r.clone(), id.clone(), conv_target.clone(), found_space.clone());
                        let mut items = vec![
                            Item::new("message-square-share", t("chat_jump_to_message"), move |this, _, cx| this.open_search_result(&k, conv_target.clone(), &found_space, &r, &id, cx)),
                            Item::copy("link", t("chat_copy_link"), message_link_url(&link)),
                        ];
                        if !text.is_empty() {
                            items.push(Item::copy("copy", t("chat_copy_text"), text.clone()));
                        }
                        vec![items]
                    })
                };
                results = results.child(
                    div()
                        .id(SharedString::from(format!("sres-{}", m.id)))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .p(px(8.))
                        .rounded(px(12.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        // role="button" tabindex="0": a tab stop, lit as under the pointer while the keys put the focus
                        // there (focus-visible), whose menu the menu key opens too.
                        .when(ui::focus::keyed(), |d| d.focus(move |s| s.bg(hover)))
                        .focus_stop(px(12.), None)
                        .menu(menu)
                        .on_click(cx.listener(move |this, _, _, cx| this.open_search_result(&k, conv_target.clone(), &found_space, &r, &id, cx)))
                        .when(conv_here.is_none(), |d| d.child(div().flex().items_center().gap(px(2.)).text_size(px(10.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).when(!is_conv, |d| d.child(ui::lucide("hash", 12., th.c.ink2))).child(room_name)))
                        .child(crate::chat::pins::preview(m, result_space.as_ref(), &room_id, &names, self.expanded_previews.contains(&m.id), &seen, &entity, &th, cx)),
                );
            }
            if !everywhere && b.failure.is_none() && !b.results.is_empty() && (b.results.len() as u64) < b.total {
                let k = leaf.to_string();
                let hover = th.c.hover;
                results = results.child(
                    div()
                        .id(SharedString::from(format!("search-more-{leaf}")))
                        .flex_none()
                        .py(px(8.))
                        .rounded(px(12.))
                        .text_center()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.c.accent_text)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .when(b.loading, |d| d.opacity(0.45))
                        .on_click(cx.listener(move |this, _, _, cx| this.run_search(&k, true, cx)))
                        .child(t(if b.loading { "chat_search_loading" } else { "chat_search_more" }))
                        // A <button>, disabled while the page is on its way.
                        .focus_stop(px(12.), None)
                        .skip(b.loading),
                );
            }
            panel = panel.child(results);
        }
        // Under the box, its end there, 8 px off, kept inside the window.
        let size = window.viewport_size();
        let w = px(420.).min(size.width - px(20.));
        let left = (bounds.right() - w).max(px(10.));
        let top = bounds.bottom() + px(8.);
        let k = leaf.to_string();
        // float-in and fade-in, and float-out once it's closed (#400).
        Some(crate::motion::surface(
            crate::motion::Surface::Float,
            SharedString::from(format!("search-panel-shown-{leaf}")),
            panel
                .left(left)
                .top(top)
                .w(w)
                .max_h(px(560.).min(size.height * 0.72))
                .on_mouse_down_out(cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    // A result's menu over it takes the press first.
                    if this.a_menu_is_open() {
                        return;
                    }
                    if let Some(b) = this.searches.get_mut(&k) {
                        if b.bounds.get().is_some_and(|bb| bb.contains(&ev.position)) {
                            return;
                        }
                        b.hidden = true;
                        cx.notify();
                    }
                }))
                .into_any_element(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn members() -> Vec<Person> {
        vec![Person { id: "b".into(), name: "Bob".into(), username: "bob".into(), avatar: None }]
    }

    #[test]
    fn searches_parse_as_the_source_reads_them() {
        let rooms = vec![("r".into(), "Release Notes".into())];
        let mid = |(y, m, d): (i32, u32, u32)| crate::i18n::local_midnight(y, m, d) - crate::i18n::local_midnight(y, m, d) + i64::from(d) * 86400 + i64::from(m) * 100_000_000 + i64::from(y) * 10;
        let s = parse_search("hello from:Bob in:release-notes has:image world", &members(), &rooms, (2026, 11, 29), mid).unwrap();
        assert_eq!(s.query, "hello world");
        assert_eq!(s.author_ids, vec!["b"]);
        assert_eq!(s.room_ids, vec!["r"]);
        assert_eq!(s.has, vec!["image"]);
        assert!(parse_search("from:nobody", &members(), &rooms, (2026, 11, 29), mid).is_err());
        assert!(parse_search("has:gif", &members(), &rooms, (2026, 11, 29), mid).is_err());
        assert!(parse_search("before:2026-02-30", &members(), &rooms, (2026, 11, 29), mid).is_err());
        let real = |(y, m, d): (i32, u32, u32)| crate::i18n::local_midnight(y, m, d);
        let d = parse_search("during:2026-11-01 after:2026-10-01", &members(), &rooms, (2026, 11, 29), real).unwrap();
        assert_eq!(d.after, Some(crate::i18n::iso_utc(real((2026, 11, 1)))));
        assert_eq!(d.before, Some(crate::i18n::iso_utc(real((2026, 11, 2)))));
        assert!(d.params(None).contains("after=2026-1"));
    }

    #[test]
    fn suggestions_follow_the_word() {
        assert_eq!(token("hi fr", 5), (3, "fr".into()));
        let s = suggestions("fr", &members(), &[], true, "2026-11-29");
        assert_eq!(s[0].insert, "from:");
        let s = suggestions("from:b", &members(), &[], true, "2026-11-29");
        assert_eq!(s[0].insert, "from:bob ");
        assert_eq!(suggestions("during:20", &[], &[], true, "2026-11-29")[0].insert, "during:2026-11-29 ");
        assert_eq!(crate::i18n::iso_utc(0), "1970-01-01T00:00:00.000Z");
    }

    // MessageSearch's popover shows with its suggestions or its results not put away, and it's a dialog: the panel draws
    // by that one rule, which the shell's keys ask of every box, a pane's or the Friends view's, as runShellShortcut and
    // the switcher's key find its role="dialog".
    #[test]
    fn the_popover_shows_with_suggestions_or_results_and_the_shell_keys_wait_for_it() {
        assert!(popover_open(3, false, false));
        assert!(popover_open(1, true, true));
        assert!(popover_open(0, true, false));
        assert!(!popover_open(0, true, true));
        assert!(!popover_open(0, false, false));
        let src = |s: &str| s.replace("\r\n", "\n");
        let search = src(include_str!("search.rs"));
        let code = &search[..search.find("#[cfg(test)]").unwrap()];
        let view = &code[code.find("fn search_view(").unwrap()..];
        assert!(view[..view.find("let bounds = b.bounds.get()?;").unwrap()].contains("if !popover_open(suggestions.len(), b.open, b.hidden) {\n            return None;\n        }"));
        assert!(code.contains("pub(crate) fn search_panel_open(&self, cx: &gpui::App) -> bool {\n        self.searches.iter().any(|(leaf, b)| popover_open(self.current_suggestions(leaf, cx).len(), b.open, b.hidden))\n    }"));
        let shell = src(include_str!("../shell/mod.rs"));
        let dialogs = &shell[shell.find("pub(crate) fn dialog_open(&self, cx: &gpui::App) -> bool {").unwrap()..];
        assert!(dialogs[..dialogs.find("\n    }\n").unwrap()].contains(" || self.search_panel_open(cx);"));
    }
}

/// reads.loaded: the sticker of each conversation message the app already holds as the API listed it, by its ID.
fn loaded_stickers(st: &crate::store::state::State) -> HashMap<String, String> {
    st.conversations
        .iter()
        .filter_map(|c| st.room_messages.get(&c.id))
        .flat_map(|l| l.messages.iter())
        .filter_map(|m| Some((m.id.clone(), m.sticker()?)))
        .collect()
}

/// shownRow: a row the core's search found, as a result: the message its row is, by the API's ID, its author among
/// the conversation's members. None for one it can't open, or the device holds no API ID of (one being sent); nor for
/// a sticker's empty envelope whose sticker only the API's row says: drawn when the app already holds that row
/// (`stickers`), as asking for it would tell the API what the search found.
fn found_row(row: &Value, conversation: &str, members: &[crate::model::ConversationMember], stickers: &HashMap<String, String>) -> Option<GatewayMessage> {
    if row.get("status").and_then(Value::as_str).is_some_and(|s| s != "ok") {
        return None;
    }
    let id = row.get("message_id").and_then(Value::as_str)?.to_string();
    let author = row.get("user_id").and_then(Value::as_str).unwrap_or_default().to_string();
    let user = members.iter().find(|m| m.user_id == author).map(|m| crate::model::GatewayUser { id: m.user_id.clone(), username: m.user.username.clone(), alias: m.user.alias.clone(), avatar: m.user.avatar.clone(), ..Default::default() });
    let sent = row.get("sent_at").and_then(Value::as_i64).unwrap_or(0);
    let text = row.get("text").and_then(Value::as_str).filter(|t| !t.is_empty()).map(str::to_string);
    let empty = text.is_none() && row.get("attachments").and_then(Value::as_array).is_none_or(|a| a.is_empty());
    let sticker = if empty { stickers.get(&id).cloned() } else { None };
    if empty && sticker.is_none() {
        return None;
    }
    let mut m = GatewayMessage { id, room_id: Some(conversation.to_string()), author_id: Some(author), user, content: text, created_at: crate::i18n::iso_utc(sent.div_euclid(1000)), ..Default::default() };
    if let Some(sticker) = sticker {
        if crate::chat::default_stickers::is_default_sticker_id(&sticker) {
            m.default_sticker_id = Some(sticker);
        } else {
            m.sticker_attachment_id = Some(sticker);
        }
    }
    Some(m)
}

#[cfg(test)]
mod found_row_tests {
    use super::*;

    #[test]
    fn an_empty_envelope_is_drawn_only_with_the_sticker_the_app_holds() {
        let stickers: HashMap<String, String> = [("m1".to_string(), "ghost/wave".to_string())].into();
        let row = |id: &str, text: Option<&str>| json!({ "status": "ok", "message_id": id, "user_id": "u", "sent_at": 0, "text": text, "attachments": [] });
        let found = found_row(&row("m1", None), "c", &[], &stickers).unwrap();
        assert_eq!(found.default_sticker_id.as_deref(), Some("ghost/wave"));
        assert!(found.only_sticker());
        // An empty envelope the app holds no sticker of draws nothing.
        assert!(found_row(&row("m2", None), "c", &[], &stickers).is_none());
        // A text is drawn as it is, its sticker the API's word alone.
        let text = found_row(&row("m1", Some("hi")), "c", &[], &stickers).unwrap();
        assert_eq!(text.content.as_deref(), Some("hi"));
        assert!(!text.is_sticker());
        // A row it can't open is none.
        assert!(found_row(&json!({ "status": "failed", "message_id": "m3", "text": "x" }), "c", &[], &stickers).is_none());
    }
}
