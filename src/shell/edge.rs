//! lib/layout-prefs.ts (the layout's modes, `duvet.layout.panels.v1`), the sidebar's toggle, Hide sidebar and Show
//! sidebar, and the tabs', Hide tabs and Show tabs (#777). Hidden, nothing of the sidebar is drawn; the title line's
//! Show sidebar brings it back. Hidden tabs are in neither the title line nor the sidebar; its Show tabs brings them
//! back.
use serde::{Deserialize, Serialize};
use serde_json::Value;

use gpui::Context;

use crate::shell::AppView;

pub const LAYOUT_PREFS_KEY: &str = "duvet.layout.panels.v1";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MembersColumn {
    pub rooms: bool,
    pub groups: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutPrefs {
    pub show_channels_sidebar: bool,
    /// "tabs" (in the title line), "vertical" (listed in the sidebar) or "hidden" (in neither, #777: the panes, the
    /// quick switcher and the tab keys still work).
    pub open_chats: String,
    pub keyboard_navigation: bool,
    pub members_column: MembersColumn,
}

impl Default for LayoutPrefs {
    fn default() -> Self {
        LayoutPrefs {
            show_channels_sidebar: true,
            open_chats: "tabs".into(),
            keyboard_navigation: false,
            members_column: MembersColumn { rooms: true, groups: true },
        }
    }
}

/// parseLayoutPrefs: each pref it lacks, or holds something else in, at its default. The spaces column's mode
/// (spacesColumn: fixed, or auto-hide, folded to an edge it showed from over the chat on hover) is read past: its
/// auto-hide is gone, and the column is there, or hidden by the sidebar's toggle.
pub fn parse_layout_prefs(raw: Option<&str>) -> LayoutPrefs {
    let mut p = LayoutPrefs::default();
    let Some(saved) = raw.and_then(|r| serde_json::from_str::<Value>(r).ok()).filter(Value::is_object) else { return p };
    if let Some(b) = saved.get("showChannelsSidebar").and_then(Value::as_bool) {
        p.show_channels_sidebar = b;
    }
    if let Some(s) = saved.get("openChats").and_then(Value::as_str).filter(|s| ["tabs", "vertical", "hidden"].contains(s)) {
        p.open_chats = s.into();
    }
    if let Some(b) = saved.get("keyboardNavigation").and_then(Value::as_bool) {
        p.keyboard_navigation = b;
    }
    if let Some(col) = saved.get("membersColumn").filter(|c| c.is_object()) {
        if let Some(b) = col.get("rooms").and_then(Value::as_bool) {
            p.members_column.rooms = b;
        }
        if let Some(b) = col.get("groups").and_then(Value::as_bool) {
            p.members_column.groups = b;
        }
    }
    p
}

/// The open chats changing to `mode`, from Settings or the tabs' toggle: the mode it leaves, unless that's hidden, is
/// where Show tabs brings them back to (`shown`).
pub fn change_open_chats(prefs: &mut LayoutPrefs, shown: &mut String, mode: &str) {
    if prefs.open_chats != "hidden" {
        *shown = prefs.open_chats.clone();
    }
    prefs.open_chats = mode.to_string();
}

/// toggleTabs's next mode: hidden, or shown again where they were hidden from.
pub fn tabs_toggled(prefs: &LayoutPrefs, shown: &str) -> String {
    if prefs.open_chats == "hidden" { shown.to_string() } else { "hidden".to_string() }
}

pub fn load_layout_prefs() -> LayoutPrefs {
    parse_layout_prefs(crate::storage::Storage::shared().get(LAYOUT_PREFS_KEY).as_deref())
}

pub fn save_layout_prefs(p: &LayoutPrefs) {
    if let Ok(s) = serde_json::to_string(p) {
        crate::storage::Storage::shared().set(LAYOUT_PREFS_KEY, &s);
    }
}

impl AppView {
    /// The sidebar is there (navDocked), or hidden by its toggle, which leaves nothing of it in the window.
    pub(crate) fn nav_docked(&self) -> bool {
        self.layout.show_channels_sidebar
    }

    /// toggleSidebar: Hide sidebar and Show sidebar (⌃⌘S).
    pub(crate) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.layout.show_channels_sidebar = !self.layout.show_channels_sidebar;
        save_layout_prefs(&self.layout);
        cx.notify();
    }

    /// The open chats' mode, Settings' pick or the tabs' toggle, saved.
    pub(crate) fn set_open_chats(&mut self, mode: &str, cx: &mut Context<Self>) {
        change_open_chats(&mut self.layout, &mut self.shown_chats, mode);
        save_layout_prefs(&self.layout);
        cx.notify();
    }

    /// toggleTabs: Hide tabs, Show tabs and ⌃⌘T (Ctrl Shift T). Shown again, they come back where they were hidden from:
    /// tabs at first, as nothing else says.
    pub(crate) fn toggle_tabs(&mut self, cx: &mut Context<Self>) {
        let next = tabs_toggled(&self.layout, &self.shown_chats);
        self.set_open_chats(&next, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_prefs_take_only_what_they_know() {
        let p = parse_layout_prefs(Some(r#"{"showChannelsSidebar":false,"spacesColumn":"auto-hide","openChats":"x","membersColumn":"auto"}"#));
        assert!(!p.show_channels_sidebar);
        assert_eq!(p.open_chats, "tabs");
        assert!(p.members_column.rooms);
        assert_eq!(parse_layout_prefs(Some("[1]")), LayoutPrefs::default());
    }

    // The spaces column's mode is gone with its auto-hide: one saved as auto-hide is read past, and the column is
    // there, or hidden by the sidebar's toggle. It isn't saved again.
    #[test]
    fn a_saved_auto_hide_is_read_past() {
        let p = parse_layout_prefs(Some(r#"{"spacesColumn":"auto-hide","showChannelsSidebar":true}"#));
        assert_eq!(p, LayoutPrefs::default());
        assert!(!serde_json::to_string(&p).unwrap().contains("spacesColumn"));
        assert_eq!(parse_layout_prefs(Some(r#"{"openChats":"vertical"}"#)).open_chats, "vertical");
    }

    // desktop#777: the open chats are tabs in the title line, a list in the sidebar, or hidden, which hides them whole;
    // anything else reads as tabs. Shown again, they come back where they were hidden from, tabs at first.
    #[test]
    fn the_tabs_hide_whole_and_come_back_where_they_were_hidden_from() {
        assert_eq!(LayoutPrefs::default().open_chats, "tabs");
        for mode in ["tabs", "vertical", "hidden"] {
            assert_eq!(parse_layout_prefs(Some(&format!(r#"{{"openChats":"{mode}"}}"#))).open_chats, mode);
        }
        for saved in [r#"{"openChats":"none"}"#, r#"{"openChats":false}"#, "{}", "not json"] {
            assert_eq!(parse_layout_prefs(Some(saved)).open_chats, "tabs", "{saved}");
        }
        let mut prefs = LayoutPrefs::default();
        let mut shown = "tabs".to_string();
        let toggle = |prefs: &mut LayoutPrefs, shown: &mut String| {
            let next = tabs_toggled(prefs, shown);
            change_open_chats(prefs, shown, &next);
        };
        toggle(&mut prefs, &mut shown);
        assert_eq!(prefs.open_chats, "hidden");
        toggle(&mut prefs, &mut shown);
        assert_eq!(prefs.open_chats, "tabs");
        // The sidebar's list, hidden from Settings, comes back as the list.
        change_open_chats(&mut prefs, &mut shown, "vertical");
        change_open_chats(&mut prefs, &mut shown, "hidden");
        toggle(&mut prefs, &mut shown);
        assert_eq!(prefs.open_chats, "vertical");
        // Saved hidden, with nothing else said: tabs.
        let (mut prefs, mut shown) = (parse_layout_prefs(Some(r#"{"openChats":"hidden"}"#)), "tabs".to_string());
        toggle(&mut prefs, &mut shown);
        assert_eq!(prefs.open_chats, "tabs");
    }
}
