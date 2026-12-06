//! Moving files between the user's storages (lib/storage-transfers.ts, stores/storage-transfers.svelte.ts,
//! file-picker.svelte.ts, MoveFilesDialog, StorageTransferCard, FilePickerBar and StorageTransferFailures): the files of
//! a storage picked (by hand, or by their kinds), or a whole bucket's, moved to another storage; the transfer under way
//! as a card with its progress and Cancel; its end told in a toast, with Show for the files that didn't move.
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, AppContext, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative,
};
use serde::Deserialize;

use super::files::{Owner, StorageBucket, StorageStatus, UserAttachment, list_file_size};
use super::recipes::{self, Tone};
use crate::i18n::{Arg, t, tv};
use crate::shell::AppView;
use crate::theme::{faces, radius, theme};
use crate::ui::{self, Size, Variant, toast::Kind};

pub mod status {
    pub const QUEUED: u8 = 0;
    pub const MOVING: u8 = 1;
    pub const DONE: u8 = 2;
    pub const FAILED: u8 = 3;
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct StorageTransfer {
    pub id: String,
    pub owner_id: String,
    pub started_by: String,
    pub source_bucket_id: Option<String>,
    pub target_bucket_id: Option<String>,
    pub keep_source: bool,
    pub status: u8,
    pub error: Option<String>,
    pub total_files: u64,
    pub total_bytes: u64,
    pub moved_files: u64,
    pub moved_bytes: u64,
    pub skipped_files: u64,
    pub failed_files: u64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct TransferFile {
    pub attachment_id: String,
    pub filename: String,
    pub size_bytes: u64,
    pub error: Option<String>,
}

/// isTransferActive: queued or moving.
pub fn is_active(t: &StorageTransfer) -> bool {
    t.status == status::QUEUED || t.status == status::MOVING
}

fn files_done(t: &StorageTransfer) -> u64 {
    t.moved_files + t.skipped_files + t.failed_files
}

/// isLaterTransfer: a transfer only moves forward (queued, moving, ended) and its counts only grow.
pub fn is_later(next: &StorageTransfer, prev: &StorageTransfer) -> bool {
    let stage = |t: &StorageTransfer| if is_active(t) { t.status } else { status::DONE };
    if stage(next) != stage(prev) {
        return stage(next) > stage(prev);
    }
    files_done(next) >= files_done(prev)
}

/// transferProgress: its files done of its total, and the percent of its bytes moved.
pub fn progress(t: &StorageTransfer) -> (u64, u64, u32) {
    let done = files_done(t);
    let ratio = if t.total_bytes > 0 {
        t.moved_bytes as f64 / t.total_bytes as f64
    } else if t.total_files > 0 {
        done as f64 / t.total_files as f64
    } else {
        0.
    };
    (done, t.total_files, ((ratio * 100.).floor()).clamp(0., 100.) as u32)
}

/// FILE_KINDS and fileKind: a file's kind by its content type, as the API sorts it.
pub const FILE_KINDS: [&str; 4] = ["image", "video", "audio", "other"];

fn is_token(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| (c as u32) > 0x20 && (c as u32) < 0x7f && !"()<>@,;:\\\"/[]?=".contains(c))
}

pub fn file_kind(content_type: &str) -> &'static str {
    let main = content_type.split(';').next().unwrap_or("").trim().to_lowercase();
    let parts: Vec<&str> = main.split('/').collect();
    if parts.len() != 2 || !is_token(parts[0]) || !is_token(parts[1]) {
        return "other";
    }
    match parts[0] {
        "image" => "image",
        "video" => "video",
        "audio" => "audio",
        _ => "other",
    }
}

fn kind_label(kind: &str) -> String {
    t(match kind {
        "image" => "storage_kind_images",
        "video" => "storage_kind_videos",
        "audio" => "storage_kind_audio",
        _ => "storage_kind_other",
    })
}

/// MAX_PICKED_FILES: the most files a transfer takes by ID.
pub const MAX_PICKED_FILES: usize = 1000;

/// shownFiles: the files the kind filters let through, all of them when none is on.
pub fn shown_files<'a>(files: &'a [UserAttachment], kinds: &[&str]) -> Vec<&'a UserAttachment> {
    files.iter().filter(|f| kinds.is_empty() || kinds.contains(&file_kind(&f.content_type))).collect()
}

/// How a transfer takes files from its source: every one, some kinds, or some IDs.
#[derive(Clone, Debug, PartialEq)]
pub enum Filter {
    All,
    Kinds(Vec<&'static str>),
    Ids(Vec<String>),
}

/// transferFilter: none when the picked files are all of the list, the kinds when a kind filter is on and every file it
/// shows is picked, their IDs otherwise.
pub fn transfer_filter(files: &[UserAttachment], kinds: &[&'static str], picked: &HashSet<String>) -> Filter {
    let picked_files: Vec<&UserAttachment> = files.iter().filter(|f| picked.contains(&f.id)).collect();
    let exactly = |list: &[&UserAttachment]| list.len() == picked_files.len() && list.iter().all(|f| picked.contains(&f.id));
    let all: Vec<&UserAttachment> = files.iter().collect();
    if kinds.is_empty() && exactly(&all) {
        return Filter::All;
    }
    if !kinds.is_empty() && exactly(&shown_files(files, kinds)) {
        return Filter::Kinds(kinds.to_vec());
    }
    Filter::Ids(picked_files.iter().map(|f| f.id.clone()).collect())
}

/// A storage files can move from or to.
#[derive(Clone, Debug)]
pub struct Choice {
    /// "default" or a bucket's ID.
    pub id: String,
    pub name: String,
    pub is_bucket: bool,
    pub active: bool,
    pub max_bytes: Option<u64>,
    pub used_bytes: u64,
    pub file_limit: Option<u64>,
}

pub fn choices(status: Option<&StorageStatus>, buckets: &[StorageBucket]) -> Vec<Choice> {
    let mut out = vec![];
    if let Some(s) = status {
        out.push(Choice { id: "default".into(), name: t("storage_default_name"), is_bucket: false, active: !buckets.iter().any(|b| b.is_active), max_bytes: Some(s.max_bytes), used_bytes: s.used_bytes, file_limit: Some(s.upload_limit_bytes) });
    }
    out.extend(buckets.iter().map(|b| Choice { id: b.id.clone(), name: b.name.clone(), is_bucket: true, active: b.is_active, max_bytes: b.max_bytes.filter(|m| *m > 0), used_bytes: b.used_bytes, file_limit: b.upload_limit_bytes.filter(|m| *m > 0) }));
    out
}

/// targetRoom: the files within the target's per-file limit go, and must fit in what its total leaves.
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub files: usize,
    pub bytes: u64,
    pub skipped: usize,
    pub free: Option<u64>,
    pub fits: bool,
}

pub fn target_room(target: &Choice, sizes: &[u64]) -> Room {
    let going: Vec<u64> = sizes.iter().copied().filter(|s| target.file_limit.is_none_or(|l| *s <= l)).collect();
    let bytes = going.iter().sum();
    let (files, skipped) = (going.len(), sizes.len() - going.len());
    match target.max_bytes {
        None => Room { files, bytes, skipped, free: None, fits: true },
        Some(max) => Room { files, bytes, skipped, free: Some(max.saturating_sub(target.used_bytes)), fits: target.used_bytes + bytes <= max },
    }
}

/// storageCase: how a sentence names a storage: "default", "named" or "unknown".
fn storage_case(bucket: Option<&str>, name: Option<&str>) -> &'static str {
    match (bucket, name) {
        (None, _) => "default",
        (Some(_), Some(n)) if !n.is_empty() => "named",
        _ => "unknown",
    }
}

/// transferReason: why a transfer stopped, in the app's words.
fn transfer_reason(error: &str) -> String {
    match error {
        "target full" => t("storage_transfer_reason_target_full"),
        "a bucket of the transfer is gone" => t("storage_transfer_reason_bucket_gone"),
        "internal error" => t("storage_transfer_reason_internal"),
        e => match unreachable_why(e, "unreachable: ") {
            Some((side, why, status)) => tv("storage_transfer_reason_unreachable", &[("side", side.into()), ("why", why.into()), ("status", status.into())]),
            None => e.to_string(),
        },
    }
}

/// transferFileReason: why a file didn't move, in the app's words.
fn file_reason(error: &str) -> String {
    match error {
        "not in the source" => t("storage_file_reason_not_in_source"),
        "the source has other content than was uploaded" => t("storage_file_reason_other_content"),
        "size mismatch in the source" => t("storage_file_reason_source_size"),
        "size mismatch in the target" => t("storage_file_reason_target_size"),
        "the target has another file under its key" => t("storage_file_reason_target_has_other"),
        e => match e.strip_prefix("the ").and_then(|r| unreachable_why(r, "refused it: ")) {
            Some((side, why, status)) => tv("storage_file_reason_refused", &[("side", side.into()), ("why", why.into()), ("status", status.into())]),
            None => transfer_reason(e),
        },
    }
}

/// The side, why and status of "source unreachable: answered 403" and the like.
fn unreachable_why(e: &str, joint: &str) -> Option<(String, String, String)> {
    let (side, rest) = e.split_once(' ')?;
    if side != "source" && side != "target" {
        return None;
    }
    let why = rest.strip_prefix(joint)?;
    let (kind, status) = match why {
        "refused the credentials" => ("refused", String::new()),
        "has no such bucket" => ("missing", String::new()),
        "kept nothing" if joint == "unreachable: " => ("kept_nothing", String::new()),
        "didn't answer" => ("other", String::new()),
        w => match w.strip_prefix("answered ") {
            Some(n) if n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty() => ("status", n.to_string()),
            _ => return None,
        },
    };
    Some((side.to_string(), kind.to_string(), status))
}

/// transferEndNotice: what to tell of a transfer that ended.
pub fn end_notice(tr: &StorageTransfer, target: Option<&str>) -> (String, Kind) {
    let to = storage_case(tr.target_bucket_id.as_deref(), target);
    let named = to != "unknown";
    let counts: Vec<(&str, Arg)> = vec![("moved", tr.moved_files.into()), ("total", tr.total_files.into()), ("failed", tr.failed_files.into()), ("skipped", tr.skipped_files.into()), ("to", to.into()), ("target", target.unwrap_or("").into())];
    match tr.status {
        status::DONE => {
            let left = match (tr.failed_files > 0, tr.skipped_files > 0) {
                (true, true) => Some("both"),
                (true, false) => Some("failed"),
                (false, true) => Some("skipped"),
                _ => None,
            };
            match left {
                None => {
                    let mut c = counts;
                    c.push(("count", tr.moved_files.into()));
                    (tv(if named { "storage_transfer_done_to" } else { "storage_transfer_done" }, &c), Kind::Success)
                }
                Some(left) => {
                    let mut c = counts;
                    c.push(("left", left.into()));
                    (tv(if named { "storage_transfer_done_partly_to" } else { "storage_transfer_done_partly" }, &c), if tr.failed_files > 0 { Kind::Error } else { Kind::Success })
                }
            }
        }
        status::FAILED => match tr.error.as_deref() {
            Some(e) => {
                let mut c = counts;
                c.push(("reason", transfer_reason(e).into()));
                (tv(if named { "storage_transfer_failed_to_reason" } else { "storage_transfer_failed_reason" }, &c), Kind::Error)
            }
            None => (tv(if named { "storage_transfer_failed_to" } else { "storage_transfer_failed" }, &counts), Kind::Error),
        },
        _ => (tv(if named { "storage_transfer_cancelled_to" } else { "storage_transfer_cancelled" }, &counts), Kind::Info),
    }
}

/// MoveFilesDialog's state.
pub struct MoveDialog {
    /// Whose files it moves.
    pub owner: Owner,
    pub source: String,
    pub files: Vec<u64>,
    pub filter: Filter,
    pub target: String,
    pub keep_source: bool,
    pub make_active: bool,
    pub starting: bool,
    pub error: Option<String>,
    pub target_bounds: std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
    pub target_open: bool,
}

/// StorageTransferFailures' state: a page at a time of the files that didn't move.
pub struct Failures {
    pub owner: Owner,
    pub transfer: StorageTransfer,
    pub files: Vec<TransferFile>,
    pub loading: bool,
    pub error: Option<String>,
    pub has_more: bool,
}

const FAILURES_PAGE: usize = 100;
const POLL: Duration = Duration::from_secs(5);
const STALE: Duration = Duration::from_secs(4);

/// The transfers the app knows of, by ID.
#[derive(Default)]
pub struct Transfers {
    pub by_id: HashMap<String, StorageTransfer>,
    pub seen_at: HashMap<String, Instant>,
    pub bucket_names: HashMap<String, String>,
    pub failures: Option<Failures>,
    pub move_dialog: Option<MoveDialog>,
    pub cancelling: Option<String>,
    pub moving_bucket: Option<String>,
    /// The owners whose poll runs (while their files' sections show).
    pub watching: HashSet<Owner>,
}

impl Transfers {
    /// The queued or moving transfer of an owner: there's one at most.
    pub fn active(&self, owner: &str) -> Option<&StorageTransfer> {
        self.by_id.values().find(|t| t.owner_id == owner && is_active(t))
    }

    fn name(&self, bucket: Option<&str>) -> Option<String> {
        bucket.and_then(|b| self.bucket_names.get(b).cloned())
    }
}

impl AppView {
    /// Whose a transfer is: the user's, or else its Space's.
    pub(crate) fn owner_of_transfer(&self, tr: &StorageTransfer, cx: &gpui::App) -> Owner {
        let me = crate::store::store(cx).read(cx).state.me().map(str::to_string).unwrap_or_default();
        if tr.owner_id == me { Owner::Me } else { Owner::Space(tr.owner_id.clone()) }
    }

    /// Whether an owner's files show: Settings' Attachments or S3 buckets, or a Space's Storage or Attachments.
    fn files_showing(&self, owner: &Owner) -> bool {
        match owner {
            Owner::Me => self.settings.is_some() && matches!(self.settings_section, super::Section::Attachments | super::Section::Buckets),
            Owner::Space(id) => self.space_settings.as_ref().is_some_and(|s| &s.space_id == id && matches!(s.section, crate::space_settings::SpaceSection::Storage | crate::space_settings::SpaceSection::Attachments)),
        }
    }

    /// set: a state of a transfer, unless the one known is later; an end is told (live: an end first heard of in an
    /// event is told too, while a list's ended transfers are old news).
    pub(crate) fn transfer_set(&mut self, tr: StorageTransfer, live: bool, cx: &mut Context<Self>) {
        let prev = self.transfers.by_id.get(&tr.id).cloned();
        if prev.as_ref().is_some_and(|p| !is_later(&tr, p)) {
            return;
        }
        self.transfers.seen_at.insert(tr.id.clone(), Instant::now());
        self.transfers.by_id.insert(tr.id.clone(), tr.clone());
        let ended = !is_active(&tr) && prev.as_ref().map(is_active).unwrap_or(live);
        if ended {
            let (text, kind) = end_notice(&tr, self.transfers.name(tr.target_bucket_id.as_deref()).as_deref());
            if tr.failed_files > 0 {
                let failed = tr.clone();
                let show: crate::ui::toast::Action = std::rc::Rc::new(move |this, cx| this.open_failures(failed.clone(), cx));
                self.toast_with(text, kind, Duration::from_secs(12), Some((t("storage_transfer_failures_show"), show)), cx);
            } else {
                self.toast_with(text, kind, Duration::from_secs(6), None, cx);
            }
            // The lists show where the files are now.
            let owner = self.owner_of_transfer(&tr, cx);
            if self.files_showing(&owner) {
                let lists = match &owner {
                    Owner::Me => self.settings_section == super::Section::Attachments,
                    Owner::Space(_) => self.space_settings.as_ref().is_some_and(|s| s.section == crate::space_settings::SpaceSection::Attachments),
                };
                if lists {
                    self.load_attachments(&owner, cx);
                } else {
                    self.load_buckets(&owner, cx);
                }
            }
        }
        cx.notify();
    }

    /// watch: the user's transfers loaded, then the active one read again while no state of it came for a while, for as
    /// long as Settings shows their files.
    pub(crate) fn watch_transfers(&mut self, owner: &Owner, cx: &mut Context<Self>) {
        if !self.transfers.watching.insert(owner.clone()) {
            return;
        }
        let (owner, base) = (owner.clone(), owner.base());
        cx.spawn(async move |this, cx| {
            let b = base.clone();
            let list = cx.background_spawn(async move { crate::api::get::<Vec<StorageTransfer>>(&format!("{b}/storage/transfers")) }).await;
            let _ = this.update(cx, |this, cx| match list {
                Ok(list) => list.into_iter().for_each(|tr| this.transfer_set(tr, false, cx)),
                Err(e) => log::warn!("[transfers] Failed to load the transfers: {e}"),
            });
            loop {
                cx.background_executor().timer(POLL).await;
                let stale: Option<Vec<String>> = this
                    .update(cx, |this, _| {
                        if !this.files_showing(&owner) {
                            this.transfers.watching.remove(&owner);
                            return None;
                        }
                        Some(this.transfers.by_id.values().filter(|t| is_active(t) && this.transfers.seen_at.get(&t.id).is_none_or(|s| s.elapsed() >= STALE)).map(|t| t.id.clone()).collect())
                    })
                    .ok()
                    .flatten();
                let Some(stale) = stale else { break };
                for id in stale {
                    let b = base.clone();
                    let read = cx.background_spawn(async move { crate::api::get::<StorageTransfer>(&format!("{b}/storage/transfers/{id}")) }).await;
                    match read {
                        Ok(tr) => {
                            let _ = this.update(cx, |this, cx| this.transfer_set(tr, false, cx));
                        }
                        Err(e) => log::warn!("[transfers] Failed to re-read a transfer: {e}"),
                    }
                }
            }
        })
        .detach();
    }

    fn cancel_transfer(&mut self, tr: StorageTransfer, cx: &mut Context<Self>) {
        let base = self.owner_of_transfer(&tr, cx).base();
        self.transfers.cancelling = Some(tr.id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let id = tr.id.clone();
            let res = cx
                .background_spawn(async move {
                    match crate::api::request("POST", &format!("{base}/storage/transfers/{id}/cancel"), None, crate::api::ANSWER_MS) {
                        Err(e) if !e.downcast_ref::<crate::api::ApiError>().is_some_and(|a| a.status == 409) => Err(e),
                        _ => crate::api::get::<StorageTransfer>(&format!("{base}/storage/transfers/{id}")),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(tr) => this.transfer_set(tr, false, cx),
                    Err(e) => {
                        this.transfers.cancelling = None;
                        this.toast(crate::api::api_error(&e, &t("storage_transfer_cancel_failed")), Kind::Error, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// StorageTransferCard: the user's transfer under way, with its progress and Cancel.
    pub(crate) fn transfer_card(&mut self, owner: &Owner, cx: &mut Context<Self>) -> Option<AnyElement> {
        let me = crate::store::store(cx).read(cx).state.me().map(str::to_string)?;
        let tr = self.transfers.active(&owner.id(&me))?.clone();
        let th = theme(cx).clone();
        let names = |b: Option<&str>| -> Option<String> {
            let b = b?;
            self.files_ref(owner).and_then(|f| f.buckets.iter().find(|x| x.id == b).map(|x| x.name.clone())).or_else(|| self.transfers.name(Some(b)))
        };
        let (source, target) = (names(tr.source_bucket_id.as_deref()), names(tr.target_bucket_id.as_deref()));
        let (done, total, percent) = progress(&tr);
        let queued = tr.status == status::QUEUED;
        let line = tv(
            "storage_transfer_progress",
            &[
                ("state", (if queued { "queued" } else { "moving" }).into()),
                ("to", storage_case(tr.target_bucket_id.as_deref(), target.as_deref()).into()),
                ("target", target.clone().unwrap_or_default().into()),
                ("done", done.into()),
                ("total", total.into()),
                ("ratio", format!("{percent}%").into()),
            ],
        );
        let bytes = tv(
            "storage_transfer_bytes",
            &[("from", storage_case(tr.source_bucket_id.as_deref(), source.as_deref()).into()), ("source", source.unwrap_or_default().into()), ("moved", crate::i18n::format_file_size(tr.moved_bytes).into()), ("total", crate::i18n::format_file_size(tr.total_bytes).into())],
        );
        let cancelling = self.transfers.cancelling.as_deref() == Some(tr.id.as_str());
        let mut cancel = ui::button("transfer-cancel", if cancelling { t("storage_transfer_cancelling") } else { t("storage_transfer_cancel") }, Variant::Secondary, Size::Sm, cancelling, cx);
        if !cancelling {
            let tr2 = tr.clone();
            cancel = cancel.on_click(cx.listener(move |this, _, _, cx| this.cancel_transfer(tr2.clone(), cx)));
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .rounded(px(16.))
                .px(px(14.))
                .py(px(12.))
                .bg(th.c.card)
                .shadow(th.shadow.raised.clone())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(div().size(px(30.)).flex_none().rounded(radius::TILE).bg(th.c.secondary_fill).flex().items_center().justify_center().child(ui::lucide("arrow-right-left", 16., th.c.accent_text)))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .child(div().truncate().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(recipes::rich_text(&line, FontWeight::MEDIUM, Some(th.c.ink2))))
                                .child(div().truncate().text_size(px(12.)).text_color(th.c.ink2).child(bytes)),
                        )
                        .child(cancel),
                )
                .child(div().h(px(6.)).w_full().overflow_hidden().rounded_full().bg(th.c.toggle_off).child(div().h_full().w(relative(percent as f32 / 100.)).rounded_full().bg(th.c.alive)))
                .into_any_element(),
        )
    }

    /// openMovePicked: the files picked in a storage's list.
    pub(crate) fn open_move_picked(&mut self, owner: &Owner, cx: &mut Context<Self>) {
        let Some(f) = self.files_ref(owner) else { return };
        let Some(source) = f.listed.clone().filter(|l| l != "all") else { return };
        let kinds: Vec<&'static str> = f.kinds.clone();
        let filter = transfer_filter(&f.attachments, &kinds, &f.picked);
        let files: Vec<u64> = f.attachments.iter().filter(|a| f.picked.contains(&a.id)).map(|a| a.size_bytes).collect();
        let all = filter == Filter::All;
        self.open_move(owner, source, files, filter, all, cx);
    }

    /// openMoveBucket: all of a bucket's files, with fresh numbers for the room left in each storage.
    pub(crate) fn open_move_bucket(&mut self, owner: &Owner, bucket: StorageBucket, cx: &mut Context<Self>) {
        self.transfers.moving_bucket = Some(bucket.id.clone());
        let (owner, base) = (owner.clone(), owner.base());
        let is_space = matches!(owner, Owner::Space(_));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let id = bucket.id.clone();
            let res = cx
                .background_spawn(async move {
                    let files: Vec<UserAttachment> = crate::api::get(&format!("{base}/attachments?bucket={id}"))?;
                    // A Space has no quota: its choices are its buckets.
                    let status: Option<StorageStatus> = if is_space { None } else { Some(crate::api::get(&format!("{base}/storage"))?) };
                    let buckets: Vec<StorageBucket> = crate::api::get(&format!("{base}/buckets"))?;
                    Ok::<_, anyhow::Error>((files, status, buckets))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.transfers.moving_bucket = None;
                match res {
                    Ok((files, status, buckets)) => {
                        for b in &buckets {
                            this.transfers.bucket_names.insert(b.id.clone(), b.name.clone());
                        }
                        if let Some(f) = this.files_of(&owner) {
                            f.status = status;
                            f.buckets = buckets;
                        }
                        if files.is_empty() {
                            this.toast(tv("settings_bucket_no_files", &[("name", bucket.name.clone().into())]), Kind::Info, cx);
                        } else {
                            this.open_move(&owner, bucket.id.clone(), files.iter().map(|a| a.size_bytes).collect(), Filter::All, true, cx);
                        }
                    }
                    Err(e) => this.toast(crate::api::api_error(&e, &t("settings_bucket_files_load_failed")), Kind::Error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_move(&mut self, owner: &Owner, source: String, files: Vec<u64>, filter: Filter, takes_all: bool, cx: &mut Context<Self>) {
        let Some(f) = self.files_ref(owner) else { return };
        let choices = choices(f.status.as_ref(), &f.buckets);
        let targets: Vec<&Choice> = choices.iter().filter(|c| c.id != source).collect();
        let target = targets.iter().find(|c| c.active).or(targets.first()).map(|c| c.id.clone()).unwrap_or_default();
        self.transfers.move_dialog = Some(MoveDialog { owner: owner.clone(), source, files, filter, target, keep_source: false, make_active: takes_all, starting: false, error: None, target_bounds: Default::default(), target_open: false });
        cx.notify();
    }

    fn start_move(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.transfers.move_dialog.as_ref().map(|d| d.owner.clone()) else { return };
        let Some(f) = self.files_ref(&owner) else { return };
        let choices = choices(f.status.as_ref(), &f.buckets);
        let Some(d) = self.transfers.move_dialog.as_mut() else { return };
        let (Some(source), Some(target)) = (choices.iter().find(|c| c.id == d.source).cloned(), choices.iter().find(|c| c.id == d.target).cloned()) else { return };
        let room = target_room(&target, &d.files);
        if d.starting || room.files == 0 || !room.fits {
            return;
        }
        d.starting = true;
        d.error = None;
        let mut body = serde_json::json!({ "source": source.id, "target": target.id });
        match &d.filter {
            Filter::All => {}
            Filter::Kinds(k) => body["kinds"] = serde_json::json!(k),
            Filter::Ids(ids) => body["attachment_ids"] = serde_json::json!(ids),
        }
        if source.is_bucket && d.keep_source {
            body["keep_source"] = serde_json::json!(true);
        }
        let make_active = d.make_active && !target.active;
        let active_bucket = choices.iter().find(|c| c.is_bucket && c.active).map(|c| c.id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let path = format!("{}/storage/transfers", owner.base());
            let res = cx.background_spawn(async move { crate::api::request("POST", &path, Some(&body), crate::api::SLOW_ANSWER_MS) }).await;
            let created = match res {
                Ok(v) => serde_json::from_value::<StorageTransfer>(v).map_err(|e| e.to_string()),
                Err(e) => {
                    // transferStartError: a 413 says how much room it lacks.
                    let message = crate::api::api_error(&e, &t("storage_move_start_failed"));
                    let missing = e.downcast_ref::<crate::api::ApiError>().filter(|a| a.status == 413).and_then(|a| a.body.as_ref()).and_then(|b| b["missing_bytes"].as_u64());
                    Err(match missing {
                        Some(m) => tv("storage_move_start_failed_more_needed", &[("reason", message.into()), ("size", crate::i18n::format_file_size(m).into())]),
                        None => message,
                    })
                }
            };
            let _ = this.update(cx, |this, cx| {
                match created {
                    Ok(tr) => {
                        this.transfers.move_dialog = None;
                        this.transfer_set(tr, false, cx);
                        if let Some(f) = this.files_of(&owner) {
                            f.picked.clear();
                        }
                        this.load_buckets(&owner, cx);
                        if make_active {
                            this.activate_storage(&owner, target.clone(), active_bucket.clone(), cx);
                        }
                    }
                    Err(e) => {
                        if let Some(d) = this.transfers.move_dialog.as_mut() {
                            d.starting = false;
                            d.error = Some(e);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// activateStorage: a bucket activated, or for the default storage the active bucket deactivated.
    fn activate_storage(&mut self, owner: &Owner, target: Choice, active_bucket: Option<String>, cx: &mut Context<Self>) {
        let (owner, base) = (owner.clone(), owner.base());
        cx.spawn(async move |this, cx| {
            let path = if target.is_bucket { Some(format!("{base}/buckets/{}/activate", target.id)) } else { active_bucket.map(|b| format!("{base}/buckets/{b}/deactivate")) };
            let Some(path) = path else { return };
            let res = cx.background_spawn(async move { crate::api::request("POST", &path, None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = res {
                    let reason = crate::api::api_error(&e, &t("storage_move_activate_failed_unknown"));
                    this.toast(tv("storage_move_activate_failed", &[("to", (if target.is_bucket { "named" } else { "default" }).into()), ("name", target.name.clone().into()), ("reason", reason.into())]), Kind::Error, cx);
                }
                this.load_buckets(&owner, cx);
            });
        })
        .detach();
    }

    fn open_failures(&mut self, tr: StorageTransfer, cx: &mut Context<Self>) {
        let owner = self.owner_of_transfer(&tr, cx);
        self.transfers.failures = Some(Failures { owner, transfer: tr, files: vec![], loading: false, error: None, has_more: false });
        self.load_failures_page(None, cx);
    }

    fn load_failures_page(&mut self, after: Option<String>, cx: &mut Context<Self>) {
        let Some(fl) = self.transfers.failures.as_mut() else { return };
        fl.loading = true;
        fl.error = None;
        let (id, base) = (fl.transfer.id.clone(), fl.owner.base());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let tid = id.clone();
            let after_q = after.clone();
            let res = cx
                .background_spawn(async move {
                    let mut path = format!("{base}/storage/transfers/{tid}/files?status=4&limit={FAILURES_PAGE}");
                    if let Some(a) = after_q {
                        path.push_str(&format!("&after={a}"));
                    }
                    crate::api::get::<Vec<TransferFile>>(&path)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(fl) = this.transfers.failures.as_mut().filter(|f| f.transfer.id == id) else { return };
                fl.loading = false;
                match res {
                    Ok(page) => {
                        fl.has_more = page.len() == FAILURES_PAGE;
                        if after.is_some() {
                            fl.files.extend(page);
                        } else {
                            fl.files = page;
                        }
                    }
                    Err(e) => fl.error = Some(crate::api::api_error(&e, &t("storage_transfer_failures_load_failed"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// FilePickerBar: Select all over a storage's list, and its kind filters, those of the kinds it has.
    pub(crate) fn picker_bar(&mut self, owner: &Owner, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.files_ref(owner)?;
        let th = theme(cx).clone();
        let shown = shown_files(&f.attachments, &f.kinds);
        let all = !shown.is_empty() && shown.iter().all(|a| f.picked.contains(&a.id));
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for a in &f.attachments {
            *counts.entry(file_kind(&a.content_type)).or_default() += 1;
        }
        let mut pills = div().ml_auto().flex().flex_wrap().items_center().gap(px(4.));
        for kind in FILE_KINDS {
            let n = counts.get(kind).copied().unwrap_or(0);
            if n == 0 {
                continue;
            }
            let on = f.kinds.contains(&kind);
            pills = pills.child(
                ui::select::pill(SharedString::from(format!("kind-{kind}")), "", on, cx)
                    .child(div().child(kind_label(kind)))
                    .child(div().opacity(0.7).child(n.to_string()))
                    .on_click(cx.listener({
                        let o = owner.clone();
                        move |this, _, _, cx| {
                        if let Some(f) = this.files_of(&o) {
                            let turn_on = !f.kinds.contains(&kind);
                            f.kinds = FILE_KINDS.iter().copied().filter(|k| if *k == kind { turn_on } else { f.kinds.contains(k) }).collect();
                            // The files it hides are unpicked.
                            let shown: HashSet<String> = shown_files(&f.attachments, &f.kinds).into_iter().map(|a| a.id.clone()).collect();
                            f.picked.retain(|id| shown.contains(id));
                        }
                        cx.notify();
                    }})),
            );
        }
        let disabled = shown.is_empty();
        // The row's press, and its box's keyboard click (a `<label>`'s).
        let pick_all = |o: Owner, cx: &mut Context<Self>| -> Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)> {
            Box::new(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                if let Some(f) = this.files_of(&o) {
                    let ids: Vec<String> = shown_files(&f.attachments, &f.kinds).into_iter().map(|a| a.id.clone()).collect();
                    if all {
                        ids.iter().for_each(|i| {
                            f.picked.remove(i);
                        });
                    } else {
                        f.picked.extend(ids);
                    }
                }
                cx.notify();
            }))
        };
        let select_all = div()
            .id("pick-all")
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(th.c.ink)
            .when(!disabled, |d| d.cursor_pointer().on_click(pick_all(owner.clone(), cx)))
            .child(ui::checkbox("pick-all-box", all, cx).when(disabled, |d| d.opacity(0.45)).skip(disabled).on_click(ui::keyed_click(pick_all(owner.clone(), cx))))
            .child(t("storage_files_select_all"));
        Some(div().flex().flex_wrap().items_center().gap(px(8.)).px(px(6.)).child(select_all).child(pills).into_any_element())
    }

    /// The move bar under Attachments while files of a location are picked.
    pub(crate) fn move_bar(&mut self, owner: &Owner, cx: &mut Context<Self>) -> Option<AnyElement> {
        let on_attachments = match owner {
            Owner::Me => self.settings_section == super::Section::Attachments,
            Owner::Space(_) => self.space_settings.as_ref().is_some_and(|s| s.section == crate::space_settings::SpaceSection::Attachments),
        };
        if !on_attachments {
            return None;
        }
        let f = self.files_ref(owner)?;
        let picking = f.listed.as_deref() == Some(f.location.as_str()) && f.location != "all";
        let picked: Vec<&UserAttachment> = f.attachments.iter().filter(|a| f.picked.contains(&a.id)).collect();
        if !picking || picked.is_empty() {
            return None;
        }
        let th = theme(cx).clone();
        let me = crate::store::store(cx).read(cx).state.me().map(str::to_string).unwrap_or_default();
        let busy = self.transfers.active(&owner.id(&me)).is_some();
        let too_many = matches!(transfer_filter(&f.attachments, &f.kinds, &f.picked), Filter::Ids(ref ids) if ids.len() > MAX_PICKED_FILES);
        let count = picked.len();
        let bytes: u64 = picked.iter().map(|a| a.size_bytes).sum();
        // The words are a Space's own in its settings (its keys, the same texts).
        let space = matches!(owner, Owner::Space(_));
        let line = if busy {
            t(if space { "space_attachments_wait_transfer" } else { "settings_transfer_wait_notice" })
        } else if too_many {
            if space { tv("space_attachments_pick_max", &[("count", MAX_PICKED_FILES.into())]) } else { tv("settings_move_too_many", &[("max", MAX_PICKED_FILES.into())]) }
        } else {
            tv(if space { "space_attachments_picked" } else { "settings_move_picked" }, &[("count", count.into())])
        };
        let mut go = ui::button("move-picked", tv(if space { "space_attachments_move_picked" } else { "settings_move_files" }, &[("count", count.into()), ("size", list_file_size(bytes).into())]), Variant::Primary, Size::Md, busy || too_many, cx).flex_row_reverse().child(ui::lucide("arrow-right-left", 15., th.c.on_accent));
        if !busy && !too_many {
            let o = owner.clone();
            go = go.on_click(cx.listener(move |this, _, _, cx| this.open_move_picked(&o, cx)));
        }
        let o = owner.clone();
        Some(
            recipes::action_bar(cx)
                .child(div().min_w_0().truncate().text_color(th.c.ink2).child(line))
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(ui::button("move-clear", t(if space { "space_attachments_clear_picked" } else { "settings_move_clear" }), Variant::Quiet, Size::Md, false, cx).on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(f) = this.files_of(&o) {
                                f.picked.clear();
                            }
                            cx.notify();
                        })))
                        .child(go),
                )
                .into_any_element(),
        )
    }

    /// MoveFilesDialog and StorageTransferFailures, over Settings.
    pub(crate) fn transfer_dialogs(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let mut out = vec![];
        if let Some((d, f)) = self.transfers.move_dialog.as_ref().and_then(|d| self.files_ref(&d.owner).map(|f| (d, f))) {
            let choices = choices(f.status.as_ref(), &f.buckets);
            let source = choices.iter().find(|c| c.id == d.source).cloned();
            let targets: Vec<Choice> = choices.iter().filter(|c| c.id != d.source).cloned().collect();
            let total: u64 = d.files.iter().sum();
            let target = targets.iter().find(|c| c.id == d.target).cloned();
            let room = target.as_ref().map(|t| target_room(t, &d.files));
            let can_start = source.is_some() && room.as_ref().is_some_and(|r| r.files > 0 && r.fits);
            let starting = d.starting;
            let from = match &source {
                Some(s) => tv("storage_move_from", &[("from", (if s.is_bucket { "named" } else { "default" }).into()), ("name", s.name.clone().into()), ("size", list_file_size(total).into())]),
                None => tv("storage_move_from_unknown", &[("size", list_file_size(total).into())]),
            };
            let mut body: Vec<AnyElement> = vec![];
            if targets.is_empty() {
                body.push(div().text_size(px(14.)).text_color(th.c.ink2).child(t("storage_move_no_target")).into_any_element());
            } else {
                let label = |c: &Choice| if c.active { tv("storage_move_target_active", &[("name", c.name.clone().into())]) } else { c.name.clone() };
                let field = ui::select::select_field("move-target", target.as_ref().map(label).unwrap_or_default(), d.target_bounds.clone(), false, cx.listener(|this, _, _, cx| {
                    if let Some(d) = this.transfers.move_dialog.as_mut().filter(|d| !d.starting) {
                        d.target_open = !d.target_open;
                    }
                    cx.notify();
                }), cx).h(px(38.)).w_full().skip(starting);
                let mut target_block = div().child(div().mb(px(6.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(t("storage_move_to_label"))).child(field);
                if let (Some(tg), Some(r)) = (&target, &room) {
                    let mut notes = div().mt(px(6.)).flex().flex_col().gap(px(4.)).text_size(px(12.));
                    let to = if tg.is_bucket { "named" } else { "default" };
                    notes = notes.child(if r.files == 0 {
                        div().text_color(th.c.danger).child(tv("storage_move_none_fit", &[("to", to.into()), ("name", tg.name.clone().into()), ("limit", list_file_size(tg.file_limit.unwrap_or(0)).into())]))
                    } else if r.free.is_none() {
                        div().text_color(th.c.ink2).child(tv("storage_move_size_no_limit", &[("size", list_file_size(r.bytes).into())]))
                    } else if r.fits {
                        div().text_color(th.c.ink2).child(tv("storage_move_size_free", &[("size", list_file_size(r.bytes).into()), ("free", list_file_size(r.free.unwrap_or(0)).into())]))
                    } else {
                        div().text_color(th.c.danger).child(tv("storage_move_size_too_big", &[("size", list_file_size(r.bytes).into()), ("free", list_file_size(r.free.unwrap_or(0)).into())]))
                    });
                    if r.skipped > 0 && r.files > 0 {
                        let limit = list_file_size(tg.file_limit.unwrap_or(0));
                        notes = notes.child(div().text_color(crate::theme::mix_alpha(th.c.warn, 0.9)).child(match &source {
                            Some(s) => tv("storage_move_skipped", &[("from", (if s.is_bucket { "named" } else { "default" }).into()), ("count", r.skipped.into()), ("limit", limit.into()), ("name", s.name.clone().into())]),
                            None => tv("storage_move_skipped_unknown_source", &[("count", r.skipped.into()), ("limit", limit.into())]),
                        }));
                    }
                    target_block = target_block.child(notes);
                }
                body.push(target_block.into_any_element());
                let check = |id: &'static str, on: bool, label: String, note: String, set: fn(&mut MoveDialog), cx: &mut Context<Self>| {
                    div()
                        .id(id)
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(d) = this.transfers.move_dialog.as_mut().filter(|d| !d.starting) {
                                set(d);
                            }
                            cx.notify();
                        }))
                        .child(div().mt(px(2.)).child(ui::checkbox(SharedString::from(format!("{id}-box")), on, cx).skip(starting).on_click(ui::keyed_click(cx.listener(move |this, _, _, cx| {
                            if let Some(d) = this.transfers.move_dialog.as_mut().filter(|d| !d.starting) {
                                set(d);
                            }
                            cx.notify();
                        })))))
                        .child(div().text_size(px(12.)).text_color(th.c.ink).child(label).child(div().text_color(th.c.ink2).child(note)))
                        .into_any_element()
                };
                if let Some(s) = source.as_ref().filter(|s| s.is_bucket) {
                    body.push(check("move-keep", d.keep_source, tv("storage_move_keep_originals", &[("name", s.name.clone().into())]), t("storage_move_keep_originals_note"), |d| d.keep_source = !d.keep_source, cx));
                }
                if let Some(tg) = target.as_ref().filter(|t| !t.active) {
                    body.push(check("move-active", d.make_active, tv("storage_move_make_active", &[("to", (if tg.is_bucket { "named" } else { "default" }).into()), ("name", tg.name.clone().into())]), t("storage_move_make_active_note"), |d| d.make_active = !d.make_active, cx));
                }
                if let Some(s) = source.as_ref().filter(|s| s.is_bucket) {
                    body.push(div().text_size(px(11.)).text_color(th.c.ink2).child(tv("storage_move_egress_note", &[("name", s.name.clone().into())])).into_any_element());
                }
            }
            if let Some(e) = &d.error {
                body.push(recipes::callout(Tone::Danger, cx).0.child(e.clone()).into_any_element());
            }
            let close = {
                let view = cx.entity().downgrade();
                move |_: &mut Window, cx: &mut gpui::App| {
                    let _ = view.update(cx, |this, cx| {
                        if this.transfers.move_dialog.as_ref().is_some_and(|d| !d.starting) {
                            this.transfers.move_dialog = None;
                        }
                        cx.notify();
                    });
                }
            };
            let cancel = close.clone();
            let mut foot = vec![ui::button("move-cancel", t("storage_cancel"), Variant::Quiet, Size::Md, starting, cx).on_click(move |_, w, cx| cancel(w, cx)).into_any_element()];
            if !targets.is_empty() {
                let label = if starting { t("storage_move_starting") } else { tv("storage_move_button", &[("count", room.as_ref().map(|r| r.files).unwrap_or(0).into())]) };
                let mut go = ui::button("move-start", label, Variant::Primary, Size::Md, !can_start || starting, cx).min_w(px(96.));
                if can_start && !starting {
                    go = go.on_click(cx.listener(|this, _, _, cx| this.start_move(cx)));
                }
                foot.push(go.into_any_element());
            }
            let title = tv("storage_move_title", &[("count", d.files.len().into())]);
            out.push(ui::sheet::sheet(ui::sheet::SheetParts { title: title.into(), description: Some(from.into()), body, foot, width: 448., lead: None, close_outside: true }, close, window, cx).into_any_element());
            if d.target_open {
                let current = d.target.clone();
                let items = targets
                    .iter()
                    .map(|c| {
                        let id = c.id.clone();
                        let label = if c.active { tv("storage_move_target_active", &[("name", c.name.clone().into())]) } else { c.name.clone() };
                        ui::menu::check_item(SharedString::from(format!("move-to-{}", c.id)), None, label, c.id == current, cx.listener(move |this, _, _, cx| {
                            if let Some(d) = this.transfers.move_dialog.as_mut() {
                                d.target = id.clone();
                                d.target_open = false;
                            }
                            cx.notify();
                        }), cx)
                    })
                    .collect();
                let view = cx.entity().downgrade();
                out.push(ui::select::select_menu(d.target_bounds.get(), items, None, None, move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if let Some(d) = this.transfers.move_dialog.as_mut() {
                            d.target_open = false;
                        }
                        cx.notify();
                    });
                }, cx));
            }
        }
        if let Some(fl) = self.transfers.failures.as_ref() {
            let source = self.transfers.name(fl.transfer.source_bucket_id.as_deref());
            let from = storage_case(fl.transfer.source_bucket_id.as_deref(), source.as_deref());
            let description = if from != "unknown" {
                tv("storage_transfer_failures_description", &[("from", from.into()), ("count", fl.transfer.failed_files.into()), ("name", source.unwrap_or_default().into())])
            } else {
                tv("storage_transfer_failures_description_unknown", &[("count", fl.transfer.failed_files.into())])
            };
            let mut list = div().id("failures").max_h(px(f32::from(window.viewport_size().height) * 0.7 - 120.)).overflow_y_scroll().flex().flex_col().gap(px(6.));
            for file in &fl.files {
                list = list.child(
                    div()
                        .rounded(px(12.))
                        .px(px(12.))
                        .py(px(8.))
                        .bg(th.c.card)
                        .shadow(th.shadow.raised.clone())
                        .child(div().flex().items_center().justify_between().gap(px(12.)).child(div().truncate().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child(file.filename.clone())).child(div().flex_none().text_size(px(12.)).text_color(th.c.ink2).child(list_file_size(file.size_bytes))))
                        .children(file.error.as_ref().map(|e| div().mt(px(2.)).text_size(px(12.)).text_color(th.c.danger).child(file_reason(e)))),
                );
            }
            if fl.loading {
                list = list.child(div().flex().flex_col().gap(px(4.)).children((0..3).map(|_| div().h(px(48.)).rounded(radius::ROW).bg(th.c.secondary_fill))));
            } else if let Some(e) = &fl.error {
                list = list.child(recipes::callout(Tone::Danger, cx).0.child(e.clone()));
            } else if fl.files.is_empty() {
                list = list.child(div().py(px(24.)).text_center().text_size(px(14.)).text_color(th.c.ink2).child(t("storage_transfer_failures_empty")));
            } else if fl.has_more {
                let last = fl.files.last().map(|f| f.attachment_id.clone());
                list = list.child(ui::button("failures-more", t("storage_transfer_failures_load_more"), Variant::Secondary, Size::Md, false, cx).mt(px(4.)).w_full().on_click(cx.listener(move |this, _, _, cx| this.load_failures_page(last.clone(), cx))));
            }
            let view = cx.entity().downgrade();
            out.push(
                ui::sheet::sheet(ui::sheet::SheetParts { title: t("storage_transfer_failures_title").into(), description: Some(description.into()), body: vec![list.into_any_element()], foot: vec![], width: 512., lead: None, close_outside: true }, move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.transfers.failures = None;
                        cx.notify();
                    });
                }, window, cx)
                .into_any_element(),
            );
        }
        let _ = faces::SANS;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(status: u8, moved: u64, failed: u64, skipped: u64) -> StorageTransfer {
        StorageTransfer { id: "t".into(), status, total_files: 10, total_bytes: 1000, moved_files: moved, moved_bytes: moved * 100, failed_files: failed, skipped_files: skipped, ..Default::default() }
    }

    #[test]
    fn a_transfer_only_moves_forward() {
        assert!(is_later(&tr(status::MOVING, 1, 0, 0), &tr(status::QUEUED, 0, 0, 0)));
        assert!(!is_later(&tr(status::QUEUED, 0, 0, 0), &tr(status::MOVING, 1, 0, 0)));
        assert!(is_later(&tr(status::DONE, 10, 0, 0), &tr(status::MOVING, 9, 0, 0)));
        assert!(!is_later(&tr(status::MOVING, 9, 0, 0), &tr(status::FAILED, 3, 1, 0)));
        assert!(!is_later(&tr(status::MOVING, 2, 0, 0), &tr(status::MOVING, 3, 0, 0)));
        assert_eq!(progress(&tr(status::MOVING, 4, 1, 0)), (5, 10, 40));
    }

    #[test]
    fn kinds_and_filters_read_as_the_api_sorts_them() {
        assert_eq!(file_kind("image/png"), "image");
        assert_eq!(file_kind("Video/MP4; codecs=x"), "video");
        assert_eq!(file_kind("text/plain"), "other");
        assert_eq!(file_kind("image"), "other");
        assert_eq!(file_kind("image/png/x"), "other");
        let files: Vec<UserAttachment> = [("a", "image/png"), ("b", "image/jpeg"), ("c", "text/plain")]
            .iter()
            .map(|(id, ct)| UserAttachment { id: id.to_string(), content_type: ct.to_string(), ..Default::default() })
            .collect();
        let picked = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<HashSet<_>>();
        assert_eq!(transfer_filter(&files, &[], &picked(&["a", "b", "c"])), Filter::All);
        assert_eq!(transfer_filter(&files, &["image"], &picked(&["a", "b"])), Filter::Kinds(vec!["image"]));
        assert_eq!(transfer_filter(&files, &[], &picked(&["a"])), Filter::Ids(vec!["a".into()]));
    }

    #[test]
    fn a_targets_room_skips_files_over_its_limit_and_checks_its_total() {
        let target = Choice { id: "b".into(), name: "B".into(), is_bucket: true, active: false, max_bytes: Some(1000), used_bytes: 600, file_limit: Some(300) };
        assert_eq!(target_room(&target, &[100, 200, 500]), Room { files: 2, bytes: 300, skipped: 1, free: Some(400), fits: true });
        assert!(!target_room(&target, &[250, 250]).fits);
        let open = Choice { max_bytes: None, file_limit: None, ..target };
        assert_eq!(target_room(&open, &[5000]).free, None);
    }

    #[test]
    fn reasons_read_in_the_apps_words() {
        assert_eq!(unreachable_why("source unreachable: answered 403", "unreachable: "), Some(("source".into(), "status".into(), "403".into())));
        assert_eq!(unreachable_why("target unreachable: kept nothing", "unreachable: "), Some(("target".into(), "kept_nothing".into(), String::new())));
        assert_eq!(unreachable_why("source refused it: has no such bucket", "refused it: "), Some(("source".into(), "missing".into(), String::new())));
        assert_eq!(transfer_reason("something new"), "something new");
    }
}
