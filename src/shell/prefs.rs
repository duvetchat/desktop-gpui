//! What the shell keeps on the device (lib/shell-layout.ts, lib/space-tree.ts, lib/nav.ts): the sidebar's width and
//! filter, which Spaces and categories are unfolded, and the pins.
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::storage::Storage;

pub const SIDEBAR_MIN: f32 = 232.;
pub const SIDEBAR_MAX: f32 = 380.;
pub const SIDEBAR_DEFAULT: f32 = 288.;
pub const SIDEBAR_PREFS_KEY: &str = "duvet.sidebar.v1";
pub const SPACE_TREE_KEY: &str = "duvet.nav.spaces.v1";
pub const PINS_KEY: &str = "duvet.nav.pinned.v2";
pub const OLD_PINNED_SPACES_KEY: &str = "duvet.nav.pinned.v1";
/// chatsUnderAll: the latest chats shown under All, the pinned ones aside.
pub const LATEST_CHATS: usize = 6;

pub fn clamp_sidebar(w: f32) -> f32 {
    if !w.is_finite() {
        return SIDEBAR_DEFAULT;
    }
    w.clamp(SIDEBAR_MIN, SIDEBAR_MAX).round()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Filter {
    #[default]
    All,
    Chats,
    Spaces,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SidebarPrefs {
    pub width: f32,
    pub filter: Filter,
}

impl Default for SidebarPrefs {
    fn default() -> Self {
        SidebarPrefs { width: SIDEBAR_DEFAULT, filter: Filter::All }
    }
}

pub fn parse_sidebar(raw: Option<&str>) -> SidebarPrefs {
    let mut p = SidebarPrefs::default();
    let Some(v) = raw.and_then(|r| serde_json::from_str::<Value>(r).ok()).filter(Value::is_object) else { return p };
    if let Some(w) = v.get("width").and_then(Value::as_f64) {
        p.width = clamp_sidebar(w as f32);
    }
    if let Some(f) = v.get("filter").and_then(|f| serde_json::from_value::<Filter>(f.clone()).ok()) {
        p.filter = f;
    }
    p
}

pub fn save_sidebar(p: &SidebarPrefs) {
    let v = serde_json::json!({ "width": p.width, "filter": p.filter });
    Storage::shared().set(SIDEBAR_PREFS_KEY, &v.to_string());
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SpaceTree {
    pub open_spaces: Vec<String>,
    pub folded_categories: Vec<String>,
    pub quiet_open: bool,
}

impl SpaceTree {
    pub fn is_space_open(&self, id: &str) -> bool {
        self.open_spaces.iter().any(|s| s == id)
    }
    pub fn is_category_open(&self, id: &str) -> bool {
        !self.folded_categories.iter().any(|s| s == id)
    }
    pub fn set_space_open(&mut self, id: &str, open: bool) {
        let has = self.is_space_open(id);
        if open && !has {
            self.open_spaces.push(id.to_string());
        } else if !open && has {
            self.open_spaces.retain(|s| s != id);
        }
    }
    pub fn set_category_open(&mut self, id: &str, open: bool) {
        let folded = !self.is_category_open(id);
        if open && folded {
            self.folded_categories.retain(|s| s != id);
        } else if !open && !folded {
            self.folded_categories.push(id.to_string());
        }
    }
    /// collapseAll: the active Space alone open, every category folded but the active one's.
    pub fn collapse_all(&mut self, active_space: Option<&str>, active_category: Option<&str>, categories: Vec<String>) {
        self.open_spaces = active_space.map(|s| vec![s.to_string()]).unwrap_or_default();
        let mut seen = std::collections::BTreeSet::new();
        self.folded_categories = categories.into_iter().filter(|c| Some(c.as_str()) != active_category && seen.insert(c.clone())).collect();
        self.quiet_open = false;
    }
}

pub fn space_tree_key(user: &str) -> String {
    format!("{SPACE_TREE_KEY}.{user}")
}

/// loadSpaceTree: the user's saved tree, else the active Space open. `saved` says whether one was saved.
pub fn load_space_tree(user: &str) -> (SpaceTree, bool) {
    match Storage::shared().get(&space_tree_key(user)).and_then(|r| serde_json::from_str::<SpaceTree>(&r).ok()) {
        Some(t) => (t, true),
        None => (SpaceTree::default(), false),
    }
}

pub fn save_space_tree(user: &str, t: &SpaceTree) {
    if let Ok(s) = serde_json::to_string(t) {
        Storage::shared().set(&space_tree_key(user), &s);
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pins {
    pub spaces: Vec<String>,
    pub chats: Vec<String>,
}

fn parse_pinned(raw: Option<&str>) -> Vec<String> {
    let Some(v) = raw.and_then(|r| serde_json::from_str::<Value>(r).ok()) else { return vec![] };
    let mut out: Vec<String> = vec![];
    for s in v.as_array().into_iter().flatten().filter_map(Value::as_str) {
        if !out.iter().any(|o| o == s) {
            out.push(s.to_string());
        }
    }
    out
}

/// parsePins: v2's keyed list, or v1's Space IDs while v2 holds nothing.
pub fn parse_pins(raw: Option<&str>, old_spaces: Option<&str>) -> Pins {
    let Some(raw) = raw else { return Pins { spaces: parse_pinned(old_spaces), chats: vec![] } };
    let keys = parse_pinned(Some(raw));
    let ids = |prefix: &str| keys.iter().filter_map(|k| k.strip_prefix(prefix)).filter(|k| !k.is_empty()).map(str::to_string).collect();
    Pins { spaces: ids("space:"), chats: ids("conv:") }
}

pub fn load_pins() -> Pins {
    let s = Storage::shared();
    parse_pins(s.get(PINS_KEY).as_deref(), s.get(OLD_PINNED_SPACES_KEY).as_deref())
}

pub fn save_pins(p: &Pins) {
    let keys: Vec<String> = p.spaces.iter().map(|id| format!("space:{id}")).chain(p.chats.iter().map(|id| format!("conv:{id}"))).collect();
    Storage::shared().set(PINS_KEY, &serde_json::to_string(&keys).unwrap_or_default());
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpaceGroups {
    pub pinned: Vec<String>,
    pub news: Vec<String>,
    pub quiet: Vec<String>,
}

pub fn group_spaces(ids: &[String], pinned: &[String], has_news: impl Fn(&str) -> bool) -> SpaceGroups {
    let pinned_ids: Vec<String> = pinned.iter().filter(|p| ids.contains(p)).cloned().collect();
    let rest: Vec<&String> = ids.iter().filter(|id| !pinned_ids.contains(id)).collect();
    SpaceGroups {
        pinned: pinned_ids,
        news: rest.iter().filter(|id| has_news(id)).map(|s| s.to_string()).collect(),
        quiet: rest.iter().filter(|id| !has_news(id)).map(|s| s.to_string()).collect(),
    }
}

/// frozenNews (SpaceNav.svelte): the selected Space stays in the group it was in when it was selected, as its row moving
/// behind the quiet Spaces' row would take its rooms' tree away. `kept` is the Space the news were kept for, and whether
/// it had any; they're taken again once another Space is selected.
pub fn keep_selected_news(kept: Option<(String, bool)>, selected: Option<&str>, news_now: impl Fn(&str) -> Option<bool>) -> Option<(String, bool)> {
    match (kept, selected) {
        (Some(k), Some(id)) if k.0 == id => Some(k),
        (_, Some(id)) => news_now(id).map(|news| (id.to_string(), news)),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SpaceRow {
    Space(String),
    Quiet(usize),
}

/// spaceListRows: pinned, with news, the quiet row, then the quiet ones it shows (all, or the open one).
pub fn space_list_rows(g: &SpaceGroups, quiet_open: bool, open_space: Option<&str>) -> Vec<SpaceRow> {
    let mut rows: Vec<SpaceRow> = g.pinned.iter().chain(g.news.iter()).map(|id| SpaceRow::Space(id.clone())).collect();
    if !g.quiet.is_empty() {
        rows.push(SpaceRow::Quiet(g.quiet.len()));
    }
    for id in &g.quiet {
        if quiet_open || Some(id.as_str()) == open_space {
            rows.push(SpaceRow::Space(id.clone()));
        }
    }
    rows
}

/// chipCount: up to 99, then 99+.
pub fn chip_count(n: u64) -> String {
    if n > 99 { "99+".into() } else { n.to_string() }
}

/// monogram: the name's first grapheme, upper case.
pub fn monogram(name: &str) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    name.trim().graphemes(true).next().map(|g| g.to_uppercase()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows() {
        let ids: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        let g = group_spaces(&ids, &["c".into()], |id| id == "a");
        assert_eq!(g, SpaceGroups { pinned: vec!["c".into()], news: vec!["a".into()], quiet: vec!["b".into()] });
        assert_eq!(space_list_rows(&g, false, None), vec![SpaceRow::Space("c".into()), SpaceRow::Space("a".into()), SpaceRow::Quiet(1)]);
        assert_eq!(space_list_rows(&g, false, Some("b")).len(), 4);
    }

    // frozenNews (#433): the selected Space keeps whether it had news when it was selected, read or not since, until
    // another is selected.
    #[test]
    fn the_selected_space_keeps_the_group_it_was_in() {
        let kept = keep_selected_news(None, Some("a"), |_| Some(true));
        assert_eq!(kept, Some(("a".into(), true)));
        // Its rooms read meanwhile: it stays with news.
        let kept = keep_selected_news(kept, Some("a"), |_| Some(false));
        assert_eq!(kept, Some(("a".into(), true)));
        // Another selected: its news as they are then.
        let kept = keep_selected_news(kept, Some("b"), |_| Some(false));
        assert_eq!(kept, Some(("b".into(), false)));
        // None selected, or a Space gone: nothing kept.
        assert_eq!(keep_selected_news(kept, None, |_| Some(true)), None);
        assert_eq!(keep_selected_news(None, Some("c"), |_| None), None);
    }

    #[test]
    fn prefs() {
        assert_eq!(parse_sidebar(Some(r#"{"width":9999,"filter":"chats"}"#)), SidebarPrefs { width: 380., filter: Filter::Chats });
        assert_eq!(parse_pins(None, Some(r#"["s1"]"#)).spaces, vec!["s1"]);
        assert_eq!(parse_pins(Some(r#"["space:s","conv:c","conv:"]"#), None), Pins { spaces: vec!["s".into()], chats: vec!["c".into()] });
        assert_eq!(chip_count(150), "99+");
        assert_eq!(monogram(" duvet"), "D");
    }
}
