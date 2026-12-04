//! lib/layout-prefs.ts (the layout's modes, `duvet.layout.panels.v1`) and SpaceEdge.svelte: the sidebar folded to a
//! 60 px edge at the window's side, under the title line. Friends, the focused pane's tabs, the pinned Spaces and those
//! with news (and the selected one), then the user's avatar and Settings, while the sidebar is hidden. The title line's
//! Show sidebar brings the whole sidebar back; pointing at the edge doesn't. Each has its menu on a right-click, as its
//! row in the column has (#753), and an open chat its tab's (OpenChatMenuItems).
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
use crate::shell::sidebar_menus::MenuOf;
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

/// MediaButton's square shape: 30 px, a rounded square on the secondary fill (circles are for people).
/// MediaButton's square shape (30 × 30): pressed, the call red (mute, deafen) or the ink; `leave` the danger fill.
fn media_square(id: &'static str, glyph: &'static str, label: String, pressed: bool, danger: bool, leave: bool, disabled: bool, th: &Theme) -> gpui::Stateful<Div> {
    media_square_ink(id, glyph, label, pressed, danger, leave, disabled, None, th)
}

/// media_square with its glyph in `ink` (the place's alive ink while connected).
#[allow(clippy::too_many_arguments)]
fn media_square_ink(id: &'static str, glyph: &'static str, label: String, pressed: bool, danger: bool, leave: bool, disabled: bool, glyph_ink: Option<gpui::Hsla>, th: &Theme) -> gpui::Stateful<Div> {
    let (bg, ink) = if leave {
        (th.c.danger, th.c.on_danger)
    } else if pressed && danger {
        (th.c.call_red, gpui::white())
    } else if pressed {
        (th.c.ink, th.c.bg)
    } else {
        (th.c.secondary_fill, th.c.ink)
    };
    let hover = th.c.hover;
    div()
        .id(id)
        .relative()
        .size(px(30.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(10.))
        .bg(bg)
        .when(disabled, |d| d.opacity(0.45).cursor_not_allowed())
        .when(!disabled, |d| d.cursor_pointer())
        .when(!disabled && !pressed && !leave, |d| d.child(div().absolute().inset_0().rounded(px(10.)).invisible().group_hover(SharedString::from(format!("{id}-g")), move |s| s.visible().bg(hover))).group(SharedString::from(format!("{id}-g"))))
        .when(leave, |d| d.hover(|s| s.opacity(0.94)))
        .tooltip(ui::tooltip::tip(label, None))
        .child(ui::lucide(glyph, if leave || glyph_ink.is_some() { 15. } else { 16. }, glyph_ink.unwrap_or(ink)))
}

fn pip(th: &Theme) -> Div {
    div().absolute().top(px(-2.)).right(px(-2.)).size(px(10.)).rounded_full().bg(th.c.accent).border_2().border_color(th.c.sb_ring)
}

impl AppView {
    /// MediaControls folded: in voice, where the user is (which opens it, its tooltip how the connection is) and
    /// Disconnect; then the microphone (no picker), deafen, and in voice noise suppression, stacked.
    fn edge_media(&mut self, st: &State, cx: &mut Context<Self>) -> Div {
        let th = theme(cx).clone();
        let snap = crate::voice::snapshot();
        let can_speak = crate::shell::voice_panel::voice_can_speak(st);
        let mut col = div().flex().flex_col().items_center().gap(px(4.));
        if let Some(room_id) = snap.room.clone() {
            let space = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == room_id));
            let room = space.and_then(|s| s.rooms.iter().find(|r| r.id == room_id));
            let call = if space.is_none() { st.conversations.iter().find(|c| c.id == room_id) } else { None };
            let place = match (room, space, call) {
                (Some(r), Some(s), _) => format!("{} · {}", r.name, s.name),
                (_, _, Some(c)) => crate::shell::pane::conversation_title(c, st.me()),
                _ => String::new(),
            };
            let live = snap.conn == crate::voice::Conn::Connected;
            let is_call = call.is_some();
            let title = match snap.conn {
                crate::voice::Conn::Connected if is_call => t("call_status_in_call"),
                crate::voice::Conn::Connected => t("call_status_voice_connected"),
                crate::voice::Conn::Failed => t("call_status_failed"),
                _ => t("call_status_connecting"),
            };
            let (space_id, open_room) = (space.map(|s| s.id.clone()).unwrap_or_default(), room_id.clone());
            // Where the user is and Leave, with the call panel's place row's menu on a right-click (#753).
            let menu = || crate::shell::voice_panel::place_menu(cx.entity().downgrade(), space_id.clone(), room_id.clone(), place.clone(), is_call);
            let (place_menu, leave_menu) = (menu(), menu());
            col = col
                .child(
                    media_square_ink("edge-place", if is_call { "phone-call" } else { "signal-high" }, [title, place.clone()].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · "), false, false, false, false, Some(if live { th.c.alive_text } else { th.c.ink2 }), &th)
                        .on_mouse_down(gpui::MouseButton::Right, place_menu)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if is_call {
                                this.open_conversation(&open_room, crate::shell::pane::OpenHow::Here, cx)
                            } else {
                                this.open_room(&space_id, &open_room, crate::shell::pane::OpenHow::Here, cx)
                            }
                        })),
                )
                .child(media_square("edge-leave", "phone-off", if is_call { format!("{} · {}", t("call_leave_call"), t("call_status_in_call")) } else { format!("{} · {}", t("call_disconnect"), crate::voice::ping_label()) }, false, false, true, false, &th).on_mouse_down(gpui::MouseButton::Right, leave_menu).on_click(|_, _, cx| crate::store::store(cx).update(cx, |s, cx| {
                        s.disconnect_voice();
                        cx.notify();
                    })));
        }
        let muted = snap.muted || snap.server_muted;
        let can_speak = can_speak && !snap.server_muted;
        let deafened = snap.deafened || snap.server_deafened;
        col = col
            .child(
                media_square("edge-mute", if muted { "mic-off" } else { "mic" }, if snap.server_muted { t("call_server_muted") } else if !can_speak { t("call_cannot_speak") } else if muted { t("call_unmute") } else { t("call_mute") }, muted, true, false, !can_speak, &th).on_click(move |_, _, _| {
                    if can_speak {
                        crate::voice::toggle_mute();
                    }
                }),
            )
            .child(media_square("edge-deafen", if deafened { "headphone-off" } else { "headphones" }, if snap.server_deafened { t("call_server_deafened") } else if deafened { t("call_undeafen") } else { t("call_deafen") }, deafened, true, false, snap.server_deafened, &th).on_click(|_, _, _| crate::voice::toggle_deafen()));
        if snap.room.is_some() {
            let noise = crate::voice::noise_suppression();
            col = col.child(media_square("edge-noise", "audio-lines", if noise { t("call_noise_suppression_on") } else { t("call_noise_suppression_off") }, noise, false, false, false, &th).on_click(|_, _, _| crate::voice::toggle_noise_suppression()));
        }
        col
    }

    /// The sidebar is there (navDocked), or hidden by its toggle to the folded edge, which doesn't bring it out over the
    /// chat on hover.
    pub(crate) fn nav_docked(&self) -> bool {
        self.layout.show_channels_sidebar
    }

    /// toggleSidebar: Hide sidebar and Show sidebar (⌃⌘S).
    pub(crate) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.layout.show_channels_sidebar = !self.layout.show_channels_sidebar;
        save_layout_prefs(&self.layout);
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
                        // Its tab's menu (OpenChatMenuItems, #753).
                        .on_mouse_down(gpui::MouseButton::Right, {
                            let id = tab.channel_id.clone();
                            cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.open_sidebar_menu(MenuOf::OpenChat(id.clone()), ev.position, cx);
                            })
                        })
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
                        // Its row's menu (SpaceMenuItems, #753).
                        .on_mouse_down(gpui::MouseButton::Right, {
                            let id = id.clone();
                            cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.open_sidebar_menu(MenuOf::Space(id.clone()), ev.position, cx);
                            })
                        })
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
                        // The user's own menu (StatusMenu's right-click, #753).
                        .on_mouse_down(gpui::MouseButton::Right, cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_sidebar_menu(MenuOf::Me, ev.position, cx);
                        }))
                        .child(avatar("edge-me", avatar_url(me.avatar.as_deref()), me.name(), 28.))
                        .when(crate::voice::snapshot().room.is_some() && crate::voice::speaking(&me.id), |d| d.child(ui::ring(2., th.c.alive, px(14.))))
                        .child(status_dot(choice, st.mobile_only(&me.id), 12., 2., th.c.sb_ring, &th).absolute().right(px(-2.)).bottom(px(-2.))),
                )
                .child(self.edge_media(st, cx))
                .child(ui::icon_button("edge-settings", "settings", Size::Md, false, false, cx.listener(|this, _, _, cx| {
                    this.open_settings(cx);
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
                    // Friends' menu (FriendsMenuItems, #753).
                    .on_mouse_down(gpui::MouseButton::Right, crate::shell::friends::friends_menu(cx.entity().downgrade()))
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
