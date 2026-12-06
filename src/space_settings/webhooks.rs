//! Webhooks.svelte: the webhooks of a Space's text rooms, for whoever may manage them (Manage Webhooks, which the API
//! checks with ViewChannels in each room). A Space's settings show every text room's the user can view
//! (webhookRooms); with several rooms a new one is made in the room picked, and each says where it posts. A new one
//! takes a name and an optional avatar (cropped to 256 px), and shows its token once with its URLs; each is renamed
//! (with its avatar) in place, its token reset, or deleted, each after asking.
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, AppContext, Bounds, ClipboardItem, Context, Entity, FontWeight, Hsla, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, px,
};
use serde::Deserialize;
use serde_json::Value;

use crate::i18n::{t, tv};
use crate::model::{GatewayRoom, ROOM_TEXT, Space};
use crate::settings::account::Staged;
use crate::settings::image_crop::CropTarget;
use crate::settings::recipes::{self, Tone};
use crate::shell::AppView;
use crate::theme::{Palette, faces, radius, theme};
use crate::ui::{self, LitHover, Size, Variant, focus::FocusStop, text_input::{InputEvent, TextInput}, toast::Kind};

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Webhook {
    pub id: String,
    pub room_id: String,
    pub username: String,
    pub avatar: Option<String>,
    pub created_at: String,
}

/// webhookRooms: the text rooms the user can view, by position then ID.
pub fn webhook_rooms(space: &Space) -> Vec<GatewayRoom> {
    let mut rooms: Vec<GatewayRoom> = space.rooms.iter().filter(|r| r.kind == ROOM_TEXT && crate::permissions::can_view_room(space, r)).cloned().collect();
    rooms.sort_by(|a, b| a.position.cmp(&b.position).then_with(|| a.id.cmp(&b.id)));
    rooms
}

/// webhookUrls: the URL that posts as it, and the same with /github for a GitHub repository's webhook.
pub fn webhook_urls(host: &str, id: &str, token: &str) -> (String, String) {
    let url = format!("{host}/api/webhooks/{id}/{token}");
    let github = format!("{url}/github");
    (url, github)
}

/// A webhook's Reset token, an icon button whose glyph turns to the warning colour under the pointer
/// (`hover:text-duvet-warn!`): its glyph at rest, then its fill and its glyph under the pointer.
fn reset_token_inks(c: &Palette) -> (Hsla, Hsla, Hsla) {
    let (ink, fill, _) = ui::icon_button_inks(false, None, c);
    (ink, fill, c.warn)
}

pub struct WebhooksForm {
    /// None while loading; the lists of every room, together, by name.
    pub hooks: Option<Vec<Webhook>>,
    pub failed: bool,
    pub load: u64,
    pub new_name: Entity<TextInput>,
    pub new_room: String,
    pub room_open: bool,
    pub room_field: Rc<Cell<Bounds<Pixels>>>,
    pub new_avatar: Option<Staged>,
    pub creating: bool,
    /// The token shown once, with its webhook.
    pub created: Option<(String, String)>,
    /// The one being edited: its ID, its name's field, and its avatar (picked, removed, or as it was).
    pub editing: Option<(String, Entity<TextInput>, Option<Staged>)>,
}

impl WebhooksForm {
    pub fn new(cx: &mut Context<AppView>) -> Self {
        let new_name = cx.new(|cx| TextInput::new(cx, t("room_webhook_username_placeholder")));
        cx.subscribe(&new_name, |_, _, _: &InputEvent, cx| cx.notify()).detach();
        WebhooksForm { hooks: None, failed: false, load: 0, new_name, new_room: String::new(), room_open: false, room_field: Default::default(), new_avatar: None, creating: false, created: None, editing: None }
    }
}

/// Which screen holds the list: a Space's settings, or a room's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    Space,
    Room,
}

impl AppView {
    pub(crate) fn hooks_form(&mut self, holder: Holder) -> Option<&mut WebhooksForm> {
        match holder {
            Holder::Space => self.space_settings.as_mut().map(|s| &mut s.webhooks),
            Holder::Room => self.room_settings.as_mut().map(|s| &mut s.webhooks),
        }
    }

    /// loadWebhooks: each room's list, all together, by name; only the latest load's answer shows.
    pub(crate) fn load_webhooks(&mut self, holder: Holder, space: &str, rooms: Vec<String>, cx: &mut Context<Self>) {
        let Some(f) = self.hooks_form(holder) else { return };
        f.load += 1;
        let load = f.load;
        f.hooks = None;
        let space = space.to_string();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    let mut all = vec![];
                    for room in rooms {
                        all.extend(crate::api::get::<Vec<Webhook>>(&format!("/api/spaces/{space}/rooms/{room}/webhooks"))?);
                    }
                    all.sort_by_key(|w| w.username.to_lowercase());
                    Ok::<_, anyhow::Error>(all)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(f) = this.hooks_form(holder).filter(|f| f.load == load) else { return };
                match res {
                    Ok(list) => {
                        f.hooks = Some(list);
                        f.failed = false;
                    }
                    Err(e) => {
                        f.hooks = Some(vec![]);
                        f.failed = true;
                        this.toast(crate::api::api_error(&e, &t("room_webhooks_load_failed")), Kind::Error, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reload_webhooks(&mut self, holder: Holder, space: &Space, cx: &mut Context<Self>) {
        // A room's settings list its own webhooks alone.
        let rooms = match holder {
            Holder::Space => webhook_rooms(space).into_iter().map(|r| r.id).collect(),
            Holder::Room => self.room_settings.iter().map(|s| s.room_id.clone()).collect(),
        };
        self.load_webhooks(holder, &space.id, rooms, cx);
    }

    fn create_webhook(&mut self, holder: Holder, space: &Space, room: String, cx: &mut Context<Self>) {
        let Some(f) = self.hooks_form(holder) else { return };
        let name = f.new_name.read(cx).text().trim().to_string();
        if name.is_empty() || room.is_empty() || f.creating {
            return;
        }
        f.creating = true;
        f.created = None;
        let avatar = f.new_avatar.clone();
        let path = format!("/api/spaces/{}/rooms/{room}/webhooks", space.id);
        let sp = space.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    use crate::api::Part;
                    let mut parts = vec![Part::Text("username".into(), name)];
                    if let Some(Staged::Picture { bytes, filename, content_type, .. }) = avatar {
                        parts.push(Part::File { name: "avatar".into(), filename, content_type, bytes });
                    }
                    crate::api::send_form("POST", &path, &parts)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(f) = this.hooks_form(holder) {
                    f.creating = false;
                }
                match res {
                    Ok(v) => {
                        if let Some(f) = this.hooks_form(holder) {
                            let (token, id) = (v["token"].as_str().unwrap_or("").to_string(), v["webhook"]["id"].as_str().unwrap_or("").to_string());
                            f.created = Some((id, token));
                            f.new_name.update(cx, |i, cx| i.set_text("", cx));
                            f.new_avatar = None;
                        }
                        this.reload_webhooks(holder, &sp, cx);
                    }
                    Err(e) => this.toast(crate::api::api_error(&e, &t("room_webhook_create_failed")), Kind::Error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn update_webhook(&mut self, holder: Holder, space: &Space, hook: &Webhook, cx: &mut Context<Self>) {
        let Some(f) = self.hooks_form(holder) else { return };
        let Some((_, input, avatar)) = f.editing.clone() else { return };
        let name = input.read(cx).text().trim().to_string();
        if name.is_empty() {
            return;
        }
        let path = format!("/api/spaces/{}/rooms/{}/webhooks/{}", space.id, hook.room_id, hook.id);
        let sp = space.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    use crate::api::Part;
                    let mut parts = vec![Part::Text("username".into(), name)];
                    match avatar {
                        Some(Staged::Picture { bytes, filename, content_type, .. }) => parts.push(Part::File { name: "avatar".into(), filename, content_type, bytes }),
                        Some(Staged::Remove) => parts.push(Part::Text("remove_avatar".into(), "true".into())),
                        None => {}
                    }
                    crate::api::send_form("PATCH", &path, &parts)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(_) => {
                        if let Some(f) = this.hooks_form(holder) {
                            f.editing = None;
                        }
                        this.reload_webhooks(holder, &sp, cx);
                    }
                    Err(e) => this.toast(crate::api::api_error(&e, &t("room_webhook_update_failed")), Kind::Error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn delete_webhook(&mut self, holder: Holder, space: &Space, hook: &Webhook, cx: &mut Context<Self>) {
        let path = format!("/api/spaces/{}/rooms/{}/webhooks/{}", space.id, hook.room_id, hook.id);
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || crate::api::request("DELETE", &path, None, crate::api::ANSWER_MS).map(|_| None).map_err(|e| crate::api::api_error(&e, &t("room_webhook_delete"))));
        self.confirm_action(tv("room_webhook_delete_confirm", &[("name", hook.username.clone().into())]), t("room_webhook_delete"), t("room_webhook_delete_busy"), run, cx);
        let sp = space.clone();
        if let Some(c) = self.confirm.as_mut() {
            c.then = Some(Rc::new(move |this, _, cx| this.reload_webhooks(holder, &sp, cx)));
        }
    }

    fn reset_webhook_token(&mut self, holder: Holder, space: &Space, hook: &Webhook, cx: &mut Context<Self>) {
        let path = format!("/api/spaces/{}/rooms/{}/webhooks/{}/reset-token", space.id, hook.room_id, hook.id);
        let token = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
        let slot = token.clone();
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || match crate::api::request("POST", &path, None, crate::api::ANSWER_MS) {
            Ok(v) => {
                if let Ok(mut s) = slot.lock() {
                    *s = v["token"].as_str().map(str::to_string);
                }
                Ok(Some((t("room_webhook_token_reset_done"), Kind::Success)))
            }
            Err(e) => Ok(Some((crate::api::api_error(&e, &t("room_webhook_reset_token_failed")), Kind::Error))),
        });
        self.confirm_action(t("room_webhook_reset_token_confirm"), t("room_webhook_reset_token"), t("room_webhook_reset_token_busy"), run, cx);
        let id = hook.id.clone();
        if let Some(c) = self.confirm.as_mut() {
            c.then = Some(Rc::new(move |this, _, _| {
                if let (Some(tok), Some(f)) = (token.lock().ok().and_then(|mut t| t.take()), this.hooks_form(holder)) {
                    f.created = Some((id.clone(), tok));
                }
            }));
        }
    }

    fn start_webhook_edit(&mut self, holder: Holder, hook: &Webhook, window: &mut Window, cx: &mut Context<Self>) {
        let name = hook.username.clone();
        let input = cx.new(|cx| {
            let mut i = TextInput::new(cx, t("room_webhook_name_label"));
            i.set_text(name, cx);
            i
        });
        let (h, sid) = (hook.clone(), self.space_settings.as_ref().map(|s| s.space_id.clone()).unwrap_or_default());
        cx.subscribe(&input, move |this, _, ev: &InputEvent, cx| {
            if let InputEvent::Submitted = ev {
                if let Some(space) = this.space_of(&sid, cx) {
                    this.update_webhook(holder, &space, &h, cx);
                }
            }
            cx.notify();
        })
        .detach();
        let handle = gpui::Focusable::focus_handle(input.read(cx), cx);
        window.focus(&handle);
        if let Some(f) = self.hooks_form(holder) {
            f.editing = Some((hook.id.clone(), input, None));
        }
        cx.notify();
    }

    /// avatarSlot: the picture (picked, or as it is) with Change and Remove on hover, or the webhook mark.
    #[allow(clippy::too_many_arguments)]
    fn webhook_avatar_slot(&mut self, id: &str, size: f32, picked: Option<AnyElement>, pick: Rc<dyn Fn(&mut AppView, &mut Context<AppView>)>, remove: Rc<dyn Fn(&mut AppView, &mut Context<AppView>)>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let group = SharedString::from(format!("{id}-g"));
        let has = picked.is_some();
        let scrim = crate::theme::mix_alpha(gpui::black(), 0.5);
        let soft = crate::theme::mix_alpha(gpui::white(), 0.2);
        let tool = |key: &str, icon: &'static str, ink: gpui::Hsla, tip: String, act: Rc<dyn Fn(&mut AppView, &mut Context<AppView>)>, cx: &mut Context<Self>| {
            div()
                .id(SharedString::from(format!("{id}-{key}")))
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .cursor_pointer()
                .hover(move |s| s.bg(soft))
                .tooltip(ui::tooltip::tip(tip, None))
                .on_click(cx.listener(move |this, _, _, cx| {
                    act(this, cx);
                    cx.notify();
                }))
                .child(ui::lucide(icon, 12., ink))
                .focus_stop(px(6.), None)
        };
        // Its tools show under the pointer, and while the keys put the focus in them (group-focus-within).
        let (focus, within) = ui::focus::keyed_within(SharedString::from(format!("{id}-focus")), window, cx);
        div()
            .id(SharedString::from(id.to_string()))
            .group(group.clone())
            .track_focus(&focus)
            .relative()
            .flex_none()
            .size(px(size))
            .rounded(px(size * 0.28))
            .overflow_hidden()
            .bg(th.c.secondary_fill)
            .child(match picked {
                Some(pic) => pic,
                None => div().size_full().flex().items_center().justify_center().child(ui::lucide("link-2", size / 2., th.c.ink2)).into_any_element(),
            })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .bg(scrim)
                    .opacity(0.)
                    .group_hover(group, |s| s.opacity(1.))
                    .when(within, |d| d.opacity(1.))
                    .child(tool("pick", "camera", gpui::white(), t("room_webhook_avatar_change"), pick, cx))
                    .when(has, |d| d.child(tool("remove", "trash-2", th.c.call_red_ink, t("room_webhook_avatar_remove"), remove, cx))),
            )
            .into_any_element()
    }

    pub(crate) fn webhooks_view(&mut self, holder: Holder, space: &Space, rooms: &[GatewayRoom], window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let several = rooms.len() > 1;
        let Some(f) = self.hooks_form(holder) else { return vec![] };
        // The room a new one goes to: the first until another is picked, and again if the one picked goes.
        if !rooms.iter().any(|r| r.id == f.new_room) {
            f.new_room = rooms.first().map(|r| r.id.clone()).unwrap_or_default();
        }
        let Some(hooks) = f.hooks.clone() else {
            return vec![div().px(px(6.)).text_size(px(14.)).text_color(th.c.ink2).child(t("room_webhooks_loading")).into_any_element()];
        };
        let mut out = vec![];
        // Create new webhook.
        if !rooms.is_empty() {
            let Some(f) = self.hooks_form(holder) else { return out };
            let (name, typed, creating, new_room) = (f.new_name.clone(), !f.new_name.read(cx).text().trim().is_empty(), f.creating, f.new_room.clone());
            let preview = match &f.new_avatar {
                Some(Staged::Picture { preview, .. }) => Some(crate::ui::picture::picture_bytes(preview.clone(), 56., 56., ObjectFit::Cover).size(px(56.)).into_any_element()),
                _ => None,
            };
            let room_field = f.room_field.clone();
            let avatar = self.webhook_avatar_slot(
                "hook-new-avatar",
                56.,
                preview,
                Rc::new(move |this, cx| this.open_crop(CropTarget::WebhookNew, cx)),
                Rc::new(move |this, _| {
                    if let Some(f) = this.hooks_form(holder) {
                        f.new_avatar = None;
                    }
                }),
                window,
                cx,
            );
            let sp = space.clone();
            let mut create = ui::button("hook-create", if creating { t("room_webhook_creating") } else { t("room_webhook_create") }, Variant::Primary, Size::Md, creating || !typed, cx).flex_row_reverse().child(ui::lucide("plus", 15., th.c.on_accent));
            if typed && !creating {
                create = create.on_click(cx.listener(move |this, _, _, cx| {
                    let room = this.hooks_form(holder).map(|f| f.new_room.clone()).unwrap_or_default();
                    this.create_webhook(holder, &sp, room, cx);
                }));
            }
            let mut form = div().flex().flex_col().gap(px(12.)).child(div().child(recipes::label(t("room_webhook_username_label"), cx)).child(ui::field(&name, true, false, None, window, cx)));
            if several {
                let label = rooms.iter().find(|r| r.id == new_room).map(|r| format!("#{}", r.name)).unwrap_or_default();
                form = form.child(div().child(recipes::label(t("room_webhook_room_label"), cx)).child(ui::select::select_field("hook-room", label, room_field, false, cx.listener(move |this, _, _, cx| {
                    if let Some(f) = this.hooks_form(holder) {
                        f.room_open = !f.room_open;
                    }
                    cx.notify();
                }), cx).w_full().h(px(38.))));
            }
            form = form
                .child(div().child(recipes::label(t("room_webhook_avatar_label"), cx)).child(div().flex().items_center().gap(px(12.)).child(avatar).child(div().text_size(px(12.)).text_color(th.c.ink2).child(t("room_webhook_avatar_hint")))))
                .child(div().flex().child(create));
            let note = if several { t("room_webhooks_note_any_room") } else { tv("room_webhooks_note", &[("room", rooms[0].name.clone().into())]) };
            out.push(recipes::group(Some(t("room_webhook_create_title")), Some(note), true, vec![form.into_any_element()], cx));
        }
        // The token, shown once.
        let Some(f) = self.hooks_form(holder) else { return out };
        if let Some((id, token)) = f.created.clone() {
            let (url, github) = webhook_urls(&crate::common::host_url(), &id, &token);
            let (c, _) = recipes::callout(Tone::Warn, cx);
            let (u1, u2) = (url.clone(), github.clone());
            out.push(
                c.flex_col()
                    .gap(px(8.))
                    .overflow_hidden()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(t("room_webhook_token_title")))
                    .child(div().truncate().rounded(px(6.)).px(px(12.)).py(px(8.)).bg(th.c.code_bg).font_family(faces::MONO).text_size(px(12.)).text_color(th.c.ink).child(token))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.))
                            .child(ui::button("hook-copy-url", t("room_webhook_copy_url"), Variant::Secondary, Size::Sm, false, cx).flex_row_reverse().child(ui::lucide("copy", 13., th.c.accent_text)).tooltip(ui::tooltip::tip(t("room_webhook_copy_url_tooltip"), None)).on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(u1.clone()));
                                this.toast(t("room_webhook_url_copied"), Kind::Success, cx);
                            })))
                            .child(ui::button("hook-copy-github", t("room_webhook_copy_github_url"), Variant::Secondary, Size::Sm, false, cx).flex_row_reverse().child(ui::lucide("copy", 13., th.c.accent_text)).tooltip(ui::tooltip::tip(t("room_webhook_copy_github_url_tooltip"), None)).on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(u2.clone()));
                                this.toast(t("room_webhook_github_url_copied"), Kind::Success, cx);
                            }))),
                    )
                    .child(div().truncate().text_size(px(11.)).opacity(0.8).child(tv("room_webhook_url", &[("url", url.into())])))
                    .child(div().text_size(px(11.)).text_color(th.c.ink2).child(t("room_webhook_github_hint")))
                    .child(div().flex().child(ui::button("hook-dismiss", t("room_webhook_token_dismiss"), Variant::Quiet, Size::Sm, false, cx).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(f) = this.hooks_form(holder) {
                            f.created = None;
                        }
                        cx.notify();
                    }))))
                    .into_any_element(),
            );
        }
        // The list.
        let Some(f) = self.hooks_form(holder) else { return out };
        let (failed, editing) = (f.failed, f.editing.clone());
        if failed || hooks.is_empty() {
            let (main, hint) = if failed { (t("room_webhooks_load_failed_empty"), None) } else { (t("room_webhooks_empty"), Some(if rooms.is_empty() { t("room_webhooks_no_rooms") } else { t("room_webhooks_empty_hint") })) };
            out.push(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .py(px(48.))
                    .child(ui::lucide("link-2", 36., th.c.ink2))
                    .child(div().mt(px(12.)).text_size(px(14.)).text_color(th.c.ink2).child(main))
                    .children(hint.map(|h| div().mt(px(4.)).text_size(px(12.)).text_color(th.c.ink2).child(h)))
                    .into_any_element(),
            );
            return out;
        }
        let mut rows = vec![];
        for hook in &hooks {
            let group = SharedString::from(format!("hook-{}", hook.id));
            let mut row = div().id(group.clone()).group(group.clone()).min_h(px(52.)).flex().items_center().gap(px(12.)).px(px(14.)).py(px(8.));
            match editing.as_ref().filter(|(id, _, _)| *id == hook.id) {
                Some((_, input, staged)) => {
                    let shown = match staged {
                        Some(Staged::Picture { preview, .. }) => Some(crate::ui::picture::picture_bytes(preview.clone(), 40., 40., ObjectFit::Cover).size(px(40.)).into_any_element()),
                        Some(Staged::Remove) => None,
                        None => hook.avatar.as_deref().and_then(|a| crate::common::avatar_url(Some(a))).map(|u| crate::ui::picture::picture(u, 40., 40., ObjectFit::Cover).size(px(40.)).into_any_element()),
                    };
                    let slot = self.webhook_avatar_slot(
                        &format!("hook-edit-avatar-{}", hook.id),
                        40.,
                        shown,
                        Rc::new(move |this, cx| this.open_crop(CropTarget::WebhookEdit, cx)),
                        Rc::new(move |this, _| {
                            if let Some((_, _, a)) = this.hooks_form(holder).and_then(|f| f.editing.as_mut()) {
                                *a = Some(Staged::Remove);
                            }
                        }),
                        window,
                        cx,
                    );
                    let (sp, h) = (space.clone(), hook.clone());
                    row = row
                        .on_key_down(cx.listener(move |this, ev: &gpui::KeyDownEvent, _, cx| {
                            if ev.keystroke.key == "escape" {
                                if let Some(f) = this.hooks_form(holder) {
                                    f.editing = None;
                                }
                                cx.stop_propagation();
                                cx.notify();
                            }
                        }))
                        .child(slot)
                        .child(div().min_w_0().flex_1().child(ui::field(input, false, false, None, window, cx).h(px(32.))))
                        .child(ui::icon_button_in("hook-save", "check", Size::Md, false, false, Some(th.c.alive_text), cx.listener(move |this, _, _, cx| this.update_webhook(holder, &sp, &h, cx)), cx).tooltip(ui::tooltip::tip(t("room_webhook_save"), None)))
                        .child(ui::icon_button("hook-cancel", "x", Size::Md, false, false, cx.listener(move |this, _, _, cx| {
                            if let Some(f) = this.hooks_form(holder) {
                                f.editing = None;
                            }
                            cx.notify();
                        }), cx).tooltip(ui::tooltip::tip(t("room_webhook_cancel"), None)));
                }
                None => {
                    let pic: AnyElement = match hook.avatar.as_deref().and_then(|a| crate::common::avatar_url(Some(a))) {
                        Some(u) => crate::ui::picture::picture(u, 32., 32., ObjectFit::Cover).size(px(32.)).rounded(px(9.)).flex_none().into_any_element(),
                        None => div().size(px(32.)).flex_none().flex().items_center().justify_center().rounded(px(9.)).bg(th.c.secondary_fill).child(ui::lucide("link-2", 16., th.c.ink2)).into_any_element(),
                    };
                    let date = crate::i18n::format_date(&hook.created_at).unwrap_or_default();
                    let line = if several {
                        let place = rooms.iter().find(|r| r.id == hook.room_id);
                        let text = tv("room_webhook_details", &[("place", if place.is_some() { "room" } else { "gone" }.into()), ("room", place.map(|r| r.name.clone()).unwrap_or_default().into()), ("date", date.into())]);
                        crate::i18n::rich(&text).into_iter().map(|p| match p {
                            crate::i18n::Piece::Plain(s) => s,
                            crate::i18n::Piece::Tag(_, s) => format!("  {s}  "),
                        }).collect::<String>()
                    } else {
                        tv("room_webhook_created", &[("date", date.into())])
                    };
                    let (a, b, c, sp2, sp3) = (hook.clone(), hook.clone(), hook.clone(), space.clone(), space.clone());
                    let (ink, fill, warn) = reset_token_inks(&th.c);
                    // Its tools show under the pointer, and while the keys put the focus in them (group-focus-within).
                    let (focus, within) = ui::focus::keyed_within(SharedString::from(format!("hook-focus-{}", hook.id)), window, cx);
                    row = row
                        .track_focus(&focus)
                        .child(pic)
                        .child(div().min_w_0().flex_1().child(div().truncate().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(hook.username.clone())).child(div().truncate().text_size(px(12.)).text_color(th.c.ink2).child(line)))
                        .child(
                            div()
                                .flex()
                                .gap(px(4.))
                                .opacity(0.)
                                .group_hover(group, |s| s.opacity(1.))
                                .when(within, |d| d.opacity(1.))
                                .child(ui::icon_button(SharedString::from(format!("hook-rename-{}", hook.id)), "pencil", Size::Md, false, false, cx.listener(move |this, _, window, cx| this.start_webhook_edit(holder, &a, window, cx)), cx).tooltip(ui::tooltip::tip(t("room_webhook_rename"), None)))
                                .child(
                                    div()
                                        .id(SharedString::from(format!("hook-reset-{}", hook.id)))
                                        .size(px(30.))
                                        .flex()
                                        .flex_none()
                                        .items_center()
                                        .justify_center()
                                        .rounded(radius::TILE)
                                        .cursor_pointer()
                                        .lit_hover(move |s| s.bg(fill))
                                        .tooltip(ui::tooltip::tip(t("room_webhook_reset_token"), None))
                                        .on_click(cx.listener(move |this, _, _, cx| this.reset_webhook_token(holder, &sp2, &b, cx)))
                                        .child(ui::lit_lucide("link-2", 16., ink, warn))
                                        .focus_stop(radius::TILE, None),
                                )
                                .child(recipes::danger_icon_button(SharedString::from(format!("hook-del-{}", hook.id)), "trash-2", cx).tooltip(ui::tooltip::tip(t("room_webhook_delete"), None)).on_click(cx.listener(move |this, _, _, cx| this.delete_webhook(holder, &sp3, &c, cx)))),
                        );
                }
            }
            rows.push(row.into_any_element());
        }
        out.push(recipes::group(None, None, false, rows, cx));
        out
    }

    /// The room picker's list, under its field.
    pub(crate) fn webhook_room_menu(&mut self, holder: Holder, rooms: &[GatewayRoom], cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.hooks_form(holder).filter(|f| f.room_open)?;
        let (field, current) = (f.room_field.get(), f.new_room.clone());
        let th = theme(cx).clone();
        let options = rooms
            .iter()
            .map(|r| {
                let id = r.id.clone();
                let tint = th.c.accent_tint;
                let row = div()
                    .id(SharedString::from(format!("hook-room-{}", r.id)))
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
                    .child(div().min_w_0().flex_1().truncate().child(format!("#{}", r.name)))
                    .when(r.id == current, |d| d.child(ui::lucide("check", 15., th.c.accent_text)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(f) = this.hooks_form(holder) {
                            f.new_room = id.clone();
                            f.room_open = false;
                        }
                        cx.notify();
                    }));
                // A select's option, which its list opens on while it's the chosen one.
                ui::menu::entry(row, format!("#{}", r.name), tint).chosen(r.id == current).into_any_element()
            })
            .collect();
        let view = cx.entity().downgrade();
        Some(ui::select::select_menu(field, options, None, None, move |_, cx| {
            let _ = view.update(cx, |this, cx| {
                if let Some(f) = this.hooks_form(holder) {
                    f.room_open = false;
                }
                cx.notify();
            });
        }, cx))
    }
}

#[allow(unused_imports)]
use Value as _;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_webhook_has_two_urls() {
        let (url, github) = webhook_urls("https://api.duvet.chat", "w1", "tok");
        assert_eq!(url, "https://api.duvet.chat/api/webhooks/w1/tok");
        assert_eq!(github, "https://api.duvet.chat/api/webhooks/w1/tok/github");
    }

    /// A webhook's Reset token lights its glyph in the warning colour, on the hover's fill, as its
    /// `hover:text-duvet-warn!` has it; the second ink at rest, as any icon button (#306). The glyph is an `svg`, which
    /// a `.hover` never reaches: it lights as a `lit_part`.
    #[test]
    fn a_webhooks_reset_token_lights_in_the_warning_colour() {
        let c = crate::theme::Theme::new(crate::theme::Mode::Dark).c;
        assert_eq!(reset_token_inks(&c), (c.ink2, c.hover, c.warn));
        let file = include_str!("webhooks.rs").replace("\r\n", "\n");
        let code = &file[..file.find("#[cfg(test)]").unwrap()];
        let button = &code[code.find("\"hook-reset-{}\"").unwrap()..];
        let button = &button[..button.find("\"hook-del-{}\"").unwrap()];
        assert!(button.contains(".lit_hover(move |s| s.bg(fill))") && button.contains(".child(ui::lit_lucide(\"link-2\", 16., ink, warn))"), "{button}");
    }
}
