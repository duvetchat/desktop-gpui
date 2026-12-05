//! A Space's Roles (SpaceSettingsScreen.svelte's "roles"): a role made with its name, colour (one, or a gradient
//! through a middle stop), whether its members are listed apart, and the permissions the user may grant; then the
//! roles, highest first, each with its colour strip, edited in place or deleted, and dragged to another place within
//! what the API lets the user manage (canManageRoleAt).
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyElement, AppContext, Bounds, Context, Entity, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled, Window, anchored, canvas, deferred,
    div, point, prelude::FluentBuilder, px,
};
use serde_json::{Value, json};

use crate::i18n::{t, tv};
use crate::model::{GatewayRole, Space};
use crate::permissions;
use crate::settings::recipes;
use crate::shell::AppView;
use crate::theme::{faces, radius, theme};
use crate::ui::{self, Size, Variant, color_picker::{self, Part, Picker}, focus::FocusStop, text_input::{InputEvent, TextInput}, toast::Kind};

/// The colour a new role starts with, and a role without one shows in its editor (intToHex's default).
pub const DEFAULT_COLOR: u32 = 0x7b83f5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stop {
    From,
    Via,
    To,
}

/// A role as it's being made or edited.
pub struct RoleDraft {
    pub name: Entity<TextInput>,
    pub permissions: u32,
    pub hoisted: bool,
    pub from: u32,
    /// The gradient's other stops, none until one is picked (the input's empty value).
    pub via: Option<u32>,
    pub to: Option<u32>,
    pub gradient: bool,
    /// An edit's «Clear color»: the role keeps no colour.
    pub clear: bool,
}

/// The picker open over a colour well: whose stop it is, the well's box, and the picker with its hex field.
pub struct OpenPicker {
    pub editing: bool,
    pub stop: Stop,
    pub anchor: Bounds<Pixels>,
    pub picker: Picker,
    pub hex: Entity<TextInput>,
}

pub struct RolesForm {
    pub new: RoleDraft,
    pub creating: bool,
    /// The role being edited, by ID.
    pub editing: Option<(String, RoleDraft)>,
    pub saving: bool,
    pub picker: Option<OpenPicker>,
    pub wells: HashMap<(bool, Stop), Rc<Cell<Bounds<Pixels>>>>,
}

fn name_input(name: &str, cx: &mut Context<AppView>) -> Entity<TextInput> {
    let input = cx.new(|cx| {
        let mut i = TextInput::new(cx, t("space_role_name"));
        i.set_max_len(64);
        i.set_text(name.to_string(), cx);
        i
    });
    cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify()).detach();
    input
}

impl RolesForm {
    pub fn new(cx: &mut Context<AppView>) -> Self {
        RolesForm {
            new: RoleDraft { name: name_input("", cx), permissions: 0, hoisted: false, from: DEFAULT_COLOR, via: None, to: None, gradient: false, clear: false },
            creating: false,
            editing: None,
            saving: false,
            picker: None,
            wells: HashMap::new(),
        }
    }
}

/// startEdit: the role's values, a role without a colour cleared, one with an end stop a gradient.
fn draft_of(role: &GatewayRole, cx: &mut Context<AppView>) -> RoleDraft {
    RoleDraft {
        name: name_input(&role.name, cx),
        permissions: role.permissions as u32,
        hoisted: role.hoisted,
        from: role.color_from.map(|c| c as u32).unwrap_or(DEFAULT_COLOR),
        via: role.color_via.map(|c| c as u32),
        to: role.color_to.map(|c| c as u32),
        gradient: role.color_to.is_some(),
        clear: role.color_from.is_none(),
    }
}

/// A draft's colours, as its bodies read them.
#[derive(Clone, Copy, Debug)]
pub struct Colors {
    pub from: u32,
    pub via: Option<u32>,
    pub to: Option<u32>,
    pub gradient: bool,
    pub clear: bool,
}

impl RoleDraft {
    fn colors(&self) -> Colors {
        Colors { from: self.from, via: self.via, to: self.to, gradient: self.gradient, clear: self.clear }
    }
}

/// createRole's body: a new role always has its first stop; the others only in a gradient, once picked.
pub fn create_body(name: &str, permissions: u32, hoisted: bool, c: Colors) -> Value {
    json!({
        "name": name,
        "permissions": permissions,
        "hoisted": hoisted,
        "color_from": c.from,
        "color_via": if c.gradient { c.via } else { None },
        "color_to": if c.gradient { c.to } else { None },
    })
}

/// updateRole's body: `clear_colors` always, so the stops it leaves null are cleared; «Clear color» clears them all.
pub fn update_body(name: &str, permissions: u32, hoisted: bool, c: Colors) -> Value {
    let keep = !c.clear;
    json!({
        "name": name,
        "permissions": permissions,
        "hoisted": hoisted,
        "color_from": if keep { Some(c.from) } else { None },
        "color_via": if keep && c.gradient { c.via } else { None },
        "color_to": if keep && c.gradient { c.to } else { None },
        "clear_colors": true,
    })
}

/// roleGradientStyle: none shows the second ink, one stop a fill, two or three a gradient left to right (two halves
/// with a middle stop, as GPUI's gradients take two stops).
/// GPUI clips to rectangles, so each half rounds its own outer corners.
pub fn color_strip(from: Option<u32>, via: Option<u32>, to: Option<u32>, h: f32, round: Pixels, ink2: gpui::Hsla) -> gpui::Div {
    let base = div().w_full().h(px(h)).flex().rounded(round);
    let c = color_picker::color;
    match (from, via, to) {
        (None, _, _) => base.bg(ink2),
        (Some(f), _, None) => base.bg(c(f)),
        (Some(f), None, Some(t)) => base.bg(gpui::linear_gradient(90., gpui::linear_color_stop(c(f), 0.), gpui::linear_color_stop(c(t), 1.))),
        (Some(f), Some(v), Some(t)) => base
            .child(div().flex_1().h_full().rounded_l(round).bg(gpui::linear_gradient(90., gpui::linear_color_stop(c(f), 0.), gpui::linear_color_stop(c(v), 1.))))
            .child(div().flex_1().h_full().rounded_r(round).bg(gpui::linear_gradient(90., gpui::linear_color_stop(c(v), 0.), gpui::linear_color_stop(c(t), 1.)))),
    }
}

/// What a role being dragged carries, and its preview under the pointer.
#[derive(Clone)]
pub struct RoleDrag {
    pub id: String,
    pub name: String,
    pub index: usize,
}

pub struct RoleDragView {
    name: String,
}

impl Render for RoleDragView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = theme(cx);
        div().px(px(12.)).py(px(8.)).rounded(radius::CARD).bg(th.c.card).shadow(th.shadow.float.clone()).text_size(px(14.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).font_family(faces::SANS).child(self.name.clone())
    }
}

impl AppView {
    fn roles_form(&mut self) -> Option<&mut RolesForm> {
        self.space_settings.as_mut().map(|s| &mut s.roles)
    }

    fn draft(&mut self, editing: bool) -> Option<&mut RoleDraft> {
        let f = self.roles_form()?;
        if editing { f.editing.as_mut().map(|(_, d)| d) } else { Some(&mut f.new) }
    }

    fn create_role(&mut self, space: &str, cx: &mut Context<Self>) {
        let Some(f) = self.roles_form() else { return };
        let name = f.new.name.read(cx).text().trim().to_string();
        if name.is_empty() || f.creating {
            return;
        }
        f.creating = true;
        let body = create_body(&name, f.new.permissions, f.new.hoisted, f.new.colors());
        let path = format!("/api/spaces/{space}/roles");
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::request("POST", &path, Some(&body), crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(_) => {
                        // The form starts over; the role comes with ROLE_CREATE.
                        if let Some(f) = this.roles_form() {
                            f.new.name.update(cx, |i, cx| i.set_text("", cx));
                            f.new.permissions = 0;
                            f.new.hoisted = false;
                            f.new.from = DEFAULT_COLOR;
                            f.new.via = None;
                            f.new.to = None;
                            f.new.gradient = false;
                        }
                    }
                    Err(e) => this.toast(crate::api::api_error(&e, &t("space_role_create_failed")), Kind::Error, cx),
                }
                if let Some(f) = this.roles_form() {
                    f.creating = false;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn update_role(&mut self, space: &str, cx: &mut Context<Self>) {
        let Some(f) = self.roles_form() else { return };
        let Some((id, d)) = f.editing.as_ref() else { return };
        let name = d.name.read(cx).text().trim().to_string();
        if name.is_empty() || f.saving {
            return;
        }
        f.saving = true;
        let body = update_body(&name, d.permissions, d.hoisted, d.colors());
        let path = format!("/api/spaces/{space}/roles/{id}");
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::request("PATCH", &path, Some(&body), crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(_) => {
                        if let Some(f) = this.roles_form() {
                            f.editing = None;
                        }
                    }
                    Err(e) => this.toast(crate::api::api_error(&e, &t("space_role_update_failed")), Kind::Error, cx),
                }
                if let Some(f) = this.roles_form() {
                    f.saving = false;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn delete_role(&mut self, space: &str, role: &GatewayRole, cx: &mut Context<Self>) {
        let (sid, rid) = (space.to_string(), role.id.clone());
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || {
            crate::api::request("DELETE", &format!("/api/spaces/{sid}/roles/{rid}"), None, crate::api::ANSWER_MS).map(|_| None).map_err(|e| crate::api::api_error(&e, &t("space_role_update_failed")))
        });
        let question = if role.name.is_empty() { t("space_role_delete_confirm_unknown") } else { tv("space_role_delete_confirm", &[("name", role.name.clone().into())]) };
        self.confirm_action(question, t("space_item_delete"), t("space_item_delete_busy"), run, cx);
        let id = role.id.clone();
        if let Some(c) = self.confirm.as_mut() {
            c.then = Some(Rc::new(move |this, ok, _| {
                if let (true, Some(f)) = (ok, this.roles_form()) {
                    if f.editing.as_ref().is_some_and(|(e, _)| *e == id) {
                        f.editing = None;
                    }
                }
            }));
        }
    }

    /// onDragEnd: the role takes the place it was dropped on, counted from the top (the highest position), where the
    /// user may put it; the list follows ROLE_UPDATE.
    fn drop_role(&mut self, space: &Space, dragged: &RoleDrag, target: usize, total: usize, cx: &mut Context<Self>) {
        if dragged.index == target {
            return;
        }
        let place = total.saturating_sub(1 + target) as i64;
        if dragged.id != space.id && !permissions::can_manage_role_at(space, place.max(1)) {
            return;
        }
        let path = format!("/api/spaces/{}/roles/{}", space.id, dragged.id);
        cx.spawn(async move |this, cx| {
            let body = json!({ "position": place });
            let res = cx.background_spawn(async move { crate::api::request("PATCH", &path, Some(&body), crate::api::ANSWER_MS) }).await;
            if let Err(e) = res {
                log::warn!("[roles] couldn't reorder role: {e}");
                let _ = this.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
    }

    fn open_color_picker(&mut self, editing: bool, stop: Stop, cx: &mut Context<Self>) {
        let Some(f) = self.roles_form() else { return };
        let anchor = f.wells.get(&(editing, stop)).map(|b| b.get()).unwrap_or_default();
        let Some(d) = (if editing { f.editing.as_ref().map(|(_, d)| d) } else { Some(&f.new) }) else { return };
        // An empty stop shows as the input's black.
        let rgb = match stop {
            Stop::From => d.from,
            Stop::Via => d.via.unwrap_or(0),
            Stop::To => d.to.unwrap_or(0),
        };
        let hex = cx.new(|cx| {
            let mut i = TextInput::new(cx, "#000000");
            i.set_max_len(7);
            i.set_text(color_picker::hex_of(rgb), cx);
            i
        });
        cx.subscribe(&hex, |this, input, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Changed | InputEvent::Submitted) {
                if let Some(rgb) = color_picker::parse_hex(input.read(cx).text()) {
                    if let Some(p) = this.roles_form().and_then(|f| f.picker.as_mut()) {
                        p.picker.set_rgb(rgb);
                    }
                    this.apply_picked(rgb, cx);
                }
            }
            cx.notify();
        })
        .detach();
        if let Some(f) = self.roles_form() {
            f.picker = Some(OpenPicker { editing, stop, anchor, picker: Picker::new(rgb), hex });
        }
        cx.notify();
    }

    /// The picker's colour goes to its stop at once, as the input's oninput does.
    fn apply_picked(&mut self, rgb: u32, cx: &mut Context<Self>) {
        let Some((editing, stop)) = self.roles_form().and_then(|f| f.picker.as_ref()).map(|p| (p.editing, p.stop)) else { return };
        if let Some(d) = self.draft(editing) {
            match stop {
                Stop::From => d.from = rgb,
                Stop::Via => d.via = Some(rgb),
                Stop::To => d.to = Some(rgb),
            }
        }
        cx.notify();
    }

    fn pick_at(&mut self, part: Part, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let Some(p) = self.roles_form().and_then(|f| f.picker.as_mut()) else { return };
        p.picker.point_at(part, at);
        let rgb = p.picker.rgb();
        let hex = p.hex.clone();
        hex.update(cx, |i, cx| i.set_text(color_picker::hex_of(rgb), cx));
        self.apply_picked(rgb, cx);
    }

    /// The colour wells: From, and Via and To for a gradient, then the preview of what they make.
    fn color_wells(&mut self, editing: bool, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let Some(d) = self.draft(editing) else { return div().into_any_element() };
        let (from, via, to, gradient) = (d.from, d.via, d.to, d.gradient);
        let mut row = div().flex().items_center().gap(px(12.));
        let stops: Vec<(Stop, u32, &str, &str)> = if gradient {
            vec![(Stop::From, from, "space_role_color_from", "space_role_color_from_title"), (Stop::Via, via.unwrap_or(0), "space_role_color_via", "space_role_color_via_title"), (Stop::To, to.unwrap_or(0), "space_role_color_to", "space_role_color_to_title")]
        } else {
            vec![(Stop::From, from, "space_role_color_from", "space_role_color_from_title")]
        };
        for (stop, rgb, label, title) in stops {
            let cell = self.roles_form().map(|f| f.wells.entry((editing, stop)).or_default().clone()).unwrap_or_default();
            row = row.child(
                div()
                    .id(SharedString::from(format!("well-{editing}-{stop:?}")))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(th.c.ink2)
                    .cursor_pointer()
                    .tooltip(ui::tooltip::tip(t(title), None))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_color_picker(editing, stop, cx)))
                    .child(
                        // The browser's colour well: its swatch filling it, inside a 2 px line. The well is the stop, as
                        // the label's input is; the label's click opens it from the mouse.
                        div()
                            .id(SharedString::from(format!("well-swatch-{editing}-{stop:?}")))
                            .relative()
                            .size(px(28.))
                            .flex_none()
                            .rounded(px(6.))
                            .border_2()
                            .border_color(th.c.line)
                            .child(canvas(move |b, _, _| cell.set(b), |_, _, _, _| {}).absolute().size_full())
                            .child(div().size_full().rounded(px(4.)).bg(color_picker::color(rgb)))
                            .on_click(ui::keyed_click(cx.listener(move |this, _, _, cx| this.open_color_picker(editing, stop, cx))))
                            .focus_stop(px(6.), None)
                            .mark(ui::focus_ring(px(6.), th.c.accent).inset(px(-6.))),
                    )
                    .child(t(label)),
            );
        }
        let preview = color_strip(Some(from), if gradient { via } else { None }, if gradient { to } else { None }, 28., px(8.), th.c.ink2);
        // The preview swatch: 64 × 28 inside a hairline border 1 px outside it (-m-px), its colour inside the border (#800).
        let swatch = div().flex_none().m(px(-1.)).w(px(66.)).h(px(30.)).rounded(px(9.)).border_1().border_color(th.c.line).overflow_hidden().child(preview);
        div().w_full().flex().items_center().justify_between().gap(px(12.)).child(row).child(swatch).into_any_element()
    }

    /// permissionSwitches: every permission with what it allows; one the user can't grant is dimmed.
    fn permission_switches(&mut self, space: &Space, editing: bool, saved: u32, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let granted = crate::permissions::space_permissions(space);
        let Some(d) = self.draft(editing) else { return div().into_any_element() };
        let perms = d.permissions;
        // Its hairline is a border 1 px outside the rows' box (-m-px), its corners 1 px rounder (#800).
        let mut list = div().m(px(-1.)).rounded(px(13.)).border_1().border_color(th.c.line).flex().flex_col();
        for (i, (flag, name, description)) in permissions::ALL.iter().enumerate() {
            let flag = *flag;
            let settable = permissions::can_set_permission(granted, saved, flag);
            let on = perms & flag == flag;
            let mut toggle = ui::toggle(SharedString::from(format!("perm-{editing}-{flag}")), on, !settable, cx);
            if settable {
                toggle = toggle.on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(d) = this.draft(editing) {
                        d.permissions ^= flag;
                    }
                    cx.notify();
                }));
            }
            list = list.child(
                div()
                    .id(SharedString::from(format!("perm-row-{editing}-{flag}")))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(12.))
                    .py(px(8.))
                    .when(i > 0, |d| d.border_t_1().border_color(th.c.line))
                    .when(!settable, |d| d.opacity(0.5).tooltip(ui::tooltip::tip(t("space_role_permission_not_yours"), None)))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(div().text_size(px(14.)).line_height(px(18.2)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(t(name)))
                            .child(div().mt(px(2.)).text_size(px(13.)).line_height(px(17.9)).text_color(th.c.ink2).child(t(description))),
                    )
                    .child(toggle),
            );
        }
        list.into_any_element()
    }

    /// The colour's head: its label, «Clear color» on an edit, and the gradient's box.
    fn color_head(&mut self, editing: bool, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let Some(d) = self.draft(editing) else { return div().into_any_element() };
        let (gradient, clear) = (d.gradient, d.clear);
        let check = div()
            .id(SharedString::from(format!("gradient-{editing}")))
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(13.))
            .text_color(th.c.ink2)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(d) = this.draft(editing) {
                    d.gradient = !d.gradient;
                }
                cx.notify();
            }))
            .child(ui::checkbox(SharedString::from(format!("gradient-box-{editing}")), gradient, cx).on_click(ui::keyed_click(cx.listener(move |this, _, _, cx| {
                if let Some(d) = this.draft(editing) {
                    d.gradient = !d.gradient;
                }
                cx.notify();
            }))))
            .child(t("space_role_gradient"));
        let mut tools = div().flex().items_center().gap(px(8.));
        if editing {
            let (bg, ink) = if clear { (th.c.danger, th.c.on_danger) } else { (th.c.secondary_fill, th.c.ink) };
            tools = tools.child(
                div()
                    .id("role-clear-color")
                    // TAG with py-1: 11 px, semibold.
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(6.))
                    .text_size(px(11.))
                    .line_height(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .bg(bg)
                    .text_color(ink)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(d) = this.draft(true) {
                            d.clear = !d.clear;
                        }
                        cx.notify();
                    }))
                    .child(t("space_role_clear_color"))
                    .focus_stop(px(6.), None),
            );
            if !clear {
                tools = tools.child(check);
            }
        } else {
            tools = tools.child(check);
        }
        div().flex().items_center().justify_between().child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(t("space_role_color"))).child(tools).into_any_element()
    }

    fn hoist_row(&mut self, editing: bool, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let on = self.draft(editing).is_some_and(|d| d.hoisted);
        let toggle = ui::toggle(SharedString::from(format!("hoist-{editing}")), on, false, cx).on_click(cx.listener(move |this, _, _, cx| {
            if let Some(d) = this.draft(editing) {
                d.hoisted = !d.hoisted;
            }
            cx.notify();
        }));
        div().flex().items_center().justify_between().gap(px(12.)).child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(t("space_role_hoist"))).child(toggle).into_any_element()
    }

    pub(crate) fn roles_section(&mut self, space: &Space, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        if !permissions::has_space_permission(space, permissions::flag::MANAGE_ROLES) {
            return vec![div().px(px(6.)).text_size(px(14.5)).text_color(th.c.ink2).child(t("space_roles_no_permission")).into_any_element()];
        }
        let mut out = vec![];
        // Create new role.
        let Some(f) = self.roles_form() else { return out };
        let name = f.new.name.clone();
        let (creating, typed) = (f.creating, !name.read(cx).text().trim().is_empty());
        let color_head = self.color_head(false, cx);
        let wells = self.color_wells(false, cx);
        let hoist = self.hoist_row(false, cx);
        let switches = self.permission_switches(space, false, 0, cx);
        let sid = space.id.clone();
        let mut create = ui::button("role-create", if creating { t("space_role_creating") } else { t("space_role_create") }, Variant::Primary, Size::Md, creating || !typed, cx);
        if !creating && typed {
            create = create.on_click(cx.listener(move |this, _, _, cx| this.create_role(&sid, cx)));
        }
        let form = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().child(recipes::label(t("space_role_name"), cx)).child(ui::field(&name, true, false, None, window, cx)))
            .child(div().flex().flex_col().gap(px(8.)).child(color_head).child(wells))
            .child(hoist)
            .child(div().child(recipes::label(t("space_role_permissions"), cx)).child(switches))
            .child(div().child(create.w_full()));
        out.push(recipes::group(Some(t("space_role_create_title")), Some(t("space_role_create_note")), true, vec![form.into_any_element()], cx));

        // Existing roles, highest first.
        let mut roles = space.roles.clone();
        roles.sort_by(|a, b| b.position.cmp(&a.position));
        let total = roles.len();
        let editing_id = self.roles_form().and_then(|f| f.editing.as_ref().map(|(id, _)| id.clone()));
        let mut list = div().flex().flex_col().gap(px(8.));
        for (i, role) in roles.iter().enumerate() {
            let manageable = permissions::can_manage_role_at(space, role.position);
            // The colour strip: the card's top 4 px, curving with its corners as the browser clips it. The strip lies
            // under the body, which covers it but for those 4 px.
            let strip = color_strip(role.color_from.map(|c| c as u32), role.color_via.map(|c| c as u32), role.color_to.map(|c| c as u32), 32., radius::CARD, th.c.ink2);
            let body: AnyElement = if editing_id.as_deref() == Some(role.id.as_str()) {
                let Some(name) = self.roles_form().and_then(|f| f.editing.as_ref()).map(|(_, d)| d.name.clone()) else { continue };
                let head = self.color_head(true, cx);
                let clear = self.draft(true).is_some_and(|d| d.clear);
                let wells = if clear { None } else { Some(self.color_wells(true, cx)) };
                let hoist = self.hoist_row(true, cx);
                let switches = self.permission_switches(space, true, role.permissions as u32, cx);
                let saving = self.roles_form().is_some_and(|f| f.saving);
                let sid = space.id.clone();
                let mut save = ui::button("role-save", t("space_save"), Variant::Primary, Size::Md, saving, cx).flex_1();
                if !saving {
                    save = save.on_click(cx.listener(move |this, _, _, cx| this.update_role(&sid, cx)));
                }
                let cancel = ui::button("role-cancel", t("space_cancel"), Variant::Secondary, Size::Md, false, cx).flex_1().on_click(cx.listener(|this, _, _, cx| {
                    if let Some(f) = this.roles_form() {
                        f.editing = None;
                        f.picker = None;
                    }
                    cx.notify();
                }));
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(div().child(ui::field(&name, true, false, None, window, cx)))
                    .child(div().flex().flex_col().gap(px(8.)).child(head).children(wells))
                    .child(hoist)
                    .child(div().child(recipes::label(t("space_role_permissions"), cx)).child(switches))
                    .child(div().flex().gap(px(8.)).child(save).child(cancel))
                    .into_any_element()
            } else {
                let names: Vec<String> = permissions::ALL.iter().filter(|(f, _, _)| role.permissions as u32 & f == *f).map(|(_, n, _)| t(n)).collect();
                let summary = if names.is_empty() { t("space_role_no_permissions") } else { crate::i18n::format_unit_list(&names) };
                let r = role.clone();
                let mut edit = ui::button(SharedString::from(format!("role-edit-{}", role.id)), t("space_item_edit"), Variant::Secondary, Size::Sm, !manageable, cx);
                if manageable {
                    edit = edit.on_click(cx.listener(move |this, _, _, cx| {
                        let draft = draft_of(&r, cx);
                        if let Some(f) = this.roles_form() {
                            f.editing = Some((r.id.clone(), draft));
                            f.picker = None;
                        }
                        cx.notify();
                    }));
                }
                let mut actions = div().ml(px(4.)).flex_none().flex().gap(px(6.)).child(edit);
                // @everyone (its ID is the Space's) is edited, never deleted.
                if role.id != space.id {
                    let (sid, r) = (space.id.clone(), role.clone());
                    actions = actions.child(recipes::danger_quiet_button(SharedString::from(format!("role-del-{}", role.id)), t("space_item_delete"), None, !manageable, cx).when(manageable, |b| {
                        b.on_click(cx.listener(move |this, _, _, cx| this.delete_role(&sid, &r, cx)))
                    }));
                }
                let actions = div().id(SharedString::from(format!("role-actions-{}", role.id))).when(!manageable, |d| d.tooltip(ui::tooltip::tip(t("space_role_above_yours"), None))).child(actions);
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().opacity(0.55).cursor_grab().child(ui::lucide("grip-vertical", 16., th.c.ink2)))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(div().mb(px(2.)).flex().items_center().gap(px(8.)).child(div().truncate().text_size(px(14.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(role.name.clone())).when(role.hoisted, |d| d.child(recipes::tag(t("space_role_hoisted"), th.c.secondary_fill, th.c.ink2))))
                            .child(div().truncate().text_size(px(13.)).text_color(th.c.ink2).child(summary)),
                    )
                    .child(actions)
                    .into_any_element()
            };
            let draggable = manageable && editing_id.as_deref() != Some(role.id.as_str());
            let accent = th.c.accent;
            let mut card = div()
                .id(SharedString::from(format!("role-{}", role.id)))
                .relative()
                .rounded(radius::CARD)
                .shadow(th.shadow.raised.clone())
                .child(div().absolute().top_0().left_0().right_0().child(strip))
                .child(div().relative().mt(px(4.)).p(px(12.)).rounded_b(radius::CARD).bg(th.c.card).child(body));
            card = card.drag_over::<RoleDrag>(move |s, _, _, _| s.border_2().border_color(accent));
            let sp = space.clone();
            card = card.on_drop(cx.listener(move |this, d: &RoleDrag, _, cx| this.drop_role(&sp, d, i, total, cx)));
            if draggable {
                let drag = RoleDrag { id: role.id.clone(), name: role.name.clone(), index: i };
                card = card.on_drag(drag, |d, _, _, cx| cx.new(|_| RoleDragView { name: d.name.clone() }));
            }
            list = list.child(card);
        }
        let mut section = div().flex().flex_col().gap(px(8.)).child(recipes::group_title(t("space_roles_existing"), cx)).child(recipes::note(t("space_roles_note"), cx)).child(list);
        if space.roles.is_empty() {
            section = section.child(div().py(px(16.)).text_center().text_size(px(14.5)).text_color(th.c.ink2).child(t("space_roles_empty")));
        }
        out.push(section.into_any_element());
        out
    }

    /// The colour picker over its well: the field, the hue strip, the hex code.
    pub(crate) fn role_color_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.space_settings.as_ref()?.roles.picker.as_ref()?;
        let th = theme(cx).clone();
        let vp = window.viewport_size();
        let hue = color_picker::color(color_picker::hsv_to_rgb(p.picker.h, 1., 1.));
        let (field_cell, hue_cell) = (p.picker.field.clone(), p.picker.hue.clone());
        let (s, v, h) = (p.picker.s, p.picker.v, p.picker.h);
        let dragging = p.picker.drag.is_some();
        let (w, fh) = (208f32, 140f32);
        let field = div()
            .id("picker-field")
            .relative()
            .w(px(w))
            .h(px(fh))
            .rounded(px(8.))
            .overflow_hidden()
            .bg(hue)
            .cursor_crosshair()
            .child(canvas(move |b, _, _| field_cell.set(b), |_, _, _, _| {}).absolute().size_full())
            .child(div().absolute().inset_0().bg(gpui::linear_gradient(90., gpui::linear_color_stop(gpui::white(), 0.), gpui::linear_color_stop(crate::theme::mix_alpha(gpui::white(), 0.), 1.))))
            .child(div().absolute().inset_0().bg(gpui::linear_gradient(180., gpui::linear_color_stop(crate::theme::mix_alpha(gpui::black(), 0.), 0.), gpui::linear_color_stop(gpui::black(), 1.))))
            .child(div().absolute().left(px(s * w - 6.)).top(px((1. - v) * fh - 6.)).size(px(12.)).rounded_full().border_2().border_color(gpui::white()).shadow(th.shadow.raised.clone()))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                if let Some(p) = this.roles_form().and_then(|f| f.picker.as_mut()) {
                    p.picker.drag = Some(Part::Field);
                }
                this.pick_at(Part::Field, ev.position, cx);
            }));
        // Lucide's hue wheel unrolled: red, yellow, green, cyan, blue, magenta, red.
        let stops = [0xff0000u32, 0xffff00, 0x00ff00, 0x00ffff, 0x0000ff, 0xff00ff, 0xff0000];
        let mut strip = div()
            .id("picker-hue")
            .relative()
            .w(px(w))
            .h(px(12.))
            .rounded(px(6.))
            .flex()
            .overflow_hidden()
            .cursor_pointer()
            .child(canvas(move |b, _, _| hue_cell.set(b), |_, _, _, _| {}).absolute().size_full())
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                if let Some(p) = this.roles_form().and_then(|f| f.picker.as_mut()) {
                    p.picker.drag = Some(Part::Hue);
                }
                this.pick_at(Part::Hue, ev.position, cx);
            }));
        for pair in stops.windows(2) {
            strip = strip.child(div().flex_1().h_full().bg(gpui::linear_gradient(90., gpui::linear_color_stop(color_picker::color(pair[0]), 0.), gpui::linear_color_stop(color_picker::color(pair[1]), 1.))));
        }
        let strip = div().relative().child(strip).child(div().absolute().top(px(-2.)).left(px(h / 360. * w - 4.)).w(px(8.)).h(px(16.)).rounded(px(4.)).border_2().border_color(gpui::white()).shadow(th.shadow.raised.clone()));
        let panel = div()
            .id("picker")
            .occlude()
            .p(px(12.))
            .rounded(radius::PANEL)
            .bg(th.c.card)
            .shadow(th.shadow.float.clone())
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(field)
            .child(strip)
            .child(div().flex().items_center().gap(px(8.)).child(div().size(px(24.)).rounded(px(6.)).border_1().border_color(th.c.line).bg(color_picker::color(color_picker::hsv_to_rgb(h, s, v)))).child(div().flex_1().child(ui::field(&p.hex, false, false, None, window, cx).h(px(32.)))));
        let at = point(p.anchor.origin.x, p.anchor.origin.y + p.anchor.size.height + px(6.));
        // A layer over the window keeps a drag going past the panel's edge, and a press outside closes it.
        let layer = div()
            .id("picker-layer")
            .absolute()
            .top_0()
            .left_0()
            .w(vp.width)
            .h(vp.height)
            .on_mouse_move(cx.listener(move |this, ev: &gpui::MouseMoveEvent, _, cx| {
                let Some(part) = this.roles_form().and_then(|f| f.picker.as_ref()).and_then(|p| p.picker.drag) else { return };
                if ev.pressed_button == Some(MouseButton::Left) {
                    this.pick_at(part, ev.position, cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                if let Some(p) = this.roles_form().and_then(|f| f.picker.as_mut()) {
                    p.picker.drag = None;
                }
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                if !dragging {
                    if let Some(f) = this.roles_form() {
                        f.picker = None;
                    }
                    cx.notify();
                }
            }))
            .child(anchored().position(at).snap_to_window_with_margin(px(10.)).child(panel));
        Some(div().absolute().top_0().left_0().child(deferred(layer).with_priority(1000)).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colors(gradient: bool, via: Option<u32>, to: Option<u32>, clear: bool) -> Colors {
        Colors { from: 0x112233, via, to, gradient, clear }
    }

    #[test]
    fn a_new_role_sends_its_other_stops_only_in_a_gradient() {
        let plain = create_body("Mods", 5, true, colors(false, Some(1), Some(2), false));
        assert_eq!(plain, json!({ "name": "Mods", "permissions": 5, "hoisted": true, "color_from": 0x112233, "color_via": null, "color_to": null }));
        // A gradient whose middle stop wasn't picked sends none.
        let gradient = create_body("Mods", 5, false, colors(true, None, Some(2), false));
        assert_eq!((gradient["color_via"].clone(), gradient["color_to"].clone()), (Value::Null, json!(2)));
    }

    #[test]
    fn an_edit_clears_what_it_leaves_out() {
        let body = update_body("Mods", 5, false, colors(false, Some(1), Some(2), false));
        assert_eq!(body["clear_colors"], true);
        assert_eq!(body["color_to"], Value::Null);
        let cleared = update_body("Mods", 5, false, colors(true, Some(1), Some(2), true));
        assert_eq!((cleared["color_from"].clone(), cleared["color_via"].clone(), cleared["color_to"].clone()), (Value::Null, Value::Null, Value::Null));
    }
}
