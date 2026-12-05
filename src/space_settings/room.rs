//! A room's or a category's settings (ChannelSettings.svelte): Overview (its name and a room's description), its
//! Permissions (the overwrites of roles, edited here and saved together from the bar under the page), and a text
//! room's Webhooks for who manages them; Delete at the foot asks first, as the sidebar's does.
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, AppContext, Bounds, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder, px, relative,
};

use super::webhooks::{Holder, WebhooksForm};
use crate::i18n::{t, tv};
use crate::model::{GatewayRoom, ROOM_CATEGORY, ROOM_TEXT, Space};
use crate::permissions::{self, flag};
use crate::settings::frame::{Frame, NavEntry};
use crate::settings::recipes;
use crate::shell::AppView;
use crate::theme::{faces, radius, theme};
use crate::ui::{self, Size, Variant, focus::FocusStop, message_box::{MessageBox, MessageBoxEvent}, text_input::{InputEvent, TextInput}};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomSection {
    Overview,
    Permissions,
    Webhooks,
}

impl RoomSection {
    fn label(self) -> String {
        t(match self {
            RoomSection::Overview => "room_section_overview",
            RoomSection::Permissions => "room_section_permissions",
            RoomSection::Webhooks => "room_section_webhooks",
        })
    }

    fn icon(self) -> &'static str {
        match self {
            RoomSection::Overview => "settings",
            RoomSection::Permissions => "shield",
            RoomSection::Webhooks => "link-2",
        }
    }

    fn tile(self) -> u32 {
        match self {
            RoomSection::Overview => 0x5e6380,
            RoomSection::Permissions => 0x7c5cff,
            RoomSection::Webhooks => 0xe44fcb,
        }
    }
}

/// A room's sections: Permissions for rooms (not categories), Webhooks for text rooms whose webhooks the user manages.
pub fn room_sections(kind: u8, can_webhooks: bool) -> Vec<RoomSection> {
    let mut out = vec![RoomSection::Overview];
    if kind != ROOM_CATEGORY {
        out.push(RoomSection::Permissions);
    }
    if kind == ROOM_TEXT && can_webhooks {
        out.push(RoomSection::Webhooks);
    }
    out
}

/// An overwrite as edited, not yet saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingOverwrite {
    pub target_id: String,
    pub target_type: i64,
    pub allow: u32,
    pub deny: u32,
}

/// One of a permission's three states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermState {
    Deny,
    Inherit,
    Allow,
}

impl PendingOverwrite {
    pub fn state(&self, f: u32) -> PermState {
        if self.allow & f != 0 {
            PermState::Allow
        } else if self.deny & f != 0 {
            PermState::Deny
        } else {
            PermState::Inherit
        }
    }

    /// setPermState: the bit leaves both masks, then joins the one its state names.
    pub fn set(&mut self, f: u32, state: PermState) {
        self.allow &= !f;
        self.deny &= !f;
        match state {
            PermState::Allow => self.allow |= f,
            PermState::Deny => self.deny |= f,
            PermState::Inherit => {}
        }
    }
}

/// The room's saved overwrites, as the edit starts from them.
pub fn saved_overwrites(space: &Space, room: &str) -> Vec<PendingOverwrite> {
    space
        .room_overwrites
        .iter()
        .filter(|o| o.room_id == room)
        .map(|o| PendingOverwrite { target_id: o.target_id.clone(), target_type: o.target_type, allow: o.allow_flags as u32, deny: o.deny_flags as u32 })
        .collect()
}

/// hasChanges: another number of overwrites, one the server hasn't, or other masks.
pub fn has_changes(pending: &[PendingOverwrite], saved: &[PendingOverwrite]) -> bool {
    pending.len() != saved.len() || pending.iter().any(|p| saved.iter().find(|s| s.target_id == p.target_id).is_none_or(|s| s.allow != p.allow || s.deny != p.deny))
}

/// saveAll's diff: the saved overwrites gone from the edit, and those new or changed.
pub fn overwrite_diff(pending: &[PendingOverwrite], saved: &[PendingOverwrite]) -> (Vec<String>, Vec<PendingOverwrite>) {
    let gone = saved.iter().filter(|s| !pending.iter().any(|p| p.target_id == s.target_id)).map(|s| s.target_id.clone()).collect();
    let changed = pending.iter().filter(|p| saved.iter().find(|s| s.target_id == p.target_id).is_none_or(|s| s.allow != p.allow || s.deny != p.deny)).cloned().collect();
    (gone, changed)
}

/// getTargetLabel: a role's name (@everyone for the Space's own ID), or a member's, else the ID's start.
pub fn target_label(space: &Space, o: &PendingOverwrite) -> String {
    let short = || format!("{}…", o.target_id.chars().take(8).collect::<String>());
    if o.target_type == 0 {
        if let Some(r) = space.roles.iter().find(|r| r.id == o.target_id) {
            return r.name.clone();
        }
        if o.target_id == space.id {
            return "@everyone".into();
        }
        return short();
    }
    if let Some(u) = space.users.iter().find(|u| u.id == o.target_id) {
        return u.alias.clone().unwrap_or_else(|| u.username.clone());
    }
    space.members.iter().find(|m| m.user_id == o.target_id).and_then(|m| m.alias.clone()).unwrap_or_else(short)
}

/// The bits a room's overwrites change something with, by group, each with its name and description.
const PERMISSION_GROUPS: [(&str, [(u32, &str, &str); 3]); 3] = [
    ("room_permissions_general", [(flag::VIEW_CHANNELS, "perm_room_view", "perm_room_view_description"), (flag::MANAGE_CHANNELS, "perm_room_manage", "perm_room_manage_description"), (flag::CREATE_INVITES, "perm_room_create_invite", "perm_room_create_invite_description")]),
    ("room_permissions_text", [(flag::SEND_MESSAGES, "perm_send_messages", "perm_room_send_messages_description"), (flag::MANAGE_MESSAGES, "perm_manage_messages", "perm_room_manage_messages_description"), (flag::PIN_MESSAGES, "perm_pin_messages", "perm_room_pin_messages_description")]),
    ("room_permissions_voice", [(flag::JOIN_VOICE, "perm_join_voice", "perm_join_voice_description"), (flag::SPEAK_IN_VOICE, "perm_speak_in_voice", "perm_speak_in_voice_description"), (flag::VIDEO, "perm_video", "perm_video_description")]),
];

pub struct RoomSettings {
    pub space_id: String,
    pub room_id: String,
    pub section: RoomSection,
    pub query: Entity<TextInput>,
    pub name: Entity<TextInput>,
    pub description: Entity<MessageBox>,
    pub overview_saving: bool,
    pub overview_error: Option<String>,
    pub pending: Vec<PendingOverwrite>,
    pub selected: Option<String>,
    pub add_open: bool,
    pub add_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub saving: bool,
    pub save_error: Option<String>,
    pub confirm_delete: bool,
    pub webhooks: WebhooksForm,
    pub hooks_loaded: bool,
}

impl AppView {
    /// openChannelSettings: a room's or a category's settings, on Overview.
    pub(crate) fn open_room_settings(&mut self, space: &str, room: &str, cx: &mut Context<Self>) {
        let Some(sp) = self.space_of(space, cx) else { return };
        let Some(r) = sp.rooms.iter().find(|r| r.id == room).cloned() else { return };
        let kind = if r.kind == ROOM_CATEGORY { "category" } else { "room" };
        let query = cx.new(|cx| TextInput::new(cx, t("settings_search_placeholder")));
        cx.subscribe(&query, |_, _, _: &InputEvent, cx| cx.notify()).detach();
        self.focus_when_drawn(&query, cx);
        let name = cx.new(|cx| {
            let mut i = TextInput::new(cx, tv("room_name_placeholder", &[("kind", kind.into())]));
            i.set_max_len(64);
            i.set_text(r.name.clone(), cx);
            i
        });
        cx.subscribe(&name, |_, _, _: &InputEvent, cx| cx.notify()).detach();
        let description = cx.new(|cx| {
            let mut b = MessageBox::new(cx, t("room_description_placeholder"));
            b.area = true;
            b.set_text(r.description.clone().unwrap_or_default(), cx);
            b
        });
        cx.subscribe(&description, |_, _, _: &MessageBoxEvent, cx| cx.notify()).detach();
        let pending = saved_overwrites(&sp, room);
        let selected = pending.first().map(|o| o.target_id.clone());
        self.room_settings = Some(RoomSettings {
            space_id: space.to_string(),
            room_id: room.to_string(),
            section: RoomSection::Overview,
            query,
            name,
            description,
            overview_saving: false,
            overview_error: None,
            pending,
            selected,
            add_open: false,
            add_bounds: Default::default(),
            saving: false,
            save_error: None,
            confirm_delete: false,
            webhooks: WebhooksForm::new(cx),
            hooks_loaded: false,
        });
        cx.notify();
    }

    pub(crate) fn close_room_settings(&mut self, cx: &mut Context<Self>) {
        self.room_settings = None;
        cx.notify();
    }

    fn room_of_settings(&self, cx: &gpui::App) -> Option<(Space, GatewayRoom)> {
        let rs = self.room_settings.as_ref()?;
        let space = self.space_of(&rs.space_id, cx)?;
        let room = space.rooms.iter().find(|r| r.id == rs.room_id).cloned()?;
        Some((space, room))
    }

    /// saveOverview: only what changed goes; a description emptied is cleared.
    fn save_room_overview(&mut self, room: &GatewayRoom, cx: &mut Context<Self>) {
        let Some(rs) = self.room_settings.as_mut() else { return };
        let name = rs.name.read(cx).text().trim().to_string();
        if name.is_empty() || rs.overview_saving {
            return;
        }
        let description = rs.description.read(cx).text().to_string();
        let mut body = serde_json::Map::new();
        if name != room.name {
            body.insert("name".into(), name.into());
        }
        if description != room.description.clone().unwrap_or_default() {
            if description.is_empty() {
                body.insert("clear_description".into(), true.into());
            } else {
                body.insert("description".into(), description.into());
            }
        }
        rs.overview_error = None;
        if body.is_empty() {
            cx.notify();
            return;
        }
        rs.overview_saving = true;
        let path = format!("/api/spaces/{}/rooms/{}", rs.space_id, rs.room_id);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::request("PATCH", &path, Some(&serde_json::Value::Object(body)), crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(rs) = this.room_settings.as_mut() {
                    rs.overview_saving = false;
                    if let Err(e) = res {
                        rs.overview_error = Some(crate::api::api_error(&e, &t("room_save_failed")));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// saveAll: the overwrites gone are deleted and those new or changed put, all at once.
    fn save_overwrites(&mut self, space: &Space, cx: &mut Context<Self>) {
        let Some(rs) = self.room_settings.as_mut() else { return };
        if rs.saving {
            return;
        }
        let (gone, changed) = overwrite_diff(&rs.pending, &saved_overwrites(space, &rs.room_id));
        rs.saving = true;
        rs.save_error = None;
        let base = format!("/api/spaces/{}/rooms/{}/overwrites", rs.space_id, rs.room_id);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    let calls: Vec<_> = gone
                        .into_iter()
                        .map(|id| {
                            let path = format!("{base}/{id}");
                            std::thread::spawn(move || crate::api::request("DELETE", &path, None, crate::api::ANSWER_MS).map(|_| ()))
                        })
                        .chain(changed.into_iter().map(|o| {
                            let path = base.clone();
                            std::thread::spawn(move || {
                                let body = serde_json::json!({ "target_id": o.target_id, "target_type": o.target_type, "allow_flags": o.allow, "deny_flags": o.deny });
                                crate::api::request("PUT", &path, Some(&body), crate::api::ANSWER_MS).map(|_| ())
                            })
                        }))
                        .collect();
                    let mut first = None;
                    for c in calls {
                        if let Ok(Err(e)) = c.join() {
                            first.get_or_insert(e);
                        }
                    }
                    first.map_or(Ok(()), Err)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(rs) = this.room_settings.as_mut() {
                    rs.saving = false;
                    if let Err(e) = res {
                        log::warn!("Failed to save overwrites: {e}");
                        rs.save_error = Some(crate::api::api_error(&e, &t("room_save_failed")));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn overview_page(&mut self, room: &GatewayRoom, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let Some(rs) = self.room_settings.as_ref() else { return vec![] };
        let kind = if room.kind == ROOM_CATEGORY { "category" } else { "room" };
        let mut body = div().flex().flex_col().gap(px(16.)).child(div().child(recipes::label(tv("room_name_label", &[("kind", kind.into())]), cx)).child(ui::field(&rs.name, true, false, None, window, cx)));
        if room.kind != ROOM_CATEGORY {
            let focused = rs.description.read(cx).is_focused(window);
            let handle = gpui::Focusable::focus_handle(rs.description.read(cx), cx);
            // FIELD_AREA: its hairline a border inside its box, its fill within it and its padding 1 px less; focused, the
            // accent's border inside a 3 px tint, round the border (#800).
            let area = div()
                .relative()
                .w_full()
                .min_h(px(110.))
                .px(px(11.))
                .py(px(7.))
                .rounded(radius::CONTROL)
                .border_1()
                .border_color(if focused { th.c.accent } else { th.c.line })
                .child(ui::padding_fill(th.c.card, radius::CONTROL - px(1.)))
                .when(focused, |d| d.child(ui::ring(3., th.c.accent_tint, radius::CONTROL).inset(px(-4.))))
                .font_family(faces::CONTENT)
                .text_size(px(14.5))
                .line_height(relative(1.5))
                .text_color(th.c.ink)
                .on_mouse_down(gpui::MouseButton::Left, move |_, window, _| window.focus(&handle))
                .child(rs.description.clone());
            body = body.child(div().child(recipes::label(t("room_description_label"), cx)).child(area));
        }
        if let Some(e) = &rs.overview_error {
            body = body.child(div().text_size(px(13.)).text_color(th.c.danger).child(e.clone()));
        }
        let saving = rs.overview_saving;
        let empty = rs.name.read(cx).text().trim().is_empty();
        let mut save = ui::button("room-overview-save", if saving { t("room_saving") } else { t("room_save") }, Variant::Primary, Size::Md, saving || empty, cx);
        if !saving && !empty {
            let r = room.clone();
            save = save.on_click(cx.listener(move |this, _, _, cx| this.save_room_overview(&r, cx)));
        }
        let r = room.clone();
        let reset = ui::button("room-overview-reset", t("room_reset"), Variant::Secondary, Size::Md, false, cx).on_click(cx.listener(move |this, _, _, cx| {
            if let Some(rs) = this.room_settings.as_mut() {
                let (name, desc) = (rs.name.clone(), rs.description.clone());
                rs.overview_error = None;
                name.update(cx, |i, cx| i.set_text(r.name.clone(), cx));
                desc.update(cx, |b, cx| b.set_text(r.description.clone().unwrap_or_default(), cx));
            }
            cx.notify();
        }));
        body = body.child(div().flex().gap(px(8.)).pt(px(4.)).child(save).child(reset));
        vec![recipes::group(Some(t("room_about_title")), None, true, vec![body.into_any_element()], cx)]
    }

    fn permissions_page(&mut self, space: &Space, room: &GatewayRoom, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let Some(rs) = self.room_settings.as_ref() else { return vec![] };
        let hover = th.c.hover;
        // The list of overwrites, with its add button.
        let add_bounds = rs.add_bounds.clone();
        let add = div()
            .relative()
            .child(ui::icon_button("room-overwrite-add", "plus", Size::Sm, false, false, cx.listener(|this, _, _, cx| {
                if let Some(rs) = this.room_settings.as_mut() {
                    rs.add_open = !rs.add_open;
                }
                cx.notify();
            }), cx).tooltip(ui::tooltip::tip(t("room_overwrite_add"), None)))
            .child(canvas(move |b, _, _| add_bounds.set(b), |_, _, _, _| {}).absolute().size_full());
        let mut rows = div().flex().flex_col().gap(px(1.));
        for o in &rs.pending {
            let picked = rs.selected.as_deref() == Some(o.target_id.as_str());
            let id = o.target_id.clone();
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("room-ow-{}", o.target_id)))
                    .h(px(34.))
                    .w_full()
                    .flex()
                    .items_center()
                    .px(px(10.))
                    .rounded(px(10.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .when(picked, |d| d.bg(th.c.accent_tint))
                    .when(!picked, |d| d.hover(move |s| s.bg(hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(rs) = this.room_settings.as_mut() {
                            rs.selected = Some(id.clone());
                        }
                        cx.notify();
                    }))
                    .child(div().truncate().child(target_label(space, o)))
                    .focus_stop(px(10.), None),
            );
        }
        if rs.pending.is_empty() {
            rows = rows.child(div().px(px(6.)).py(px(8.)).text_size(px(12.)).text_color(th.c.ink2).child(t("room_overwrites_empty")));
        }
        let list = div().w(px(200.)).flex_none().flex().flex_col().gap(px(8.)).child(div().flex().items_center().justify_between().child(recipes::group_title(t("room_overwrites_title"), cx)).child(add)).child(rows);

        // The selected overwrite's toggles.
        let selected = rs.selected.as_ref().and_then(|id| rs.pending.iter().find(|o| &o.target_id == id)).cloned();
        let mut detail = div().min_w_0().flex_1().flex().flex_col().gap(px(16.));
        match selected {
            None => detail = detail.child(div().mt(px(32.)).text_center().text_size(px(14.)).text_color(th.c.ink2).child(t("room_overwrite_pick"))),
            Some(o) => {
                // A flag newly allowed or denied takes having it in this room; what the saved one has can be kept or removed.
                let granted = permissions::room_permissions(space, room);
                let saved = saved_overwrites(space, &room.id).into_iter().find(|s| s.target_id == o.target_id);
                let remove = recipes::danger_quiet_button("room-overwrite-remove", t("room_overwrite_remove"), None, false, cx).on_click(cx.listener(|this, _, _, cx| {
                    if let Some(rs) = this.room_settings.as_mut() {
                        if let Some(id) = rs.selected.take() {
                            rs.pending.retain(|o| o.target_id != id);
                        }
                        rs.selected = rs.pending.first().map(|o| o.target_id.clone());
                    }
                    cx.notify();
                }));
                detail = detail.child(div().flex().items_center().justify_between().gap(px(12.)).child(div().min_w_0().truncate().font_family(faces::SERIF).text_size(px(18.)).font_weight(FontWeight::MEDIUM).child(target_label(space, &o))).child(remove));
                for (label, perms) in PERMISSION_GROUPS {
                    let mut card = recipes::card(cx);
                    for (i, (f, name, description)) in perms.into_iter().enumerate() {
                        let state = o.state(f);
                        let can_deny = state == PermState::Deny || permissions::can_set_permission(granted, saved.as_ref().map_or(0, |s| s.deny), f);
                        let can_allow = state == PermState::Allow || permissions::can_set_permission(granted, saved.as_ref().map_or(0, |s| s.allow), f);
                        let target = o.target_id.clone();
                        let button = |which: PermState, icon: &'static str, tone: gpui::Hsla, title: String, disabled: bool, cx: &mut Context<Self>| {
                            let on = state == which;
                            let target = target.clone();
                            let next = if which == PermState::Inherit || !on { which } else { PermState::Inherit };
                            div()
                                .id(SharedString::from(format!("room-perm-{f}-{which:?}")))
                                .h(px(28.))
                                .w(px(36.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(8.))
                                .when(on, |d| d.bg(th.c.seg_thumb).shadow(th.shadow.control.clone()))
                                .when(disabled, |d| d.opacity(0.4))
                                .when(!disabled, |d| d.cursor_pointer())
                                .tooltip(ui::tooltip::tip(title, None))
                                .when(!disabled, |d| {
                                    d.on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(o) = this.room_settings.as_mut().and_then(|rs| rs.pending.iter_mut().find(|o| o.target_id == target)) {
                                            o.set(f, next);
                                        }
                                        cx.notify();
                                    }))
                                })
                                .child(ui::lucide(icon, 14., if on { tone } else { th.c.ink2 }))
                                .focus_stop(px(8.), None)
                                .skip(disabled)
                        };
                        let deny = button(PermState::Deny, "x", th.c.danger, if can_deny { t("room_permission_deny") } else { t("room_permission_deny_not_held") }, !can_deny, cx);
                        let inherit = button(PermState::Inherit, "minus", th.c.ink, t("room_permission_inherit"), false, cx);
                        let allow = button(PermState::Allow, "check", th.c.alive_text, if can_allow { t("room_permission_allow") } else { t("room_permission_allow_not_held") }, !can_allow, cx);
                        card = card.child(
                            div()
                                .min_h(px(50.))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(16.))
                                .px(px(14.))
                                .py(px(8.))
                                .when(i > 0, |d| d.border_t_1().border_color(th.c.line))
                                .child(div().min_w_0().flex_1().child(div().text_size(px(13.5)).line_height(relative(1.3)).font_weight(FontWeight::MEDIUM).child(t(name))).child(div().mt(px(2.)).text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(t(description))))
                                .child(div().flex_none().flex().items_center().p(px(3.)).rounded(radius::CONTROL).bg(th.c.seg_track).child(deny).child(inherit).child(allow)),
                        );
                    }
                    detail = detail.child(div().flex().flex_col().gap(px(8.)).child(recipes::group_title(t(label), cx)).child(card));
                }
            }
        }
        vec![div().flex().items_start().gap(px(20.)).child(list).child(detail).into_any_element()]
    }

    /// The roles to add an overwrite for, under the add button.
    fn overwrite_add_menu(&mut self, space: &Space, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rs = self.room_settings.as_ref().filter(|rs| rs.add_open && rs.section == RoomSection::Permissions)?;
        let th = theme(cx).clone();
        let roles: Vec<_> = space.roles.iter().filter(|r| !rs.pending.iter().any(|o| o.target_id == r.id && o.target_type == 0)).cloned().collect();
        let b = rs.add_bounds.get();
        let tint = th.c.accent_tint;
        let mut menu = div()
            .id("room-overwrite-add-menu")
            .occlude()
            .absolute()
            .top(b.origin.y + b.size.height + px(4.))
            .left(b.origin.x + b.size.width - px(192.))
            .w(px(192.))
            .max_h(px(192.))
            .overflow_y_scroll()
            // The floating card (#808), its edge a border inside its box and its padding 1 px less (#800).
            .p(px(5.))
            .rounded(radius::PANEL)
            .bg(th.c.card)
            .shadow(th.shadow.float.clone())
            .border_1()
            .border_color(th.c.line)
            .text_color(th.c.ink);
        if roles.is_empty() {
            menu = menu.child(div().px(px(8.)).py(px(6.)).text_size(px(12.)).text_color(th.c.ink2).child(t("room_overwrite_all_added")));
        }
        for r in roles {
            let id = r.id.clone();
            menu = menu.child(
                div()
                    .id(SharedString::from(format!("room-ow-add-{}", r.id)))
                    .w_full()
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(radius::TILE)
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .hover(move |s| s.bg(tint))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(rs) = this.room_settings.as_mut() {
                            rs.add_open = false;
                            rs.pending.push(PendingOverwrite { target_id: id.clone(), target_type: 0, allow: 0, deny: 0 });
                            rs.selected = Some(id.clone());
                        }
                        cx.notify();
                    }))
                    .child(r.name.clone())
                    // Plain buttons in the source's dropdown, not a menu's items. Deferred, they're walked last.
                    .focus_stop(radius::TILE, None),
            );
        }
        let view = cx.entity().downgrade();
        Some(
            gpui::deferred(
                div()
                    .id("room-overwrite-add-scrim")
                    .absolute()
                    .size_full()
                    .top_0()
                    .left_0()
                    .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            if let Some(rs) = this.room_settings.as_mut() {
                                rs.add_open = false;
                            }
                            cx.notify();
                        });
                    })
                    // float-in and fade-in, and its `out:scale` from 0.97 (#400).
                    .child(crate::motion::surface(
                        crate::motion::Surface::AddRole,
                        "room-ow-add-shown",
                        menu.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation()),
                    )),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    pub(crate) fn room_settings_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.room_settings.as_ref()?;
        let Some((space, room)) = self.room_of_settings(cx) else {
            // The room is gone, or the Space: the settings go with it.
            self.room_settings = None;
            return None;
        };
        let th = theme(cx).clone();
        let can_webhooks = permissions::has_space_permission(&space, flag::MANAGE_SPACE_WEBHOOKS);
        let sections = room_sections(room.kind, can_webhooks);
        if let Some(rs) = self.room_settings.as_mut().filter(|rs| !sections.contains(&rs.section)) {
            rs.section = RoomSection::Overview;
        }
        let active = self.room_settings.as_ref()?.section;
        if active == RoomSection::Webhooks && !self.room_settings.as_ref()?.hooks_loaded {
            if let Some(rs) = self.room_settings.as_mut() {
                rs.hooks_loaded = true;
            }
            self.load_webhooks(Holder::Room, &space.id, vec![room.id.clone()], cx);
        }
        let kind = if room.kind == ROOM_CATEGORY { "category" } else { "room" };
        let icon = match room.kind {
            ROOM_CATEGORY => "settings",
            ROOM_TEXT => "hash",
            _ => "volume-2",
        };
        let head = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .p(px(8.))
            .child(div().size(px(34.)).flex_none().flex().items_center().justify_center().rounded(px(10.)).bg(th.c.secondary_fill).child(ui::lucide(icon, 16., th.c.accent_text)))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(div().truncate().font_family(faces::SERIF_SM).text_size(px(15.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(room.name.clone()))
                    .child(div().truncate().text_size(px(11.5)).text_color(th.c.ink2).child(tv("room_settings_title", &[("kind", kind.into())]))),
            )
            .into_any_element();

        let rs = self.room_settings.as_ref()?;
        let query = rs.query.clone();
        let query_text = query.read(cx).text().to_string();
        let groups = crate::settings::frame::filter_nav(vec![("", sections.clone())], &query_text, RoomSection::label)
            .into_iter()
            .map(|(title, items)| {
                let entries = items
                    .into_iter()
                    .map(|s| NavEntry {
                        key: format!("{s:?}"),
                        label: s.label(),
                        icon: s.icon(),
                        tile: s.tile(),
                        picked: s == active,
                        count: 0,
                        pick: Rc::new(move |this: &mut AppView, cx: &mut Context<AppView>| {
                            if let Some(rs) = this.room_settings.as_mut() {
                                rs.section = s;
                            }
                            cx.notify();
                        }),
                    })
                    .collect();
                (title.to_string(), entries)
            })
            .collect();

        // The foot: Delete, asked here, then as the sidebar asks.
        let foot = if !rs.confirm_delete {
            let danger = th.c.danger;
            div()
                .id("room-delete")
                .h(px(32.))
                .w_full()
                .flex()
                .items_center()
                .gap(px(9.))
                .px(px(8.))
                .rounded(radius::TILE)
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(danger)
                .cursor_pointer()
                .hover(move |s| s.bg(crate::theme::mix_alpha(danger, 0.1)))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(rs) = this.room_settings.as_mut() {
                        rs.confirm_delete = true;
                    }
                    cx.notify();
                }))
                .child(div().size(px(22.)).flex_none().flex().items_center().justify_center().child(ui::lucide("trash-2", 15., danger)))
                .child(tv("room_delete", &[("kind", kind.into())]))
                .focus_stop(radius::TILE, None)
                .into_any_element()
        } else {
            let (sid, rid, name, category) = (space.id.clone(), room.id.clone(), room.name.clone(), room.kind == ROOM_CATEGORY);
            div()
                .px(px(8.))
                .py(px(4.))
                .text_size(px(12.))
                .child(div().mb(px(8.)).font_weight(FontWeight::MEDIUM).text_color(th.c.danger).child(tv("room_delete_confirm", &[("kind", kind.into())])))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(div().flex_1().child(ui::button("room-delete-yes", t("room_delete_confirm_button"), Variant::Danger, Size::Sm, false, cx).w_full().on_click(cx.listener(move |this, _, _, cx| {
                            this.close_room_settings(cx);
                            this.ask_delete_room(sid.clone(), rid.clone(), name.clone(), category, cx);
                        }))))
                        .child(div().flex_1().child(ui::button("room-delete-no", t("room_delete_cancel"), Variant::Secondary, Size::Sm, false, cx).w_full().on_click(cx.listener(|this, _, _, cx| {
                            if let Some(rs) = this.room_settings.as_mut() {
                                rs.confirm_delete = false;
                            }
                            cx.notify();
                        })))),
                )
                .into_any_element()
        };

        // The bar of unsaved overwrites.
        let mut bars = vec![];
        if active == RoomSection::Permissions && has_changes(&rs.pending, &saved_overwrites(&space, &room.id)) {
            let saving = rs.saving;
            let line = rs.save_error.clone();
            let reset = ui::button("room-perm-reset", t("room_reset"), Variant::Quiet, Size::Md, saving, cx);
            let reset = if saving {
                reset
            } else {
                let sp = space.clone();
                reset.on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(rs) = this.room_settings.as_mut() {
                        rs.pending = saved_overwrites(&sp, &rs.room_id);
                        if rs.selected.as_ref().is_some_and(|id| !rs.pending.iter().any(|o| &o.target_id == id)) {
                            rs.selected = rs.pending.first().map(|o| o.target_id.clone());
                        }
                    }
                    cx.notify();
                }))
            };
            let save = ui::button("room-perm-save", if saving { t("room_saving") } else { t("room_save") }, Variant::Primary, Size::Md, saving, cx);
            let save = if saving {
                save
            } else {
                let sp = space.clone();
                save.on_click(cx.listener(move |this, _, _, cx| this.save_overwrites(&sp, cx)))
            };
            bars.push(
                recipes::action_bar(cx)
                    .child(div().min_w_0().truncate().text_color(if line.is_some() { th.c.danger } else { th.c.ink2 }).child(line.unwrap_or_else(|| t("room_unsaved_changes"))))
                    .child(div().flex_none().flex().items_center().gap(px(8.)).child(reset).child(save))
                    .into_any_element(),
            );
        }

        let content = match active {
            RoomSection::Overview => self.overview_page(&room, window, cx),
            RoomSection::Permissions => self.permissions_page(&space, &room, cx),
            RoomSection::Webhooks => {
                let rooms = vec![room.clone()];
                let parts = self.webhooks_view(Holder::Room, &space, &rooms, window, cx);
                vec![div().flex().flex_col().gap(px(20.)).children(parts).into_any_element()]
            }
        };
        let sheet = self.settings_frame(
            Frame {
                id: "room-settings",
                head,
                query,
                groups,
                foot: Some(foot),
                title: active.label(),
                page_key: format!("{active:?}"),
                wide: active == RoomSection::Permissions,
                content,
                bars,
                close: Rc::new(|this: &mut AppView, cx: &mut Context<AppView>| this.close_room_settings(cx)),
                escape_closes: Rc::new(|this: &AppView| this.room_settings.as_ref().is_some_and(|rs| !rs.add_open && !rs.webhooks.room_open)),
            },
            window,
            cx,
        );
        Some(div().absolute().top_0().left_0().child(sheet).children(self.overwrite_add_menu(&space, cx)).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ow(id: &str, allow: u32, deny: u32) -> PendingOverwrite {
        PendingOverwrite { target_id: id.into(), target_type: 0, allow, deny }
    }

    #[test]
    fn a_room_has_permissions_and_a_text_room_webhooks_for_who_manages_them() {
        assert_eq!(room_sections(ROOM_TEXT, true), vec![RoomSection::Overview, RoomSection::Permissions, RoomSection::Webhooks]);
        assert_eq!(room_sections(ROOM_TEXT, false), vec![RoomSection::Overview, RoomSection::Permissions]);
        assert_eq!(room_sections(crate::model::ROOM_VOICE, true), vec![RoomSection::Overview, RoomSection::Permissions]);
        assert_eq!(room_sections(ROOM_CATEGORY, true), vec![RoomSection::Overview]);
    }

    #[test]
    fn a_bit_takes_one_state_at_a_time() {
        let mut o = ow("r", 0, 0);
        o.set(flag::SEND_MESSAGES, PermState::Allow);
        assert_eq!(o.state(flag::SEND_MESSAGES), PermState::Allow);
        o.set(flag::SEND_MESSAGES, PermState::Deny);
        assert_eq!((o.allow, o.deny), (0, flag::SEND_MESSAGES));
        o.set(flag::SEND_MESSAGES, PermState::Inherit);
        assert_eq!((o.allow, o.deny), (0, 0));
        // A bit it has no row for (ManageRoles) stays as it was.
        let mut kept = ow("r", flag::MANAGE_ROLES, 0);
        kept.set(flag::VIEW_CHANNELS, PermState::Deny);
        assert_eq!((kept.allow, kept.deny), (flag::MANAGE_ROLES, flag::VIEW_CHANNELS));
    }

    #[test]
    fn the_save_deletes_what_went_and_puts_what_changed() {
        let saved = vec![ow("a", 1, 0), ow("b", 0, 2), ow("c", 4, 0)];
        let pending = vec![ow("a", 1, 0), ow("b", 2, 0), ow("d", 0, 0)];
        assert!(has_changes(&pending, &saved));
        let (gone, changed) = overwrite_diff(&pending, &saved);
        assert_eq!(gone, vec!["c".to_string()]);
        assert_eq!(changed.iter().map(|o| o.target_id.as_str()).collect::<Vec<_>>(), vec!["b", "d"]);
        assert!(!has_changes(&saved, &saved));
    }

    #[test]
    fn the_settings_name_the_room_in_the_small_titles_cut() {
        // ChannelSettings' head names the room in font-serif-sm, Fraunces at opsz 24 (a Windows checkout has CRLF).
        let src = include_str!("room.rs").replace("\r\n", "\n");
        let head = &src[src.find("let head = div()").unwrap()..];
        let head = &head[..head.find(".into_any_element();").unwrap()];
        assert!(head.contains(".font_family(faces::SERIF_SM).text_size(px(15.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(room.name.clone())"));
    }
}
