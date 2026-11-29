//! lib/layout-prefs.ts (the layout's modes, `duvet.layout.panels.v1`) and SpaceEdge.svelte: the sidebar folded to a
//! 60 px edge at the window's side, under the title line. Friends, the focused pane's tabs, the pinned Spaces and those
//! with news (and the selected one), then the user's avatar and Settings. Pointing at it slides the sidebar out over
//! the chat; it goes 350 ms after the pointer leaves.
use serde::{Deserialize, Serialize};
use serde_json::Value;

use gpui::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, div, prelude::*, px,
};

use crate::common::avatar_url;
use crate::i18n::t;
use crate::shell::pane::{self, Tab};
use crate::shell::prefs::group_spaces;
use crate::shell::sidebar::{space_icon, space_news, status_dot};
use crate::shell::AppView;
use crate::store::state::State;
use crate::theme::{Theme, theme};
use crate::ui::{self, Size, avatar::avatar};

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
    /// "fixed" or "auto-hide".
    pub spaces_column: String,
    /// "tabs" or "vertical".
    pub open_chats: String,
    pub keyboard_navigation: bool,
    pub members_column: MembersColumn,
}

impl Default for LayoutPrefs {
    fn default() -> Self {
        LayoutPrefs {
            show_channels_sidebar: true,
            spaces_column: "fixed".into(),
            open_chats: "tabs".into(),
            keyboard_navigation: false,
            members_column: MembersColumn { rooms: true, groups: true },
        }
    }
}

/// parseLayoutPrefs: each pref it lacks, or holds something else in, at its default.
pub fn parse_layout_prefs(raw: Option<&str>) -> LayoutPrefs {
    let mut p = LayoutPrefs::default();
    let Some(saved) = raw.and_then(|r| serde_json::from_str::<Value>(r).ok()).filter(Value::is_object) else { return p };
    if let Some(b) = saved.get("showChannelsSidebar").and_then(Value::as_bool) {
        p.show_channels_sidebar = b;
    }
    if let Some(s) = saved.get("spacesColumn").and_then(Value::as_str).filter(|s| *s == "fixed" || *s == "auto-hide") {
        p.spaces_column = s.into();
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

/// MediaButton's square shape: 30 px, a rounded square on the secondary fill (circles are for people).
fn media_square(id: &'static str, glyph: &'static str, label: String, th: &Theme) -> gpui::Stateful<Div> {
    let hover = th.c.hover;
    div()
        .id(id)
        .size(px(30.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(10.))
        .bg(th.c.secondary_fill)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .tooltip(ui::tooltip::tip(label, None))
        .child(ui::lucide(glyph, 16., th.c.ink))
}

fn pip(th: &Theme) -> Div {
    div().absolute().top(px(-2.)).right(px(-2.)).size(px(10.)).rounded_full().bg(th.c.accent).border_2().border_color(th.c.sb_ring)
}

impl AppView {
    /// The sidebar is docked in its column: fixed, and shown (navDocked).
    pub(crate) fn nav_docked(&self) -> bool {
        self.layout.spaces_column == "fixed" && self.layout.show_channels_sidebar
    }

    /// toggleSidebar: Hide sidebar and Show sidebar, where the column is fixed.
    pub(crate) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        if self.layout.spaces_column != "fixed" {
            return;
        }
        self.layout.show_channels_sidebar = !self.layout.show_channels_sidebar;
        save_layout_prefs(&self.layout);
        self.nav_revealed = false;
        cx.notify();
    }

    pub(super) fn space_edge(&mut self, st: &State, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let friends_active = self.show_friends;
        let dm_news = !st.pending.is_empty() || st.unread_conversations.iter().any(|c| !crate::shell::conversation_quiet(&st.notification_levels, c));
        let mut col = div().id("edge-rows").mt(px(8.)).min_h_0().w_full().flex_1().flex().flex_col().items_center().gap(px(8.)).py(px(4.)).overflow_y_scroll();
        let leaf = pane::find_leaf(&self.root, &self.focused).cloned();
        let tabs: Vec<Tab> = leaf.as_ref().map(|l| l.tabs.clone()).unwrap_or_default();
        let active = leaf.and_then(|l| l.active_channel_id);
        let rule = |th: &Theme| div().h(px(1.)).w(px(24.)).flex_none().rounded_full().bg(th.c.sb_edge);
        if !tabs.is_empty() {
            col = col.child(rule(&th));
            for tab in &tabs {
                let is_active = Some(&tab.channel_id) == active.as_ref() && !friends_active;
                let (unread, _) = (!is_active && crate::shell::panes::news_of(tab, st).0, 0);
                let title = pane::tab_title(tab, &st.conversations, st.me());
                let id = tab.channel_id.clone();
                let hover = th.c.sb_hover;
                col = col.child(
                    div()
                        .id(SharedString::from(format!("edge-tab-{}", tab.channel_id)))
                        .relative()
                        .size(px(36.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(10.))
                        .cursor_pointer()
                        .when(is_active, |d| d.bg(th.c.accent_tint))
                        .when(!is_active, |d| d.hover(move |s| s.bg(hover)))
                        .tooltip(ui::tooltip::tip(title, None))
                        .on_click(cx.listener(move |this, _, _, cx| this.activate_tab(&id, cx)))
                        .child(crate::shell::panes::icon_of(tab, 16., false, st, &th))
                        .when(unread, |d| d.child(pip(&th))),
                );
            }
        }
        let ids: Vec<String> = st.spaces.iter().map(|s| s.id.clone()).collect();
        let news = |id: &str| {
            st.space(id).is_some_and(|sp| {
                let quiet = |room: &str| crate::shell::room_quiet(&st.notification_levels, &sp.id, sp.default_notifications, room);
                space_news(sp, st, &quiet).unread
            })
        };
        let groups = group_spaces(&ids, &self.pins.spaces, news);
        let mut shown: Vec<String> = groups.pinned.iter().chain(groups.news.iter()).cloned().collect();
        let selected = if friends_active { None } else { self.selected_space_id().or(self.sidebar_space.clone()) };
        if let Some(sel) = &selected {
            if !shown.contains(sel) && st.space(sel).is_some() {
                shown.push(sel.clone());
            }
        }
        if !shown.is_empty() {
            col = col.child(rule(&th));
            for id in shown {
                let Some(sp) = st.space(&id) else { continue };
                let is_selected = selected.as_deref() == Some(id.as_str());
                let has_news = news(&id);
                let sid = id.clone();
                col = col.child(
                    div()
                        .id(SharedString::from(format!("edge-space-{id}")))
                        .relative()
                        .flex()
                        .flex_none()
                        .rounded(px(8.))
                        .cursor_pointer()
                        .tooltip(ui::tooltip::tip(sp.name.clone(), None))
                        .on_click(cx.listener(move |this, _, _, cx| this.open_space_here(&sid, cx)))
                        .child(space_icon(sp.icon.as_deref().and_then(|i| avatar_url(Some(i))), &sp.name, 30., &th))
                        .when(is_selected, |d| d.child(ui::ring(2., th.c.accent, px(8.)).top(px(-4.)).left(px(-4.)).right(px(-4.)).bottom(px(-4.))))
                        .when(has_news, |d| d.child(pip(&th))),
                );
            }
        }
        let me = st.current_user.clone();
        let foot = me.map(|me| {
            let choice = if me.status == Some(2) { 2 } else { 1 };
            div()
                .flex_none()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .px(px(4.))
                .py(px(8.))
                .border_t_1()
                .border_color(th.c.sb_edge)
                .child(
                    div()
                        .id("edge-status-menu")
                        .relative()
                        .rounded_full()
                        .cursor_pointer()
                        // StatusMenu's trigger on the folded edge, as the profile row is in the column.
                        .child({
                            let b = self.status_trigger.clone();
                            gpui::canvas(move |at, _, _| b.set(at), |_, _, _, _| {}).absolute().size_full()
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            let trigger = this.status_trigger.clone();
                            this.toggle_status_menu(&trigger, cx);
                        }))
                        .child(avatar("edge-me", avatar_url(me.avatar.as_deref()), me.name(), 28.))
                        .child(status_dot(choice, st.mobile_only(&me.id), 12., 2., th.c.sb_ring, &th).absolute().right(px(-2.)).bottom(px(-2.))),
                )
                .child(media_square("edge-mute", "mic", t("call_mute"), &th))
                .child(media_square("edge-deafen", "headphones", t("call_deafen"), &th))
                .child(ui::icon_button("edge-settings", "settings", Size::Md, false, false, cx.listener(|this, _, _, cx| {
                    this.settings_open = true;
                    cx.notify();
                }), cx).tooltip(ui::tooltip::tip(t("shell_settings"), None)))
        });
        div()
            .relative()
            .h_full()
            .w(px(60.))
            .flex()
            .flex_col()
            .items_center()
            .pt(px(8.))
            .bg(th.c.sb_bg)
            .child(
                div()
                    .id("edge-friends")
                    .relative()
                    .size(px(36.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .bg(if friends_active { th.c.accent_tint } else { th.c.secondary_fill })
                    .tooltip(ui::tooltip::tip(t("shell_friends"), None))
                    .on_click(cx.listener(|this, _, _, cx| this.show_friends_view(cx)))
                    .child(ui::lucide("users", 16., th.c.accent_text))
                    .when(dm_news, |d| d.child(pip(&th))),
            )
            .child(col)
            .children(foot)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_prefs_take_only_what_they_know() {
        let p = parse_layout_prefs(Some(r#"{"showChannelsSidebar":false,"spacesColumn":"auto-hide","openChats":"x","membersColumn":"auto"}"#));
        assert!(!p.show_channels_sidebar);
        assert_eq!(p.spaces_column, "auto-hide");
        assert_eq!(p.open_chats, "tabs");
        assert!(p.members_column.rooms);
        assert_eq!(parse_layout_prefs(Some("[1]")), LayoutPrefs::default());
    }
}
