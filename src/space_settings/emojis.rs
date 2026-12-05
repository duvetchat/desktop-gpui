//! A Space's Emojis and Stickers (SpaceSettingsScreen.svelte's "emojis" and "stickers"): for whoever may manage them,
//! a new one's name and image (picked through the crop editor, 128 px square for an emoji, 320 for a sticker) and
//! Upload; then the list, each renamed in place or deleted after asking. Everyone else sees the list alone. Each list
//! loads as its section opens.
use std::collections::HashSet;

use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, StyledImage, Window, div, img, prelude::FluentBuilder, px,
};
use serde::Deserialize;

use crate::i18n::{t, tv};
use crate::model::Space;
use crate::permissions;
use crate::settings::account::Staged;
use crate::settings::image_crop::CropTarget;
use crate::settings::recipes;
use crate::shell::AppView;
use crate::theme::{radius, theme};
use crate::ui::{self, Size, Variant, focus::FocusStop, text_input::{InputEvent, TextInput}, toast::Kind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Emoji,
    Sticker,
}

impl ItemKind {
    fn path(self) -> &'static str {
        match self {
            ItemKind::Emoji => "emojis",
            ItemKind::Sticker => "stickers",
        }
    }

    fn key(self, emoji: &'static str, sticker: &'static str) -> &'static str {
        match self {
            ItemKind::Emoji => emoji,
            ItemKind::Sticker => sticker,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub attachment_id: String,
}

pub struct ItemsForm {
    pub items: Option<Vec<Item>>,
    pub new_name: Entity<TextInput>,
    pub file: Option<Staged>,
    pub uploading: bool,
    /// The one being renamed, by ID, with its name's field.
    pub editing: Option<(String, Entity<TextInput>)>,
    pub deleting: HashSet<String>,
}

impl ItemsForm {
    pub fn new(kind: ItemKind, cx: &mut Context<AppView>) -> Self {
        let placeholder = t(kind.key("space_emoji_name_placeholder", "space_sticker_name_placeholder"));
        let new_name = cx.new(|cx| TextInput::new(cx, placeholder));
        cx.subscribe(&new_name, |_, _, _: &InputEvent, cx| cx.notify()).detach();
        ItemsForm { items: None, new_name, file: None, uploading: false, editing: None, deleting: HashSet::new() }
    }
}

impl AppView {
    fn items_form(&mut self, kind: ItemKind) -> Option<&mut ItemsForm> {
        self.space_settings.as_mut().map(|s| match kind {
            ItemKind::Emoji => &mut s.emojis,
            ItemKind::Sticker => &mut s.stickers,
        })
    }

    /// loadEmojis, loadStickers.
    pub(crate) fn load_items(&mut self, space: &str, kind: ItemKind, cx: &mut Context<Self>) {
        if let Some(f) = self.items_form(kind) {
            f.items = None;
        }
        let path = format!("/api/spaces/{space}/{}", kind.path());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::get::<Vec<Item>>(&path) }).await;
            let _ = this.update(cx, |this, cx| {
                let list = match res {
                    Ok(l) => l,
                    Err(e) => {
                        this.toast(crate::api::api_error(&e, &t(kind.key("space_emojis_load_failed", "space_stickers_load_failed"))), Kind::Error, cx);
                        vec![]
                    }
                };
                if let Some(f) = this.items_form(kind) {
                    f.items = Some(list);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn upload_item(&mut self, space: &str, kind: ItemKind, cx: &mut Context<Self>) {
        let Some(f) = self.items_form(kind) else { return };
        let name = f.new_name.read(cx).text().trim().to_string();
        let Some(Staged::Picture { bytes, filename, content_type, .. }) = f.file.clone() else { return };
        if name.is_empty() || f.uploading {
            return;
        }
        f.uploading = true;
        let (path, sid) = (format!("/api/spaces/{space}/{}", kind.path()), space.to_string());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    use crate::api::Part;
                    crate::api::send_form("POST", &path, &[Part::Text("name".into(), name), Part::File { name: "file".into(), filename, content_type, bytes }])
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(f) = this.items_form(kind) {
                    f.uploading = false;
                }
                match res {
                    // Up and saved: what follows is the list read again.
                    Ok(_) => {
                        if let Some(f) = this.items_form(kind) {
                            f.new_name.update(cx, |i, cx| i.set_text("", cx));
                            f.file = None;
                        }
                        this.load_items(&sid, kind, cx);
                    }
                    Err(e) => this.toast(crate::api::api_error(&e, &t(kind.key("space_emoji_upload_failed", "space_sticker_upload_failed"))), Kind::Error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn rename_item(&mut self, space: &str, kind: ItemKind, cx: &mut Context<Self>) {
        let Some(f) = self.items_form(kind) else { return };
        let Some((id, input)) = f.editing.clone() else { return };
        let name = input.read(cx).text().trim().to_string();
        if name.is_empty() {
            return;
        }
        let (path, sid) = (format!("/api/spaces/{space}/{}/{id}", kind.path()), space.to_string());
        cx.spawn(async move |this, cx| {
            let body = serde_json::json!({ "name": name });
            let res = cx.background_spawn(async move { crate::api::request("PATCH", &path, Some(&body), crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(_) => {
                        if let Some(f) = this.items_form(kind) {
                            f.editing = None;
                        }
                        this.load_items(&sid, kind, cx);
                    }
                    Err(e) => this.toast(crate::api::api_error(&e, &t(kind.key("space_emoji_rename_failed", "space_sticker_rename_failed"))), Kind::Error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn delete_item(&mut self, space: &str, kind: ItemKind, item: &Item, cx: &mut Context<Self>) {
        let path = format!("/api/spaces/{space}/{}/{}", kind.path(), item.id);
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || crate::api::request("DELETE", &path, None, crate::api::ANSWER_MS).map(|_| None).map_err(|e| crate::api::api_error(&e, &t("space_item_delete"))));
        let question = tv(kind.key("space_emoji_delete_confirm", "space_sticker_delete_confirm"), &[("name", item.name.clone().into())]);
        self.confirm_action(question, t("space_item_delete"), t("space_item_delete_busy"), run, cx);
        let sid = space.to_string();
        if let Some(c) = self.confirm.as_mut() {
            c.then = Some(std::rc::Rc::new(move |this, _, cx| this.load_items(&sid, kind, cx)));
        }
    }

    fn start_rename(&mut self, kind: ItemKind, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        let label = t(kind.key("space_emoji_name", "space_sticker_name"));
        let name = item.name.clone();
        let input = cx.new(|cx| {
            let mut i = TextInput::new(cx, label);
            i.set_text(name, cx);
            i
        });
        let sid = self.space_settings.as_ref().map(|s| s.space_id.clone()).unwrap_or_default();
        cx.subscribe(&input, move |this, _, ev: &InputEvent, cx| {
            if let InputEvent::Submitted = ev {
                this.rename_item(&sid, kind, cx);
            }
            cx.notify();
        })
        .detach();
        let handle = gpui::Focusable::focus_handle(input.read(cx), cx);
        window.focus(&handle);
        if let Some(f) = self.items_form(kind) {
            f.editing = Some((item.id.clone(), input));
        }
        cx.notify();
    }

    pub(crate) fn items_section(&mut self, space: &Space, kind: ItemKind, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let can = permissions::has_space_permission(space, if kind == ItemKind::Emoji { permissions::flag::MANAGE_SPACE_EMOJIS } else { permissions::flag::MANAGE_SPACE_STICKERS });
        let Some(f) = self.space_settings.as_ref().map(|s| if kind == ItemKind::Emoji { &s.emojis } else { &s.stickers }) else { return vec![] };
        let Some(items) = f.items.clone() else {
            return vec![div().px(px(6.)).text_size(px(14.5)).text_color(th.c.ink2).child(t(kind.key("space_emojis_loading", "space_stickers_loading"))).into_any_element()];
        };
        let mut out = vec![];
        if can {
            let preview = match &f.file {
                Some(Staged::Picture { preview, .. }) => Some(preview.clone()),
                _ => None,
            };
            let typed = !f.new_name.read(cx).text().trim().is_empty();
            let ready = typed && preview.is_some() && !f.uploading;
            let strong = th.c.hover_strong;
            let choose = div()
                .id(SharedString::from(format!("{}-image", kind.path())))
                .size(px(44.))
                .flex()
                .items_center()
                .justify_center()
                // Rounded, not clipping: an element that clips what overflows it clips its own ring.
                .rounded(radius::ROW)
                .bg(th.c.secondary_fill)
                .cursor_pointer()
                .hover(move |s| s.bg(strong))
                .tooltip(ui::tooltip::tip(if preview.is_some() { t("space_upload_image_change") } else { t("space_upload_image_choose") }, None))
                .on_click(cx.listener(move |this, _, _, cx| this.open_crop(if kind == ItemKind::Emoji { CropTarget::Emoji } else { CropTarget::Sticker }, cx)))
                .child(match &preview {
                    Some(p) => img(gpui::ImageSource::Image(p.clone())).size(px(44.)).rounded(radius::ROW).object_fit(ObjectFit::Contain).into_any_element(),
                    None => ui::lucide("image-plus", 16., th.c.accent_text).into_any_element(),
                })
                .focus_stop(radius::ROW, None);
            let sid = space.id.clone();
            let mut upload = ui::button(SharedString::from(format!("{}-upload", kind.path())), if f.uploading { t("space_uploading") } else { t("space_upload") }, Variant::Primary, Size::Md, !ready, cx).h(px(44.)).flex_row_reverse().child(ui::lucide("upload", 15., th.c.on_accent));
            if ready {
                upload = upload.on_click(cx.listener(move |this, _, _, cx| this.upload_item(&sid, kind, cx)));
            }
            let form = div()
                .flex()
                .flex_wrap()
                .items_end()
                .gap(px(12.))
                .child(div().min_w(px(160.)).flex_1().child(recipes::label(t("space_upload_name"), cx)).child(ui::field(&f.new_name, true, false, None, window, cx)))
                .child(div().child(recipes::label(t("space_upload_image"), cx)).child(choose))
                .child(upload);
            out.push(recipes::group(Some(t(kind.key("space_emoji_upload_title", "space_sticker_upload_title"))), Some(t(kind.key("space_emoji_upload_note", "space_sticker_upload_note"))), true, vec![form.into_any_element()], cx));
        }
        let Some(f) = self.space_settings.as_ref().map(|s| if kind == ItemKind::Emoji { &s.emojis } else { &s.stickers }) else { return out };
        if items.is_empty() {
            out.push(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .py(px(48.))
                    .child(ui::lucide(if kind == ItemKind::Emoji { "smile" } else { "sticker" }, 36., th.c.ink2))
                    .child(div().mt(px(12.)).text_size(px(14.5)).text_color(th.c.ink2).child(t(kind.key("space_emojis_empty", "space_stickers_empty"))))
                    .when(can, |d| d.child(div().mt(px(4.)).text_size(px(13.)).text_color(th.c.ink2).child(t("space_upload_first"))))
                    .into_any_element(),
            );
            return out;
        }
        let (side, min_h) = if kind == ItemKind::Emoji { (32., 62.) } else { (48., 76.) };
        let editing = f.editing.clone();
        let deleting = f.deleting.clone();
        let rows: Vec<AnyElement> = items
            .iter()
            .map(|item| {
                let group = SharedString::from(format!("{}-row-{}", kind.path(), item.id));
                let src = format!("{}/attachments/{}", crate::common::host_url(), item.attachment_id);
                let pic = crate::ui::picture::picture(src, side, side, ObjectFit::Contain).size(px(side)).rounded(px(6.));
                let mut row = div().id(group.clone()).group(group.clone()).min_h(px(min_h)).flex().items_center().gap(px(12.)).px(px(16.)).py(px(12.)).child(pic);
                match editing.as_ref().filter(|(id, _)| *id == item.id) {
                    Some((_, input)) => {
                        let sid = space.id.clone();
                        // Escape in the field cancels the rename, and goes no further: the sheet stays.
                        row = row
                            .on_key_down(cx.listener(move |this, ev: &gpui::KeyDownEvent, _, cx| {
                                if ev.keystroke.key == "escape" {
                                    if let Some(f) = this.items_form(kind) {
                                        f.editing = None;
                                    }
                                    cx.stop_propagation();
                                    cx.notify();
                                }
                            }))
                            .child(div().min_w_0().flex_1().child(ui::field(input, false, false, None, window, cx).h(px(32.))))
                            .child(ui::icon_button_in(SharedString::from(format!("{}-save", kind.path())), "check", Size::Md, false, false, Some(th.c.alive_text), cx.listener(move |this, _, _, cx| this.rename_item(&sid, kind, cx)), cx).tooltip(ui::tooltip::tip(t("space_save"), None)))
                            .child(ui::icon_button(SharedString::from(format!("{}-cancel", kind.path())), "x", Size::Md, false, false, cx.listener(move |this, _, _, cx| {
                                if let Some(f) = this.items_form(kind) {
                                    f.editing = None;
                                }
                                cx.notify();
                            }), cx).tooltip(ui::tooltip::tip(t("space_cancel"), None)));
                    }
                    None => {
                        let label = if kind == ItemKind::Emoji { format!(":{}:", item.name) } else { item.name.clone() };
                        row = row.child(div().min_w_0().flex_1().truncate().text_size(px(14.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(label));
                        if can {
                            let (a, b, sid) = (item.clone(), item.clone(), space.id.clone());
                            let busy = deleting.contains(&item.id);
                            row = row.child(
                                div()
                                    .flex()
                                    .gap(px(4.))
                                    .opacity(0.)
                                    .group_hover(group, |s| s.opacity(1.))
                                    .child(ui::icon_button(SharedString::from(format!("{}-rename-{}", kind.path(), item.id)), "pencil", Size::Md, false, false, cx.listener(move |this, _, window, cx| this.start_rename(kind, &a, window, cx)), cx).tooltip(ui::tooltip::tip(t("space_item_rename"), None)))
                                    .child(recipes::danger_icon_button(SharedString::from(format!("{}-del-{}", kind.path(), item.id)), "trash-2", cx).skip(busy).when(busy, |d| d.opacity(0.45)).tooltip(ui::tooltip::tip(t("space_item_delete"), None)).when(!busy, |d| d.on_click(cx.listener(move |this, _, _, cx| this.delete_item(&sid, kind, &b, cx))))),
                            );
                        }
                    }
                }
                row.into_any_element()
            })
            .collect();
        out.push(recipes::group(None, None, false, rows, cx));
        out
    }
}
