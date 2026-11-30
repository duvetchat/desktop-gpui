//! The encryption engine (lib/e2e/engine/engine.ts): it carries what the core makes to the API and what the API hands
//! out to the core, never opening or making anything itself. Its work goes one flow at a time, in the order it came
//! (the source's turn): the start («Arranque», steps 1 to 7), the person's taps, and what the gateway's events ask for.
//! It runs on a thread of its own, which owns the core; the views read the state it publishes.
pub mod approval;
pub mod bootstrap;
pub mod commits;
pub mod contacts;
pub mod content;
pub mod backup;
pub mod deviceless;
pub mod history;
pub mod devices;
pub mod failures;
pub mod groups;
pub mod identity;
pub mod inbox;
pub mod key_packages;
pub mod legacy;
pub mod members;
pub mod recover;
pub mod send;
pub mod start_over;
pub mod sync;

use std::cell::{Ref, RefCell, RefMut};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::e2e::api::{self, status_of, update_required};
use crate::e2e::core::{Core, CoreError, Opened};
use crate::e2e::store::{DEVICE_RECORD, EXTERNAL_SENDER, EngineStore, KEPT_RESET, KEYS_AGAIN, LISTED, RELISTED};
use recover::FirstList;
use bootstrap::{bind_session, core_status, own_device};
use identity::{IdentityMade, first_list_waits, identity_state, observe_users, publish_identity, served_identity};

/// What the views show (engine.ts' EngineState).
#[derive(Clone, Debug, PartialEq)]
pub enum EngineState {
    Starting,
    FirstDevice { recovery_key: Option<String>, finishing: bool },
    NewDevice { setup: Option<Value> },
    Ready { rotation: Option<Value>, approval: Option<Value>, keys_again: bool },
    Removed,
    Locked,
    Unsupported,
    Failed { lost_key: bool, storage: bool, refused: bool },
    /// The API answered 426: the lowest version with encryption for this platform, none where it has none yet.
    Update { minimum: Option<String> },
}

impl EngineState {
    pub fn ready() -> Self {
        Self::Ready { rotation: None, approval: None, keys_again: false }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::FirstDevice { .. } => "first_device",
            Self::NewDevice { .. } => "new_device",
            Self::Ready { .. } => "ready",
            Self::Removed => "removed",
            Self::Locked => "locked",
            Self::Unsupported => "unsupported",
            Self::Failed { .. } => "failed",
            Self::Update { .. } => "update",
        }
    }
}

/// What the views read of the engine: its state and what the start learned.
#[derive(Clone, Debug)]
pub struct Shown {
    pub state: EngineState,
    pub cutover_at: Option<String>,
    pub server_key_changed: bool,
    pub key_storage: Option<String>,
    /// What each conversation says over its message box of its group (sync.rs' ConversationState).
    pub conversations: HashMap<String, Value>,
    /// The person's contacts: their changed keys, and whom they verified (contacts.rs).
    pub contacts: contacts::ContactsShown,
    /// What each conversation offers of the history its members shared, its newest three (history.rs).
    pub offers: HashMap<String, Vec<history::SharedOffer>>,
    /// What the encrypted backup shows (backup.rs): a restore's progress, a pause, or how far it's up.
    pub backup: backup::BackupShown,
}

impl Default for Shown {
    fn default() -> Self {
        Self { state: EngineState::Starting, cutover_at: None, server_key_changed: false, key_storage: None, conversations: HashMap::new(), contacts: Default::default(), offers: HashMap::new(), backup: Default::default() }
    }
}

/// What the engine tells the app: the device the session is bound to, and that what the views read changed.
pub enum Out {
    Registered(String),
    Changed,
    /// A conversation's messages changed on this device (`ids`: these; none: all of them), how far its queue is applied
    /// moved (`through`), or these were deleted: the views read them again.
    Messages { conversation: String, ids: Option<Vec<String>>, through: Option<Option<i64>>, deleted: Vec<String> },
    /// The person's message the API took, by the nonce they sent it with.
    Sent { conversation: String, nonce: String, message: Value },
    /// An edit or a deletion the API refused for good.
    ChangeRefused { conversation: String, message: String, kind: &'static str },
    /// The API's conversations, as the engine just listed them: the views take them too.
    Listed(Vec<Value>),
    /// A batch of rows the views asked for (content.rs), with how far its queue is applied and its leaf's number; none
    /// when it couldn't be read.
    Rows(Option<(String, Vec<String>, Vec<Value>, Option<Option<i64>>, Option<i64>)>),
    /// What the engine tells of the user's devices, each once (decisions 13 and 52): one added to their account
    /// (`added`), or one not seen in 45 days, by its name.
    Device { added: bool, name: String },
}

/// The engine's parts (EngineParts): its core, its record, the session's user and this installation's name.
pub struct Parts {
    core: RefCell<Core>,
    pub store: Box<dyn EngineStore>,
    pub user: String,
    pub device_name: String,
    /// What the core answers of each other user observed (contacts.ts' observed).
    pub observed: Box<dyn Fn(&str, &Value) + Send>,
}

impl Parts {
    pub fn new(core: Core, store: Box<dyn EngineStore>, user: &str, device_name: &str) -> Self {
        Self { core: RefCell::new(core), store, user: user.to_string(), device_name: device_name.to_string(), observed: Box::new(|_, _| {}) }
    }

    pub fn core(&self) -> Ref<'_, Core> {
        self.core.borrow()
    }

    pub fn core_mut(&self) -> RefMut<'_, Core> {
        self.core.borrow_mut()
    }

    /// The conversation as the views draw it now (Parts.shown), none while they don't.
    pub fn drawn(&self, id: &str) -> Option<members::Drawn> {
        crate::e2e::app::drawn(id)
    }
}

/// A flow in the engine's turn.
pub type Job = Box<dyn FnOnce(&mut Engine) + Send>;

/// A day, for the uploads every day.
const DAY: Duration = Duration::from_secs(24 * 3600);
/// A start that failed goes again after 2 s, then twice as long each time, up to a minute apart.
const RETRY_MS: u64 = 2_000;
const RETRY_MOST_MS: u64 = 60_000;

/// The API's external sender as this device pinned it (Ruling 32): the first one it saw, which the record keeps.
fn pinned_sender(store: &dyn EngineStore, served: &str, held: Option<&str>) -> String {
    let recorded = store.read(EXTERNAL_SENDER).and_then(|v| v.as_str().map(str::to_string)).filter(|s| !s.is_empty());
    let pinned = recorded.clone().or(held.map(str::to_string)).unwrap_or_else(|| served.to_string());
    if recorded.is_none() {
        store.write(EXTERNAL_SENDER, json!(pinned));
    }
    if pinned != served {
        log::warn!("[e2e] The API serves another external sender than the one this device pinned: it stays the pinned one.");
    }
    pinned
}

pub struct Engine {
    pub parts: Parts,
    shown: Arc<Mutex<Shown>>,
    jobs: std::sync::mpsc::Sender<Job>,
    out: Box<dyn Fn(Out) + Send>,
    stopped: bool,
    /// A start that failed and goes again (by its number: a newer one calls it off).
    retry: Option<u64>,
    retries: u32,
    turns: u64,
    daily: bool,
    /// The device this session is bound to, once it is.
    device: Option<String>,
    /// This installation's device, as its database names it.
    self_device: Option<String>,
    /// What create_identity answered, until it's uploaded.
    made: Option<IdentityMade>,
    pinned: Option<String>,
    tries: HashMap<String, u32>,
    keys_again: bool,
    /// What rotate_keys answered, until it's uploaded (its recovery key shows meanwhile).
    keys: Option<Value>,
    /// A change of keys that can't finish, with the devices gone it can go on without.
    stuck: Option<Vec<String>>,
    relisted: bool,
    replaces: Option<String>,
    /// A new device's setup that waits: starting over's (`reset`, its recovery key while it shows) or a first list's
    /// (`finishing`, with the devices it leaves out).
    setup: Option<Value>,
    /// A new device's approval, and the approvals this device takes part in for the user's new ones (Task 26).
    approvals: approval::Approvals,
    /// The conversations' queues and groups, what's sent to them, the failures to report and the catch-ups due.
    conversations: sync::Conversations,
    sends: send::Sends,
    failures: failures::Failures,
    catch_ups: deviceless::CatchUps,
    /// The person's shares of a conversation's history going up, and the packages this device is handed (Task 30).
    shares: history::Shares,
    received: history::Received,
    /// The encrypted backup (Task 32).
    backups: backup::Backups,
    /// The person's contacts, and what the core answered of each user observed since they last took it.
    contacts: contacts::Contacts,
    seen: Arc<Mutex<Vec<(String, Value)>>>,
}

impl Engine {
    pub fn new(mut parts: Parts, shown: Arc<Mutex<Shown>>, jobs: std::sync::mpsc::Sender<Job>, out: Box<dyn Fn(Out) + Send>) -> Self {
        let seen: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let into = seen.clone();
        parts.observed = Box::new(move |user, v| into.lock().unwrap_or_else(|e| e.into_inner()).push((user.to_string(), v.clone())));
        let contacts = contacts::Contacts::new(parts.store.as_ref(), &parts.user);
        {
            let shown_now = contacts.shown();
            shown.lock().unwrap_or_else(|e| e.into_inner()).contacts = shown_now;
        }
        Self { parts, shown, jobs, out, stopped: false, retry: None, retries: 0, turns: 0, daily: false, device: None, self_device: None, made: None, pinned: None, tries: HashMap::new(), keys_again: false, keys: None, stuck: None, relisted: false, replaces: None, setup: None, approvals: Default::default(), conversations: Default::default(), sends: Default::default(), failures: Default::default(), catch_ups: Default::default(), shares: Default::default(), received: Default::default(), backups: Default::default(), contacts, seen }
    }

    pub fn state(&self) -> EngineState {
        self.shown.lock().unwrap_or_else(|e| e.into_inner()).state.clone()
    }

    fn with_shown(&self, f: impl FnOnce(&mut Shown)) {
        f(&mut self.shown.lock().unwrap_or_else(|e| e.into_inner()));
        (self.out)(Out::Changed);
    }

    /// The state the views read, and what it brings with it (#set).
    fn set(&mut self, state: EngineState) {
        // Ready: the API listed this device, which no list it serves makes a new one again (firstListWaits).
        if state.name() == "ready" {
            if let Some(me) = &self.self_device {
                if self.parts.store.read(LISTED).and_then(|v| v.as_str().map(str::to_string)).as_deref() != Some(me.as_str()) {
                    self.parts.store.write(LISTED, json!(me));
                }
            }
        }
        let state = match state {
            // A ready one shows a new device's approval, none while a change of keys waits, which approves nothing.
            EngineState::Ready { rotation, .. } => EngineState::Ready { keys_again: rotation.is_none() && self.keys_again, approval: if rotation.is_none() { self.approval_shown() } else { None }, rotation },
            EngineState::NewDevice { .. } => EngineState::NewDevice { setup: self.setup.clone().or_else(|| self.approval_setup()) },
            s => s,
        };
        let was_ready = self.state().name() == "ready";
        let ready = state.name() == "ready";
        self.with_shown(|s| s.state = state);
        // Ready again: the packages that came meanwhile are offered, or come in, now.
        if ready && !was_ready {
            self.received_again();
        }
    }

    /// Runs `job` after `delay`, in the turn.
    fn later(&self, delay: Duration, job: Job) {
        let jobs = self.jobs.clone();
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            let _ = jobs.send(job);
        });
    }

    pub fn stop(&mut self) {
        self.approvals_stop();
        self.history_stop();
        self.backup_stop();
        self.stopped = true;
        self.retry = None;
        self.parts.core_mut().close();
    }

    pub fn stopped(&self) -> bool {
        self.stopped
    }

    /// start: the engine's first flow.
    pub fn start(&mut self) {
        self.boot();
    }

    /// A failure of the start: a client too old waits for its update, a no to opening this account's database waits
    /// for the person's Try again, anything else goes again later.
    fn failed(&mut self, err: anyhow::Error) {
        if let Some(minimum) = update_required(&err) {
            return self.set(EngineState::Update { minimum });
        }
        if err.downcast_ref::<CoreError>().is_some_and(|e| e.code == "refused") {
            return self.set(EngineState::Failed { lost_key: false, storage: false, refused: true });
        }
        log::error!("[e2e] The engine didn't start: {err}");
        self.again_later();
    }

    /// The start goes again after a while, or at the next READY.
    fn again_later(&mut self) {
        let ms = RETRY_MOST_MS.min(RETRY_MS.saturating_mul(1u64 << self.retries.min(10)));
        self.retries += 1;
        self.turns += 1;
        let turn = self.turns;
        self.retry = Some(turn);
        self.later(Duration::from_millis(ms), Box::new(move |e: &mut Engine| {
            if e.retry == Some(turn) && !e.stopped {
                e.retry = None;
                e.boot();
            }
        }));
    }

    /// #boot: the API's config and pinned sender, the core opened, this device made and the session bound to it, then
    /// the rest of the start (#settle).
    fn boot(&mut self) {
        if let Err(e) = self.try_boot() {
            self.failed(e);
        }
    }

    fn try_boot(&mut self) -> anyhow::Result<()> {
        let config = api::config()?;
        let served = config.get("external_sender").and_then(Value::as_str).unwrap_or_default().to_string();
        let cutover = config.get("cutover_at").and_then(Value::as_str).map(str::to_string);
        let pinned = pinned_sender(self.parts.store.as_ref(), &served, self.pinned.as_deref());
        let changed = pinned != served;
        self.conversations_start(&pinned);
        self.pinned = Some(pinned);
        self.with_shown(|s| {
            s.cutover_at = cutover;
            s.server_key_changed = changed;
        });
        let opened = self.parts.core_mut().open(&self.parts.user);
        let key_storage = match opened {
            Opened::Ready { key_storage } => key_storage,
            other => {
                self.closed(other);
                return Ok(());
            }
        };
        self.with_shown(|s| s.key_storage = key_storage);
        self.keys_again = self.parts.store.read(KEYS_AGAIN) == Some(json!(true));
        self.relisted = self.parts.store.read(RELISTED) == Some(json!(true));
        let (status, keys) = own_device(&self.parts)?;
        let device = status.device_id.clone();
        self.self_device = device.clone();
        let bound = match &device {
            Some(d) => match bind_session(&self.parts, d, keys.as_ref()) {
                Ok(b) => Some(b),
                // The binding's refusals that no try changes end the tries with the failed bar; a rate limit, a
                // renewal's 401 and an update's 426 go on as failures that pass.
                Err(e) => match status_of(&e) {
                    Some(st) if (400..500).contains(&st) && ![401, 426, 429].contains(&st) => {
                        log::error!("[e2e] The API refused this device: {e}");
                        None
                    }
                    _ => return Err(e),
                },
            },
            None => Some(false),
        };
        let Some(bound) = bound else {
            self.set(EngineState::Failed { lost_key: false, storage: false, refused: false });
            return Ok(());
        };
        let (Some(device), true) = (device, bound) else {
            self.set(EngineState::Removed);
            return Ok(());
        };
        self.device = Some(device.clone());
        (self.out)(Out::Registered(device));
        self.retries = 0;
        // An identity made before the app closed, still waiting for its upload: from the person's tap as the first time.
        if status.waiting_upload.as_deref() == Some("create_identity") {
            self.replaces = start_over::replaced_by_reset(&self.parts);
            if self.replaces.is_none() {
                self.set(EngineState::FirstDevice { recovery_key: None, finishing: true });
                return Ok(());
            }
            self.setup = Some(json!({ "way": "reset", "recoveryKey": null, "finishing": true }));
            self.set(EngineState::NewDevice { setup: None });
            return Ok(());
        }
        self.settle()
    }

    /// The core didn't open: unsupported for good, a lost key until the person starts over, anything else again later.
    fn closed(&mut self, opened: Opened) {
        match opened {
            Opened::Unsupported => self.set(EngineState::Unsupported),
            Opened::Locked => {
                self.set(EngineState::Locked);
                self.again_later();
            }
            Opened::Failed(reason) => {
                let lost_key = reason == "bad_key";
                self.set(EngineState::Failed { lost_key, storage: reason == "storage", refused: false });
                if !lost_key {
                    self.again_later();
                }
            }
            Opened::Ready { .. } => {}
        }
    }

    /// #identity: step 5, with the inbox for a rotation's transfer this device may need first.
    fn identity(&mut self) -> anyhow::Result<EngineState> {
        let mut tries = std::mem::take(&mut self.tries);
        let parts = &self.parts;
        let mut take = || -> anyhow::Result<()> {
            inbox::take_inbox(parts, &mut tries, &mut inbox::Hooks { on_key: &mut |k| history::key_came(parts, k), relisted: &mut || {}, failed_direct: &mut || {} }).map(|_| ())
        };
        let state = identity_state(parts, &mut take);
        self.tries = tries;
        let state = state?;
        if state.name() == "ready" && core_status(&self.parts)?.waiting_upload.as_deref() == Some("rotate_keys") {
            let key = self.keys.as_ref().and_then(|k| k.get("recovery_key")).cloned().unwrap_or(Value::Null);
            // One another device's change made impossible, as the record says after a restart too, is said at once.
            let stuck = key.is_null() && (self.stuck.is_some() || self.relisted);
            let rotation = if stuck { self.stuck_rotation_now() } else { json!({ "recoveryKey": key }) };
            return Ok(EngineState::Ready { rotation: Some(rotation), approval: None, keys_again: false });
        }
        self.keys = None;
        self.stuck = None;
        if self.relisted {
            self.relisted = false;
            self.parts.store.write(RELISTED, Value::Null);
        }
        Ok(state)
    }

    /// The inbox, once this device is bound.
    fn inbox(&mut self) -> anyhow::Result<()> {
        if self.device.is_none() {
            return Ok(());
        }
        let mut tries = std::mem::take(&mut self.tries);
        let mut relisted = false;
        let mut keys = vec![];
        let parts = &self.parts;
        let result = inbox::take_inbox(parts, &mut tries, &mut inbox::Hooks {
            on_key: &mut |k| {
                let holds = history::key_came(parts, k);
                if let Some(id) = k.get("share_id").and_then(Value::as_str) {
                    keys.push(id.to_string());
                }
                holds
            },
            relisted: &mut || relisted = true,
            failed_direct: &mut || {},
        });
        self.tries = tries;
        self.received_keys(keys);
        if relisted {
            self.relisted = true;
            self.parts.store.write(RELISTED, json!(true));
        }
        if result? {
            observe_users(&self.parts, std::slice::from_ref(&self.parts.user))?;
        }
        self.take_approvals()?;
        self.release_hold()
    }

    /// The list of a device this one approved, up (the served list names it): this device's own changes go on, and the
    /// questions of the new devices that waited for it are asked. At its IDENTITY_UPDATE and at each round of the
    /// inbox, a READY's too.
    fn release_hold(&mut self) -> anyhow::Result<()> {
        if !self.approval_holds() {
            return Ok(());
        }
        if let Some(served) = served_identity(&self.parts)? {
            self.approval_listed(&served);
        }
        if !self.approval_holds() {
            self.take_approvals()?;
        }
        Ok(())
    }

    /// Which approvals this device takes part in: as a new one, or as one that may approve the user's new ones.
    fn role(&self) -> Option<approval::Role> {
        match self.state() {
            EngineState::NewDevice { .. } if self.setup.is_none() => Some(approval::Role::New),
            EngineState::Ready { rotation: None, .. } => Some(approval::Role::Approver),
            _ => None,
        }
    }

    /// The kept approval frames, by this device's role; a transfer that set it up lists it next.
    fn take_approvals(&mut self) -> anyhow::Result<()> {
        if !self.approvals_take(self.role())? {
            return Ok(());
        }
        self.approval_end();
        self.list_this_device(false)
    }

    /// The person sets this new device up: an approval's attempt begins, shown as its QR.
    pub fn begin_approval(&mut self) -> anyhow::Result<()> {
        if self.is_new() {
            self.approval_begin()?;
        }
        Ok(())
    }

    /// The person's «Use a code instead»: an attempt by the code, its commitment to the user's listed devices.
    pub fn use_code(&mut self) -> anyhow::Result<()> {
        if self.is_new() {
            self.approval_use_code()?;
        }
        Ok(())
    }

    /// The code the person typed, from the approving device's screen: accepted, a transfer kept for it is taken.
    pub fn accept_code(&mut self, code: &str) -> anyhow::Result<()> {
        if self.is_new() && self.approval_accept(code)? {
            self.take_approvals()?;
        }
        Ok(())
    }

    /// The setup's sheet closed: the attempt shows no more, and no new QR is made.
    pub fn end_approval(&mut self) {
        self.approval_end();
    }

    /// The person's yes to «Is this device yours?», to the question they answered: this device offers to approve it.
    /// Its identity replaced meanwhile, its inbox goes first, and the yes is tried again on that question alone.
    pub fn approve_device(&mut self, device: &str, question: &str) -> anyhow::Result<()> {
        if self.role() != Some(approval::Role::Approver) {
            return Ok(());
        }
        if self.approval_approve(device, question)? {
            self.inbox()?;
            if self.role() != Some(approval::Role::Approver) || self.approval_approve(device, question)? {
                return Ok(());
            }
        }
        // A reveal kept from before the app started again: taken now.
        self.approvals_take(Some(approval::Role::Approver)).map(|_| ())
    }

    /// The person's no: the new device's request goes, and another one waiting its turn is asked.
    pub fn decline_device(&mut self, device: &str) -> anyhow::Result<()> {
        self.approval_decline(device);
        self.take_approvals()
    }

    /// The person's Confirm, once the new device accepted the code: the transfer goes, and this device's lists and
    /// keys wait for the new device's list.
    pub fn confirm_approval(&mut self, device: &str) -> anyhow::Result<()> {
        if self.role() != Some(approval::Role::Approver) {
            return Ok(());
        }
        self.approval_confirm(device)?;
        self.take_approvals()
    }

    /// Steps 5 to 7: what the user's identity makes of this device, the inbox, then the key packages.
    fn settle(&mut self) -> anyhow::Result<()> {
        let state = self.identity()?;
        // Set up here before the app closed, its first list not up: its setup's Finish puts it up.
        if state.name() == "new_device" && self.first_list_waits()? {
            return self.list_this_device(false);
        }
        // The core's records of the groups it let go, taken back before anything can bring a group back (#594).
        if state.name() == "ready" {
            self.take_back_forgotten()?;
        }
        self.set(state);
        self.inbox()?;
        if self.state().name() != "ready" {
            return Ok(());
        }
        // Whom the person verified, looked at again: a change of theirs the record never took holds from the start.
        self.observe_verified();
        self.conversations_all()?;
        // What waits to be sent goes once the queues are applied, before anything new.
        self.resend_all();
        // The packages of history for this device, now that its groups are in (Task 30).
        self.received_listed_logged();
        self.key_packages()?;
        if let Err(e) = self.conversations_renew() {
            log::error!("[e2e] The leaf renewals wait for tomorrow's: {e}");
        }
        if let Err(e) = self.tell_inactive() {
            log::error!("[e2e] The devices weren't read: {e}");
        }
        if !self.daily {
            self.daily = true;
            self.every_day();
        }
        // A new device's restore starts now; the rest of the backup waits for the app to be quiet.
        self.backup_wake();
        Ok(())
    }

    fn first_list_waits(&self) -> anyhow::Result<bool> {
        Ok(match served_identity(&self.parts)? {
            Some(s) => first_list_waits(&s, &core_status(&self.parts)?, &self.parts),
            None => false,
        })
    }

    /// The key packages: nothing while this device isn't on the list, which the API refuses.
    fn key_packages(&mut self) -> anyhow::Result<()> {
        if self.state().name() == "ready" {
            key_packages::upload(&self.parts)?;
        }
        Ok(())
    }

    fn every_day(&self) {
        self.later(DAY, Box::new(|e: &mut Engine| {
            if e.stopped {
                return;
            }
            e.every_day();
            if let Err(err) = e.key_packages() {
                log::error!("[e2e] The key packages wait for tomorrow's upload: {err}");
            }
            if e.state().name() == "ready" {
                if let Err(err) = e.conversations_renew() {
                    log::error!("[e2e] The leaf renewals wait for tomorrow's: {err}");
                }
            }
            if let Err(err) = e.tell_inactive() {
                log::error!("[e2e] The devices weren't read: {err}");
            }
        }));
    }

    /// The person's tap on a first device: create_identity, whose recovery key the views show next.
    pub fn make_identity(&mut self) -> anyhow::Result<()> {
        let EngineState::FirstDevice { finishing, .. } = self.state() else { return Ok(()) };
        if !self.still_first()? {
            return Ok(());
        }
        let made = match self.parts.core().handle(&json!({ "cmd": "create_identity" })) {
            Ok(v) => IdentityMade::of(v),
            Err(e) if e.code == "refused" => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let key = made.recovery_key.clone();
        self.made = Some(made);
        self.set(EngineState::FirstDevice { recovery_key: Some(key), finishing });
        Ok(())
    }

    /// #stillFirst: another device published the identity this one was to make meanwhile: it's a new device now.
    fn still_first(&mut self) -> anyhow::Result<bool> {
        if served_identity(&self.parts)?.is_none() {
            return Ok(true);
        }
        let state = self.identity()?;
        self.set(state);
        Ok(false)
    }

    /// The person saved the recovery key: the identity goes up, and only once the API took it is it confirmed. A refusal
    /// or a lost answer fails, the key still shown, and the same bytes go next time.
    pub fn key_saved(&mut self) -> anyhow::Result<()> {
        if self.keys.is_some() && self.state().name() == "ready" {
            return self.keys_saved();
        }
        if self.state().name() == "new_device" && self.setup_way() == Some("reset") {
            return self.reset_saved();
        }
        let Some(made) = self.made.clone() else { return Ok(()) };
        if self.state().name() != "first_device" {
            return Ok(());
        }
        let published = match publish_identity(&self.parts, &made, None) {
            Ok(p) => p,
            Err(e) => {
                if let Some(minimum) = update_required(&e) {
                    self.made = None;
                    self.set(EngineState::Update { minimum });
                    return Ok(());
                }
                return Err(e);
            }
        };
        if !published {
            return self.start_over();
        }
        self.made = None;
        self.set(EngineState::Starting);
        if let Err(e) = self.settle() {
            self.failed(e);
        }
        Ok(())
    }

    /// The key's sheet closed after its upload failed: the upload waits for Finish, which brings the same key back.
    pub fn upload_later(&mut self) {
        // New keys too: their change waits for Finish, which brings the same ones back.
        if self.keys_later() {
            return;
        }
        // Starting over's: its upload waits for Finish, which brings the same identity and key back.
        if self.state().name() == "new_device" && self.setup_way() == Some("reset") && self.setup.as_ref().and_then(|s| s.get("recoveryKey")).is_some_and(|k| !k.is_null()) {
            self.made = None;
            self.setup = Some(json!({ "way": "reset", "recoveryKey": null, "finishing": true }));
            self.set(EngineState::NewDevice { setup: None });
            return;
        }
        if let EngineState::FirstDevice { recovery_key: Some(_), .. } = self.state() {
            self.made = None;
            self.set(EngineState::FirstDevice { recovery_key: None, finishing: true });
        }
    }

    /// Try again: the core opened again now, after a keyring that didn't open or a no to opening it.
    pub fn try_again(&mut self) {
        self.retry = None;
        self.boot();
    }

    /// The person's yes to starting over (a removed device, a lost key).
    pub fn start_over_now(&mut self) -> anyhow::Result<()> {
        self.start_over()
    }

    /// #startOver: this installation as a new device (Ruling 26): its database destroyed with its key, then a new device
    /// registered, which this session binds to, and only then the old one's registration deleted.
    fn start_over(&mut self) -> anyhow::Result<()> {
        let old = api::devices()?.as_array().and_then(|a| a.iter().find(|d| d.get("current").and_then(Value::as_bool) == Some(true)).and_then(|d| d.get("id")?.as_str().map(str::to_string)));
        let user = self.parts.user.clone();
        self.parts.core_mut().destroy(&user)?;
        self.backup_forget();
        for key in DEVICE_RECORD {
            self.parts.store.write(key, Value::Null);
        }
        self.made = None;
        self.replaces = None;
        self.setup = None;
        self.device = None;
        self.tries.clear();
        self.conversations_forget();
        self.contacts_forget();
        self.set(EngineState::Starting);
        self.boot();
        // Not before the session is bound to the new device: it would end with the old one.
        if let (Some(old), Some(now)) = (old, self.device.clone()) {
            if old != now {
                if let Err(e) = api::delete_device(&old) {
                    if !matches!(status_of(&e), Some(404) | Some(409)) {
                        return Err(e);
                    }
                }
            }
        }
        Ok(())
    }

    fn setup_way(&self) -> Option<&str> {
        self.setup.as_ref().and_then(|s| s.get("way")).and_then(Value::as_str)
    }

    /// #isNew: a new device with no identity in its core yet, whose setup may begin one way.
    fn is_new(&self) -> bool {
        self.state().name() == "new_device" && self.setup.is_none()
    }

    /// recover: a new device set up with the person's recovery key, typed as they like: a mistyped one is the core's
    /// refusal before the API is asked for anything; one that doesn't open the identity is `decrypt_failed`. Then the
    /// device's first list goes up, and it's ready.
    pub fn recover(&mut self, key: &str) -> anyhow::Result<()> {
        if !self.is_new() {
            return Ok(());
        }
        recover::check_recovery_key(&self.parts, key)?;
        recover::recover_identity(&self.parts, key)?;
        // One way per attempt: an approval under way is over.
        self.approval_end();
        self.list_this_device(false)
    }

    /// resetIdentity: the person's start over, after the warning: a new identity in the place of the one the API
    /// serves, its recovery key shown next, which goes up once saved (keySaved).
    pub fn reset_identity(&mut self) -> anyhow::Result<()> {
        if !self.is_new() {
            return Ok(());
        }
        let Some(served) = served_identity(&self.parts)? else { return Ok(()) };
        let replaces = served.get("identity_key").and_then(Value::as_str).unwrap_or_default().to_string();
        let made = match start_over::make_reset(&self.parts, &replaces, false) {
            Ok(m) => m,
            Err(e) if e.code == "refused" => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        self.approval_end();
        self.setup = Some(json!({ "way": "reset", "recoveryKey": made.recovery_key, "finishing": false }));
        self.made = Some(made);
        self.replaces = Some(replaces);
        self.set(EngineState::NewDevice { setup: None });
        Ok(())
    }

    /// finishSetup: the person's Finish on a new device whose setup waits: its first list (signed without the devices
    /// the API took away), or starting over's recovery key again, made before the app closed.
    pub fn finish_setup(&mut self) -> anyhow::Result<()> {
        if self.state().name() != "new_device" {
            return Ok(());
        }
        if self.setup_way() == Some("finishing") {
            return self.list_this_device(true);
        }
        let finishing = self.setup.as_ref().and_then(|s| s.get("finishing")).and_then(Value::as_bool) == Some(true);
        let Some(replaces) = self.replaces.clone() else { return Ok(()) };
        if self.setup_way() != Some("reset") || !finishing {
            return Ok(());
        }
        let made = match start_over::make_reset(&self.parts, &replaces, true) {
            Ok(m) => m,
            Err(e) if e.code == "refused" => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        self.setup = Some(json!({ "way": "reset", "recoveryKey": made.recovery_key, "finishing": true }));
        self.made = Some(made);
        self.set(EngineState::NewDevice { setup: None });
        Ok(())
    }

    /// #listThisDevice: this device, holding the user's identity now, puts up its first list, and once it's listed
    /// starts its last steps. One that must leave devices out names them and waits for the person's Finish; one that
    /// lost to another list starts again as a new device.
    fn list_this_device(&mut self, sign_off: bool) -> anyhow::Result<()> {
        // Set up as a new device: what it holds of before comes from the backup, once it's ready (Task 32).
        self.backup_restore_due();
        let listed = match recover::put_first_list(&self.parts, sign_off) {
            Ok(l) => l,
            Err(e) => {
                let leaving: Option<Value> = if self.setup_way() == Some("finishing") { self.setup.as_ref().and_then(|s| s.get("leavingOut")).cloned() } else { None };
                self.wait_to_finish(leaving.and_then(|v| v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())));
                if e.downcast_ref::<CoreError>().is_some_and(|c| c.code == "refused") {
                    return Ok(());
                }
                return Err(e);
            }
        };
        match listed {
            FirstList::LeavingOut(ids) => {
                self.wait_to_finish(Some(ids.iter().map(|id| id.chars().take(8).collect()).collect()));
                Ok(())
            }
            FirstList::Lost => {
                self.start_over()?;
                Err(CoreError::new("list_changed", "another device's list went up first: this device starts again as a new one").into())
            }
            FirstList::Listed => {
                self.setup = None;
                self.set(EngineState::Starting);
                self.settle()
            }
        }
    }

    /// Finish is left for the person, naming the devices the list leaves out by their IDs' start.
    fn wait_to_finish(&mut self, leaving_out: Option<Vec<String>>) {
        self.setup = Some(match leaving_out.filter(|l| !l.is_empty()) {
            Some(mut l) => {
                l.sort();
                json!({ "way": "finishing", "leavingOut": l })
            }
            None => json!({ "way": "finishing" }),
        });
        self.set(EngineState::NewDevice { setup: None });
    }

    /// #resetSaved: the person saved starting over's recovery key: the new identity goes up in the place of the one it
    /// replaces, and only once the API took it is it confirmed.
    fn reset_saved(&mut self) -> anyhow::Result<()> {
        let (Some(made), Some(replaces)) = (self.made.clone(), self.replaces.clone()) else { return Ok(()) };
        let published = match publish_identity(&self.parts, &made, Some(&replaces)) {
            Ok(p) => p,
            Err(e) => {
                if let Some(minimum) = update_required(&e) {
                    self.made = None;
                    self.setup = Some(json!({ "way": "reset", "recoveryKey": null, "finishing": true }));
                    self.set(EngineState::Update { minimum });
                    return Ok(());
                }
                return Err(e);
            }
        };
        self.made = None;
        self.setup = None;
        self.replaces = None;
        self.parts.store.write(KEPT_RESET, Value::Null);
        if !published {
            return self.start_over();
        }
        self.set(EngineState::Starting);
        if let Err(e) = self.settle() {
            self.failed(e);
        }
        Ok(())
    }

    /// #heard: the gateway's events.
    pub fn heard(&mut self, kind: &str, data: &Value) {
        let own = |d: Option<&str>, me: &Option<String>| d.is_some() && d == me.as_deref();
        // A conversation's entries only while ready: before, the queue has them all, which the start reads.
        if self.state().name() == "ready" {
            self.conversation_heard(kind, data);
        }
        match kind {
            "READY" => {
                if self.retry.is_some() {
                    self.retry = None;
                    self.boot();
                } else if self.device.is_some() {
                    if let Err(e) = self.inbox() {
                        log::error!("[e2e] The inbox waits for its next round: {e}");
                    }
                    if self.state().name() == "ready" {
                        if let Err(e) = self.conversations_all() {
                            log::error!("[e2e] The conversations wait for the next READY: {e}");
                        }
                        // What waits to be sent goes once the queues are applied.
                        self.resend_all();
                        // The packages for this device: some may have come, or gone, meanwhile.
                        self.received_listed_logged();
                    }
                }
            }
            "CONVERSATION_UPDATE" => {
                if let (Some(id), "ready") = (data.get("id").and_then(Value::as_str), self.state().name()) {
                    if let Err(e) = self.conversation_changed(id) {
                        log::error!("[e2e] A conversation's change waits for its next turn: {e}");
                    }
                }
            }
            "DM_MESSAGE_CREATE" => self.sends_heard(data),
            "HISTORY_SHARE_CREATE" => self.received_heard(data),
            "DEVICE_MESSAGE" => {
                if own(data.get("device_id").and_then(Value::as_str), &self.device) {
                    if let Err(e) = self.inbox() {
                        log::error!("[e2e] The inbox waits for its next round: {e}");
                    }
                }
            }
            "KEY_PACKAGES_LOW" => {
                if own(data.get("device_id").and_then(Value::as_str), &self.device) {
                    if let Err(e) = self.key_packages() {
                        log::error!("[e2e] The key packages didn't go up: {e}");
                    }
                }
            }
            "DEVICE_REMOVE" => {
                if own(data.get("device_id").and_then(Value::as_str), &self.device) {
                    self.set(EngineState::Removed);
                }
            }
            "DEVICE_ADD" => {
                // What it is, kept for a list that may drop it once the API no longer lists it (#575, N-M7).
                devices::know_devices(self.parts.store.as_ref(), std::slice::from_ref(data));
                // Its registration, then its listing: told once, and never of this installation's own device.
                let id = data.get("id").and_then(Value::as_str).unwrap_or_default();
                if self.self_device.as_deref() != Some(id) && devices::added_to_tell(self.parts.store.as_ref(), id) {
                    (self.out)(Out::Device { added: true, name: data.get("name").and_then(Value::as_str).unwrap_or_default().to_string() });
                }
            }
            "IDENTITY_UPDATE" => {
                if let Some(user) = data.get("user_id").and_then(Value::as_str).filter(|u| *u != self.parts.user) {
                    // Another user's: observed as the API serves them now, and whether they have a device may have
                    // changed, which their conversations tell the core.
                    if self.state().name() == "ready" {
                        if let Err(e) = identity::observe_users(&self.parts, &[user.to_string()]) {
                            log::warn!("[e2e] A contact whose identity changed wasn't observed: {e}");
                        }
                        self.conversations_identity_changed(user);
                    }
                    return;
                }
                // The user's own: another device changed the list or the keys, or published the identity this first
                // device was to make, if it hasn't shown a key yet.
                match self.state() {
                    EngineState::Ready { .. } => {
                        match self.identity() {
                            Ok(s) => self.set(s),
                            Err(e) => log::error!("[e2e] The identity wasn't read again: {e}"),
                        }
                        if let Err(e) = self.release_hold() {
                            log::error!("[e2e] The approvals wait for the inbox's next round: {e}");
                        }
                        if self.state().name() == "ready" {
                            if let Err(e) = self.conversations_all() {
                                log::error!("[e2e] The conversations wait for the next READY: {e}");
                            }
                        }
                    }
                    EngineState::FirstDevice { recovery_key: None, .. } => {
                        if let Err(e) = self.still_first() {
                            log::error!("[e2e] The identity wasn't read again: {e}");
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

/// A UUIDv7 (engine's uuid.ts): 48 bits of Unix milliseconds, then random bits, with its version and variant.
pub fn uuidv7() -> String {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let mut b = [0u8; 16];
    b[..6].copy_from_slice(&ms.to_be_bytes()[2..]);
    let mut rand = [0u8; 10];
    if getrandom::fill(&mut rand).is_err() {
        rand = std::array::from_fn(|_| fastrand::u8(..));
    }
    b[6..].copy_from_slice(&rand);
    b[6] = (b[6] & 0x0f) | 0x70;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuids_are_v7() {
        let u = uuidv7();
        assert_eq!(u.len(), 36);
        assert_eq!(&u[14..15], "7");
        assert!(matches!(&u[19..20], "8" | "9" | "a" | "b"));
    }
}
