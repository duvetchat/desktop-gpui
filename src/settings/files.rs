//! Settings → Attachments and S3 buckets (SettingsScreen.svelte): the user's files where they're kept, with the default
//! storage's quota, each file's preview, download and deletion, a deletion of those picked or of all; and the user's own
//! S3/R2 buckets, added (after a warning and a question), edited, made active or not, and deleted (BucketFilesDialog
//! when one still has files). TextFilePreview reads a text file in a sheet.
use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui::{
    AnyElement, AppContext, Bounds, ClipboardItem, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled, Window, div, 
    prelude::FluentBuilder, px, relative,
};
use serde::Deserialize;

use super::recipes::{self, Tone};
use crate::i18n::{t, tv};
use crate::shell::AppView;
use crate::theme::{faces, radius, theme};
use crate::ui::{self, Size, Variant, focus::FocusStop, text_input::{InputEvent, TextInput}, toast::Kind};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct UserAttachment {
    pub id: String,
    pub filename: String,
    pub content_type: String,
    pub size_bytes: u64,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub created_at: String,
    pub url: Option<String>,
    /// 0 a file as uploaded, 1 a conversation's encrypted file, which only its message names.
    pub kind: Option<u8>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct StorageStatus {
    pub used_bytes: u64,
    pub max_bytes: u64,
    pub upload_limit_bytes: u64,
    pub percentage_used: f64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct StorageBucket {
    pub id: String,
    pub name: String,
    pub endpoint: String,
    pub region: String,
    pub bucket_name: String,
    pub access_key_id: String,
    pub is_active: bool,
    pub use_path_style: bool,
    pub max_bytes: Option<u64>,
    pub upload_limit_bytes: Option<u64>,
    pub used_bytes: u64,
}

/// listFileSize: B, KB or MB, to a decimal.
pub fn list_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        tv("format_size_bytes", &[("size", bytes.to_string().into())])
    } else if bytes < 1024 * 1024 {
        tv("format_size_kb", &[("size", format!("{:.1}", bytes as f64 / 1024.).into())])
    } else {
        tv("format_size_mb", &[("size", format!("{:.1}", bytes as f64 / (1024. * 1024.)).into())])
    }
}

/// usagePercent: how full a storage is, 0 to 100, whole.
pub fn usage_percent(used: u64, limit: u64) -> u32 {
    if limit == 0 {
        return 0;
    }
    ((used as f64 / limit as f64) * 100.).round().clamp(0., 100.) as u32
}

/// usageTone: azure under 20%, green to 60%, amber to 90%, red beyond.
fn usage_tone(percent: u32, th: &crate::theme::Theme) -> gpui::Hsla {
    if percent > 90 {
        th.c.danger
    } else if percent >= 60 {
        th.c.warn
    } else if percent >= 20 {
        th.c.alive
    } else {
        th.c.azure
    }
}

/// isImageAttachment: a picture the app draws. An SVG, or any type with XML, isn't: the API serves it as a download,
/// never inline (its streamedFileHeaders), so it shows as a file (desktop#673).
pub fn is_image(content_type: &str) -> bool {
    let kind = content_type.to_lowercase();
    let kind = kind.split(';').next().unwrap_or_default().trim();
    kind.starts_with("image/") && !kind.contains("xml") && !kind.contains("svg")
}

const TEXT_TYPES: [&str; 11] = ["application/json", "application/ld+json", "application/xml", "application/xhtml+xml", "application/javascript", "application/x-javascript", "application/typescript", "application/x-yaml", "application/yaml", "application/toml", "application/sql"];
const TEXT_EXTENSIONS: &[&str] = &[
    "txt", "md", "markdown", "mdx", "json", "jsonl", "csv", "tsv", "log", "yml", "yaml", "toml", "xml", "html", "htm", "css", "scss", "less", "js", "mjs", "cjs", "jsx", "ts", "tsx", "svelte", "py", "rb", "go", "rs", "java", "kt", "kts", "c", "h", "cpp", "hpp", "cs", "php", "sh", "bash", "zsh", "fish", "ps1", "bat", "sql", "ini", "cfg", "conf", "env",
];

/// isTextAttachment: its type says text, or a type that names nothing (or an x- one) leaves it to its extension.
pub fn is_text(content_type: &str, filename: &str) -> bool {
    let kind = content_type.split(';').next().unwrap_or("").trim().to_lowercase();
    if kind.starts_with("text/") || TEXT_TYPES.contains(&kind.as_str()) {
        return true;
    }
    if !kind.is_empty() && kind != "application/octet-stream" && kind != "binary/octet-stream" && !kind.starts_with("application/x-") {
        return false;
    }
    let name = filename.to_lowercase();
    match name.rfind('.') {
        Some(dot) if dot > 0 => {
            TEXT_EXTENSIONS.contains(&&name[dot + 1..])
        }
        _ => false,
    }
}

/// A file's address: its signed URL, else /attachments/{id}.
fn src_of(a: &UserAttachment) -> String {
    format!("{}{}", crate::common::host_url(), a.url.clone().unwrap_or_else(|| format!("/attachments/{}", a.id)))
}

/// A row of an attachments list (Settings' and a Space's): its 40 px tile with 10 px above and below, and the line
/// above it but the first's.
pub const ATTACHMENT_ROW: f32 = 62.;

/// The height of an attachments list's row `i`, which takes no line above it as the first.
pub fn attachment_row_height(i: usize) -> f32 {
    if i == 0 { ATTACHMENT_ROW - 1. } else { ATTACHMENT_ROW }
}

/// How tall rows [from, to) of an attachments list stand, as a spacer holds their place while they aren't laid out.
pub fn attachment_rows_height(from: usize, to: usize) -> f32 {
    (from..to).map(attachment_row_height).sum()
}

/// The rows of an attachments list in view (shownRows, as the members lists'): [start, end) of its `n` rows, from `top`
/// to `bottom` px of the list, with 10 more on each side. A browser draws every row and decodes only the pictures it
/// shows; GPUI lays out and loads every row it's given, and kept the state of each row's elements, in each of its two
/// frames, for as long as the window lived: the rows out of view are spacers here.
pub fn attachment_rows(n: usize, top: f32, bottom: f32) -> (usize, usize) {
    // shown_rows counts a group's heading above its rows, which this list doesn't have.
    let heading = crate::chat::members::GROUP_HEADING;
    crate::chat::members::shown_rows(&[n], top + heading, bottom + heading, 10, ATTACHMENT_ROW)[0]
}

/// `attachment_rows` of a list whose box the last frame placed at `list` in the window, the window's height in view;
/// before it's placed, its first 30.
pub(crate) fn attachment_rows_in(n: usize, list: Bounds<Pixels>, window: &Window) -> (usize, usize) {
    if list.size.height == px(0.) {
        return (0, n.min(30));
    }
    let top = -f32::from(list.origin.y);
    attachment_rows(n, top, top + f32::from(window.viewport_size().height))
}

/// An attachments list's card, its `rows` of `n` to be added: the spacer of those above, and what measures the card's
/// box (`attachment_rows_in`). The rows come from the box the frame before placed, so a frame that finds others in view
/// draws once more: a long scroll jumps past every row laid out.
pub(crate) fn attachment_list(n: usize, rows: (usize, usize), list: Rc<Cell<Bounds<Pixels>>>, cx: &mut Context<AppView>) -> gpui::Div {
    recipes::card(cx)
        .relative()
        .child(
            gpui::canvas(
                move |b, window, _| {
                    list.set(b);
                    if attachment_rows_in(n, b, window) != rows {
                        window.request_animation_frame();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .when(rows.0 > 0, |d| d.child(div().flex_none().h(px(attachment_rows_height(0, rows.0)))))
}

pub struct BucketForm {
    pub editing: Option<StorageBucket>,
    pub name: Entity<TextInput>,
    pub region: Entity<TextInput>,
    pub endpoint: Entity<TextInput>,
    pub bucket_name: Entity<TextInput>,
    pub access_key: Entity<TextInput>,
    pub secret_key: Entity<TextInput>,
    pub max_mb: Entity<TextInput>,
    pub upload_mb: Entity<TextInput>,
    pub path_style: bool,
    pub saving: bool,
}

/// BucketFilesDialog's request: the bucket whose deletion was refused for its files, and how many.
pub struct BucketFiles {
    pub bucket: StorageBucket,
    pub files: u64,
    pub deleting: bool,
    pub error: Option<String>,
}

/// TextFilePreview: a text file's first megabyte, read-only, with Copy.
pub struct TextPreview {
    pub filename: String,
    pub text: Option<Result<(String, bool), String>>,
    pub copied: bool,
}

/// Whose files a list shows: the user's own (Settings), or a Space's (its settings). Their routes are the same under
/// the owner's base, but the storage's total.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Owner {
    #[default]
    Me,
    Space(String),
}

impl Owner {
    pub fn base(&self) -> String {
        match self {
            Owner::Me => "/api/users/@me".into(),
            Owner::Space(id) => format!("/api/spaces/{id}"),
        }
    }

    /// The transfers' owner: the user's ID, or the Space's.
    pub fn id(&self, me: &str) -> String {
        match self {
            Owner::Me => me.to_string(),
            Owner::Space(id) => id.clone(),
        }
    }
}

#[derive(Default)]
pub struct FilesForm {
    pub owner: Owner,
    /// A Space's storage used in all (getSpaceStorageUsed's total_size).
    pub space_used: Option<u64>,
    pub attachments: Vec<UserAttachment>,
    pub loading: bool,
    pub error: Option<String>,
    pub status: Option<StorageStatus>,
    /// "all", "default" or a bucket's ID.
    pub location: String,
    /// The location whose files the list holds.
    pub listed: Option<String>,
    pub selected: HashSet<String>,
    pub load_id: u64,
    pub location_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The list's box as the last frame placed it, which decides the rows laid out (`attachment_rows_in`).
    pub list: Rc<Cell<Bounds<Pixels>>>,
    pub location_open: bool,
    pub buckets: Vec<StorageBucket>,
    pub buckets_loading: bool,
    pub buckets_error: Option<String>,
    pub form: Option<BucketForm>,
    pub toggling: Option<String>,
    pub bucket_files: Option<BucketFiles>,
    pub text_preview: Option<TextPreview>,
    /// FilePicker: the files picked to move, and the kind filters on.
    pub picked: HashSet<String>,
    pub kinds: Vec<&'static str>,
}

impl FilesForm {
    pub fn new() -> Self {
        FilesForm { location: "all".into(), ..Default::default() }
    }

    pub fn of(owner: Owner) -> Self {
        FilesForm { owner, location: "all".into(), ..Default::default() }
    }
}

/// TEXT_PREVIEW_LIMIT: a text file's preview shows its first million characters.
const TEXT_PREVIEW_LIMIT: usize = 1_000_000;

/// A message in the owner's words: Settings' for the user, Space settings' for a Space.
fn said(owner: &Owner, me: &'static str, space: &'static str) -> String {
    t(if matches!(owner, Owner::Space(_)) { space } else { me })
}

impl AppView {
    /// The files' form of an owner: Settings' for the user, the open Space settings' for that Space.
    pub(crate) fn files_of(&mut self, owner: &Owner) -> Option<&mut FilesForm> {
        match owner {
            Owner::Me => self.settings.as_mut().map(|s| &mut s.files),
            Owner::Space(id) => self.space_settings.as_mut().filter(|s| &s.space_id == id).map(|s| &mut s.files),
        }
    }

    pub(crate) fn files_ref(&self, owner: &Owner) -> Option<&FilesForm> {
        match owner {
            Owner::Me => self.settings.as_ref().map(|s| &s.files),
            Owner::Space(id) => self.space_settings.as_ref().filter(|s| &s.space_id == id).map(|s| &s.files),
        }
    }

    /// loadAttachments: a location's files, the quota and the buckets, at once; an older load's answer is dropped.
    pub(crate) fn load_attachments(&mut self, owner: &Owner, cx: &mut Context<Self>) {
        let owner = owner.clone();
        let base = owner.base();
        let Some(f) = self.files_of(&owner) else { return };
        f.load_id += 1;
        let (id, location) = (f.load_id, f.location.clone());
        f.loading = true;
        f.error = None;
        cx.notify();
        let is_space = matches!(owner, Owner::Space(_));
        cx.spawn(async move |this, cx| {
            let loc = location.clone();
            let res = cx
                .background_spawn(async move {
                    let path = if loc == "all" { format!("{base}/attachments") } else { format!("{base}/attachments?bucket={loc}") };
                    let list: Vec<UserAttachment> = crate::api::get(&path)?;
                    // The user's quota, or a Space's total (getSpaceStorageUsed).
                    let status: Option<StorageStatus> = if is_space { None } else { Some(crate::api::get(&format!("{base}/storage"))?) };
                    let used = if is_space { crate::api::get::<serde_json::Value>(&format!("{base}/attachments/storage"))?["total_size"].as_u64() } else { None };
                    let buckets: Vec<StorageBucket> = crate::api::get(&format!("{base}/buckets"))?;
                    Ok::<_, anyhow::Error>((list, (status, used), buckets))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(f) = this.files_of(&owner).filter(|f| f.load_id == id) else { return };
                f.loading = false;
                match res {
                    Ok((list, (status, used), buckets)) => {
                        f.selected.retain(|s| list.iter().any(|a| &a.id == s));
                        f.attachments = list;
                        f.listed = Some(location);
                        f.status = status;
                        f.space_used = used;
                        f.picked.retain(|p| f.attachments.iter().any(|a| &a.id == p));
                        for b in &buckets {
                            this.transfers.bucket_names.insert(b.id.clone(), b.name.clone());
                        }
                        if let Some(f) = this.files_of(&owner) {
                            f.buckets = buckets;
                        }
                    }
                    Err(e) if is_space => {
                        // A Space's says so in a toast, its list saying the location didn't load.
                        let said = crate::api::api_error(&e, &t("space_attachments_load_failed"));
                        this.toast(said, Kind::Error, cx);
                    }
                    Err(e) => f.error = Some(crate::api::api_error(&e, &t("settings_load_failed"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn set_location(&mut self, owner: &Owner, location: String, cx: &mut Context<Self>) {
        let owner = owner.clone();
        let Some(f) = self.files_of(&owner) else { return };
        f.selected.clear();
        f.picked.clear();
        f.kinds.clear();
        f.location = location;
        f.location_open = false;
        self.load_attachments(&owner, cx);
    }

    fn refresh_storage_status(&mut self, owner: &Owner, cx: &mut Context<Self>) {
        let owner = owner.clone();
        let base = owner.base();
        let is_space = matches!(owner, Owner::Space(_));
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    if is_space {
                        Ok::<_, anyhow::Error>((None, crate::api::get::<serde_json::Value>(&format!("{base}/attachments/storage"))?["total_size"].as_u64()))
                    } else {
                        Ok((Some(crate::api::get::<StorageStatus>(&format!("{base}/storage"))?), None))
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let (Ok((status, used)), Some(f)) = (res, this.files_of(&owner)) {
                    if status.is_some() {
                        f.status = status;
                    }
                    f.space_used = used.or(f.space_used);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Deletes these files, asked first; the list loses those that went, and the first failure is said.
    pub(crate) fn delete_attachments(&mut self, owner: &Owner, ids: Vec<String>, question: String, cx: &mut Context<Self>) {
        let owner = owner.clone();
        let base = owner.base();
        let all = ids.is_empty();
        let deleted = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let gone = deleted.clone();
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || {
            let mut failure = None;
            if all {
                if let Err(e) = crate::api::request("DELETE", &format!("{base}/attachments"), None, 24 * 60 * 60 * 1000) {
                    failure = Some(crate::api::api_error(&e, &t("settings_load_failed")));
                }
            } else {
                for id in &ids {
                    match crate::api::request("DELETE", &format!("{base}/attachments/{id}"), None, crate::api::SLOW_ANSWER_MS) {
                        Ok(_) => gone.lock().map(|mut g| g.push(id.clone())).unwrap_or_default(),
                        Err(e) => {
                            failure.get_or_insert(crate::api::api_error(&e, &t("settings_load_failed")));
                        }
                    }
                }
            }
            match failure {
                Some(e) => Err(e),
                None => Ok(None),
            }
        });
        self.confirm_action(question, said(&owner, "settings_delete", "space_item_delete"), said(&owner, "settings_delete_busy", "space_item_delete_busy"), run, cx);
        if let Some(c) = self.confirm.as_mut() {
            c.then = Some(Rc::new(move |this, ok, cx| {
                let deleted = deleted.lock().map(|d| d.clone()).unwrap_or_default();
                if let Some(f) = this.files_of(&owner) {
                    if all && ok {
                        f.attachments.clear();
                        f.selected.clear();
                    } else {
                        f.attachments.retain(|a| !deleted.contains(&a.id));
                        f.selected.retain(|s| !deleted.contains(s));
                    }
                }
                this.refresh_storage_status(&owner, cx);
            }));
        }
    }

    fn open_text_preview(&mut self, owner: &Owner, src: String, filename: String, cx: &mut Context<Self>) {
        let owner = owner.clone();
        let Some(f) = self.files_of(&owner) else { return };
        f.text_preview = Some(TextPreview { filename, text: None, copied: false });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    let streamed = if src.contains('?') { format!("{src}&stream=1") } else { format!("{src}?stream=1") };
                    let read = |url: &str| ureq::get(url).timeout(std::time::Duration::from_secs(20)).call().map_err(|e| e.to_string()).and_then(|r| r.into_string().map_err(|e| e.to_string()));
                    read(&streamed).or_else(|_| read(&src))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = this.files_of(&owner).and_then(|f| f.text_preview.as_mut()) {
                    p.text = Some(match res {
                        Ok(body) => {
                            let truncated = body.chars().count() > TEXT_PREVIEW_LIMIT;
                            Ok((body.chars().take(TEXT_PREVIEW_LIMIT).collect(), truncated))
                        }
                        Err(e) => {
                            log::warn!("[TextFilePreview] The file wasn't read: {e}");
                            Err(t("media_text_preview_failed"))
                        }
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The default storage's quota card.
    fn quota_card(&self, status: &StorageStatus, cx: &gpui::App) -> AnyElement {
        let th = theme(cx);
        let pct = status.percentage_used.min(100.).max(0.) as u32;
        recipes::card(cx)
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap(px(12.))
                    .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(t("settings_storage_default")))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(4.))
                            .child(div().text_size(px(24.)).line_height(relative(1.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(list_file_size(status.used_bytes)))
                            .child(div().text_size(px(14.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(format!("/ {}", list_file_size(status.max_bytes)))),
                    ),
            )
            .child(usage_bar(pct, cx))
            .child(
                div()
                    .flex()
                    .gap(px(16.))
                    .text_size(px(13.))
                    .text_color(th.c.ink2)
                    .child(tv("settings_storage_used", &[("percent", format!("{}%", status.percentage_used.round() as i64).into())]))
                    .child(tv("settings_storage_upload_limit", &[("size", list_file_size(status.upload_limit_bytes).into())])),
            )
            .into_any_element()
    }

    pub(crate) fn attachments_section(&mut self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let mut out: Vec<AnyElement> = self.transfer_card(&Owner::Me, cx).into_iter().collect();
        let Some(f) = self.settings.as_ref().map(|s| &s.files) else { return out };
        // Uploads go to the user's own active bucket.
        if let Some(active) = f.buckets.iter().find(|b| b.is_active) {
            let (c, ink) = recipes::callout(Tone::Good, cx);
            out.push(
                c.items_center()
                    .child(ui::lucide("database", 18., ink))
                    .child(div().min_w_0().flex_1().child(div().font_weight(FontWeight::SEMIBOLD).child(t("settings_storage_own"))).child(div().truncate().opacity(0.8).child(format!("{} · {}", active.name, active.bucket_name))))
                    .child(recipes::tag(t("settings_storage_no_quota").to_uppercase(), crate::theme::mix_alpha(th.c.alive, 0.2), ink))
                    .into_any_element(),
            );
        }
        if let Some(status) = f.status.clone() {
            out.push(self.quota_card(&status, cx));
        }
        let Some(f) = self.settings.as_ref().map(|s| &s.files) else { return out };
        let listed_here = f.listed.as_deref() == Some(f.location.as_str());
        // The summary: the count, then the location and the buttons at the right.
        let mut summary = div().flex().flex_col().gap(px(8.)).px(px(8.));
        if listed_here {
            let count = f.attachments.len();
            let mut line = div().flex().items_baseline().text_size(px(14.)).text_color(th.c.ink2).child(recipes::rich_text(&tv("settings_attachments_count", &[("count", count.into())]), FontWeight::SEMIBOLD, Some(th.c.ink)));
            if f.location != "all" {
                let bytes: u64 = f.attachments.iter().map(|a| a.size_bytes).sum();
                line = line.child(div().mx(px(4.)).opacity(0.6).child("·")).child(list_file_size(bytes));
            }
            summary = summary.child(line);
        }
        let mut actions = div().flex().flex_wrap().items_center().justify_end().gap(px(8.));
        if !f.buckets.is_empty() || f.location != "all" {
            let label = match f.location.as_str() {
                "all" => t("settings_attachments_all"),
                "default" => t("settings_storage_default"),
                id => f.buckets.iter().find(|b| b.id == id).map(|b| b.name.clone()).unwrap_or_default(),
            };
            actions = actions.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .text_color(th.c.ink2)
                    .child(t("settings_attachments_location"))
                    .child(ui::select::select_field("attachments-location", label, f.location_bounds.clone(), false, cx.listener(|this, _, _, cx| {
                        if let Some(f) = this.files_of(&Owner::Me) {
                            f.location_open = !f.location_open;
                        }
                        cx.notify();
                    }), cx).max_w(px(224.))),
            );
        }
        let picked: Vec<String> = f.attachments.iter().filter(|a| f.selected.contains(&a.id)).map(|a| a.id.clone()).collect();
        let mut delete_selected = ui::button("att-delete-selected", t("settings_attachments_delete_selected"), Variant::Warn, Size::Sm, picked.is_empty(), cx).flex_row_reverse().child(ui::lucide("trash-2", 13., th.c.bg));
        if !picked.is_empty() {
            let ids = picked.clone();
            delete_selected = delete_selected.on_click(cx.listener(move |this, _, _, cx| {
                let q = tv("settings_attachments_delete_selected_confirm", &[("count", ids.len().into())]);
                this.delete_attachments(&Owner::Me, ids.clone(), q, cx);
            }));
        }
        let mut buttons = div().flex_none().flex().items_center().gap(px(8.)).child(delete_selected);
        if !f.attachments.is_empty() && f.location == "all" {
            buttons = buttons.child(
                ui::button("att-delete-all", t("settings_attachments_delete_all"), Variant::Danger, Size::Sm, false, cx)
                    .flex_row_reverse()
                    .child(ui::lucide("trash-2", 13., th.c.on_danger))
                    .on_click(cx.listener(|this, _, _, cx| this.delete_attachments(&Owner::Me, vec![], t("settings_attachments_delete_all_confirm"), cx))),
            );
        }
        summary = summary.child(actions.child(buttons));
        out.push(summary.into_any_element());

        if let Some(e) = &f.error {
            out.push(recipes::callout_text(Tone::Danger, e.clone(), cx).into_any_element());
        }
        if f.loading {
            out.push(div().flex().flex_col().gap(px(8.)).children((0..5).map(|_| div().h(px(56.)).rounded(radius::ROW).bg(th.c.secondary_fill))).into_any_element());
        } else if !listed_here {
            // The location's files didn't load: the error above says why.
        } else if f.attachments.is_empty() {
            out.push(
                div()
                    .py(px(56.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .text_color(th.c.ink2)
                    .child(div().mb(px(12.)).child(ui::lucide("paperclip", 36., th.c.ink2)))
                    .child(div().text_size(px(14.5)).child(if f.location == "all" { t("settings_attachments_none") } else { t("settings_attachments_none_here") }))
                    .into_any_element(),
            );
        } else {
            let picking = f.location != "all";
            let shown: Vec<UserAttachment> = if picking { super::transfers::shown_files(&f.attachments, &f.kinds).into_iter().cloned().collect() } else { f.attachments.clone() };
            if picking {
                out.extend(self.picker_bar(&Owner::Me, cx));
            }
            let Some(f) = self.settings.as_ref().map(|s| &s.files) else { return out };
            let n = shown.len();
            let (start, end) = attachment_rows_in(n, f.list.get(), window);
            let mut list = attachment_list(n, (start, end), f.list.clone(), cx);
            let hover = th.c.hover_soft;
            for (i, a) in shown.into_iter().enumerate().take(end).skip(start) {
                let picked = f.selected.contains(&a.id);
                let moving = f.picked.contains(&a.id);
                let encrypted = a.kind == Some(1);
                let image = !encrypted && is_image(&a.content_type);
                let text = !encrypted && is_text(&a.content_type, &a.filename);
                let audio = !encrypted && a.content_type.starts_with("audio/");
                let src = src_of(&a);
                let group = SharedString::from(format!("att-{}", a.id));
                let id = a.id.clone();
                let check = ui::checkbox(SharedString::from(format!("att-check-{}", a.id)), picked, cx).on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(f) = this.files_of(&Owner::Me) {
                        if !f.selected.remove(&id) {
                            f.selected.insert(id.clone());
                        }
                    }
                    cx.notify();
                }));
                let preview = {
                    let (src, name, size) = (src.clone(), a.filename.clone(), a.width.zip(a.height).map(|(w, h)| (w as f32, h as f32)));
                    move |this: &mut AppView, cx: &mut Context<AppView>| {
                        if image {
                            this.open_preview(src.clone(), name.clone(), size, cx);
                        } else {
                            this.open_text_preview(&Owner::Me, src.clone(), name.clone(), cx);
                        }
                    }
                };
                let preview = Rc::new(preview);
                let thumb: AnyElement = if image {
                    let p = preview.clone();
                    div()
                        .id(SharedString::from(format!("att-thumb-{}", a.id)))
                        .size(px(40.))
                        .flex_none()
                        .rounded(radius::TILE)
                        .bg(th.c.secondary_fill)
                        .cursor_pointer()
                        .tooltip(ui::tooltip::tip(t("settings_attachment_preview"), None))
                        .on_click(cx.listener(move |this, _, _, cx| p(this, cx)))
                        // The picture rounds itself, so that the button clips nothing, its ring included; a box of its
                        // own clips it, as GPUI paints a picture that covers its box past its bounds (#439).
                        .child(div().size(px(40.)).rounded(radius::TILE).overflow_hidden().child(crate::ui::picture::unkept_picture(src.clone(), 40., 40., ObjectFit::Cover).size(px(40.)).rounded(radius::TILE)))
                        .focus_stop(radius::TILE, None)
                        .into_any_element()
                } else {
                    let tile = div().size(px(40.)).flex_none().rounded(radius::TILE).bg(th.c.secondary_fill).flex().items_center().justify_center().child(ui::lucide(if audio { "mic" } else { "paperclip" }, 16., th.c.ink2));
                    if text {
                        let p = preview.clone();
                        let strong = th.c.hover_strong;
                        tile.id(SharedString::from(format!("att-thumb-{}", a.id)))
                            .cursor_pointer()
                            .hover(move |s| s.bg(strong))
                            .tooltip(ui::tooltip::tip(t("settings_attachment_preview"), None))
                            .on_click(cx.listener(move |this, _, _, cx| p(this, cx)))
                            .focus_stop(radius::TILE, None)
                            .into_any_element()
                    } else {
                        tile.into_any_element()
                    }
                };
                let mut tools = div().flex_none().flex().items_center().gap(px(4.)).opacity(0.).group_hover(group.clone(), |s| s.opacity(1.));
                if image || text {
                    let p = preview.clone();
                    tools = tools.child(ui::icon_button(SharedString::from(format!("att-zoom-{}", a.id)), "search", Size::Md, false, false, cx.listener(move |this, _, _, cx| p(this, cx)), cx).tooltip(ui::tooltip::tip(t("settings_attachment_preview"), None)));
                }
                if !encrypted {
                    let url = src.clone();
                    tools = tools.child(ui::icon_button(SharedString::from(format!("att-dl-{}", a.id)), "download", Size::Md, false, false, move |_, _, cx| cx.open_url(&url), cx).tooltip(ui::tooltip::tip(t("settings_attachment_download"), None)));
                }
                let (del_id, del_name) = (a.id.clone(), a.filename.clone());
                tools = tools.child(
                    recipes::danger_icon_button(SharedString::from(format!("att-del-{}", a.id)), "trash-2", cx)
                        .tooltip(ui::tooltip::tip(t("settings_attachment_delete"), None))
                        .on_click(cx.listener(move |this, _, _, cx| this.delete_attachments(&Owner::Me, vec![del_id.clone()], tv("settings_attachment_delete_confirm", &[("name", del_name.clone().into())]), cx))),
                );
                let name = if encrypted { t("e2e_file_encrypted") } else { a.filename.clone() };
                let date = crate::i18n::format_date(&a.created_at).unwrap_or_default();
                list = list.child(
                    div()
                        .id(group.clone())
                        .group(group)
                        .flex_none()
                        .h(px(attachment_row_height(i)))
                        .when(i > 0, |d| d.border_t_1().border_color(th.c.line))
                        .when(picked, |d| d.bg(th.c.accent_tint))
                        .when(!picked, |d| d.hover(move |s| s.bg(hover)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .px(px(14.))
                                .py(px(10.))
                                .child(check)
                                // A second box, while files are picked to move, with the move picker's own meaning.
                                .when(picking, |d| {
                                    let pid = a.id.clone();
                                    d.child(ui::checkbox(SharedString::from(format!("att-move-{}", a.id)), moving, cx).tooltip(ui::tooltip::tip(t("settings_attachment_select_title"), None)).on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(f) = this.files_of(&Owner::Me) {
                                            if !f.picked.remove(&pid) {
                                                f.picked.insert(pid.clone());
                                            }
                                        }
                                        cx.notify();
                                    })))
                                })
                                .child(thumb)
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .child(div().truncate().text_size(px(14.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(name))
                                        .child(div().flex().text_size(px(13.)).text_color(th.c.ink2).child(list_file_size(a.size_bytes)).child(div().mx(px(4.)).opacity(0.6).child("·")).child(date)),
                                )
                                .child(tools),
                        ),
                );
            }
            if end < n {
                list = list.child(div().flex_none().h(px(attachment_rows_height(end, n))));
            }
            out.push(list.into_any_element());
        }
        out
    }

    /// The location's options, under its field.
    pub(crate) fn location_menu(&mut self, owner: &Owner, cx: &mut Context<Self>) -> Option<AnyElement> {
        let owner = owner.clone();
        let f = self.files_ref(&owner).filter(|f| f.location_open)?;
        // A Space's: everywhere, then its buckets; the user's also the default storage.
        let mut options: Vec<(String, String)> = match owner {
            Owner::Me => vec![("all".into(), t("settings_attachments_all")), ("default".into(), t("settings_storage_default"))],
            Owner::Space(_) => vec![("all".into(), t("space_attachments_location_all"))],
        };
        options.extend(f.buckets.iter().map(|b| (b.id.clone(), b.name.clone())));
        let current = f.location.clone();
        let items = options
            .into_iter()
            .map(|(value, label)| {
                let (v, o) = (value.clone(), owner.clone());
                ui::menu::check_item(SharedString::from(format!("loc-{value}")), None, label, value == current, cx.listener(move |this, _, _, cx| this.set_location(&o, v.clone(), cx)), cx)
            })
            .collect();
        let view = cx.entity().downgrade();
        Some(ui::select::select_menu(f.location_bounds.get(), items, None, None, move |_, cx| {
            let _ = view.update(cx, |this, cx| {
                if let Some(f) = this.files_of(&owner) {
                    f.location_open = false;
                }
                cx.notify();
            });
        }, cx))
    }

    pub(crate) fn load_buckets(&mut self, owner: &Owner, cx: &mut Context<Self>) {
        let owner = owner.clone();
        let base = owner.base();
        let Some(f) = self.files_of(&owner) else { return };
        f.buckets_loading = true;
        f.buckets_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::get::<Vec<StorageBucket>>(&format!("{base}/buckets")) }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(f) = this.files_of(&owner) else { return };
                f.buckets_loading = false;
                match res {
                    Ok(b) => {
                        f.buckets = b.clone();
                        for x in &b {
                            this.transfers.bucket_names.insert(x.id.clone(), x.name.clone());
                        }
                    }
                    Err(e) => f.buckets_error = Some(crate::api::api_error(&e, &t("settings_load_failed"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn open_bucket_form(&mut self, owner: &Owner, editing: Option<StorageBucket>, cx: &mut Context<Self>) {
        let owner = owner.clone();
        let field = |cx: &mut Context<Self>, placeholder: String, text: String, masked: bool| {
            let input = cx.new(|cx| {
                let mut i = TextInput::new(cx, placeholder);
                i.set_text(text, cx);
                if masked {
                    i.set_masked(true, cx);
                }
                i
            });
            cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify()).detach();
            input
        };
        let b = editing.clone().unwrap_or_default();
        let mb = |v: Option<u64>| v.filter(|v| *v > 0).map(|v| { let m = v as f64 / 1024. / 1024.; if m.fract() == 0. { format!("{m}") } else { format!("{m:.2}") } }).unwrap_or_default();
        let form = BucketForm {
            name: field(cx, said(&owner, "settings_bucket_name_placeholder", "space_bucket_field_name_placeholder"), b.name.clone(), false),
            region: field(cx, "auto".into(), if editing.is_some() { b.region.clone() } else { "auto".into() }, false),
            endpoint: field(cx, "https://account-id.r2.cloudflarestorage.com".into(), b.endpoint.clone(), false),
            bucket_name: field(cx, said(&owner, "settings_bucket_bucket_name_placeholder", "space_bucket_field_bucket_placeholder"), b.bucket_name.clone(), false),
            access_key: field(cx, said(&owner, "settings_bucket_access_key_placeholder", "space_bucket_field_access_key_placeholder"), b.access_key_id.clone(), false),
            secret_key: field(cx, if editing.is_some() { said(&owner, "settings_bucket_secret_key_keep", "space_bucket_field_secret_key_keep") } else { said(&owner, "settings_bucket_secret_key_placeholder", "space_bucket_field_secret_key_placeholder") }, String::new(), true),
            max_mb: field(cx, said(&owner, "settings_bucket_no_limit", "space_bucket_field_no_limit"), mb(b.max_bytes), false),
            upload_mb: field(cx, said(&owner, "settings_bucket_no_limit", "space_bucket_field_no_limit"), mb(b.upload_limit_bytes), false),
            path_style: b.use_path_style,
            saving: false,
            editing,
        };
        if let Some(f) = self.files_of(&owner) {
            f.form = Some(form);
        }
        cx.notify();
    }

    /// handleSaveBucket: a new bucket is asked about first (whoever owns it reads every file); an edit saves at once.
    pub(crate) fn save_bucket(&mut self, owner: &Owner, cx: &mut Context<Self>) {
        let owner = owner.clone();
        let base = owner.base();
        let Some(form) = self.files_ref(&owner).and_then(|f| f.form.as_ref()) else { return };
        let text = |e: &Entity<TextInput>| e.read(cx).text().trim().to_string();
        let (name, endpoint, bucket_name, access) = (text(&form.name), text(&form.endpoint), text(&form.bucket_name), text(&form.access_key));
        if name.is_empty() || endpoint.is_empty() || bucket_name.is_empty() || access.is_empty() {
            return;
        }
        let megabytes = |s: String| s.parse::<f64>().ok().filter(|v| *v > 0.).map(|v| (v * 1024. * 1024.).round() as u64);
        let region = Some(text(&form.region)).filter(|r| !r.is_empty()).unwrap_or_else(|| "auto".into());
        let body = serde_json::json!({
            "name": name, "endpoint": endpoint, "region": region, "bucket_name": bucket_name, "access_key_id": access,
            "secret_access_key": text(&form.secret_key), "use_path_style": form.path_style,
            "max_bytes": megabytes(text(&form.max_mb)), "upload_limit_bytes": megabytes(text(&form.upload_mb)),
        });
        let editing = form.editing.as_ref().map(|b| b.id.clone());
        let o2 = owner.clone();
        let save = move || -> Result<(), String> {
            let res = match &editing {
                Some(id) => crate::api::request("PATCH", &format!("{base}/buckets/{id}"), Some(&body), crate::api::SLOW_ANSWER_MS),
                None => crate::api::request("POST", &format!("{base}/buckets"), Some(&body), crate::api::SLOW_ANSWER_MS),
            };
            res.map(|_| ()).map_err(|e| crate::api::api_error(&e, &said(&o2, "settings_save_failed", "space_bucket_save_failed")))
        };
        // What follows a save, here: the form goes, or the error shows over it.
        let after_owner = owner.clone();
        let after = move |this: &mut AppView, result: Result<(), String>, cx: &mut Context<AppView>| {
            if let Some(f) = this.files_of(&after_owner) {
                if let Some(form) = f.form.as_mut() {
                    form.saving = false;
                }
                match result {
                    Err(e) => f.buckets_error = Some(e),
                    Ok(()) => {
                        f.form = None;
                        f.buckets_error = None;
                    }
                }
            }
            this.load_buckets(&after_owner, cx);
        };
        if form.editing.is_some() {
            if let Some(form) = self.files_of(&owner).and_then(|f| f.form.as_mut()) {
                form.saving = true;
            }
            cx.notify();
            cx.spawn(async move |this, cx| {
                let result = cx.background_spawn(async move { save() }).await;
                let _ = this.update(cx, |this, cx| after(this, result, cx));
            })
            .detach();
        } else {
            let failed = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
            let seen = failed.clone();
            let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || {
                let result = save();
                if let (Err(e), Ok(mut slot)) = (&result, seen.lock()) {
                    *slot = Some(e.clone());
                }
                // A refusal shows over the form, as the source's bucketsError: the dialog closes either way.
                Ok(None)
            });
            self.confirm_action(said(&owner, "settings_bucket_add_confirm", "space_bucket_add_confirm"), said(&owner, "settings_bucket_add_confirm_button", "space_bucket_add_confirm_button"), said(&owner, "settings_bucket_add_busy", "space_bucket_add_busy"), run, cx);
            if let Some(c) = self.confirm.as_mut() {
                c.then = Some(Rc::new(move |this, _, cx| {
                    let e = failed.lock().ok().and_then(|mut f| f.take());
                    after(this, e.map_or(Ok(()), Err), cx);
                }));
            }
        }
    }

    pub(crate) fn toggle_bucket(&mut self, owner: &Owner, b: StorageBucket, cx: &mut Context<Self>) {
        let owner = owner.clone();
        let base = owner.base();
        let Some(f) = self.files_of(&owner) else { return };
        f.toggling = Some(b.id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let path = format!("{base}/buckets/{}/{}", b.id, if b.is_active { "deactivate" } else { "activate" });
            let res = cx.background_spawn(async move { crate::api::request("POST", &path, None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(f) = this.files_of(&owner) {
                    f.toggling = None;
                }
                match res {
                    Ok(_) => this.load_buckets(&owner, cx),
                    Err(e) => this.toast(crate::api::api_error(&e, &said(&owner, "settings_bucket_toggle_failed", "space_bucket_toggle_failed")), Kind::Error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// handleDeleteBucket: asked first; a bucket with files gets BucketFilesDialog instead.
    pub(crate) fn delete_bucket(&mut self, owner: &Owner, b: StorageBucket, cx: &mut Context<Self>) {
        let owner = owner.clone();
        let base = owner.base();
        let id = b.id.clone();
        // A Space's bucket with files is moved or deleted with them only by whoever may manage its files.
        let can_files = match &owner {
            Owner::Me => true,
            Owner::Space(sid) => self.space_of(sid, cx).is_some_and(|sp| crate::permissions::has_space_permission(&sp, crate::permissions::flag::MANAGE_SPACE_ATTACHMENTS)),
        };
        let with_files = std::sync::Arc::new(std::sync::Mutex::new(None::<u64>));
        let seen = with_files.clone();
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || {
            let res = crate::api::request("DELETE", &format!("{base}/buckets/{id}"), None, crate::api::ANSWER_MS);
            let files = res.as_ref().err().and_then(|e| e.downcast_ref::<crate::api::ApiError>()).filter(|e| e.status == 409).and_then(|e| e.body.as_ref()).filter(|b| b["error"] == "bucket has files").and_then(|b| b["files"].as_u64());
            if let Ok(mut slot) = seen.lock() {
                *slot = files;
            }
            match (&res, files) {
                (Err(e), None) => Err(crate::api::api_error(e, &t("storage_bucket_delete_failed"))),
                (_, Some(n)) if !can_files => Err(tv("space_bucket_delete_needs_permission", &[("count", n.into())])),
                _ => Ok(None),
            }
        });
        let question = tv(if matches!(owner, Owner::Space(_)) { "space_bucket_delete_confirm" } else { "settings_bucket_delete_confirm" }, &[("name", b.name.clone().into())]);
        self.confirm_action(question, said(&owner, "settings_delete", "space_item_delete"), said(&owner, "settings_delete_busy", "space_item_delete_busy"), run, cx);
        if let Some(c) = self.confirm.as_mut() {
            c.then = Some(Rc::new(move |this, ok, cx| {
                if !ok {
                    return;
                }
                match with_files.lock().ok().and_then(|f| *f) {
                    Some(n) => {
                        if let Some(f) = this.files_of(&owner) {
                            f.bucket_files = Some(BucketFiles { bucket: b.clone(), files: n, deleting: false, error: None });
                        }
                    }
                    None => this.after_bucket_deleted(&owner, &b.id, cx),
                }
            }));
        }
    }

    fn after_bucket_deleted(&mut self, owner: &Owner, id: &str, cx: &mut Context<Self>) {
        let owner = owner.clone();
        if self.files_ref(&owner).is_some_and(|f| f.location == id) {
            self.set_location(&owner, "all".into(), cx);
        }
        self.load_buckets(&owner, cx);
    }

    /// BucketFilesDialog's Delete them: the bucket and its files, however long that takes.
    fn delete_bucket_with_files(&mut self, owner: &Owner, cx: &mut Context<Self>) {
        let owner = owner.clone();
        let base = owner.base();
        let Some(req) = self.files_of(&owner).and_then(|f| f.bucket_files.as_mut()) else { return };
        if req.deleting {
            return;
        }
        req.deleting = true;
        req.error = None;
        let id = req.bucket.id.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let path = format!("{base}/buckets/{id}?delete_files=true");
            let res = cx.background_spawn(async move { crate::api::request("DELETE", &path, None, 24 * 60 * 60 * 1000) }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(_) => {
                        if let Some(f) = this.files_of(&owner) {
                            f.bucket_files = None;
                        }
                        this.after_bucket_deleted(&owner, &id, cx);
                    }
                    Err(e) => {
                        if let Some(r) = this.files_of(&owner).and_then(|f| f.bucket_files.as_mut()) {
                            r.deleting = false;
                            r.error = Some(crate::api::api_error(&e, &t("storage_bucket_delete_failed")));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn buckets_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let mut out: Vec<AnyElement> = self.transfer_card(&Owner::Me, cx).into_iter().collect();
        let Some(f) = self.settings.as_ref().map(|s| &s.files) else { return out };
        out.push(recipes::note(t("settings_buckets_note"), cx).into_any_element());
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
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(t("settings_bucket_warning_title")))
                            .child(rich("settings_bucket_warning_lead"))
                            .child(div().pl(px(4.)).flex().flex_col().gap(px(2.)).child(bullet("settings_bucket_warning_owner")).child(bullet("settings_bucket_warning_revoke")).child(bullet("settings_bucket_warning_logged"))),
                    )
                    .into_any_element(),
            );
        }
        if let Some(e) = &f.buckets_error {
            out.push(recipes::callout_text(Tone::Danger, e.clone(), cx).into_any_element());
        }
        // The form, or Add bucket.
        if let Some(form) = f.form.as_ref() {
            let labelled = |key: &str, input: &Entity<TextInput>, window: &Window, cx: &gpui::App| div().min_w_0().flex_1().child(recipes::label(t(key), cx)).child(ui::field(input, true, false, None, window, cx));
            let pair = |a: gpui::Div, b: gpui::Div| div().flex().gap(px(12.)).child(a).child(b);
            let path_style = form.path_style;
            let note = div().text_size(px(13.)).text_color(th.c.ink).child(recipes::rich_text(&t("settings_bucket_path_style"), FontWeight::NORMAL, Some(th.c.ink2)));
            let saving = form.saving;
            let editing = form.editing.is_some();
            let mut save = ui::button("bucket-save", if saving { t("settings_saving") } else if editing { t("settings_bucket_update") } else { t("settings_create") }, Variant::Primary, Size::Md, saving, cx);
            if !saving {
                save = save.on_click(cx.listener(|this, _, _, cx| this.save_bucket(&Owner::Me, cx)));
            }
            let inside = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(pair(labelled("settings_bucket_name", &form.name, window, cx), labelled("settings_bucket_region", &form.region, window, cx)))
                .child(labelled("settings_bucket_endpoint", &form.endpoint, window, cx))
                .child(labelled("settings_bucket_bucket_name", &form.bucket_name, window, cx))
                .child(pair(labelled("settings_bucket_access_key", &form.access_key, window, cx), labelled("settings_bucket_secret_key", &form.secret_key, window, cx)))
                .child(
                    div()
                        .id("bucket-path-style")
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(form) = this.files_of(&Owner::Me).and_then(|f| f.form.as_mut()) {
                                form.path_style = !form.path_style;
                            }
                            cx.notify();
                        }))
                        .child(ui::checkbox("bucket-path-style-box", path_style, cx).on_click(ui::keyed_click(cx.listener(|this, _, _, cx| {
                            if let Some(form) = this.files_of(&Owner::Me).and_then(|f| f.form.as_mut()) {
                                form.path_style = !form.path_style;
                            }
                            cx.notify();
                        }))))
                        .child(note),
                )
                .child(pair(labelled("settings_bucket_total_limit", &form.max_mb, window, cx), labelled("settings_bucket_file_limit_label", &form.upload_mb, window, cx)))
                .child(div().text_size(px(13.)).text_color(th.c.ink2).child(t("settings_bucket_limits_note")))
                .child(
                    div()
                        .pt(px(4.))
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(ui::button("bucket-cancel", t("settings_cancel"), Variant::Quiet, Size::Md, false, cx).on_click(cx.listener(|this, _, _, cx| {
                            if let Some(f) = this.files_of(&Owner::Me) {
                                f.form = None;
                            }
                            cx.notify();
                        })))
                        .child(save),
                );
            out.push(recipes::group(Some(if editing { t("settings_bucket_edit_title") } else { t("settings_bucket_new_title") }), None, true, vec![inside.into_any_element()], cx));
        } else {
            out.push(
                div()
                    .flex()
                    .child(ui::button("bucket-add", t("settings_bucket_add"), Variant::Secondary, Size::Md, false, cx).flex_row_reverse().child(ui::lucide("plus", 15., th.c.accent_text)).on_click(cx.listener(|this, _, _, cx| this.open_bucket_form(&Owner::Me, None, cx))))
                    .into_any_element(),
            );
        }
        let Some(f) = self.settings.as_ref().map(|s| &s.files) else { return out };
        if f.buckets_loading {
            out.push(div().flex().flex_col().gap(px(8.)).children((0..3).map(|_| div().h(px(64.)).rounded(radius::ROW).bg(th.c.secondary_fill))).into_any_element());
        } else if f.buckets.is_empty() {
            out.push(
                div()
                    .py(px(48.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .text_color(th.c.ink2)
                    .child(div().mb(px(12.)).child(ui::lucide("database", 36., th.c.ink2)))
                    .child(div().text_size(px(14.5)).child(t("settings_buckets_none")))
                    .into_any_element(),
            );
        } else {
            let mut list = recipes::card(cx);
            let hover = th.c.hover_soft;
            for (i, b) in f.buckets.clone().into_iter().enumerate() {
                let group = SharedString::from(format!("bucket-{}", b.id));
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
                                recipes::tag(t("settings_bucket_active").to_uppercase(), crate::theme::mix_alpha(th.c.alive, 0.2), th.c.alive_text)
                            } else {
                                recipes::tag(t("settings_bucket_inactive").to_uppercase(), th.c.secondary_fill, th.c.ink2)
                            }),
                    )
                    .child(div().mt(px(2.)).truncate().text_size(px(13.)).text_color(th.c.ink2).child(format!("{} · {}", b.bucket_name, b.endpoint)));
                let mb = |bytes: u64, digits: usize| format!("{:.*}", digits, bytes as f64 / (1024. * 1024.));
                if let Some(max) = b.max_bytes.filter(|m| *m > 0) {
                    let pct = usage_percent(b.used_bytes, max);
                    info = info.child(
                        div()
                            .mt(px(6.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().flex().items_center().justify_between().text_size(px(12.)).text_color(th.c.ink2).child(tv("settings_bucket_usage", &[("used", mb(b.used_bytes, 1).into()), ("max", mb(max, 0).into())])).child(format!("{pct}%")))
                            .child(usage_bar(pct, cx))
                            .children(b.upload_limit_bytes.filter(|u| *u > 0).map(|u| div().text_size(px(12.)).text_color(th.c.ink2).child(tv("settings_bucket_file_limit", &[("size", mb(u, 0).into())])))),
                    );
                } else if let Some(u) = b.upload_limit_bytes.filter(|u| *u > 0) {
                    info = info.child(div().mt(px(2.)).text_size(px(12.)).text_color(th.c.ink2).child(tv("settings_bucket_file_limit", &[("size", mb(u, 0).into())])));
                }
                let toggling = f.toggling.as_deref() == Some(b.id.as_str());
                let (b1, b2, b3, b4) = (b.clone(), b.clone(), b.clone(), b.clone());
                let me = crate::store::store(cx).read(cx).state.me().map(str::to_string).unwrap_or_default();
                let busy = self.transfers.active(&me).is_some();
                let moving = self.transfers.moving_bucket.as_deref() == Some(b.id.as_str());
                let tools = div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .opacity(0.)
                    .group_hover(group.clone(), |s| s.opacity(1.))
                    .child(
                        ui::icon_button(SharedString::from(format!("bucket-toggle-{}", b.id)), if b.is_active { "x" } else { "check" }, Size::Md, false, toggling, cx.listener(move |this, _, _, cx| this.toggle_bucket(&Owner::Me, b1.clone(), cx)), cx)
                            .tooltip(ui::tooltip::tip(if b.is_active { t("settings_bucket_deactivate") } else { t("settings_bucket_activate") }, None)),
                    )
                    .child(
                        ui::icon_button(SharedString::from(format!("bucket-move-{}", b.id)), if moving { "loader-2" } else { "arrow-right-left" }, Size::Md, false, moving || busy, cx.listener(move |this, _, _, cx| this.open_move_bucket(&Owner::Me, b4.clone(), cx)), cx)
                            .tooltip(ui::tooltip::tip(if busy { t("settings_transfer_wait") } else { t("settings_bucket_move_files") }, None)),
                    )
                    .child(ui::icon_button(SharedString::from(format!("bucket-edit-{}", b.id)), "pencil", Size::Md, false, false, cx.listener(move |this, _, _, cx| this.open_bucket_form(&Owner::Me, Some(b2.clone()), cx)), cx).tooltip(ui::tooltip::tip(t("settings_edit"), None)))
                    .child(recipes::danger_icon_button(SharedString::from(format!("bucket-del-{}", b.id)), "trash-2", cx).tooltip(ui::tooltip::tip(t("settings_delete"), None)).on_click(cx.listener(move |this, _, _, cx| this.delete_bucket(&Owner::Me, b3.clone(), cx))));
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
        }
        out
    }

    /// The sheets over the Files sections: TextFilePreview and BucketFilesDialog.
    pub(crate) fn files_dialogs(&mut self, owner: &Owner, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let owner = owner.clone();
        let th = theme(cx).clone();
        let mut out = vec![];
        let Some(f) = self.files_ref(&owner) else { return out };
        if let Some(p) = f.text_preview.as_ref() {
            let mut body: Vec<AnyElement> = vec![];
            match &p.text {
                None => body.push(div().py(px(24.)).text_center().text_size(px(13.)).text_color(th.c.ink2).child(t("media_text_preview_loading")).into_any_element()),
                Some(Err(e)) => body.push(div().py(px(24.)).text_center().text_size(px(13.)).text_color(th.c.danger).child(e.clone()).into_any_element()),
                Some(Ok((text, truncated))) => {
                    let copy_text = text.clone();
                    let o = owner.clone();
                    body.push(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.))
                            .when(p.copied, |d| d.child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(th.c.alive_text).child(t("media_text_preview_copied"))))
                            .child(ui::icon_button("text-copy", "copy", Size::Md, false, false, cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                                if let Some(p) = this.files_of(&o).and_then(|f| f.text_preview.as_mut()) {
                                    p.copied = true;
                                }
                                cx.notify();
                                let o = o.clone();
                                cx.spawn(async move |this, cx| {
                                    cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                                    let _ = this.update(cx, |this, cx| {
                                        if let Some(p) = this.files_of(&o).and_then(|f| f.text_preview.as_mut()) {
                                            p.copied = false;
                                        }
                                        cx.notify();
                                    });
                                })
                                .detach();
                            }), cx).tooltip(ui::tooltip::tip(t("media_text_preview_copy"), None)))
                            .into_any_element(),
                    );
                    let h = (f32::from(window.viewport_size().height) * 0.6).min(520.);
                    // fieldClass("area"): its hairline a border inside its box, its fill within it, and the text scrolling
                    // inside the border, its padding 1 px less (#800). The fill is the box's, not the text's, which would
                    // scroll it away.
                    body.push(
                        div()
                            .relative()
                            .h(px(h))
                            .rounded(radius::CONTROL)
                            .border_1()
                            .border_color(th.c.line)
                            .child(ui::padding_fill(th.c.card, radius::CONTROL - px(1.)))
                            .child(
                                div()
                                    .id("text-preview")
                                    .size_full()
                                    .overflow_y_scroll()
                                    .px(px(11.))
                                    .py(px(7.))
                                    .font_family(faces::MONO)
                                    .text_size(px(13.5))
                                    .line_height(relative(1.4))
                                    .text_color(th.c.ink)
                                    .child(text.clone()),
                            )
                            .into_any_element(),
                    );
                    if *truncated {
                        body.push(div().text_size(px(12.)).text_color(th.c.ink2).child(tv("media_text_preview_truncated", &[("size", tv("format_size_mb", &[("size", "1".into())]).into())])).into_any_element());
                    }
                }
            }
            let view = cx.entity().downgrade();
            let o = owner.clone();
            out.push(
                ui::sheet::sheet(ui::sheet::SheetParts { title: p.filename.clone().into(), description: Some(t("media_text_preview_description").into()), body, foot: vec![], width: 520., lead: None, close_outside: true }, move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if let Some(f) = this.files_of(&o) {
                            f.text_preview = None;
                        }
                        cx.notify();
                    });
                }, window, cx)
                .into_any_element(),
            );
        }
        let Some(f) = self.files_ref(&owner) else { return out };
        if let Some(r) = f.bucket_files.as_ref() {
            let mut body = vec![div().text_size(px(13.5)).line_height(relative(1.4)).font_family(faces::CONTENT).text_color(th.c.ink2).child(tv("storage_bucket_files_description", &[("count", r.files.into()), ("name", r.bucket.name.clone().into())])).into_any_element()];
            if let Some(e) = &r.error {
                body.push(recipes::callout_text(Tone::Danger, e.clone(), cx).into_any_element());
            }
            let deleting = r.deleting;
            let close = {
                let view = cx.entity().downgrade();
                let o = owner.clone();
                move |_: &mut Window, cx: &mut gpui::App| {
                    let _ = view.update(cx, |this, cx| {
                        if let Some(f) = this.files_of(&o).filter(|f| f.bucket_files.as_ref().is_some_and(|r| !r.deleting)) {
                            f.bucket_files = None;
                        }
                        cx.notify();
                    });
                }
            };
            let cancel = close.clone();
            let mut delete = ui::button("bucket-files-delete", if deleting { t("storage_bucket_files_deleting") } else { t("storage_bucket_files_delete") }, Variant::Danger, Size::Md, deleting, cx);
            if !deleting {
                let o = owner.clone();
                delete = delete.on_click(cx.listener(move |this, _, _, cx| this.delete_bucket_with_files(&o, cx)));
            }
            let (bucket, o) = (r.bucket.clone(), owner.clone());
            let foot = vec![
                ui::button("bucket-files-cancel", t("settings_cancel"), Variant::Quiet, Size::Md, deleting, cx).on_click(move |_, w, cx| cancel(w, cx)).into_any_element(),
                ui::button("bucket-files-move", t("storage_bucket_files_move"), Variant::Secondary, Size::Md, deleting, cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(f) = this.files_of(&o).filter(|f| f.bucket_files.as_ref().is_some_and(|r| !r.deleting)) {
                            f.bucket_files = None;
                        }
                        this.open_move_bucket(&o, bucket.clone(), cx);
                    }))
                    .into_any_element(),
                delete.into_any_element(),
            ];
            out.push(ui::sheet::dialog(ui::sheet::SheetParts { title: tv("storage_bucket_files_title", &[("count", r.files.into())]).into(), description: None, body, foot, width: 448., lead: None, close_outside: true }, close, window, cx).into_any_element());
        }
        out
    }
}

/// A usage bar: a 6 px track, filled in the usage's tone.
pub fn usage_bar(percent: u32, cx: &gpui::App) -> gpui::Div {
    let th = theme(cx);
    div().h(px(6.)).w_full().overflow_hidden().rounded_full().bg(th.c.toggle_off).child(div().h_full().w(relative(percent as f32 / 100.)).rounded_full().bg(usage_tone(percent, th)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_usage_read_as_the_lists_write_them() {
        assert_eq!(usage_percent(0, 0), 0);
        assert_eq!(usage_percent(50, 200), 25);
        assert_eq!(usage_percent(500, 200), 100);
    }

    #[test]
    fn a_text_file_is_known_by_its_type_or_else_its_name() {
        assert!(is_text("text/plain", "notes"));
        assert!(is_text("application/json", "x.bin"));
        assert!(is_text("", "main.rs"));
        assert!(is_text("application/octet-stream", "notes.md"));
        assert!(!is_text("application/pdf", "notes.txt"));
        assert!(!is_text("", ".env"));
        assert!(!is_text("", "archive.zip"));
        assert!(is_image("IMAGE/PNG"));
        assert!(is_image("image/png; charset=binary"));
        assert!(!is_image("image/svg+xml"));
        assert!(!is_image("IMAGE/SVG+XML; charset=utf-8"));
        assert!(!is_image("image/x-xml"));
        assert!(!is_image("text/plain"));
    }

    /// A picture's thumbnail is clipped to its 40 px tile by a box of its own: GPUI paints a picture that covers its box
    /// at its covering size, past its bounds, over the row's text and the rows next to it (#439). The button itself
    /// clips nothing, so its focus ring shows.
    #[test]
    fn a_pictures_thumbnail_is_clipped_to_its_tile() {
        let file = include_str!("files.rs").replace("\r\n", "\n");
        let code = &file[..file.find("#[cfg(test)]").unwrap()];
        let thumb = &code[code.find("format!(\"att-thumb-{}\", a.id)").unwrap()..];
        let thumb = &thumb[..thumb.find(".focus_stop(").unwrap()];
        assert!(thumb.contains(".child(div().size(px(40.)).rounded(radius::TILE).overflow_hidden().child(crate::ui::picture::unkept_picture(src.clone(), 40., 40., ObjectFit::Cover)"));
        assert_eq!(thumb.matches("overflow_hidden()").count(), 1, "the box, not the button");
    }

    #[test]
    fn an_attachments_list_lays_out_the_rows_in_view_and_spaces_the_rest() {
        // The first 30 before the list is placed; then those from the top of the view to its bottom, 10 more each side.
        assert_eq!(attachment_rows(1000, 0., 900.), (0, (900. / ATTACHMENT_ROW).ceil() as usize + 10));
        let top = 400. * ATTACHMENT_ROW;
        assert_eq!(attachment_rows(1000, top, top + 900.), (390, 400 + (900. / ATTACHMENT_ROW).ceil() as usize + 10));
        // The view past the list's end, and a list shorter than the view.
        assert_eq!(attachment_rows(1000, 2000. * ATTACHMENT_ROW, 2001. * ATTACHMENT_ROW), (1000, 1000));
        assert_eq!(attachment_rows(5, 0., 900.), (0, 5));
        // The spacers stand as tall as the rows they hold the place of: the first row has no line above it.
        assert_eq!(attachment_rows_height(0, 3), 3. * ATTACHMENT_ROW - 1.);
        assert_eq!(attachment_rows_height(3, 5), 2. * ATTACHMENT_ROW);
        assert_eq!(attachment_rows_height(0, 1) + attachment_rows_height(1, 1000), attachment_rows_height(0, 1000));
    }

    /// Settings' and a Space's attachments lists lay out the rows in view alone, each as tall as its spacer counts it,
    /// and their thumbnails let go of their frames and bytes once out of view.
    #[test]
    fn both_attachments_lists_keep_only_the_rows_in_view() {
        for (name, file) in [("settings", include_str!("files.rs")), ("space settings", include_str!("../space_settings/files.rs"))] {
            let file = file.replace("\r\n", "\n");
            let code = &file[..file.find("#[cfg(test)]").unwrap()];
            let list = &code[code.rfind("attachment_rows_in(n, ").unwrap()..];
            assert!(list.contains("attachment_list(n, (start, end), "), "{name}");
            assert!(list.contains("shown.into_iter().enumerate().take(end).skip(start)"), "{name}");
            assert!(list.contains(".h(px(attachment_row_height(i)))"), "{name}");
            assert!(list.contains("list.child(div().flex_none().h(px(attachment_rows_height(end, n))))"), "{name}");
            assert!(list.contains("crate::ui::picture::unkept_picture(src.clone(), 40., 40., ObjectFit::Cover)"), "{name}");
            assert!(!list.contains("crate::ui::picture::picture("), "{name}");
        }
    }

    /// The rows laid out come from the box the frame before placed: a frame that finds others in view draws again, as a
    /// long scroll jumps past every row laid out.
    #[test]
    fn an_attachments_list_draws_again_when_other_rows_are_in_view() {
        let file = include_str!("files.rs").replace("\r\n", "\n");
        let list = &file[file.find("pub(crate) fn attachment_list(").unwrap()..];
        let list = &list[..list.find("\n}\n").unwrap()];
        assert!(list.contains("list.set(b);\n                    if attachment_rows_in(n, b, window) != rows {\n                        window.request_animation_frame();"));
    }

    /// GPUI's frames give back the room of the element states a long list took once a frame uses a quarter of it: each
    /// state is kept by its element's whole id, about 1.3 KB.
    #[test]
    fn a_frame_gives_back_the_room_of_element_states_it_no_longer_uses() {
        let window = include_str!("../../vendor/gpui/src/window.rs").replace("\r\n", "\n");
        let clear = &window[window.find("pub(crate) fn clear(&mut self) {").unwrap()..];
        let clear = &clear[..clear.find("self.mouse_listeners.clear();").unwrap()];
        assert!(clear.contains("let used = self.accessed_element_states.len().max(256);"));
        assert!(clear.contains("if self.element_states.capacity() > 4 * used {\n            self.element_states.shrink_to(2 * used);"));
        assert!(clear.contains("if self.accessed_element_states.capacity() > 4 * used {\n            self.accessed_element_states.shrink_to(2 * used);"));
    }
}
