//! A new device approved by another device of the user's (engine/approval.ts; Task 26, decision 24), through the
//! approval frames their inboxes carry, one way per attempt:
//! - by QR: the new device shows approval_begin's QR, made again before its attempt's ten minutes end. The device that
//!   scans it (Android's: the desktop never scans, Ruling 21) approves from it and sends its transfer;
//! - by the code: the new device sends the commitment of an attempt of its own to each listed device of the user's. A
//!   device that may approve asks its person «Is this device yours?», and offers only on their yes; the new device
//!   reveals with the first offer, and shows an empty field for the code the approving device then shows, which the
//!   person types; the approving device confirms on their Confirm and sends the transfer.
//!
//! The new device takes the transfer (approval_receive) only once the code typed was accepted, then goes on as with the
//! recovery key (recover.rs' put_first_list). The approving device changes no list and no key until that device's list
//! is up, and asks of no other new device meanwhile.
use std::time::Duration;

use serde_json::{Value, json};

use super::Engine;
use super::Parts;
use super::bootstrap::core_status;
use super::identity::{approved_here, forget_approved, note_approved, observe_own, served_identity};
use super::inbox::AGAIN;
use super::recover::with_previous_keys;
use crate::e2e::api::{self, retry_after_ms, status_of};
use crate::e2e::cbor::{ApprovalFrame, approval_fingerprint, approval_frame_message, canonical_bytes, commitment_device, list_devices, read_approval_frame};
use crate::e2e::core::CoreError;
use crate::e2e::store::KEPT_APPROVALS;

/// An attempt's ten minutes: the new device's from approval_begin, then from the offer it takes; the approving
/// device's from its offer.
pub const ATTEMPT_MS: u64 = 10 * 60_000;
/// The QR is made again before its attempt ends.
const QR_MS: u64 = 9 * 60_000;
/// The longest a send inside the person's act waits for a moment's refusal (a 429's Retry-After), once.
const MOMENT_MS: u64 = 5_000;
/// A list's rounds against other lists going up.
const ROUNDS: u32 = 3;

/// Which approvals this device takes part in: a new device's, or an approving one's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    New,
    Approver,
}

#[derive(Clone, Debug)]
struct Attempt {
    code: bool,
    qr: String,
    fingerprint: String,
    offered: bool,
    accepted: bool,
    /// Its timer's turn: a newer one calls it off.
    timer: u64,
}

#[derive(Clone, Debug)]
struct Asked {
    device: String,
    name: String,
    fingerprint: String,
    /// The inbox message of the commitment asked about.
    message: String,
    /// asked, offered, code, ended.
    step: &'static str,
    code: Option<String>,
    ended: Option<&'static str>,
    unfinished: bool,
    /// A confirmed approval's transfer while its send failed, with the device the core approved: the same bytes go
    /// on the next Confirm.
    transfer: Option<(String, String)>,
    timer: u64,
}

#[derive(Clone, Debug)]
struct Confirmed {
    device: String,
    name: String,
    fingerprint: String,
    timer: u64,
}

/// What the approvals hold between the engine's turns.
#[derive(Default)]
pub struct Approvals {
    attempt: Option<Attempt>,
    asked: Option<Asked>,
    confirmed: Option<Confirmed>,
    timers: u64,
}

/// What a kept frame came to.
enum Took {
    Keep,
    Done,
    Received,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn kept_in(p: &Parts) -> Vec<Value> {
    p.store.read(KEPT_APPROVALS).and_then(|v| v.as_array().cloned()).unwrap_or_default()
}

fn field<'a>(m: &'a Value, key: &str) -> &'a str {
    m.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// When a commitment's attempt ends, by the API's word on when it came.
fn ends_at(message: &Value) -> u64 {
    let at = crate::i18n::parse_rfc3339(field(message, "created_at")).map(|s| s.max(0) as u64 * 1000).unwrap_or(0);
    at + ATTEMPT_MS
}

fn core_err(code: &str, message: &str, extra: Value) -> CoreError {
    let mut e = CoreError::new(code, message);
    e.extra = extra;
    e
}

/// A failure a later round may get past (a cut call, the database, another instance), or one that isn't the core's.
fn again(err: &anyhow::Error) -> bool {
    err.downcast_ref::<CoreError>().is_none_or(|c| AGAIN.contains(&c.code.as_str()))
}

/// signWithout's way out of an approval (`alone`): a list without `device` and no other, on top of the version served;
/// one that lost its race (409) is signed again. Taken or not, the own user is observed after.
fn sign_without_alone(p: &Parts, device: &str) -> anyhow::Result<()> {
    let mut round = 1;
    loop {
        let served = served_identity(p)?.ok_or_else(|| anyhow::anyhow!("this user has no identity to sign a device list with"))?;
        observe_own(p, &served)?;
        let listed = list_devices(field(&served, "device_list")).ok_or_else(|| anyhow::anyhow!("the device list the API serves doesn't read"))?;
        let status = core_status(p)?;
        let held = status.device_list.as_deref().and_then(list_devices).unwrap_or_default();
        if !listed.iter().any(|d| d == device) && !held.iter().any(|d| d == device) {
            return Ok(());
        }
        let device_list = if held.iter().any(|d| d == device) {
            p.core().handle(&json!({ "cmd": "sign_device_list", "remove": [device] }))?.get("device_list").and_then(Value::as_str).map(str::to_string)
        } else {
            status.device_list.clone()
        };
        let device_list = device_list.ok_or_else(|| anyhow::anyhow!("this device holds no device list of its user's"))?;
        let base = served.get("device_list_version").and_then(Value::as_i64).unwrap_or(0);
        let version = match api::put_device_list(json!({ "device_list": device_list, "base_version": base })) {
            Ok(v) => v.get("version").and_then(Value::as_i64).unwrap_or(0),
            Err(e) if status_of(&e) == Some(409) && round < ROUNDS => {
                round += 1;
                continue;
            }
            Err(e) => {
                if let Ok(Some(now)) = served_identity(p) {
                    if let Err(failed) = observe_own(p, &now) {
                        log::error!("[e2e] The own user wasn't observed: {failed}");
                    }
                }
                return Err(e);
            }
        };
        if let Err(e) = p.core().handle(&json!({ "cmd": "device_list_uploaded", "version": version })) {
            if !(e.code == "not_found" && e.extra.get("what").and_then(Value::as_str) == Some("upload")) {
                return Err(e.into());
            }
        }
        if let Some(now) = served_identity(p)? {
            observe_own(p, &now)?;
        }
        return Ok(());
    }
}

impl Engine {
    /// What the new device shows of its attempt.
    pub(super) fn approval_setup(&self) -> Option<Value> {
        let a = self.approvals.attempt.as_ref()?;
        Some(if a.code {
            json!({ "way": "code", "fingerprint": a.fingerprint, "offered": a.offered, "accepted": a.accepted })
        } else {
            json!({ "way": "qr", "qr": a.qr })
        })
    }

    /// What the approving device shows: the question asked of its person first, then an approval whose list waits.
    pub(super) fn approval_shown(&self) -> Option<Value> {
        if let Some(a) = &self.approvals.asked {
            let mut v = json!({ "device": a.device, "name": a.name, "fingerprint": a.fingerprint, "question": a.message, "step": a.step });
            if let Some(code) = &a.code {
                v["code"] = json!(code);
            }
            if let Some(ended) = a.ended {
                v["ended"] = json!(ended);
            }
            if a.unfinished {
                v["unfinished"] = json!(true);
            }
            return Some(v);
        }
        let c = self.approvals.confirmed.as_ref()?;
        Some(json!({ "device": c.device, "name": c.name, "fingerprint": c.fingerprint, "step": "confirmed" }))
    }

    /// A device this one approved hasn't put up its list yet: no list or key change of this device's may leave it out.
    pub fn approval_holds(&self) -> bool {
        self.approvals.confirmed.is_some()
    }

    /// While a device this one approved sets up, no other one is approved: the same device again is its way out.
    fn refuse_while_held(&self, device: &str) -> anyhow::Result<()> {
        if self.approvals.confirmed.as_ref().is_some_and(|c| c.device != device) {
            return Err(CoreError::new("approval_waits", "a device this one approved hasn't put up its list yet").into());
        }
        Ok(())
    }

    /// Nothing goes on: timers called off, nothing shown.
    pub(super) fn approvals_stop(&mut self) {
        let timers = self.approvals.timers;
        self.approvals = Approvals { timers: timers + 1, ..Default::default() };
    }

    fn approvals_changed(&mut self) {
        let state = self.state();
        self.set(state);
    }

    fn next_timer(&mut self) -> u64 {
        self.approvals.timers += 1;
        self.approvals.timers
    }

    /// `run` in the engine's turn once `ms` passed.
    fn approval_after(&self, ms: u64, run: impl FnOnce(&mut Engine) + Send + 'static) {
        self.later(Duration::from_millis(ms), Box::new(move |e: &mut Engine| {
            if !e.stopped {
                run(e);
            }
        }));
    }

    /// A new attempt, shown as its QR, made again before its ten minutes end: the attempt before is over.
    pub(super) fn approval_begin(&mut self) -> anyhow::Result<()> {
        let qr = self.parts.core().handle(&json!({ "cmd": "approval_begin" }))?.get("qr").and_then(Value::as_str).unwrap_or_default().to_string();
        let timer = self.next_timer();
        self.approvals.attempt = Some(Attempt { code: false, qr, fingerprint: String::new(), offered: false, accepted: false, timer });
        self.approval_after(QR_MS, move |e| e.begin_again(timer));
        self.approvals_changed();
        Ok(())
    }

    /// The attempt whose timer this is, still on screen, starts over with a new QR.
    fn begin_again(&mut self, timer: u64) {
        if self.approvals.attempt.as_ref().is_some_and(|a| a.timer == timer) {
            if let Err(e) = self.approval_begin() {
                log::error!("[e2e] A new QR wasn't made: {e}");
            }
        }
    }

    /// An attempt is over: its QR or its code isn't shown any more, and no timer makes another.
    pub(super) fn approval_end(&mut self) {
        if self.approvals.attempt.take().is_some() {
            self.approvals_changed();
        }
    }

    /// The code's way, an attempt of its own: its commitment, with this device's name, to each listed device of the
    /// user's, and its fingerprint shown. None that can approve, or none that got it, is said (`not_found`
    /// `approver`); a send refused for longer than a moment stops it.
    pub(super) fn approval_use_code(&mut self) -> anyhow::Result<()> {
        let devices = api::devices()?;
        let others: Vec<String> = devices
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter(|d| d.get("listed").and_then(Value::as_bool) == Some(true) && d.get("current").and_then(Value::as_bool) != Some(true))
            .filter_map(|d| d.get("id").and_then(Value::as_str).map(str::to_string))
            .collect();
        if others.is_empty() {
            return Err(core_err("not_found", "no other device of the user's can approve this one", json!({ "what": "approver" })).into());
        }
        let commitment = self.parts.core().handle(&json!({ "cmd": "approval_begin" }))?.get("commitment").and_then(Value::as_str).unwrap_or_default().to_string();
        let frame = approval_frame_message("commitment", &commitment, Some(&self.parts.device_name));
        let mut sent = 0;
        for id in &others {
            match self.send_frame(id, &frame) {
                Ok(()) => sent += 1,
                Err(e) if status_of(&e) == Some(429) => {
                    self.approval_begin()?;
                    return Err(e);
                }
                Err(e) => log::warn!("[e2e] A device of the user's wasn't asked to approve this one: {e}"),
            }
        }
        if sent == 0 {
            // Its approval_begin replaced the QR's attempt: a new QR, as the one on screen would open nothing.
            self.approval_begin()?;
            return Err(core_err("not_found", "no other device of the user's got this one's request", json!({ "what": "approver" })).into());
        }
        let fingerprint = approval_fingerprint(&canonical_bytes(&commitment).unwrap_or_default());
        let timer = self.next_timer();
        self.approvals.attempt = Some(Attempt { code: true, qr: String::new(), fingerprint, offered: false, accepted: false, timer });
        self.approval_after(ATTEMPT_MS, move |e| e.begin_again(timer));
        self.approvals_changed();
        Ok(())
    }

    /// The code the person typed into the new device: the core compares it with its own (`rule_violation`
    /// `code_mismatch` if it isn't). True once it's accepted: a transfer kept for it can be taken.
    pub(super) fn approval_accept(&mut self, code: &str) -> anyhow::Result<bool> {
        if !self.approvals.attempt.as_ref().is_some_and(|a| a.code && a.offered) {
            return Ok(false);
        }
        self.parts.core().handle(&json!({ "cmd": "approval_accept", "code": code }))?;
        if let Some(a) = self.approvals.attempt.as_mut() {
            a.accepted = true;
        }
        self.approvals_changed();
        Ok(true)
    }

    /// A frame to a device's inbox, inside the person's act: refused for a moment (a 429 whose Retry-After asks a few
    /// seconds at most), it waits that long, once, and the same bytes go again.
    fn send_frame(&self, device: &str, frame: &str) -> anyhow::Result<()> {
        match api::send_to_device(device, frame) {
            Ok(_) => Ok(()),
            Err(e) => {
                let wait = (status_of(&e) == Some(429)).then(|| retry_after_ms(&e)).flatten().filter(|ms| *ms <= MOMENT_MS);
                let Some(wait) = wait else { return Err(e) };
                std::thread::sleep(Duration::from_millis(wait));
                api::send_to_device(device, frame).map(|_| ())
            }
        }
    }

    /// The commitment the question is about, as the record keeps it.
    fn commitment_of(&self, message: &str) -> Option<ApprovalFrame> {
        kept_in(&self.parts).iter().find(|m| field(m, "id") == message).and_then(|m| read_approval_frame(field(m, "message")))
    }

    /// A newer commitment of the device's waits in the record: its attempt replaced the one asked about.
    fn replaced_attempt(&self, device: &str, message: &str) -> bool {
        kept_in(&self.parts)
            .iter()
            .rev()
            .find(|m| field(m, "from_device_id") == device && read_approval_frame(field(m, "message")).is_some_and(|f| f.step == "commitment"))
            .is_some_and(|newest| field(newest, "id") != message)
    }

    /// Approved here before, by this device's record, and still on the list it holds: its transfer never taken.
    fn unfinished(&self, device: &str) -> anyhow::Result<bool> {
        if !approved_here(&self.parts).iter().any(|(d, _)| d == device) {
            return Ok(false);
        }
        Ok(core_status(&self.parts)?.device_list.as_deref().and_then(list_devices).unwrap_or_default().iter().any(|d| d == device))
    }

    /// The approval can't go on: it says why until the person closes it, and its timer is called off.
    fn approval_ended(&mut self, ended: &'static str) {
        let timer = self.next_timer();
        if let Some(a) = self.approvals.asked.as_mut() {
            a.timer = timer;
            a.step = "ended";
            a.ended = Some(ended);
            a.code = None;
        }
        self.approvals_changed();
    }

    /// The person's yes on the approving device: its own user observed, then the offer to the new device. True when
    /// the identity it holds was replaced meanwhile (`not_own_identity`): the engine takes its inbox first. A device
    /// this one approved before that never took its transfer comes off this device's list first, and alone.
    pub(super) fn approval_approve(&mut self, device: &str, question: &str) -> anyhow::Result<bool> {
        self.refuse_while_held(device)?;
        let Some(asked) = self.approvals.asked.clone() else { return Ok(false) };
        if asked.device != device || asked.message != question || asked.step != "asked" {
            return Ok(false);
        }
        let Some(frame) = self.commitment_of(&asked.message) else {
            self.approval_ended("over");
            return Ok(false);
        };
        if self.replaced_attempt(device, &asked.message) {
            return Ok(false);
        }
        if let Some(served) = served_identity(&self.parts)? {
            if observe_own(&self.parts, &served)?.as_deref() == Some("not_own_identity") {
                return Ok(true);
            }
            if self.unfinished(device)? {
                sign_without_alone(&self.parts, device)?;
                forget_approved(&self.parts, &[device.to_string()]);
                if self.approvals.confirmed.as_ref().is_some_and(|c| c.device == device) {
                    self.approval_release();
                }
            }
        }
        let offered = self.parts.core().handle(&json!({ "cmd": "approval_offer", "commitment": frame.data }));
        let offer = match offered {
            Ok(v) => field(&v, "offer").to_string(),
            // No device this one may approve: one set up already, another user's, or this one off its own list.
            Err(e) if ["exists", "rule_violation", "bad_command"].contains(&e.code.as_str()) => {
                log::warn!("[e2e] A new device's request can't be approved here ({}).", e.code);
                self.approval_ended(if e.code == "exists" { "listed" } else { "over" });
                return Ok(false);
            }
            Err(e) => return Err(e.into()),
        };
        self.send_frame(device, &approval_frame_message("offer", &offer, None))?;
        let timer = self.next_timer();
        if let Some(a) = self.approvals.asked.as_mut() {
            a.step = "offered";
            a.unfinished = false;
            a.timer = timer;
        }
        self.approval_after(ATTEMPT_MS, move |e| {
            if e.approvals.asked.as_ref().is_some_and(|a| a.timer == timer) {
                e.approval_ended("over");
            }
        });
        self.approvals_changed();
        Ok(false)
    }

    /// The person's no, or their Close of an approval that ended: the question goes, and what the new device sent.
    pub(super) fn approval_decline(&mut self, device: &str) {
        if self.approvals.asked.as_ref().is_some_and(|a| a.device == device) {
            self.approval_forget(device);
        }
    }

    /// The person's Confirm, after they saw the new device accept the code: approval_confirm, then the transfer to the
    /// device the core approved, the same bytes again after a send that failed. An attempt the core no longer has
    /// (`not_found`) is over.
    pub(super) fn approval_confirm(&mut self, device: &str) -> anyhow::Result<()> {
        let Some(asked) = self.approvals.asked.clone() else { return Ok(()) };
        if asked.device != device || asked.step != "code" {
            return Ok(());
        }
        let Some(code) = asked.code.clone() else { return Ok(()) };
        self.refuse_while_held(device)?;
        let transfer = match asked.transfer.clone() {
            Some(t) => t,
            None => {
                let Some(frame) = self.commitment_of(&asked.message) else {
                    self.approval_ended("over");
                    return Ok(());
                };
                let confirmed = (|| -> Result<Value, CoreError> {
                    self.parts.core().handle(&json!({ "cmd": "approval_offer", "commitment": frame.data }))?;
                    self.parts.core().handle(&json!({ "cmd": "approval_confirm", "code": code }))
                })();
                let confirmed = match confirmed {
                    Ok(v) => v,
                    Err(e) if e.code == "refused" => return Ok(()),
                    Err(e) if e.code == "not_found" => {
                        self.approval_ended("over");
                        return Ok(());
                    }
                    Err(e) => return Err(e.into()),
                };
                let approved = field(&confirmed, "device_id").to_string();
                // The core put it on this device's list: an approval of this device's, until a list it takes names it.
                note_approved(&self.parts, &approved, now_ms() as i64);
                let t = (approved, field(&confirmed, "transfer").to_string());
                if let Some(a) = self.approvals.asked.as_mut() {
                    a.transfer = Some(t.clone());
                }
                t
            }
        };
        api::send_to_device(&transfer.0, &approval_frame_message("transfer", &transfer.1, None))?;
        self.approval_forget(device);
        let timer = self.next_timer();
        self.approvals.confirmed = Some(Confirmed { device: transfer.0, name: asked.name, fingerprint: asked.fingerprint, timer });
        // The new device's attempt is over within ten minutes of its offer, which came first: so is the wait, after
        // which the questions that waited for it are asked.
        self.approval_after(ATTEMPT_MS, move |e| {
            if e.approvals.confirmed.as_ref().is_some_and(|c| c.timer == timer) {
                e.approval_release();
                if let Err(err) = e.take_approvals() {
                    log::error!("[e2e] The approvals wait for the inbox's next round: {err}");
                }
            }
        });
        self.approvals_changed();
        Ok(())
    }

    /// The user's list as served: once it names the device this one approved, its changes go on.
    pub(super) fn approval_listed(&mut self, served: &Value) {
        let named = self.approvals.confirmed.as_ref().is_some_and(|c| list_devices(field(served, "device_list")).unwrap_or_default().contains(&c.device));
        if named {
            self.approval_release();
        }
    }

    fn approval_release(&mut self) {
        self.approvals.confirmed = None;
        self.approvals_changed();
    }

    /// A new device's request let go of: its question, and its frames in the record.
    fn approval_forget(&mut self, device: &str) {
        if self.approvals.asked.as_ref().is_some_and(|a| a.device == device) {
            self.approvals.asked = None;
        }
        let left: Vec<Value> = kept_in(&self.parts).into_iter().filter(|m| field(m, "from_device_id") != device).collect();
        self.parts.store.write(KEPT_APPROVALS, if left.is_empty() { Value::Null } else { json!(left) });
        self.approvals_changed();
    }

    /// The approval frames the inbox kept, each by this device's role: what one is for is done, and what waits stays
    /// kept. One a cut call couldn't do waits for the next round. True when a transfer set this device up.
    pub(super) fn approvals_take(&mut self, role: Option<Role>) -> anyhow::Result<bool> {
        let kept = kept_in(&self.parts);
        log::debug!("[e2e] approvals: {} kept, role {role:?}", kept.len());
        let Some(role) = role else { return Ok(false) };
        if kept.is_empty() {
            return Ok(false);
        }
        // A device's newest commitment alone: one sent again replaces the one before.
        let mut newest: std::collections::HashMap<String, String> = Default::default();
        for m in &kept {
            if read_approval_frame(field(m, "message")).is_some_and(|f| f.step == "commitment") {
                newest.insert(field(m, "from_device_id").to_string(), field(m, "id").to_string());
            }
        }
        let mut stays: Vec<Value> = Vec::new();
        let mut received = false;
        for (at, m) in kept.iter().enumerate() {
            let Some(frame) = read_approval_frame(field(m, "message")) else { continue };
            if frame.step == "commitment" && newest.get(field(m, "from_device_id")).map(String::as_str) != Some(field(m, "id")) {
                continue;
            }
            let took = match role {
                Role::Approver => self.as_approver(m, &frame).map(|keep| if keep { Took::Keep } else { Took::Done }),
                Role::New => self.as_new(m, &frame),
            };
            let took = match took {
                Ok(t) => t,
                Err(e) if !again(&e) => return Err(e),
                Err(e) => {
                    log::error!("[e2e] An approval waits for the inbox's next round: {e}");
                    Took::Keep
                }
            };
            match took {
                Took::Received => {
                    received = true;
                    stays.extend(kept[at + 1..].iter().cloned());
                    break;
                }
                Took::Keep => stays.push(m.clone()),
                Took::Done => {}
            }
        }
        self.parts.store.write(KEPT_APPROVALS, if stays.is_empty() { Value::Null } else { json!(stays) });
        self.approvals_changed();
        Ok(received)
    }

    /// On the approving device: a commitment asks its person; a reveal gives the code; the rest is a new device's.
    fn as_approver(&mut self, message: &Value, frame: &ApprovalFrame) -> anyhow::Result<bool> {
        let device = field(message, "from_device_id").to_string();
        let id = field(message, "id").to_string();
        let asked = self.approvals.asked.clone();
        if frame.step == "commitment" {
            let now = now_ms();
            let ends = ends_at(message);
            if ends <= now {
                if asked.as_ref().is_some_and(|a| a.message == id && a.step == "asked") {
                    self.approval_forget(&device);
                }
                return Ok(false);
            }
            // One that names another device than its sender, which the API names, asks nothing.
            if commitment_device(&frame.data).as_deref() != Some(device.as_str()) {
                log::warn!("[e2e] A new device's request names another device than the one that sent it, and goes.");
                return Ok(false);
            }
            // While a device this one approved sets up, another one's question waits for its list.
            if self.approvals.confirmed.as_ref().is_some_and(|c| c.device != device) {
                return Ok(true);
            }
            if asked.as_ref().is_some_and(|a| a.device != device || a.message == id) {
                return Ok(true);
            }
            // A new attempt of the device's, or the first ask: the question starts over, and ends with that attempt.
            let fingerprint = approval_fingerprint(&canonical_bytes(&frame.data).unwrap_or_default());
            let unfinished = self.unfinished(&device)?;
            let timer = self.next_timer();
            self.approvals.asked = Some(Asked { device: device.clone(), name: frame.name.clone().unwrap_or_default(), fingerprint, message: id, step: "asked", code: None, ended: None, unfinished, transfer: None, timer });
            self.approval_after(ends - now, move |e| {
                if e.approvals.asked.as_ref().is_some_and(|a| a.timer == timer && a.step == "asked") {
                    e.approval_forget(&device);
                }
            });
            return Ok(true);
        }
        let Some(asked) = asked.filter(|a| frame.step == "reveal" && a.device == device) else { return Ok(false) };
        // Kept until the approval ends: a restart asks again, and the yes's offer (the same) takes it again.
        if asked.step != "offered" {
            return Ok(true);
        }
        let code = match self.parts.core().handle(&json!({ "cmd": "approval_check", "reveal": frame.data })) {
            Ok(v) => field(&v, "code").to_string(),
            Err(e) if !AGAIN.contains(&e.code.as_str()) => {
                log::warn!("[e2e] A new device's reveal doesn't hold ({}), and goes.", e.code);
                return Ok(false);
            }
            Err(e) => return Err(e.into()),
        };
        if let Some(a) = self.approvals.asked.as_mut() {
            a.code = Some(code);
            a.step = "code";
        }
        Ok(true)
    }

    /// On the new device: the first offer by the code's way, and a transfer, kept until its code is accepted.
    fn as_new(&mut self, message: &Value, frame: &ApprovalFrame) -> anyhow::Result<Took> {
        log::debug!("[e2e] a new device's approval frame: {} (attempt {:?})", frame.step, self.approvals.attempt.as_ref().map(|a| (a.code, a.offered)));
        if frame.step == "offer" {
            if !self.approvals.attempt.as_ref().is_some_and(|a| a.code && !a.offered) {
                return Ok(Took::Done);
            }
            let reveal = match self.parts.core().handle(&json!({ "cmd": "approval_reveal", "offer": frame.data })) {
                Ok(v) => field(&v, "reveal").to_string(),
                Err(e) if !AGAIN.contains(&e.code.as_str()) => {
                    log::warn!("[e2e] An approving device's offer can't be taken ({}), and goes.", e.code);
                    return Ok(Took::Done);
                }
                Err(e) => return Err(e.into()),
            };
            // The same offer again gets the same reveal: a send that failed goes on the next round.
            api::send_to_device(field(message, "from_device_id"), &approval_frame_message("reveal", &reveal, None))?;
            let timer = self.next_timer();
            if let Some(a) = self.approvals.attempt.as_mut() {
                a.offered = true;
                a.timer = timer;
            }
            self.approval_after(ATTEMPT_MS, move |e| e.begin_again(timer));
            return Ok(Took::Done);
        }
        if frame.step != "transfer" {
            return Ok(Took::Done);
        }
        let backup = api::identity_backup()?;
        let previous = backup.get("wrapped_previous_backup_keys").and_then(Value::as_str).map(str::to_string);
        let taken = with_previous_keys(previous.as_deref(), |prev| {
            let mut cmd = json!({ "cmd": "approval_receive", "transfer": frame.data });
            if let Some(prev) = prev {
                cmd["wrapped_previous_backup_keys"] = json!(prev);
            }
            self.parts.core().handle(&cmd)
        });
        match taken {
            Ok(_) => Ok(Took::Received),
            Err(e) if AGAIN.contains(&e.code.as_str()) => Err(e.into()),
            // Sealed to the commitment's key, it counts once the code is accepted: kept, and taken after it.
            Err(e) if e.code == "not_found" && e.extra.get("what").and_then(Value::as_str) == Some("code") => Ok(Took::Keep),
            Err(e) => {
                log::warn!("[e2e] A transfer to this device can't be taken ({}), and goes.", e.code);
                Ok(Took::Done)
            }
        }
    }
}
