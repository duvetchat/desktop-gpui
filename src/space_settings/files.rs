//! A Space's Storage and Attachments (SpaceSettingsScreen.svelte's "storage" and "attachments"), on the files' state and
//! actions Settings keeps for the user's (settings/files.rs and transfers.rs, their owner the Space): its buckets, with
//! the warning before adding one, each made active or not, its files moved, edited or deleted; and its files,
//! everywhere or in a bucket, picked there to move to another storage, downloaded or deleted. A transfer under way
//! shows on both.
use gpui::{
    AnyElement, Context, Entity, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::i18n::{t, tv};
use crate::model::Space;
use crate::permissions::{flag, has_space_permission};
use crate::settings::files::{Owner, UserAttachment, attachment_list, attachment_row_height, attachment_rows_height, attachment_rows_in, list_file_size, usage_bar, usage_percent};
use crate::settings::recipes::{self, Tone};
use crate::shell::AppView;
use crate::theme::{radius, theme};
use crate::ui::{self, Size, Variant, text_input::TextInput};

/// megabytes: bytes in MB to so many decimals, as the source's toFixed writes them.
pub fn megabytes(bytes: u64, digits: usize) -> String {
    format!("{:.*}", digits, bytes as f64 / 1024. / 1024.)
}

impl AppView {
    /// The bucket form (bucketForm), in the Space's words.
    fn space_bucket_form(&mut self, owner: &Owner, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let th = theme(cx).clone();
        let form = self.files_ref(owner)?.form.as_ref()?;
        let labelled = |key: &str, input: &Entity<TextInput>, window: &Window, cx: &gpui::App| div().min_w_0().flex_1().child(recipes::label(t(key), cx)).child(ui::field(input, true, false, None, window, cx));
        let pair = |a: gpui::Div, b: gpui::Div| div().flex().gap(px(12.)).child(a).child(b);
        let (path_style, saving, editing) = (form.path_style, form.saving, form.editing.is_some());
        let note = div().text_size(px(13.)).text_color(th.c.ink).child(recipes::rich_text(&t("space_bucket_path_style"), FontWeight::NORMAL, Some(th.c.ink2)));
        let mut save = ui::button("space-bucket-save", if saving { t("space_saving") } else if editing { t("space_bucket_update") } else { t("space_bucket_create") }, Variant::Primary, Size::Md, saving, cx);
        if !saving {
            let o = owner.clone();
            save = save.on_click(cx.listener(move |this, _, _, cx| this.save_bucket(&o, cx)));
        }
        let (o1, o2, o_box) = (owner.clone(), owner.clone(), owner.clone());
        let inside = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(pair(labelled("space_bucket_field_name", &form.name, window, cx), labelled("space_bucket_field_region", &form.region, window, cx)))
            .child(labelled("space_bucket_field_endpoint", &form.endpoint, window, cx))
            .child(labelled("space_bucket_field_bucket", &form.bucket_name, window, cx))
            .child(pair(labelled("space_bucket_field_access_key", &form.access_key, window, cx), labelled("space_bucket_field_secret_key", &form.secret_key, window, cx)))
            .child(
                div()
                    .id("space-bucket-path-style")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(form) = this.files_of(&o1).and_then(|f| f.form.as_mut()) {
                            form.path_style = !form.path_style;
                        }
                        cx.notify();
                    }))
                    .child(ui::checkbox("space-bucket-path-style-box", path_style, cx).on_click(ui::keyed_click(cx.listener(move |this, _, _, cx| {
                        if let Some(form) = this.files_of(&o_box).and_then(|f| f.form.as_mut()) {
                            form.path_style = !form.path_style;
                        }
                        cx.notify();
                    }))))
                    .child(note),
            )
            .child(pair(labelled("space_bucket_field_total_limit", &form.max_mb, window, cx), labelled("space_bucket_field_file_limit", &form.upload_mb, window, cx)))
            .child(div().text_size(px(13.)).text_color(th.c.ink2).child(t("space_bucket_limits_note")))
            .child(
                div()
                    .pt(px(4.))
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(ui::button("space-bucket-cancel", t("space_cancel"), Variant::Quiet, Size::Md, false, cx).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(f) = this.files_of(&o2) {
                            f.form = None;
                        }
                        cx.notify();
                    })))
                    .child(save),
            );
        Some(recipes::group(Some(if editing { t("space_bucket_form_edit") } else { t("space_bucket_form_new") }), None, true, vec![inside.into_any_element()], cx))
    }

    pub(crate) fn space_storage_section(&mut self, space: &Space, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        if !has_space_permission(space, flag::MANAGE_SPACE_BUCKETS) {
            return vec![div().px(px(6.)).text_size(px(14.5)).text_color(th.c.ink2).child(t("space_storage_no_permission")).into_any_element()];
        }
        let owner = Owner::Space(space.id.clone());
        let mut out: Vec<AnyElement> = self.transfer_card(&owner, cx).into_iter().collect();
        out.push(recipes::note(t("space_storage_note"), cx).into_any_element());
        let Some(f) = self.files_ref(&owner) else { return out };
        if !f.buckets_loading {
            let (c, ink) = recipes::callout(Tone::Warn, cx);
            let rich = |key: &str| div().child(recipes::rich_text(&t(key), FontWeight::BOLD, None));
            let bullet = |key: &str| div().flex().gap(px(6.)).child(div().flex_none().child("•")).child(rich(key));
            out.push(
                c.child(div().mt(px(2.)).child(ui::lucide("triangle-alert", 18., ink)))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(t("space_storage_warning_title")))
                            .child(rich("space_storage_warning_own"))
                            .child(div().pl(px(4.)).flex().flex_col().gap(px(2.)).child(bullet("space_storage_warning_read")).child(bullet("space_storage_warning_revoke")).child(bullet("space_storage_warning_logged"))),
                    )
                    .into_any_element(),
            );
        }
        if let Some(e) = &f.buckets_error {
            out.push(recipes::callout_text(Tone::Danger, e.clone(), cx).into_any_element());
        }
        if f.form.is_some() {
            out.extend(self.space_bucket_form(&owner, window, cx));
        } else {
            let o = owner.clone();
            out.push(
                div()
                    .flex()
                    .child(ui::button("space-bucket-add", t("space_bucket_add"), Variant::Secondary, Size::Md, false, cx).flex_row_reverse().child(ui::lucide("plus", 15., th.c.accent_text)).on_click(cx.listener(move |this, _, _, cx| this.open_bucket_form(&o, None, cx))))
                    .into_any_element(),
            );
        }
        let Some(f) = self.files_ref(&owner) else { return out };
        if f.buckets_loading {
            out.push(div().flex().flex_col().gap(px(8.)).children((0..3).map(|i| recipes::skeleton(SharedString::from(format!("space-bucket-sk-{i}")), 64., cx))).into_any_element());
            return out;
        }
        if f.buckets.is_empty() {
            out.push(
                div()
                    .py(px(48.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .text_color(th.c.ink2)
                    .child(div().mb(px(12.)).child(ui::lucide("database", 36., th.c.ink2)))
                    .child(div().text_size(px(14.5)).child(t("space_buckets_empty")))
                    .child(div().mt(px(4.)).text_size(px(13.)).child(t("space_buckets_empty_note")))
                    .into_any_element(),
            );
            return out;
        }
        // Moving a Space's files ends with their originals deleted, so it takes ManageSpaceAttachments too.
        let can_move = has_space_permission(space, flag::MANAGE_SPACE_ATTACHMENTS);
        let busy = self.transfers.active(&space.id).is_some();
        let moving_bucket = self.transfers.moving_bucket.clone();
        let (buckets, toggling) = (f.buckets.clone(), f.toggling.clone());
        let mut list = recipes::card(cx);
        let hover = th.c.hover_soft;
        for (i, b) in buckets.into_iter().enumerate() {
            let group = SharedString::from(format!("space-bucket-{}", b.id));
            let mut info = div()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().truncate().text_size(px(14.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(b.name.clone()))
                        .child(if b.is_active {
                            recipes::tag(t("space_bucket_active").to_uppercase(), crate::theme::mix_alpha(th.c.alive, 0.2), th.c.alive_text)
                        } else {
                            recipes::tag(t("space_bucket_inactive").to_uppercase(), th.c.secondary_fill, th.c.ink2)
                        }),
                )
                .child(div().mt(px(2.)).truncate().text_size(px(13.)).text_color(th.c.ink2).child(format!("{} · {}", b.bucket_name, b.endpoint)));
            let file_limit = |u: u64| tv("space_bucket_file_limit", &[("size", megabytes(u, 0).into())]);
            if let Some(max) = b.max_bytes.filter(|m| *m > 0) {
                let pct = usage_percent(b.used_bytes, max);
                info = info.child(
                    div()
                        .mt(px(6.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(div().flex().items_center().justify_between().text_size(px(12.)).text_color(th.c.ink2).child(tv("space_bucket_usage", &[("used", megabytes(b.used_bytes, 1).into()), ("limit", megabytes(max, 0).into())])).child(format!("{pct}%")))
                        .child(usage_bar(pct, cx))
                        .children(b.upload_limit_bytes.filter(|u| *u > 0).map(|u| div().text_size(px(12.)).text_color(th.c.ink2).child(file_limit(u)))),
                );
            } else if let Some(u) = b.upload_limit_bytes.filter(|u| *u > 0) {
                info = info.child(div().mt(px(2.)).text_size(px(12.)).text_color(th.c.ink2).child(file_limit(u)));
            }
            let toggling_this = toggling.as_deref() == Some(b.id.as_str());
            let (b1, b2, b3, b4) = (b.clone(), b.clone(), b.clone(), b.clone());
            let (o1, o2, o3, o4) = (owner.clone(), owner.clone(), owner.clone(), owner.clone());
            let mut tools = div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(4.))
                .opacity(0.)
                .group_hover(group.clone(), |s| s.opacity(1.))
                .child(
                    ui::icon_button(SharedString::from(format!("space-bucket-toggle-{}", b.id)), if toggling_this { "loader-2" } else if b.is_active { "x" } else { "check" }, Size::Md, false, toggling_this, cx.listener(move |this, _, _, cx| this.toggle_bucket(&o1, b1.clone(), cx)), cx)
                        .tooltip(ui::tooltip::tip(if b.is_active { t("space_bucket_deactivate") } else { t("space_bucket_activate") }, None)),
                );
            if can_move {
                let moving = moving_bucket.as_deref() == Some(b.id.as_str());
                tools = tools.child(
                    ui::icon_button(SharedString::from(format!("space-bucket-move-{}", b.id)), if moving { "loader-2" } else { "arrow-right-left" }, Size::Md, false, moving || busy, cx.listener(move |this, _, _, cx| this.open_move_bucket(&o2, b2.clone(), cx)), cx)
                        .tooltip(ui::tooltip::tip(if busy { t("space_storage_wait_transfer") } else { t("space_bucket_move") }, None)),
                );
            }
            tools = tools
                .child(ui::icon_button(SharedString::from(format!("space-bucket-edit-{}", b.id)), "pencil", Size::Md, false, false, cx.listener(move |this, _, _, cx| this.open_bucket_form(&o3, Some(b3.clone()), cx)), cx).tooltip(ui::tooltip::tip(t("space_item_edit"), None)))
                .child(recipes::danger_icon_button(SharedString::from(format!("space-bucket-del-{}", b.id)), "trash-2", cx).tooltip(ui::tooltip::tip(t("space_item_delete"), None)).on_click(cx.listener(move |this, _, _, cx| this.delete_bucket(&o4, b4.clone(), cx))));
            list = list.child(
                div()
                    .id(group.clone())
                    .group(group)
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(12.))
                    .when(i > 0, |d| d.border_t_1().border_color(th.c.line))
                    .hover(move |s| s.bg(hover))
                    .child(info)
                    .child(tools),
            );
        }
        out.push(list.into_any_element());
        out
    }

    pub(crate) fn space_attachments_section(&mut self, space: &Space, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let owner = Owner::Space(space.id.clone());
        let can_buckets = has_space_permission(space, flag::MANAGE_SPACE_BUCKETS);
        let can_files = has_space_permission(space, flag::MANAGE_SPACE_ATTACHMENTS);
        let mut out: Vec<AnyElement> = if can_buckets { self.transfer_card(&owner, cx).into_iter().collect() } else { vec![] };
        let Some(f) = self.files_ref(&owner) else { return out };
        let listed_here = f.listed.as_deref() == Some(f.location.as_str());
        let all = f.location == "all";
        // The count on a line of its own, the location and Delete all at the right.
        let mut summary = div().flex().flex_col().gap(px(8.)).px(px(8.));
        if listed_here {
            let bytes = if all { f.space_used.unwrap_or(0) } else { f.attachments.iter().map(|a| a.size_bytes).sum() };
            summary = summary.child(
                div()
                    .flex()
                    .items_baseline()
                    .text_size(px(14.))
                    .text_color(th.c.ink2)
                    .child(recipes::rich_text(&tv("space_attachments_count", &[("count", f.attachments.len().into())]), FontWeight::SEMIBOLD, Some(th.c.ink)))
                    .child(div().mx(px(4.)).opacity(0.6).child("·"))
                    .child(list_file_size(bytes)),
            );
        }
        let mut actions = div().flex().flex_wrap().items_center().justify_end().gap(px(8.));
        let mut any_action = false;
        if can_buckets && (!f.buckets.is_empty() || !all) {
            any_action = true;
            let label = if all { t("space_attachments_location_all") } else { f.buckets.iter().find(|b| b.id == f.location).map(|b| b.name.clone()).unwrap_or_default() };
            let o = owner.clone();
            actions = actions.child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .text_color(th.c.ink2)
                    .child(t("space_attachments_location"))
                    .child(ui::select::select_field("space-attachments-location", label, f.location_bounds.clone(), false, cx.listener(move |this, _, _, cx| {
                        if let Some(f) = this.files_of(&o) {
                            f.location_open = !f.location_open;
                        }
                        cx.notify();
                    }), cx).max_w(px(224.))),
            );
        }
        if !f.attachments.is_empty() && can_files && all {
            any_action = true;
            let o = owner.clone();
            actions = actions.child(
                ui::button("space-attachments-delete-all", t("space_attachments_delete_all"), Variant::Danger, Size::Sm, false, cx)
                    .flex_row_reverse()
                    .child(ui::lucide("trash-2", 13., th.c.on_danger))
                    .on_click(cx.listener(move |this, _, _, cx| this.delete_attachments(&o, vec![], t("space_attachments_delete_all_confirm"), cx))),
            );
        }
        if any_action {
            summary = summary.child(actions);
        }
        out.push(summary.into_any_element());

        let Some(f) = self.files_ref(&owner) else { return out };
        let empty = |icon: Option<&str>, text: String| {
            div()
                .py(px(56.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .text_color(th.c.ink2)
                .children(icon.map(|i| div().mb(px(12.)).child(ui::lucide(i, 36., th.c.ink2))))
                .child(div().text_size(px(14.5)).child(text))
                .into_any_element()
        };
        if f.loading {
            out.push(div().flex().flex_col().gap(px(8.)).children((0..5).map(|i| recipes::skeleton(SharedString::from(format!("space-att-sk-{i}")), 56., cx))).into_any_element());
            return out;
        }
        if !listed_here {
            // The location's files didn't load (a toast said why): the list is another's.
            out.push(empty(None, t("space_attachments_load_failed_here")));
            return out;
        }
        if f.attachments.is_empty() {
            out.push(empty(Some("paperclip"), if all { t("space_attachments_empty") } else { t("space_attachments_empty_here") }));
            return out;
        }
        let picking = can_buckets && can_files && !all;
        let shown: Vec<UserAttachment> = if picking { crate::settings::transfers::shown_files(&f.attachments, &f.kinds).into_iter().cloned().collect() } else { f.attachments.clone() };
        let picked = f.picked.clone();
        let n = shown.len();
        let (start, end) = attachment_rows_in(n, f.list.get(), window);
        let cell = f.list.clone();
        let mut column = div().flex().flex_col().gap(px(8.));
        if picking {
            column = column.children(self.picker_bar(&owner, cx));
        }
        let mut list = attachment_list(n, (start, end), cell, cx);
        let hover = th.c.hover_soft;
        for (i, a) in shown.into_iter().enumerate().take(end).skip(start) {
            let group = SharedString::from(format!("space-att-{}", a.id));
            let src = format!("{}{}", crate::common::host_url(), a.url.clone().unwrap_or_else(|| format!("/attachments/{}", a.id)));
            let thumb: AnyElement = if crate::settings::files::is_image(&a.content_type) {
                div().size(px(40.)).flex_none().rounded(radius::TILE).overflow_hidden().bg(th.c.secondary_fill).child(crate::ui::picture::unkept_picture(src.clone(), 40., 40., ObjectFit::Cover).size(px(40.))).into_any_element()
            } else {
                div()
                    .size(px(40.))
                    .flex_none()
                    .rounded(radius::TILE)
                    .bg(th.c.secondary_fill)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ui::lucide(if a.content_type.starts_with("audio/") { "mic" } else { "paperclip" }, 16., th.c.ink2))
                    .into_any_element()
            };
            let url = src.clone();
            let mut tools = div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(4.))
                .opacity(0.)
                .group_hover(group.clone(), |s| s.opacity(1.))
                .child(ui::icon_button(SharedString::from(format!("space-att-dl-{}", a.id)), "download", Size::Md, false, false, move |_, _, cx| cx.open_url(&url), cx).tooltip(ui::tooltip::tip(t("space_attachment_download_title"), None)));
            if can_files {
                let (id, name, o) = (a.id.clone(), a.filename.clone(), owner.clone());
                tools = tools.child(
                    recipes::danger_icon_button(SharedString::from(format!("space-att-del-{}", a.id)), "trash-2", cx)
                        .tooltip(ui::tooltip::tip(t("space_item_delete"), None))
                        .on_click(cx.listener(move |this, _, _, cx| this.delete_attachments(&o, vec![id.clone()], tv("space_attachment_delete_confirm", &[("name", name.clone().into())]), cx))),
                );
            }
            let date = crate::i18n::format_date(&a.created_at).unwrap_or_default();
            let mut row = div().id(group.clone()).group(group).flex_none().h(px(attachment_row_height(i))).flex().items_center().gap(px(12.)).px(px(14.)).py(px(10.)).when(i > 0, |d| d.border_t_1().border_color(th.c.line)).hover(move |s| s.bg(hover));
            if picking {
                let (pid, o) = (a.id.clone(), owner.clone());
                row = row.child(ui::checkbox(SharedString::from(format!("space-att-pick-{}", a.id)), picked.contains(&a.id), cx).tooltip(ui::tooltip::tip(tv("space_attachment_select", &[("name", a.filename.clone().into())]), None)).on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(f) = this.files_of(&o) {
                        if !f.picked.remove(&pid) {
                            f.picked.insert(pid.clone());
                        }
                    }
                    cx.notify();
                })));
            }
            list = list.child(
                row.child(thumb)
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(div().truncate().text_size(px(14.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(a.filename.clone()))
                            .child(div().flex().text_size(px(13.)).text_color(th.c.ink2).child(list_file_size(a.size_bytes)).child(div().mx(px(4.)).opacity(0.6).child("·")).child(date)),
                    )
                    .child(tools),
            );
        }
        if end < n {
            list = list.child(div().flex_none().h(px(attachment_rows_height(end, n))));
        }
        out.push(column.child(list).into_any_element());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn megabytes_are_written_to_so_many_decimals() {
        assert_eq!(megabytes(5 * 1024 * 1024, 0), "5");
        assert_eq!(megabytes(1536 * 1024, 1), "1.5");
        assert_eq!(megabytes(0, 1), "0.0");
    }
}
