//! A Space's Overview (SpaceSettingsScreen.svelte's "overview"): its banner and icon, as saved, as picked through the
//! crop editor, or marked to go; its name, description and locale; what new members are notified of; Save changes,
//! once anything changed; and, for its owner alone, deleting it once its name is typed.
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, AppContext, Bounds, Context, Entity, FontWeight, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled, Window, div, 
    prelude::FluentBuilder, px, relative,
};
use serde_json::{Value, json};

use crate::i18n::{t, tv};
use crate::model::Space;
use crate::settings::account::Staged;
use crate::settings::image_crop::CropTarget;
use crate::settings::recipes;
use crate::shell::AppView;
use crate::theme::{faces, radius, theme};
use crate::ui::{self, Size, Variant, focus::FocusStop, message_box::{MessageBox, MessageBoxEvent}, text_input::{InputEvent, TextInput}, toast::Kind};

/// The description's limit, as the source's `maxlength`.
const DESCRIPTION_MAX: usize = 256;

pub struct OverviewForm {
    pub name: Entity<TextInput>,
    pub description: Entity<MessageBox>,
    pub locale: Entity<TextInput>,
    /// What members are notified of until they choose: every message (0) or only mentions (1), the API's default.
    pub notifications: u8,
    pub notifications_open: bool,
    pub notifications_field: Rc<Cell<Bounds<Pixels>>>,
    pub icon: Option<Staged>,
    pub banner: Option<Staged>,
    pub saving: bool,
    pub confirming_delete: bool,
    pub delete_confirm: Entity<TextInput>,
    pub deleting: bool,
    pub delete_error: Option<String>,
}

/// A Space's default as the API reads it: only mentions unless it says every message.
fn default_of(space: &Space) -> u8 {
    if space.default_notifications == Some(0) { 0 } else { 1 }
}

impl OverviewForm {
    /// The form with the Space's values, as it opens.
    pub fn new(space: &Space, cx: &mut Context<AppView>) -> Self {
        let name = cx.new(|cx| {
            let mut i = TextInput::new(cx, t("space_overview_name"));
            i.set_max_len(64);
            i.set_text(space.name.clone(), cx);
            i
        });
        let locale = cx.new(|cx| {
            let mut i = TextInput::new(cx, "en");
            i.set_max_len(4);
            i.set_text(space.locale.clone().unwrap_or_default(), cx);
            i
        });
        let description = cx.new(|cx| {
            let mut b = MessageBox::new(cx, t("space_overview_description_placeholder"));
            b.area = true;
            b.set_text(space.description.clone().unwrap_or_default(), cx);
            b
        });
        let delete_confirm = cx.new(|cx| TextInput::new(cx, space.name.clone()));
        for input in [&name, &locale] {
            cx.subscribe(input, |_, _, _: &InputEvent, cx| cx.notify()).detach();
        }
        cx.subscribe(&delete_confirm, |this, _, ev: &InputEvent, cx| {
            if let InputEvent::Submitted = ev {
                this.delete_space(cx);
            }
            cx.notify();
        })
        .detach();
        // The textarea's maxlength: what's typed past it doesn't go in.
        cx.subscribe(&description, |_, b, _: &MessageBoxEvent, cx| {
            let text = b.read(cx).text().to_string();
            if text.chars().count() > DESCRIPTION_MAX {
                let cut: String = text.chars().take(DESCRIPTION_MAX).collect();
                b.update(cx, |b, cx| b.set_text(cut, cx));
            }
            cx.notify();
        })
        .detach();
        OverviewForm {
            name,
            description,
            locale,
            notifications: default_of(space),
            notifications_open: false,
            notifications_field: Default::default(),
            icon: None,
            banner: None,
            saving: false,
            confirming_delete: false,
            delete_confirm,
            deleting: false,
            delete_error: None,
        }
    }
}

/// updateSpace's body: a form with a new image or one removed, JSON otherwise. The default goes only when changed, so
/// saving the name alone never overwrites a stored «every message» a gateway from before it left out.
pub fn save_parts(name: &str, description: &str, locale: &str, notifications: Option<u8>) -> Value {
    let mut body = json!({
        "description": if description.is_empty() { Value::Null } else { description.into() },
        "locale": if locale.is_empty() { Value::Null } else { locale.into() },
    });
    if !name.is_empty() {
        body["name"] = name.into();
    }
    if let Some(n) = notifications {
        body["default_notifications"] = n.into();
    }
    body
}

impl AppView {
    fn overview(&mut self) -> Option<&mut OverviewForm> {
        self.space_settings.as_mut().map(|s| &mut s.overview)
    }

    /// ovHasChanges: anything typed or picked that the Space doesn't have.
    fn overview_changed(&self, space: &Space, cx: &gpui::App) -> bool {
        let Some(f) = self.space_settings.as_ref().map(|s| &s.overview) else { return false };
        f.name.read(cx).text() != space.name
            || f.description.read(cx).text() != space.description.clone().unwrap_or_default()
            || f.locale.read(cx).text() != space.locale.clone().unwrap_or_default()
            || f.notifications != default_of(space)
            || f.icon.is_some()
            || f.banner.is_some()
    }

    /// handleSaveOverview: the answer goes into the app at once (host.spaceSaved), the pictures picked with it.
    fn save_overview(&mut self, space: Space, cx: &mut Context<Self>) {
        if !self.overview_changed(&space, cx) {
            return;
        }
        let Some(f) = self.overview() else { return };
        if f.saving {
            return;
        }
        f.saving = true;
        let name = f.name.read(cx).text().trim().to_string();
        let description = f.description.read(cx).text().trim().to_string();
        let locale = f.locale.read(cx).text().trim().to_string();
        let notifications = (f.notifications != default_of(&space)).then_some(f.notifications);
        let (icon, banner) = (f.icon.clone(), f.banner.clone());
        let path = format!("/api/spaces/{}", space.id);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    use crate::api::Part;
                    let json = save_parts(&name, &description, &locale, notifications);
                    if icon.is_none() && banner.is_none() {
                        return crate::api::request("PATCH", &path, Some(&json), crate::api::ANSWER_MS);
                    }
                    let mut parts = vec![];
                    if let Some(n) = json["name"].as_str() {
                        parts.push(Part::Text("name".into(), n.into()));
                    }
                    for (key, value) in form_texts(&json) {
                        parts.push(Part::Text(key.into(), value));
                    }
                    let (banner_remove, icon_remove) = (matches!(banner, Some(Staged::Remove)), matches!(icon, Some(Staged::Remove)));
                    for (field, staged) in [("banner", banner), ("icon", icon)] {
                        if let Some(Staged::Picture { bytes, filename, content_type, .. }) = staged {
                            parts.push(Part::File { name: field.into(), filename, content_type, bytes });
                        }
                    }
                    if banner_remove {
                        parts.push(Part::Text("remove_banner".into(), "true".into()));
                    }
                    if icon_remove {
                        parts.push(Part::Text("remove_icon".into(), "true".into()));
                    }
                    if let Some(n) = notifications {
                        parts.push(Part::Text("default_notifications".into(), n.to_string()));
                    }
                    crate::api::send_form("PATCH", &path, &parts)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(f) = this.overview() {
                    f.saving = false;
                }
                match res {
                    Ok(saved) => {
                        if let Some(f) = this.overview() {
                            f.icon = None;
                            f.banner = None;
                        }
                        // The new name, icon and the rest show in the app at once.
                        crate::store::store(cx).update(cx, |s, cx| s.apply_local("SPACE_UPDATE", &saved, cx));
                        this.toast(t("space_overview_saved"), Kind::Success, cx);
                    }
                    Err(e) => this.toast(crate::api::api_error(&e, &t("space_overview_save_failed")), Kind::Error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// handleDeleteSpace: once the name typed is the Space's. It goes from the app at once, which says so.
    fn delete_space(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.space_settings.as_ref().map(|s| s.space_id.clone()) else { return };
        let Some(space) = self.space_of(&id, cx) else { return };
        let Some(f) = self.overview() else { return };
        if f.deleting || f.delete_confirm.read(cx).text().trim() != space.name.trim() {
            return;
        }
        f.deleting = true;
        f.delete_error = None;
        cx.notify();
        let name = space.name.clone();
        cx.spawn(async move |this, cx| {
            let path = format!("/api/spaces/{id}");
            let res = cx.background_spawn(async move { crate::api::request("DELETE", &path, None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(_) => {
                        this.space_settings = None;
                        // SPACE_DELETE follows; the Space goes at once, and with it its panes and its voice room.
                        crate::store::store(cx).update(cx, |s, cx| s.apply_local("SPACE_DELETE", &json!({ "id": id }), cx));
                        let said = if name.is_empty() { t("settings_space_deleted_unnamed") } else { tv("settings_space_deleted", &[("name", name.into())]) };
                        this.toast(said, Kind::Success, cx);
                    }
                    Err(e) => {
                        if let Some(f) = this.overview() {
                            f.deleting = false;
                            f.delete_error = Some(crate::api::api_error(&e, &t("space_delete_failed")));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// An image slot: the banner or the icon, as picked, marked to go, as saved, or none yet.
    fn image_slot(&mut self, banner: bool, saved: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let Some(f) = self.space_settings.as_ref().map(|s| &s.overview) else { return div().into_any_element() };
        let staged = if banner { f.banner.clone() } else { f.icon.clone() };
        let kind = if banner { "banner" } else { "icon" };
        let (w, h, r) = if banner { (240., 96., px(16.)) } else { (80., 80., px(22.)) };
        let group = SharedString::from(format!("ov-{kind}"));
        // Its tools show under the pointer, and while the keys put the focus in them (group-focus-within).
        let (focus, within) = ui::focus::keyed_within(SharedString::from(format!("ov-{kind}-focus")), window, cx);
        let scrim = crate::theme::mix_alpha(gpui::black(), 0.5);
        let set = move |this: &mut AppView, staged: Option<Staged>| {
            if let Some(f) = this.overview() {
                if banner {
                    f.banner = staged;
                } else {
                    f.icon = staged;
                }
            }
        };
        let edit = move |this: &mut AppView, cx: &mut Context<AppView>| this.open_crop(if banner { CropTarget::SpaceBanner } else { CropTarget::SpaceIcon }, cx);
        let tool = |id: String, icon: &'static str, ink: gpui::Hsla, tip: String, act: Rc<dyn Fn(&mut AppView, &mut Context<AppView>)>, cx: &mut Context<Self>| {
            let soft = crate::theme::mix_alpha(gpui::white(), 0.2);
            div()
                .id(SharedString::from(id))
                .p(px(6.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(move |s| s.bg(soft))
                .tooltip(ui::tooltip::tip(tip, None))
                .on_click(cx.listener(move |this, _, _, cx| {
                    act(this, cx);
                    cx.notify();
                }))
                .child(ui::lucide(icon, 16., ink))
                .focus_stop(px(6.), None)
        };
        let tools = |cx: &mut Context<Self>, second: (&'static str, String, Rc<dyn Fn(&mut AppView, &mut Context<AppView>)>)| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .bg(scrim)
                .opacity(0.)
                .group_hover(group.clone(), |s| s.opacity(1.))
                .when(within, |d| d.opacity(1.))
                .child(tool(format!("ov-{kind}-edit"), "pencil", gpui::white(), t("space_item_edit"), Rc::new(edit), cx))
                .child(tool(format!("ov-{kind}-second"), second.0, th.c.call_red_ink, second.1, second.2, cx))
        };
        let base = div().id(SharedString::from(format!("ov-{kind}-slot"))).group(group.clone()).relative().w(px(w)).h(px(h)).flex_none().rounded(r).overflow_hidden().bg(th.c.secondary_fill);
        match (staged, saved) {
            (Some(Staged::Picture { preview, .. }), _) => base
                .track_focus(&focus)
                .child(crate::ui::picture::picture_bytes(preview, w, h, ObjectFit::Cover).w(px(w)).h(px(h)))
                .child(tools(cx, ("x", t("space_overview_image_discard"), Rc::new(move |this, _| set(this, None)))))
                .into_any_element(),
            (Some(Staged::Remove), _) => base
                .track_focus(&focus)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .text_color(th.c.ink2)
                .child(if banner { div().child(t("space_overview_banner_none")).into_any_element() } else { ui::lucide("x", 20., th.c.ink2).into_any_element() })
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(scrim)
                        .opacity(0.)
                        .group_hover(group.clone(), |s| s.opacity(1.))
                        .when(within, |d| d.opacity(1.))
                        .child(
                            div()
                                .id(SharedString::from(format!("ov-{kind}-undo")))
                                .cursor_pointer()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(gpui::white())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    set(this, None);
                                    cx.notify();
                                }))
                                .child(t("space_overview_image_undo"))
                                .focus_stop(px(0.), None),
                        ),
                )
                .into_any_element(),
            (None, Some(src)) => base
                .track_focus(&focus)
                .child(crate::ui::picture::picture(src, w, h, ObjectFit::Cover).w(px(w)).h(px(h)))
                .child(tools(cx, ("trash-2", t("space_overview_image_remove"), Rc::new(move |this, _| set(this, Some(Staged::Remove))))))
                .into_any_element(),
            (None, None) => {
                let strong = th.c.hover_strong;
                base.flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(strong))
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(th.c.accent_text)
                    .tooltip(ui::tooltip::tip(if banner { t("space_overview_banner_set") } else { t("space_overview_icon_set") }, None))
                    .on_click(cx.listener(move |this, _, _, cx| edit(this, cx)))
                    .child(ui::lucide("plus", if banner { 16. } else { 20. }, th.c.accent_text))
                    .when(banner, |d| d.child(t("space_overview_banner_set")))
                    // Its ring is clipped away, as the source's button's is by the slot round it.
                    .focus_stop(r, None)
                    .into_any_element()
            }
        }
    }

    pub(crate) fn overview_section(&mut self, space: &Space, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let mut out = vec![];
        // Banner and icon.
        let banner = self.image_slot(true, crate::common::avatar_url(space.banner.as_deref()), window, cx);
        let icon = self.image_slot(false, crate::common::avatar_url(space.icon.as_deref()), window, cx);
        let images = div()
            .flex()
            .flex_wrap()
            .items_end()
            .gap(px(20.))
            .child(div().child(recipes::label(t("space_overview_banner"), cx)).child(banner))
            .child(div().child(recipes::label(t("space_overview_icon"), cx)).child(icon))
            .child(div().w_full().text_size(px(12.)).text_color(th.c.ink2).child(tv("space_overview_id", &[("id", space.id.clone().into())])));
        out.push(recipes::group(Some(t("space_overview_images")), None, true, vec![images.into_any_element()], cx));

        let Some(f) = self.space_settings.as_ref().map(|s| &s.overview) else { return out };
        // About: the name, the description, the locale.
        let focused = f.description.read(cx).is_focused(window);
        let handle = gpui::Focusable::focus_handle(f.description.read(cx), cx);
        // FIELD_AREA with rows=3, as the source measures 112 px tall: its hairline a border inside its box, its fill within
        // it and its padding 1 px less; focused, the accent's border inside a 3 px tint, round the border (#800).
        let area = div()
            .relative()
            .w_full()
            .min_h(px(112.))
            .px(px(13.))
            .py(px(9.))
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(if focused { th.c.accent } else { th.c.line })
            .child(ui::padding_fill(th.c.card, radius::CONTROL - px(1.)))
            .when(focused, |d| d.child(ui::ring(3., th.c.accent_tint, radius::CONTROL).inset(px(-4.))))
            .font_family(faces::SANS)
            .text_size(px(14.5))
            .line_height(relative(1.5))
            .text_color(th.c.ink)
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, _| window.focus(&handle))
            .child(f.description.clone());
        let about = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().child(recipes::label(t("space_overview_name"), cx)).child(ui::field(&f.name, true, false, None, window, cx)))
            .child(div().child(recipes::label(t("space_overview_description"), cx)).child(area))
            .child(div().child(recipes::label(t("space_overview_locale"), cx)).child(ui::field(&f.locale, true, false, None, window, cx)));
        out.push(recipes::group(Some(t("space_overview_about")), None, true, vec![about.into_any_element()], cx));

        // What new members are notified of.
        let chosen = if f.notifications == 0 { t("space_overview_notifications_all") } else { t("space_overview_notifications_mentions") };
        let field = ui::select::select_field("ov-default-notifications", chosen, f.notifications_field.clone(), false, cx.listener(|this, _, _, cx| {
            if let Some(f) = this.overview() {
                f.notifications_open = !f.notifications_open;
            }
            cx.notify();
        }), cx).w(px(157.));
        let row = recipes::row(None, t("space_overview_notifications"), Some(t("space_overview_notifications_line")), false, vec![field.into_any_element()], cx);
        out.push(recipes::group(Some(t("space_overview_new_members")), None, false, vec![row], cx));

        // Save, once anything changed.
        if self.overview_changed(space, cx) {
            let saving = self.space_settings.as_ref().is_some_and(|s| s.overview.saving);
            let sp = space.clone();
            let mut save = ui::button("ov-save", if saving { t("space_saving") } else { t("space_overview_save") }, Variant::Primary, Size::Md, saving, cx);
            if !saving {
                save = save.on_click(cx.listener(move |this, _, _, cx| this.save_overview(sp.clone(), cx)));
            }
            out.push(div().flex().child(save).into_any_element());
        }

        // Delete: the owner's alone, confirmed by typing the Space's name.
        let me = crate::store::store(cx).read(cx).state.me().map(str::to_string).unwrap_or_default();
        if me == space.owner_id {
            let Some(f) = self.space_settings.as_ref().map(|s| &s.overview) else { return out };
            let mut body = div()
                .child(div().text_size(px(14.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.danger).child(t("space_delete_heading")))
                .child(div().mt(px(2.)).text_size(px(13.)).text_color(th.c.ink2).child(t("space_delete_note")));
            if !f.confirming_delete {
                body = body.child(div().mt(px(12.)).flex().child(ui::button("ov-delete-start", t("space_delete_button"), Variant::Danger, Size::Sm, false, cx).on_click(cx.listener(|this, _, window, cx| {
                    if let Some(f) = this.overview() {
                        f.confirming_delete = true;
                        let handle = gpui::Focusable::focus_handle(f.delete_confirm.read(cx), cx);
                        window.focus(&handle);
                    }
                    cx.notify();
                }))));
            } else {
                let matches = f.delete_confirm.read(cx).text().trim() == space.name.trim();
                let deleting = f.deleting;
                let prompt = tv("space_delete_type_name", &[("name", space.name.clone().into())]);
                let mut confirm = ui::button("ov-delete", if deleting { t("space_delete_deleting") } else { t("space_delete_button") }, Variant::Danger, Size::Md, !matches || deleting, cx);
                if matches && !deleting {
                    confirm = confirm.on_click(cx.listener(|this, _, _, cx| this.delete_space(cx)));
                }
                let mut cancel = ui::button("ov-delete-cancel", t("space_cancel"), Variant::Quiet, Size::Md, deleting, cx);
                if !deleting {
                    cancel = cancel.on_click(cx.listener(|this, _, _, cx| {
                        if let Some(f) = this.overview() {
                            f.confirming_delete = false;
                            f.delete_error = None;
                            f.delete_confirm.update(cx, |i, cx| i.set_text("", cx));
                        }
                        cx.notify();
                    }));
                }
                body = body
                    .child(div().mt(px(12.)).mb(px(6.)).text_size(px(13.)).text_color(th.c.ink).child(recipes::rich_text(&prompt, FontWeight::SEMIBOLD, None)))
                    .child(ui::field(&f.delete_confirm, true, false, None, window, cx))
                    .children(f.delete_error.clone().map(|e| div().mt(px(8.)).text_size(px(14.)).text_color(th.c.danger).child(e)))
                    .child(div().mt(px(12.)).flex().gap(px(8.)).child(confirm).child(cancel));
            }
            // SettingsGroup plain with the danger's line at 40%: a border 1 px outside the card's box (-m-px), its corners
            // 1 px rounder and its fill inside the line (#800).
            out.push(
                recipes::card(cx)
                    .m(px(-1.))
                    .rounded(radius::CARD + px(1.))
                    .p(px(20.))
                    .border_1()
                    .border_color(crate::theme::mix_alpha(th.c.danger, 0.4))
                    .bg(gpui::transparent_black())
                    .child(ui::padding_fill(th.c.card, radius::CARD))
                    .child(body)
                    .into_any_element(),
            );
        }
        out
    }

    /// The default notifications' list, under its field: every message, or only mentions.
    pub(crate) fn default_notifications_menu(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.space_settings.as_ref().map(|s| &s.overview).filter(|f| f.notifications_open)?;
        let th = theme(cx).clone();
        let chosen = f.notifications;
        let options = [(0u8, t("space_overview_notifications_all")), (1u8, t("space_overview_notifications_mentions"))]
            .into_iter()
            .map(|(value, label)| {
                let tint = th.c.accent_tint;
                let row = div()
                    .id(SharedString::from(format!("ov-notif-{value}")))
                    .min_h(px(32.))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .py(px(6.))
                    .px(px(10.))
                    .rounded(radius::TILE)
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(th.c.ink)
                    .cursor_pointer()
                    .child(div().min_w_0().flex_1().truncate().child(label.clone()))
                    .when(value == chosen, |d| d.child(ui::lucide("check", 15., th.c.accent_text)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(f) = this.overview() {
                            f.notifications = value;
                            f.notifications_open = false;
                        }
                        cx.notify();
                    }));
                // A select's option, which its list opens on while it's the chosen one.
                ui::menu::entry(row, label, tint).chosen(value == chosen).into_any_element()
            })
            .collect();
        let view = cx.entity().downgrade();
        Some(ui::select::select_menu(f.notifications_field.get(), options, None, None, move |_, cx| {
            let _ = view.update(cx, |this, cx| {
                if let Some(f) = this.overview() {
                    f.notifications_open = false;
                }
                cx.notify();
            });
        }, cx))
    }
}

/// The description and the locale in the form a save with a new image sends: a cleared one goes empty, which the API
/// clears as it does a JSON null (desktop#698, api#448); one the body leaves out stays out, which the API keeps.
fn form_texts(json: &Value) -> Vec<(&'static str, String)> {
    ["description", "locale"]
        .into_iter()
        .filter_map(|key| json.get(key).map(|v| (key, v.as_str().unwrap_or_default().to_string())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_description_or_locale_is_cleared() {
        let body = save_parts("Club", "", "", None);
        assert_eq!(body, json!({ "name": "Club", "description": null, "locale": null }));
    }

    #[test]
    fn a_form_sends_a_cleared_description_or_locale_empty() {
        let texts = form_texts(&save_parts("Club", "", "", None));
        assert_eq!(texts, vec![("description", String::new()), ("locale", String::new())]);
        let texts = form_texts(&save_parts("Club", "About", "en", None));
        assert_eq!(texts, vec![("description", "About".to_string()), ("locale", "en".to_string())]);
        assert!(form_texts(&json!({ "name": "Club" })).is_empty());
    }

    #[test]
    fn the_default_goes_only_when_changed() {
        assert!(save_parts("Club", "About", "en", None).get("default_notifications").is_none());
        assert_eq!(save_parts("Club", "About", "en", Some(0))["default_notifications"], 0);
        // An empty name keeps the Space's.
        assert!(save_parts("", "About", "en", None).get("name").is_none());
    }
}
