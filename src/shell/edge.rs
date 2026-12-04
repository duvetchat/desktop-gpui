//! lib/layout-prefs.ts (the layout's modes, `duvet.layout.panels.v1`) and the sidebar's toggle, Hide sidebar and Show
//! sidebar. Hidden, nothing of the sidebar is drawn; the title line's Show sidebar brings it back.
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
    /// "tabs" or "vertical".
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
    if let Some(s) = saved.get("openChats").and_then(Value::as_str).filter(|s| *s == "tabs" || *s == "vertical") {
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
}
