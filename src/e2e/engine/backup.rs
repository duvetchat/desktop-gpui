//! The encrypted backup (engine/backup.ts; PLAN-E2E-CLIENTES.md, Task 32; decisions 20, 21 and 44 to 46): each
//! conversation's days as the core seals them, a segment a day, kept in the user's own storage. Only a ready device
//! backs up, with no change of keys waiting for its upload. A pass runs once the app has been quiet a minute, and at the
//! latest 30 minutes after the last one ended, or as a UTC day ends. It takes the inbox first, whose change of keys
//! brings the key the work seals with, then goes in this order:
//! - a restore, on a device set up as a new one: every segment, the newest conversation first and each day of it newest
//!   first, taken in with what the API saw deleted; one that doesn't open is skipped, and what a passing outage stops is
//!   tried again a day later, while the rest comes in;
//! - each day backup_due lists: built without what the API saw deleted, put in the place of the copy this device knows
//!   of it, and confirmed with the version its build answered. Another copy there (409) is another device's: taken in
//!   first, then the day built again over it, never overwritten unseen;
//! - what isn't under the current key: each such segment sealed anew under it, in the place of the copy it was, the
//!   record keeping how far the move went.
//!
//! A full storage (413) pauses it for a day. A day too large to keep is set aside, and so is a day, or a restore's day or
//! conversation, that failed three passes in a row: each is tried again a day later. A move's segment that failed three
//! passes in a row is passed over. Any other failure waits a minute, then twice as long each time, up to an hour.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::{Engine, EngineState, Out};
use crate::api::ApiError;
use crate::e2e::api::{self, status_of, update_required};
use crate::e2e::core::CoreError;
use crate::e2e::store::{BACKUP_KEY_SEEN, BACKUP_PAUSE, BACKUP_REENCRYPT, BACKUP_RESTORE, BACKUP_SET_ASIDE};

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;
/// The longest the backup waits for the app to be quiet.
const CEILING: u64 = 30 * MINUTE;
/// How long the app is quiet before the backup's pass.
const QUIET_MS: u64 = MINUTE;
/// The most a page of the segments or of the deleted messages has (the API's most).
const PAGE: usize = 1000;
/// The most pages a listing takes.
const MAX_PAGES: usize = 1000;
/// How many times one pass builds a day again over another device's copy.
const ROUNDS: u32 = 3;
/// How many passes in a row may fail on one item before it's set aside.
const FAILS: u32 = 3;
/// A day of no conversation: its build answers the key the core seals with, and writes nothing.
const NO_CONVERSATION: &str = "00000000-0000-0000-0000-000000000000";
const FIRST_DAY: &str = "2026-01-01";
/// The most a request's body takes (the API's 32 MiB).
const MAX_REQUEST: usize = 32 << 20;

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// What the views show of the backup (Settings → Devices, and a restore's bar).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum BackupShown {
    Restoring { done: u64, total: u64 },
    PausedFull,
    PausedTooLarge,
    #[default]
    Uploading,
    UpToDate,
}

/// A segment's body past the request's 32 MiB, which never goes (the source's TooLargeError).
#[derive(Debug)]
struct TooLarge;
impl std::fmt::Display for TooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the segment is larger than a request takes")
    }
}
impl std::error::Error for TooLarge {}

/// The pass stopped: the engine stopped, or this device started over.
#[derive(Debug)]
struct Stopped;
impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the backup stopped")
    }
}
impl std::error::Error for Stopped {}

fn said(err: &anyhow::Error) -> String {
    err.downcast_ref::<ApiError>().and_then(|e| e.said.clone()).unwrap_or_default()
}

/// The segment that holds a day the API kept another one out of (409, `current`).
fn holding(err: &anyhow::Error) -> Option<String> {
    if status_of(err) != Some(409) {
        return None;
    }
    api::body_of(err).and_then(|b| b.get("current").and_then(Value::as_str).map(str::to_string))
}

/// The user's storage is full (the API's 413 «not enough storage space»): what pauses the backup for a day.
fn storage_full(err: &anyhow::Error) -> bool {
    status_of(err) == Some(413) && said(err).to_lowercase().contains("not enough storage space")
}

/// A day too large to keep: past the request's 32 MiB, any 413 but a full storage's, or the core's own `too_large`.
fn too_large(err: &anyhow::Error) -> bool {
    if err.downcast_ref::<TooLarge>().is_some() {
        return true;
    }
    if let Some(c) = err.downcast_ref::<CoreError>() {
        return c.code == "too_large";
    }
    status_of(err) == Some(413) && !storage_full(err)
}

/// The API refused a segment's key: retired by a change of keys this device hasn't taken, or none of the user's.
fn refused_key(err: &anyhow::Error) -> bool {
    let s = said(err);
    status_of(err) == Some(400) && (s == "retired backup key" || s == "unknown backup key")
}

/// No answer at all: the network's, which counts against nothing.
fn unanswered(err: &anyhow::Error) -> bool {
    status_of(err) == Some(0)
}

/// A segment as the API lists it.
#[derive(Clone, Debug, PartialEq)]
struct Segment {
    id: String,
    conversation_id: String,
    day: String,
    key_id: String,
}

fn segment_of(v: &Value) -> Option<Segment> {
    let s = |f: &str| v.get(f).and_then(Value::as_str).map(str::to_string);
    Some(Segment { id: s("id")?, conversation_id: s("conversation_id")?, day: s("day")?, key_id: s("key_id").unwrap_or_default() })
}

fn segments_in(page: &Value) -> Vec<Segment> {
    page.as_array().map(|a| a.iter().filter_map(segment_of).collect()).unwrap_or_default()
}

/// Newest first, by day and then by ID.
fn newest_first(a: &Segment, b: &Segment) -> std::cmp::Ordering {
    b.day.cmp(&a.day).then_with(|| b.id.cmp(&a.id))
}

/// A restore's progress as the views show it: the whole percent reached.
fn step(progress: Option<(u64, u64)>) -> i64 {
    progress.map_or(-1, |(done, total)| (100 * done / total.max(1)) as i64)
}

/// What a failure counts against, as the record keeps it: passes in a row, since when it's set aside, too large.
#[derive(Clone, Debug, Default, PartialEq)]
struct Aside {
    fails: u32,
    at: Option<u64>,
    too_large: bool,
}

/// What a command that opens a segment gave: its answer; or that it doesn't open here, or not with a key held here.
enum Opened {
    Value(Value),
    Unread,
    NoKey,
}

/// The backup's state between passes.
#[derive(Default)]
pub struct Backups {
    /// Moved on by forget and stop: a pass or a timer from before them does nothing.
    generation: u64,
    stopped: bool,
    /// The copy this device knows of each day (conversation/day → its segment's ID).
    known: HashMap<String, String>,
    restoring: Option<(u64, u64)>,
    up_to_date: bool,
    /// The item the pass works on, which a failure counts against.
    item: Option<String>,
    /// The API answered the pass.
    answered: bool,
    fails: u32,
    not_before: u64,
    retry: Option<u64>,
    ceiling: Option<u64>,
    turns: u64,
    /// The app's last work, and whether a wait for its quiet minute is under way.
    quiet_at: u64,
    quiet_waits: bool,
    /// This job is the backup's own (or its quiet wait's): it doesn't count as the app's work.
    own_job: bool,
}

impl Engine {
    /// What the views show: a restore's progress, a pause and why, that it's up to date, or else days going up.
    pub fn backup_shown(&self) -> BackupShown {
        if let Some((done, total)) = self.backups.restoring {
            return BackupShown::Restoring { done, total };
        }
        if self.backup_paused_at().is_some() {
            return BackupShown::PausedFull;
        }
        if self.aside_record().values().any(|a| a.too_large) {
            return BackupShown::PausedTooLarge;
        }
        if self.backups.up_to_date { BackupShown::UpToDate } else { BackupShown::Uploading }
    }

    fn backup_tell(&self) {
        let shown = self.backup_shown();
        self.with_shown(move |s| s.backup = shown);
    }

    /// This device took the user's identity as a new one: it restores the backup once it's ready.
    pub(super) fn backup_restore_due(&self) {
        self.parts.store.write(BACKUP_RESTORE, json!({ "done": [] }));
    }

    /// The device is ready: a restore that's due starts now.
    pub(super) fn backup_wake(&mut self) {
        self.backup_at_the_latest();
        if self.restore_record().is_some() {
            self.backup_soon(true);
        }
    }

    /// What this device knew of the backup goes, as it starts over.
    pub(super) fn backup_forget(&mut self) {
        let generation = self.backups.generation + 1;
        // The timers' turns go on from where they were, so one from before can't pass for a newer one.
        let (quiet_at, quiet_waits, turns) = (self.backups.quiet_at, self.backups.quiet_waits, self.backups.turns);
        self.backups = Backups { generation, quiet_at, quiet_waits, turns, ..Default::default() };
        self.backup_tell();
    }

    /// Nothing more, for good: the engine stopped.
    pub(super) fn backup_stop(&mut self) {
        self.backup_forget();
        self.backups.stopped = true;
    }

    /// After each job of the engine's: one of the app's own puts the backup's pass off until a minute after it; the
    /// backup's own don't. One wait at a time, which looks again at when the app last worked as it ends.
    pub fn after_job(&mut self) {
        if std::mem::take(&mut self.backups.own_job) || self.stopped {
            return;
        }
        self.backups.quiet_at = now_ms() + QUIET_MS;
        if !self.backups.quiet_waits {
            self.backups.quiet_waits = true;
            self.quiet_wait(QUIET_MS);
        }
    }

    fn quiet_wait(&self, ms: u64) {
        self.later(Duration::from_millis(ms), Box::new(|e: &mut Engine| {
            e.backups.own_job = true;
            if e.stopped {
                return;
            }
            let left = e.backups.quiet_at.saturating_sub(now_ms());
            if left > 0 {
                return e.quiet_wait(left);
            }
            e.backups.quiet_waits = false;
            e.backup_pass(false);
        }));
    }

    /// A pass as the engine's next job, as the backup's own.
    fn backup_soon(&self, restore_only: bool) {
        let _ = self.jobs.send(Box::new(move |e: &mut Engine| {
            e.backups.own_job = true;
            e.backup_pass(restore_only);
        }));
    }

    /// The next pass at the latest CEILING from now, or as the UTC day ends, when that comes first.
    fn backup_at_the_latest(&mut self) {
        if self.backups.stopped {
            return;
        }
        let day_left = DAY - now_ms() % DAY;
        self.backups.turns += 1;
        let turn = self.backups.turns;
        self.backups.ceiling = Some(turn);
        self.later(Duration::from_millis(CEILING.min(day_left + 1000)), Box::new(move |e: &mut Engine| {
            e.backups.own_job = true;
            if e.backups.ceiling == Some(turn) {
                e.backups.ceiling = None;
                e.backup_pass(false);
            }
        }));
    }

    /// Whether this device backs up now: ready, with no change of keys waiting for its upload.
    fn backing_up(&self) -> bool {
        matches!(self.state(), EngineState::Ready { rotation: None, .. })
    }

    fn backup_check(&self, generation: u64) -> anyhow::Result<()> {
        if self.backups.stopped || generation != self.backups.generation || self.stopped {
            return Err(Stopped.into());
        }
        if !self.backing_up() {
            return Err(CoreError::new("not_ready", "this device doesn't back up now").into());
        }
        Ok(())
    }

    /// A pass: the restore, then (unless only that was asked) the days due and the move to the current key.
    fn backup_pass(&mut self, restore_only: bool) {
        if self.backups.stopped || now_ms() < self.backups.not_before {
            return;
        }
        log::debug!("[e2e] A pass of the encrypted backup (restore only: {restore_only}).");
        let generation = self.backups.generation;
        self.backups.answered = false;
        let r = (|| -> anyhow::Result<()> {
            self.backup_check(generation)?;
            // A change of keys' transfer first, which brings the key the work seals with.
            if let Err(e) = self.inbox() {
                log::warn!("[e2e] The inbox waits: {e}");
            }
            self.backup_restore(generation)?;
            if restore_only || self.waits_for_day() {
                return Ok(());
            }
            let up_to_date = self.backup_upload(generation)?;
            self.backup_reencrypt(generation)?;
            self.backups.fails = 0;
            if self.backup_paused_at().is_some() {
                self.parts.store.write(BACKUP_PAUSE, Value::Null);
                self.backup_tell();
            }
            self.up_to_date_now(up_to_date);
            Ok(())
        })();
        let item = self.backups.item.take();
        let Err(err) = r else { return self.backup_at_the_latest() };
        if err.downcast_ref::<Stopped>().is_some() || generation != self.backups.generation {
            return;
        }
        self.progress(None);
        self.up_to_date_now(false);
        if err.downcast_ref::<CoreError>().is_some_and(|c| c.code == "not_ready") {
            return;
        }
        if storage_full(&err) {
            self.parts.store.write(BACKUP_PAUSE, json!({ "at": now_ms() }));
            self.backup_tell();
            return self.backup_later(DAY);
        }
        if let Some(minimum) = update_required(&err) {
            return self.set(EngineState::Update { minimum });
        }
        log::warn!("[e2e] The encrypted backup tries again later: {err}");
        if refused_key(&err) {
            // A key the API retired: the change of keys' transfer may wait in the inbox.
            if let Err(e) = self.inbox() {
                log::warn!("[e2e] The inbox waits: {e}");
            }
        } else if let Some(item) = item {
            // The item's own failure; one with no answer at all is the network's, and counts against nothing.
            if self.backups.answered || !unanswered(&err) {
                self.failed_on(&item);
            }
        }
        let ms = HOUR.min(MINUTE.saturating_mul(1u64 << self.backups.fails.min(10)));
        self.backups.fails += 1;
        self.backup_later(ms);
    }

    /// The pass runs again after `ms`, and none before.
    fn backup_later(&mut self, ms: u64) {
        self.backups.not_before = now_ms() + ms;
        self.backups.turns += 1;
        let turn = self.backups.turns;
        self.backups.retry = Some(turn);
        self.later(Duration::from_millis(ms), Box::new(move |e: &mut Engine| {
            e.backups.own_job = true;
            if e.backups.retry == Some(turn) {
                e.backups.retry = None;
                e.backup_pass(false);
            }
        }));
    }

    fn up_to_date_now(&mut self, up_to_date: bool) {
        if self.backups.up_to_date != up_to_date {
            self.backups.up_to_date = up_to_date;
            self.backup_tell();
        }
    }

    fn backup_paused_at(&self) -> Option<u64> {
        self.parts.store.read(BACKUP_PAUSE).and_then(|v| v.get("at").and_then(Value::as_u64))
    }

    /// Paused less than a day ago: nothing goes up before the day is over.
    fn waits_for_day(&mut self) -> bool {
        let Some(at) = self.backup_paused_at() else { return false };
        let left = (at + DAY).saturating_sub(now_ms());
        if left == 0 {
            return false;
        }
        // After a restart, the timer the pause set went with the app.
        if self.backups.retry.is_none() {
            self.backup_later(left);
        }
        true
    }

    fn aside_record(&self) -> BTreeMap<String, Aside> {
        let mut out = BTreeMap::new();
        if let Some(Value::Object(kept)) = self.parts.store.read(BACKUP_SET_ASIDE) {
            for (item, e) in kept {
                if e.is_object() {
                    out.insert(item, Aside { fails: e.get("fails").and_then(Value::as_u64).unwrap_or(0) as u32, at: e.get("at").and_then(Value::as_u64), too_large: e.get("tooLarge").and_then(Value::as_bool) == Some(true) });
                }
            }
        }
        out
    }

    fn write_aside(&self, entries: BTreeMap<String, Aside>) {
        let before = self.aside_record().values().any(|a| a.too_large);
        let after = entries.values().any(|a| a.too_large);
        if entries.is_empty() {
            self.parts.store.write(BACKUP_SET_ASIDE, Value::Null);
        } else {
            let map: serde_json::Map<String, Value> = entries
                .into_iter()
                .map(|(k, a)| {
                    let mut v = json!({ "fails": a.fails });
                    if let Some(at) = a.at {
                        v["at"] = json!(at);
                    }
                    if a.too_large {
                        v["tooLarge"] = json!(true);
                    }
                    (k, v)
                })
                .collect();
            self.parts.store.write(BACKUP_SET_ASIDE, Value::Object(map));
        }
        if before != after {
            self.backup_tell();
        }
    }

    /// Whether the pass leaves the item alone: a move's segment for the whole move, anything else for a day.
    fn is_aside(&self, item: &str) -> bool {
        match self.aside_record().get(item).and_then(|a| a.at) {
            None => false,
            Some(at) => item.starts_with("move:") || now_ms() < at + DAY,
        }
    }

    fn failed_on(&self, item: &str) {
        let mut entries = self.aside_record();
        let fails = entries.get(item).map_or(0, |a| a.fails) + 1;
        entries.insert(item.to_string(), Aside { fails, at: (fails >= FAILS).then(now_ms), too_large: false });
        self.write_aside(entries);
    }

    fn set_aside(&self, item: &str, oversized: bool) {
        let mut entries = self.aside_record();
        let fails = entries.get(item).map_or(0, |a| a.fails);
        entries.insert(item.to_string(), Aside { fails, at: Some(now_ms()), too_large: oversized });
        self.write_aside(entries);
    }

    fn cleared(&self, item: &str) {
        let mut entries = self.aside_record();
        if entries.remove(item).is_some() {
            self.write_aside(entries);
        }
    }

    /// What's kept under `prefix` goes, but for the items in `still`.
    fn forget_aside(&self, prefix: &str, still: &HashSet<String>) {
        let mut entries = self.aside_record();
        let before = entries.len();
        entries.retain(|k, _| !k.starts_with(prefix) || still.contains(k));
        if entries.len() != before {
            self.write_aside(entries);
        }
    }

    fn progress(&mut self, next: Option<(u64, u64)>) {
        let changed = step(next) != step(self.backups.restoring);
        self.backups.restoring = next;
        if changed {
            self.backup_tell();
        }
    }

    /// The record of a restore that's due: the conversations it went through, and whether only what it set aside is
    /// left. None when none is due.
    fn restore_record(&self) -> Option<(HashSet<String>, bool)> {
        let kept = self.parts.store.read(BACKUP_RESTORE)?;
        if !kept.is_object() {
            return None;
        }
        let done = kept.get("done").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
        Some((done, kept.get("waiting").and_then(Value::as_bool) == Some(true)))
    }

    fn restore_aside(&self) -> Vec<String> {
        self.aside_record().into_keys().filter(|k| k.starts_with("restore:")).collect()
    }

    fn told_messages(&self, conversation: &str) {
        (self.out)(Out::Messages { conversation: conversation.to_string(), ids: None, through: None, deleted: vec![] });
    }

    /// The restore that's due, the newest conversation first, each of its days newest first; the record keeps the
    /// conversations gone through, so an app closed midway takes up from the next one.
    fn backup_restore(&mut self, generation: u64) -> anyhow::Result<()> {
        let Some((mut done, waiting)) = self.restore_record() else { return Ok(()) };
        let waits: HashSet<String> = self.restore_aside().into_iter().collect();
        // All of it was gone through, and none of what waits is due yet: nothing to list.
        if waiting && !waits.is_empty() && waits.iter().all(|i| self.is_aside(i)) {
            return Ok(());
        }
        let listed = self.backup_listed(generation)?;
        let mut by_conversation: HashMap<String, Vec<Segment>> = HashMap::new();
        for s in &listed {
            by_conversation.entry(s.conversation_id.clone()).or_default().push(s.clone());
        }
        let mut groups: Vec<Vec<Segment>> = by_conversation
            .into_values()
            .map(|mut days| {
                days.sort_by(newest_first);
                days
            })
            .collect();
        groups.sort_by(|a, b| newest_first(&a[0], &b[0]));
        let mut order: Vec<(String, Option<Vec<Segment>>)> = vec![];
        for days in groups {
            let conversation = days[0].conversation_id.clone();
            // Its deleted messages wait for their day: none of its days comes in meanwhile.
            if self.is_aside(&format!("restore:{conversation}")) {
                order.push((conversation, None));
                continue;
            }
            let due: Vec<Segment> = days
                .into_iter()
                .filter(|s| {
                    let item = format!("restore:{conversation}/{}", s.day);
                    (!done.contains(&conversation) || waits.contains(&item)) && !self.is_aside(&item)
                })
                .collect();
            order.push((conversation, Some(due)));
        }
        let total: u64 = order.iter().map(|(_, d)| d.as_ref().map_or(0, |d| d.len() as u64)).sum();
        let mut restored = 0;
        self.progress((total > 0).then_some((0, total)));
        for (conversation, due) in order {
            let Some(due) = due else { continue };
            if !due.is_empty() {
                let whole = format!("restore:{conversation}");
                self.backups.item = Some(whole.clone());
                let deleted = self.backup_deleted(generation, &conversation)?;
                self.backups.item = None;
                self.cleared(&whole);
                for segment in due {
                    let item = format!("restore:{conversation}/{}", segment.day);
                    self.backups.item = Some(item.clone());
                    let imported = self.backup_import(generation, &segment, &deleted)?;
                    self.backups.item = None;
                    match imported {
                        None => self.set_aside(&item, false),
                        Some(n) => {
                            self.cleared(&item);
                            if n > 0 {
                                self.told_messages(&conversation);
                            }
                        }
                    }
                    restored += 1;
                    self.progress(Some((restored, total)));
                }
            }
            if done.insert(conversation) {
                self.parts.store.write(BACKUP_RESTORE, json!({ "done": done.iter().collect::<Vec<_>>() }));
            }
        }
        // What waits of a day or a conversation the API no longer lists has nothing left to restore.
        let still: HashSet<String> = listed.iter().flat_map(|s| [format!("restore:{}", s.conversation_id), format!("restore:{}/{}", s.conversation_id, s.day)]).collect();
        self.forget_aside("restore:", &still);
        let left = self.restore_aside();
        self.parts.store.write(BACKUP_RESTORE, if left.is_empty() { Value::Null } else { json!({ "done": done.iter().collect::<Vec<_>>(), "waiting": true }) });
        self.progress(None);
        Ok(())
    }

    /// A segment taken in: how many of its records changed something here (Some), or None for one under a key this
    /// device doesn't hold even after its inbox. 0 for one the API no longer shows, or that doesn't open here.
    fn backup_import(&mut self, generation: u64, segment: &Segment, deleted: &[String]) -> anyhow::Result<Option<u64>> {
        let Some(data) = self.backup_download(&segment.id)? else { return Ok(Some(0)) };
        match self.backup_opened(generation, &json!({ "cmd": "backup_import", "data": data, "deleted": deleted }))? {
            Opened::NoKey => Ok(None),
            Opened::Unread => Ok(Some(0)),
            Opened::Value(v) => {
                self.backups.known.insert(format!("{}/{}", segment.conversation_id, segment.day), segment.id.clone());
                Ok(Some(v.get("imported").and_then(Value::as_u64).unwrap_or(0)))
            }
        }
    }

    /// A segment's bytes, in base64 as the core takes them: none for one the API no longer shows (404).
    fn backup_download(&mut self, id: &str) -> anyhow::Result<Option<String>> {
        let url = match api::segment_url(id) {
            Ok(u) => u,
            Err(e) if status_of(&e) == Some(404) => return Ok(None),
            Err(e) => return Err(e),
        };
        let bytes = match api::download(url.get("url").and_then(Value::as_str).unwrap_or_default(), MAX_REQUEST as u64) {
            Ok(b) => b,
            Err(e) if status_of(&e) == Some(404) => return Ok(None),
            Err(e) => return Err(e),
        };
        self.backups.answered = true;
        Ok(Some(STANDARD.encode(bytes)))
    }

    /// A command that opens a segment, by the core's rules: one that doesn't open, or that no core reads, is Unread;
    /// one under a key this device doesn't hold takes the inbox first, then goes once more, and is NoKey after that.
    fn backup_opened(&mut self, generation: u64, command: &Value) -> anyhow::Result<Opened> {
        let mut round = 0;
        loop {
            round += 1;
            self.backup_check(generation)?;
            let done = self.parts.core().handle(command);
            let err = match done {
                Ok(v) => return Ok(Opened::Value(v)),
                Err(e) => e,
            };
            if err.code == "not_found" && err.extra.get("what").and_then(Value::as_str) == Some("backup_key") {
                if round > 1 {
                    return Ok(Opened::NoKey);
                }
                self.inbox()?;
                continue;
            }
            if err.code == "decrypt_failed" {
                self.note_failure("segment");
            }
            let unread = err.code == "decrypt_failed" || err.code == "too_large" || (err.code == "bad_command" && err.extra.get("field").and_then(Value::as_str) == Some("data"));
            if unread {
                return Ok(Opened::Unread);
            }
            return Err(err.into());
        }
    }

    /// The conversation's deleted encrypted messages, by ID: none of one the user left. Each page is asked for at the
    /// API's most, so a short one is its last.
    fn backup_deleted(&mut self, generation: u64, conversation: &str) -> anyhow::Result<Vec<String>> {
        let mut ids: Vec<String> = vec![];
        let mut after: Option<String> = None;
        for _ in 0..MAX_PAGES {
            self.backup_check(generation)?;
            let page = match api::deleted_messages(conversation, after.as_deref(), Some(PAGE)) {
                Ok(p) => p,
                Err(e) if matches!(status_of(&e), Some(403) | Some(404)) => {
                    self.backups.answered = true;
                    return Ok(ids);
                }
                Err(e) => return Err(e),
            };
            self.backups.answered = true;
            let page: Vec<String> = page.get("ids").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
            let short = page.len() < PAGE;
            after = page.last().cloned();
            ids.extend(page);
            if short {
                return Ok(ids);
            }
        }
        anyhow::bail!("the API's listing went past {MAX_PAGES} pages")
    }

    /// Every segment of the user's backup the API shows, in its order (by ID).
    fn backup_listed(&mut self, generation: u64) -> anyhow::Result<Vec<Segment>> {
        let mut all = vec![];
        let mut after = String::new();
        for _ in 0..MAX_PAGES {
            self.backup_check(generation)?;
            let query: Vec<(&str, &str)> = if after.is_empty() { vec![] } else { vec![("after", after.as_str())] };
            let page = segments_in(&api::segments(&query)?);
            self.backups.answered = true;
            let short = page.len() < PAGE;
            if let Some(last) = page.last() {
                after = last.id.clone();
            }
            all.extend(page);
            if short {
                return Ok(all);
            }
        }
        anyhow::bail!("the API's listing went past {MAX_PAGES} pages")
    }

    /// What the core holds due to go up, in its order: by conversation, then by day.
    fn backup_due(&self) -> anyhow::Result<Vec<(String, String)>> {
        let due = self.parts.core().handle(&json!({ "cmd": "backup_due" }))?;
        Ok(due
            .get("segments")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|d| Some((d.get("conversation_id")?.as_str()?.to_string(), d.get("day")?.as_str()?.to_string()))).collect())
            .unwrap_or_default())
    }

    /// Each day backup_due lists goes up, in its order; a day too large to keep is set aside, and the rest goes on.
    /// Whether nothing was due once it's done: up to date.
    fn backup_upload(&mut self, generation: u64) -> anyhow::Result<bool> {
        self.backup_check(generation)?;
        let due = self.backup_due()?;
        log::debug!("[e2e] The encrypted backup has {} days due.", due.len());
        let items: Vec<String> = due.iter().map(|(c, d)| format!("day:{c}/{d}")).collect();
        // A day no longer due is done with, wherever it went.
        self.forget_aside("day:", &items.iter().cloned().collect());
        if due.is_empty() {
            return Ok(true);
        }
        self.up_to_date_now(false);
        let mut deleted: HashMap<String, Vec<String>> = HashMap::new();
        for ((conversation, day), item) in due.into_iter().zip(items) {
            if self.is_aside(&item) {
                continue;
            }
            self.backups.item = Some(item.clone());
            if !deleted.contains_key(&conversation) {
                let ids = self.backup_deleted(generation, &conversation)?;
                deleted.insert(conversation.clone(), ids);
            }
            let ids = deleted.get(&conversation).cloned().unwrap_or_default();
            if let Err(err) = self.backup_upload_day(generation, &conversation, &day, &ids) {
                // Any other failure ends the pass, counted against this day.
                if !too_large(&err) {
                    return Err(err);
                }
                log::warn!("[e2e] A day of the encrypted backup is too large to keep: it's tried again tomorrow. {err}");
                self.backups.item = None;
                self.set_aside(&item, true);
                continue;
            }
            self.backups.item = None;
            self.cleared(&item);
        }
        self.backup_check(generation)?;
        Ok(self.backup_due()?.is_empty())
    }

    /// One day up: built, put in the place of the copy this device knows of it, then confirmed. Another copy there
    /// (409) is taken in first, and the day built again over it while it's still due.
    fn backup_upload_day(&mut self, generation: u64, conversation: &str, day: &str, deleted: &[String]) -> anyhow::Result<()> {
        let key = format!("{conversation}/{day}");
        for _ in 0..ROUNDS {
            self.backup_check(generation)?;
            let built = self.parts.core().handle(&json!({ "cmd": "backup_segment", "conversation_id": conversation, "day": day, "deleted": deleted }))?;
            let bytes = STANDARD.decode(built.get("data").and_then(Value::as_str).unwrap_or_default())?;
            if bytes.len() > MAX_REQUEST {
                return Err(TooLarge.into());
            }
            let stored = match api::put_segment(conversation, day, &bytes, self.backups.known.get(&key).map(String::as_str)) {
                Ok(s) => s,
                Err(err) => {
                    let Some(current) = holding(&err) else { return Err(err) };
                    if !self.backup_take_in(generation, conversation, &current, deleted)? {
                        return Ok(());
                    }
                    self.backups.known.insert(key.clone(), current);
                    if !self.backup_due()?.iter().any(|(c, d)| c == conversation && d == day) {
                        return Ok(());
                    }
                    continue;
                }
            };
            self.backups.answered = true;
            if let Some(id) = stored.get("id").and_then(Value::as_str) {
                self.backups.known.insert(key, id.to_string());
            }
            self.backup_check(generation)?;
            self.parts.core().handle(&json!({ "cmd": "backup_uploaded", "conversation_id": conversation, "day": day, "complete": built.get("complete"), "version": built.get("version") }))?;
            return Ok(());
        }
        Ok(())
    }

    /// Another device's copy of a day, taken in before the day is built over it: false for one under a key this
    /// device doesn't hold, which stays where it is.
    fn backup_take_in(&mut self, generation: u64, conversation: &str, segment: &str, deleted: &[String]) -> anyhow::Result<bool> {
        let Some(data) = self.backup_download(segment)? else { return Ok(true) };
        match self.backup_opened(generation, &json!({ "cmd": "backup_import", "data": data, "deleted": deleted }))? {
            Opened::NoKey => Ok(false),
            Opened::Value(v) => {
                if v.get("imported").and_then(Value::as_u64).unwrap_or(0) > 0 {
                    self.told_messages(conversation);
                }
                Ok(true)
            }
            Opened::Unread => Ok(true),
        }
    }

    /// What isn't under the key this device seals with now, moved to it, until every segment the API shows was gone
    /// past; the record keeps the last segment gone past, so the move picks up there.
    fn backup_reencrypt(&mut self, generation: u64) -> anyhow::Result<()> {
        self.backup_check(generation)?;
        let built = self.parts.core().handle(&json!({ "cmd": "backup_segment", "conversation_id": NO_CONVERSATION, "day": FIRST_DAY }))?;
        let current = built.get("key_id").and_then(Value::as_str).unwrap_or_default().to_string();
        let seen = self.parts.store.read(BACKUP_KEY_SEEN).and_then(|v| v.as_str().map(str::to_string));
        let mut after = self.parts.store.read(BACKUP_REENCRYPT).and_then(|v| v.as_str().map(str::to_string));
        if seen.as_deref() != Some(current.as_str()) {
            after = Some(String::new());
            self.parts.store.write(BACKUP_KEY_SEEN, json!(current));
            self.parts.store.write(BACKUP_REENCRYPT, json!(""));
        }
        let Some(mut after) = after else { return Ok(()) };
        let mut deleted: HashMap<String, Vec<String>> = HashMap::new();
        for _ in 0..MAX_PAGES {
            self.backup_check(generation)?;
            let query: Vec<(&str, &str)> = if after.is_empty() { vec![] } else { vec![("after", after.as_str())] };
            let page = segments_in(&api::segments(&query)?);
            self.backups.answered = true;
            let short = page.len() < PAGE;
            for segment in page {
                let item = format!("move:{}", segment.id);
                if segment.key_id != current && !self.is_aside(&item) {
                    self.backups.item = Some(item.clone());
                    self.backup_move(generation, &segment, &current, &mut deleted)?;
                    self.backups.item = None;
                    self.cleared(&item);
                }
                after = segment.id.clone();
                self.parts.store.write(BACKUP_REENCRYPT, json!(after));
            }
            if short {
                break;
            }
        }
        self.parts.store.write(BACKUP_REENCRYPT, Value::Null);
        self.forget_aside("move:", &HashSet::new());
        Ok(())
    }

    /// A segment under an older key, sealed anew under the current one, in the place of the copy it was. One gone
    /// meanwhile, that doesn't open here, or whose day another copy took meanwhile (409) is left alone.
    fn backup_move(&mut self, generation: u64, segment: &Segment, current: &str, deleted: &mut HashMap<String, Vec<String>>) -> anyhow::Result<()> {
        if !deleted.contains_key(&segment.conversation_id) {
            let ids = self.backup_deleted(generation, &segment.conversation_id)?;
            deleted.insert(segment.conversation_id.clone(), ids);
        }
        let ids = deleted.get(&segment.conversation_id).cloned().unwrap_or_default();
        let Some(data) = self.backup_download(&segment.id)? else { return Ok(()) };
        let Opened::Value(moved) = self.backup_opened(generation, &json!({ "cmd": "backup_reencrypt", "data": data, "deleted": ids }))? else { return Ok(()) };
        // Sealed with another key than the current one, the device's key changed under the pass: the next pass sees it.
        if moved.get("key_id").and_then(Value::as_str) != Some(current) {
            return Ok(());
        }
        let bytes = STANDARD.decode(moved.get("data").and_then(Value::as_str).unwrap_or_default())?;
        let stored = match api::put_segment(&segment.conversation_id, &segment.day, &bytes, Some(&segment.id)) {
            Ok(s) => s,
            Err(err) if holding(&err).is_some() => return Ok(()),
            Err(err) => return Err(err),
        };
        // The copy this device knew of the day moved: what its next upload replaces is the one it moved to.
        let key = format!("{}/{}", segment.conversation_id, segment.day);
        if self.backups.known.get(&key) == Some(&segment.id) {
            if let Some(id) = stored.get("id").and_then(Value::as_str) {
                self.backups.known.insert(key, id.to_string());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(id: &str, day: &str) -> Segment {
        Segment { id: id.into(), conversation_id: "c".into(), day: day.into(), key_id: "k".into() }
    }

    #[test]
    fn newest_day_first_then_newest_id() {
        let mut v = vec![seg("a", "2026-11-01"), seg("c", "2026-11-03"), seg("b", "2026-11-03")];
        v.sort_by(newest_first);
        assert_eq!(v.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["c", "b", "a"]);
    }

    #[test]
    fn a_restore_is_told_by_the_whole_percent() {
        assert_eq!(step(None), -1);
        assert_eq!(step(Some((0, 1000))), 0);
        assert_eq!(step(Some((9, 1000))), 0);
        assert_eq!(step(Some((10, 1000))), 1);
        assert_eq!(step(Some((1, 0))), 100);
    }

    #[test]
    fn what_a_refusal_says() {
        let refusal = |status: u16, said: &str, body: Option<Value>| -> anyhow::Error { ApiError { status, said: Some(said.into()), detail: String::new(), body, retry_after_ms: None }.into() };
        assert!(storage_full(&refusal(413, "Not enough storage space", None)));
        assert!(!too_large(&refusal(413, "not enough storage space", None)));
        assert!(too_large(&refusal(413, "the file is too large", None)));
        assert!(too_large(&TooLarge.into()));
        assert!(refused_key(&refusal(400, "retired backup key", None)));
        assert!(!refused_key(&refusal(400, "a retired backup key", None)));
        assert_eq!(holding(&refusal(409, "taken", Some(json!({ "current": "s2" })))), Some("s2".into()));
        assert_eq!(holding(&refusal(409, "taken", None)), None);
        assert!(unanswered(&refusal(0, "", None)));
    }
}
