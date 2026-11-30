//! The user's devices (engine/devices.ts; Task 24, decisions 13 and 52): those not seen in 45 days; another device taken
//! off the account, off the list by a list signed without it, or with new keys (rotate_keys) for one that was lost; and
//! the devices the API took away though the signed list still names them (a new password's remove_devices), which no
//! list or change of keys of this device's names again. This device never takes itself off the list: the API takes no
//! list without the session's device.
use std::collections::HashMap;

use serde_json::{Value, json};

use super::bootstrap::{CoreStatus, core_status};
use super::identity::{observe_own, served_identity};
use super::{Engine, EngineState, Parts};
use crate::e2e::api::{self, status_of, update_required};
use crate::e2e::cbor::list_devices;
use crate::e2e::core::CoreError;
use crate::e2e::store::{DEVICE_RECORD, EngineStore, KEPT_ROTATION, KEYS_AGAIN, KNOWN_DEVICES, RELISTED, TOLD_ADDED, TOLD_INACTIVE};

/// How long a device goes unseen before Settings marks it and the app tells of it once (decisions 13 and 52).
pub const INACTIVE_MS: i64 = 45 * 24 * 3600 * 1000;
/// The most devices the record keeps as told of being added: the newest.
const TOLD_KEPT: usize = 50;
/// How many lists a removal signs when each loses its race to another device's.
const ROUNDS: u32 = 3;
/// How many devices' records KNOWN_DEVICES keeps: those seen last.
const KNOWN_KEPT: usize = 100;

/// A refusal the core gives when there's nothing kept of what it's told: the upload was confirmed already.
fn unless_nothing_kept(r: Result<Value, CoreError>) -> anyhow::Result<()> {
    match r {
        Ok(_) => Ok(()),
        Err(e) if e.code == "not_found" && e.extra.get("what").and_then(Value::as_str) == Some("upload") => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or_default()
}

/// Not seen in 45 days, by when the API last saw it.
pub fn inactive_device(device: &Value, now_ms: i64) -> bool {
    crate::i18n::parse_rfc3339(s(device, "last_seen_at")).is_some_and(|seen| now_ms - seen * 1000 > INACTIVE_MS)
}

/// This device has data to delete (decision 13): a database that opened, or whose key is lost.
pub fn has_device_data(state: &EngineState) -> bool {
    ["first_device", "new_device", "ready", "removed", "failed", "update"].contains(&state.name())
}

/// This device is the user's one on the list: deleting its data loses what only the recovery key brings back.
pub fn only_device(devices: &[Value]) -> bool {
    let flag = |d: &Value, k: &str| d.get(k).and_then(Value::as_bool).unwrap_or(false);
    devices.iter().any(|d| flag(d, "current") && flag(d, "listed")) && !devices.iter().any(|d| !flag(d, "current") && flag(d, "listed"))
}

fn told_in(store: &dyn EngineStore, key: &str) -> Vec<String> {
    store.read(key).and_then(|v| v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())).unwrap_or_default()
}

/// The user's other devices not seen in 45 days that the app hasn't told of yet, now kept as told (each one once).
pub fn inactive_to_tell(store: &dyn EngineStore, devices: &[Value], now_ms: i64) -> Vec<Value> {
    let told = told_in(store, TOLD_INACTIVE);
    let due: Vec<Value> = devices.iter().filter(|d| d.get("current").and_then(Value::as_bool) != Some(true) && inactive_device(d, now_ms) && !told.iter().any(|t| t == s(d, "id"))).cloned().collect();
    if !due.is_empty() {
        let mut still: Vec<String> = told.into_iter().filter(|id| devices.iter().any(|d| s(d, "id") == id)).collect();
        still.extend(due.iter().map(|d| s(d, "id").to_string()));
        store.write(TOLD_INACTIVE, json!(still));
    }
    due
}

/// Whether to tell of a device added to the user's account: once each.
pub fn added_to_tell(store: &dyn EngineStore, device: &str) -> bool {
    let mut told = told_in(store, TOLD_ADDED);
    if told.iter().any(|t| t == device) {
        return false;
    }
    told.push(device.to_string());
    let start = told.len().saturating_sub(TOLD_KEPT);
    store.write(TOLD_ADDED, json!(told[start..]));
    true
}

/// What names a device of the user's (#575, N-M7): its name, its client and when it was added; and as this
/// installation first saw it, when the API has named it otherwise since (R-M3).
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceWords {
    pub name: String,
    pub client: String,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KnownDevice {
    pub words: DeviceWords,
    pub first: Option<DeviceWords>,
}

fn words_in(v: &Value) -> Option<DeviceWords> {
    Some(DeviceWords { name: v.get("name")?.as_str()?.to_string(), client: v.get("client")?.as_str()?.to_string(), created_at: v.get("created_at")?.as_str()?.to_string() })
}

fn words_json(w: &DeviceWords) -> Value {
    json!({ "name": w.name, "client": w.client, "created_at": w.created_at })
}

/// What this installation last saw of its user's devices (KNOWN_DEVICES), by ID, in the order they were seen.
pub fn known_devices(store: &dyn EngineStore) -> Vec<(String, KnownDevice)> {
    let Some(Value::Object(kept)) = store.read(KNOWN_DEVICES) else { return vec![] };
    kept.iter()
        .filter_map(|(id, v)| {
            let words = words_in(v)?;
            Some((id.clone(), KnownDevice { words, first: v.get("first").and_then(words_in) }))
        })
        .collect()
}

/// The user's devices as GET …/devices or DEVICE_ADD gave them, kept by ID: what a list that drops one names it by.
pub fn know_devices(store: &dyn EngineStore, devices: &[Value]) {
    if devices.is_empty() {
        return;
    }
    let mut kept = known_devices(store);
    for d in devices {
        let Some(now) = words_in(d) else { continue };
        let id = s(d, "id").to_string();
        let seen = kept.iter().position(|(k, _)| *k == id).map(|i| kept.remove(i).1);
        let first = seen.map(|k| k.first.unwrap_or(k.words));
        let first = first.filter(|f| *f != now);
        kept.push((id, KnownDevice { words: now, first }));
    }
    let start = kept.len().saturating_sub(KNOWN_KEPT);
    let mut out = serde_json::Map::new();
    for (id, k) in &kept[start..] {
        let mut v = words_json(&k.words);
        if let Some(f) = &k.first {
            v["first"] = words_json(f);
        }
        out.insert(id.clone(), v);
    }
    store.write(KNOWN_DEVICES, Value::Object(out));
}

/// The devices a list this device holds names that the API no longer registers, never this one: it took them away
/// (remove_devices), and refuses a list that names them.
pub fn taken_away(p: &Parts, held: &[String], own: Option<&str>) -> anyhow::Result<Vec<String>> {
    let devices = api::devices()?.as_array().cloned().unwrap_or_default();
    know_devices(p.store.as_ref(), &devices);
    Ok(held.iter().filter(|id| Some(id.as_str()) != own && !devices.iter().any(|d| s(d, "id") == id.as_str())).cloned().collect())
}

/// The devices the list this device holds of its user names.
fn held_devices(status: &CoreStatus) -> Vec<String> {
    status.device_list.as_deref().and_then(list_devices).unwrap_or_default()
}

/// What a list signed now would leave out beside the devices asked for (#575): those the served list names that the
/// list this device holds doesn't (`along`), and those the held list names that the API no longer registers (`away`),
/// with what's known of each (N-M7).
#[derive(Clone, Debug, Default)]
pub struct Drops {
    pub along: Vec<String>,
    pub away: Vec<String>,
    pub known: HashMap<String, KnownDevice>,
}

impl Drops {
    /// Every device a list leaves out beside what's asked: what the person is shown, and what alone may go.
    pub fn dropped(&self, asked: Option<&str>) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for id in self.along.iter().chain(self.away.iter()) {
            if Some(id.as_str()) != asked && !out.contains(id) {
                out.push(id.clone());
            }
        }
        out
    }
}

/// A list goes only with what the person was shown (#575).
fn shown_all(dropped: &[String], shown: &[String]) -> anyhow::Result<()> {
    if dropped.iter().any(|id| !shown.contains(id)) {
        return Err(CoreError::new("devices_changed", "the list would leave out a device the person wasn't shown").into());
    }
    Ok(())
}

/// The own user, as served now, observed: after an upload, taken or not, before another is signed.
fn observe_served(p: &Parts) -> anyhow::Result<()> {
    if let Some(served) = served_identity(p)? {
        observe_own(p, &served)?;
    }
    Ok(())
}

/// Takes `device` off the user's list: a list signed without it, and without the devices the API took away, goes up
/// on top of the version it was signed from, and is confirmed only after its 200; one that lost its race (409) is
/// observed, and signed again. Nothing goes that leaves out a device the person wasn't shown beside it (`named`).
pub fn sign_without(p: &Parts, device: &str, named: &[String]) -> anyhow::Result<()> {
    let mut round = 1;
    loop {
        let served = served_identity(p)?.ok_or_else(|| anyhow::anyhow!("this user has no identity to sign a device list with"))?;
        observe_own(p, &served)?;
        let listed = list_devices(s(&served, "device_list")).ok_or_else(|| anyhow::anyhow!("the device list the API serves doesn't read"))?;
        let status = core_status(p)?;
        let held = held_devices(&status);
        if !listed.iter().any(|d| d == device) && !held.iter().any(|d| d == device) {
            return Ok(());
        }
        let away = taken_away(p, &held, status.device_id.as_deref())?;
        let mut dropping: Vec<String> = away.clone();
        dropping.extend(listed.iter().filter(|id| !held.contains(id)).cloned());
        let mut shown = vec![device.to_string()];
        shown.extend(named.iter().cloned());
        shown_all(&dropping, &shown)?;
        let mut off: Vec<String> = vec![];
        for id in std::iter::once(device.to_string()).chain(away) {
            if held.contains(&id) && !off.contains(&id) {
                off.push(id);
            }
        }
        let device_list = if off.is_empty() {
            status.device_list.clone()
        } else {
            p.core().handle(&json!({ "cmd": "sign_device_list", "remove": off }))?.get("device_list").and_then(Value::as_str).map(str::to_string)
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
                if let Err(failed) = observe_served(p) {
                    log::error!("[e2e] The own user wasn't observed: {failed}");
                }
                return Err(e);
            }
        };
        unless_nothing_kept(p.core().handle(&json!({ "cmd": "device_list_uploaded", "version": version })))?;
        return observe_served(p);
    }
}

/// What the next list or change of keys would leave out beside the devices asked for (Drops), the own user observed
/// first. None while a change of keys waits, whose list is another identity's.
pub fn also_dropped(p: &Parts) -> anyhow::Result<Drops> {
    let Some(served) = served_identity(p)? else { return Ok(Drops::default()) };
    observe_own(p, &served)?;
    let status = core_status(p)?;
    if status.waiting_upload.as_deref() == Some("rotate_keys") {
        return Ok(Drops::default());
    }
    let held = held_devices(&status);
    let along: Vec<String> = list_devices(s(&served, "device_list")).unwrap_or_default().into_iter().filter(|id| !held.contains(id)).collect();
    let away = taken_away(p, &held, status.device_id.as_deref())?;
    let seen: HashMap<String, KnownDevice> = known_devices(p.store.as_ref()).into_iter().collect();
    let known = along.iter().chain(away.iter()).filter_map(|id| seen.get(id).map(|k| (id.clone(), k.clone()))).collect();
    Ok(Drops { along, away, known })
}

/// Takes another device of the user's off their account: one off the list by its registration, which the API deletes
/// (one listed meanwhile, 409, goes by a list), and one on it by a list without it.
pub fn remove_device(p: &Parts, device: &Value, named: &[String]) -> anyhow::Result<()> {
    let id = s(device, "id");
    if device.get("listed").and_then(Value::as_bool) != Some(true) {
        match api::delete_device(id) {
            Ok(_) => return Ok(()),
            Err(e) if status_of(&e) == Some(404) => return Ok(()),
            Err(e) if status_of(&e) != Some(409) => return Err(e),
            Err(_) => {}
        }
    }
    sign_without(p, id, named)
}

/// The devices a change of keys under way takes off: as the record kept them, else as the core says.
fn rotation_removes(store: &dyn EngineStore, status: &CoreStatus) -> Vec<String> {
    let kept = store.read(KEPT_ROTATION).and_then(|v| v.get("remove").cloned());
    match kept.as_ref().and_then(Value::as_array) {
        Some(a) if a.iter().all(Value::is_string) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        _ => status.waiting_remove.clone(),
    }
}

/// The devices a change of keys that waits keeps and the API's list no longer names, never this one: its run again goes
/// on without them (`gone`), on the person's yes.
pub fn gone_devices(p: &Parts) -> anyhow::Result<Vec<String>> {
    let status = core_status(p)?;
    if status.waiting_upload.as_deref() != Some("rotate_keys") {
        return Ok(vec![]);
    }
    let Some(served) = served_identity(p)? else { return Ok(vec![]) };
    if Some(s(&served, "identity_key")) == status.identity_key.as_deref() {
        return Ok(vec![]);
    }
    let listed = list_devices(s(&served, "device_list")).unwrap_or_default();
    Ok(held_devices(&status).into_iter().filter(|id| Some(id.as_str()) != status.device_id.as_deref() && !listed.contains(id)).collect())
}

/// New keys (rotate_keys), taking `remove` off the list, with the devices the API took away, only once the person was
/// shown each device it leaves out (`named`). While a change of keys waits for its upload, it's that one again; with
/// `gone`, its list is signed again without them. What it answers, with the identity it replaces as `replaces`.
pub fn make_keys(p: &Parts, remove: &[String], gone: &[String], named: &[String]) -> anyhow::Result<Value> {
    let served = served_identity(p)?.ok_or_else(|| anyhow::anyhow!("this user has no identity to change"))?;
    let mut status = core_status(p)?;
    let again = status.waiting_upload.as_deref() == Some("rotate_keys");
    let removing = if again {
        rotation_removes(p.store.as_ref(), &status)
    } else {
        observe_own(p, &served)?;
        status = core_status(p)?;
        let held = held_devices(&status);
        let asked: Vec<String> = remove.iter().filter(|id| held.contains(id)).cloned().collect();
        let away = taken_away(p, &held, status.device_id.as_deref())?;
        let along: Vec<String> = list_devices(s(&served, "device_list")).unwrap_or_default().into_iter().filter(|id| !held.contains(id)).collect();
        let mut dropping = away.clone();
        dropping.extend(along);
        let mut shown: Vec<String> = remove.to_vec();
        shown.extend(named.iter().cloned());
        shown_all(&dropping, &shown)?;
        let mut removing = asked;
        for id in away {
            if !removing.contains(&id) {
                removing.push(id);
            }
        }
        p.store.write(KEPT_ROTATION, json!({ "remove": removing }));
        removing
    };
    let mut cmd = json!({ "cmd": "rotate_keys", "remove": removing, "certificates": served.get("certificates") });
    if again && !gone.is_empty() {
        cmd["gone"] = json!(gone);
        cmd["served_list"] = served.get("device_list").cloned().unwrap_or(Value::Null);
    }
    let mut made = p.core().handle(&cmd)?;
    made["replaces"] = served.get("identity_key").cloned().unwrap_or(Value::Null);
    Ok(made)
}

/// The API holds the new keys: confirmed, the record let go of, and the own user observed.
pub fn confirm_keys(p: &Parts, version: i64) -> anyhow::Result<()> {
    unless_nothing_kept(p.core().handle(&json!({ "cmd": "identity_uploaded" })))?;
    unless_nothing_kept(p.core().handle(&json!({ "cmd": "device_list_uploaded", "version": version })))?;
    p.store.write(KEPT_ROTATION, Value::Null);
    observe_served(p)
}

/// The new keys go up (PUT …/identity: a rotation of the identity they replace, with each staying device's transfer),
/// once the person saved the recovery key, and only after the API's 200 are they confirmed.
pub fn publish_keys(p: &Parts, made: &Value) -> anyhow::Result<()> {
    let mut body = json!({
        "identity_key": made.get("identity_key"),
        "device_list": made.get("device_list"),
        "certificate": made.get("certificate"),
        "encrypted_identity": made.get("encrypted_identity"),
        "wrapped_backup_key": made.get("wrapped_backup_key"),
        "replaces": made.get("replaces"),
        "transfers": made.get("transfers").and_then(Value::as_array).cloned().unwrap_or_default().iter().map(|t| json!({ "device_id": t.get("device_id"), "certificate": t.get("certificate"), "message": t.get("transfer") })).collect::<Vec<_>>(),
    });
    if let Some(prev) = made.get("wrapped_previous_backup_keys").filter(|v| v.as_str().is_some_and(|s| !s.is_empty())) {
        body["wrapped_previous_backup_keys"] = prev.clone();
    }
    let published = api::put_identity(body)?;
    confirm_keys(p, published.get("device_list_version").and_then(Value::as_i64).unwrap_or(0))
}

/// What a change of keys that can't finish shows: why, and the devices gone it can go on without.
pub fn stuck_rotation(relisted: bool, gone: &[String]) -> Value {
    if relisted {
        return json!({ "recoveryKey": null, "stuck": true, "relisted": true });
    }
    if gone.is_empty() { json!({ "recoveryKey": null, "stuck": true }) } else { json!({ "recoveryKey": null, "stuck": true, "gone": gone }) }
}

impl Engine {
    /// The user's devices not seen in 45 days, each told of once, on a device that can take them off (ready).
    pub(super) fn tell_inactive(&mut self) -> anyhow::Result<()> {
        if self.state().name() != "ready" {
            return Ok(());
        }
        let devices = api::devices()?.as_array().cloned().unwrap_or_default();
        know_devices(self.parts.store.as_ref(), &devices);
        let now = crate::common::now_ms() as i64;
        for device in inactive_to_tell(self.parts.store.as_ref(), &devices, now) {
            (self.out)(super::Out::Device { added: false, name: s(&device, "name").to_string() });
        }
        Ok(())
    }

    fn hold_for_approval(&self) -> anyhow::Result<()> {
        if self.approval_holds() {
            return Err(CoreError::new("approval_waits", "a device this one approved hasn't put up its list yet").into());
        }
        Ok(())
    }

    fn rotating(&self) -> bool {
        matches!(self.state(), EngineState::Ready { rotation: Some(_), .. })
    }

    /// The person's removal of another device of theirs (Settings → Devices): by its registration when it's off the
    /// list, by a list without it when it's on it, or, for one that was lost (`change_keys`), with new keys whose
    /// recovery key the views show next. What it leaves out beside it goes only if the person was shown it (`named`).
    pub fn remove_device_act(&mut self, device_id: &str, change_keys: bool, named: &[String]) -> anyhow::Result<()> {
        if self.rotating() {
            anyhow::bail!("the change of keys under way goes first");
        }
        self.hold_for_approval()?;
        let devices = api::devices()?.as_array().cloned().unwrap_or_default();
        let Some(device) = devices.iter().find(|d| s(d, "id") == device_id).cloned() else { return Ok(()) };
        if device.get("current").and_then(Value::as_bool) == Some(true) {
            anyhow::bail!("this device goes with its data, never by its own list");
        }
        if change_keys && device.get("listed").and_then(Value::as_bool) == Some(true) {
            return self.make_new_keys(&[device_id.to_string()], &[], named);
        }
        match remove_device(&self.parts, &device, named) {
            Err(e) if e.downcast_ref::<CoreError>().is_some_and(|c| c.code == "refused") => Ok(()),
            r => r,
        }
    }

    /// The person's Change security keys, or Finish of a change made before the app closed.
    pub fn change_keys(&mut self, named: &[String]) -> anyhow::Result<()> {
        self.hold_for_approval()?;
        self.make_new_keys(&[], &[], named)
    }

    /// The person's yes to going on without the devices another device took off meanwhile (`gone`): the same change,
    /// its list signed again without them; once it's up another change is offered (`keysAgain`).
    pub fn finish_keys_without(&mut self) -> anyhow::Result<()> {
        let gone: Vec<String> = match self.state() {
            EngineState::Ready { rotation: Some(r), .. } if r.get("relisted").is_none() => r.get("gone").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(),
            _ => vec![],
        };
        if gone.is_empty() {
            return Ok(());
        }
        self.hold_for_approval()?;
        self.make_new_keys(&[], &gone, &[])?;
        if self.keys.is_some() {
            self.offer_keys_again(true);
        }
        Ok(())
    }

    fn offer_keys_again(&mut self, offer: bool) {
        self.keys_again = offer;
        self.parts.store.write(KEYS_AGAIN, if offer { json!(true) } else { Value::Null });
    }

    /// What the next list or change of keys would leave out beside the devices asked for.
    pub fn also_removed(&mut self) -> anyhow::Result<Drops> {
        also_dropped(&self.parts)
    }

    /// New keys, made once at a time: a change already showing its key goes on.
    fn make_new_keys(&mut self, remove: &[String], gone: &[String], named: &[String]) -> anyhow::Result<()> {
        if self.keys.is_some() {
            return Ok(());
        }
        let fresh = !self.rotating();
        let made = match make_keys(&self.parts, remove, gone, named) {
            Ok(m) => m,
            Err(err) => {
                let Some(core) = err.downcast_ref::<CoreError>().cloned() else { return Err(err) };
                if core.code == "refused" {
                    return Ok(());
                }
                let waiting = |p: &Parts| core_status(p).map(|s| s.waiting_upload.as_deref() == Some("rotate_keys")).unwrap_or(false);
                if core.code == "bad_command" && core.extra.get("field").and_then(Value::as_str) == Some("certificates") && waiting(&self.parts) {
                    let gone = gone_devices(&self.parts)?;
                    self.stuck_keys(gone);
                    return Ok(());
                }
                if core.code != "invalid_signature" || !waiting(&self.parts) {
                    return Err(err);
                }
                self.inbox()?;
                if waiting(&self.parts) {
                    self.stuck_keys(vec![]);
                }
                return Ok(());
            }
        };
        self.stuck = None;
        if fresh && self.keys_again {
            self.offer_keys_again(false);
        }
        let key = made.get("recovery_key").cloned().unwrap_or(Value::Null);
        self.keys = Some(made);
        self.set(EngineState::Ready { rotation: Some(json!({ "recoveryKey": key })), approval: None, keys_again: false });
        Ok(())
    }

    /// A change of keys that can't finish: the views say why.
    fn stuck_keys(&mut self, gone: Vec<String>) {
        self.keys = None;
        self.stuck = Some(gone);
        let rotation = self.stuck_rotation_now();
        self.set(EngineState::Ready { rotation: Some(rotation), approval: None, keys_again: false });
    }

    pub(super) fn stuck_rotation_now(&self) -> Value {
        stuck_rotation(self.relisted, self.stuck.as_deref().unwrap_or(&[]))
    }

    /// The person saved the new recovery key: the keys go up, and only once the API took them are they confirmed. A
    /// refusal or a lost answer fails, the key still shown, and the same bytes go next time.
    pub(super) fn keys_saved(&mut self) -> anyhow::Result<()> {
        let Some(made) = self.keys.clone() else { return Ok(()) };
        if let Err(err) = publish_keys(&self.parts, &made) {
            if let Some(minimum) = update_required(&err) {
                self.keys = None;
                self.set(EngineState::Update { minimum });
                return Ok(());
            }
            let refusal = err.downcast_ref::<crate::api::ApiError>().and_then(|e| e.said.clone()).unwrap_or_default();
            if status_of(&err) == Some(400) && refusal.contains("isn't a registered device of yours") {
                let gone = gone_devices(&self.parts)?;
                self.stuck_keys(gone);
                return Ok(());
            }
            if status_of(&err) != Some(409) {
                return Err(err);
            }
            self.keys = None;
            self.inbox()?;
            if core_status(&self.parts)?.waiting_upload.as_deref() == Some("rotate_keys") {
                self.stuck_keys(vec![]);
                return Ok(());
            }
        }
        self.keys = None;
        let state = self.identity()?;
        self.set(state);
        self.take_approvals()
    }

    /// The key's sheet closed after the upload of new keys failed: the change waits for Finish.
    pub(super) fn keys_later(&mut self) -> bool {
        if let EngineState::Ready { rotation: Some(r), .. } = self.state() {
            if r.get("recoveryKey").is_some_and(|k| !k.is_null()) {
                self.keys = None;
                self.set(EngineState::Ready { rotation: Some(json!({ "recoveryKey": null })), approval: None, keys_again: false });
                return true;
            }
        }
        false
    }

    /// This device's data deleted, on the person's word (decision 13): its database with its key, then its record, and
    /// the engine does nothing more; then its registration, when it's off the list, which the API takes away. The page
    /// signs out after. Once the account is deleted (`account_gone`, api#315), its devices went with it, and nothing is
    /// asked of the API: its session ended too.
    pub fn remove_this_device(&mut self, account_gone: bool) -> anyhow::Result<()> {
        let device = self.device.clone();
        let unlisted = match &device {
            Some(_) if !account_gone => match api::devices() {
                Ok(own) => own.as_array().is_some_and(|a| a.iter().any(|d| d.get("current").and_then(Value::as_bool) == Some(true) && d.get("listed").and_then(Value::as_bool) != Some(true))),
                Err(e) => {
                    log::error!("[e2e] This device's registration wasn't read: {e}");
                    false
                }
            },
            _ => false,
        };
        let user = self.parts.user.clone();
        self.parts.core_mut().destroy(&user)?;
        for key in DEVICE_RECORD.iter().chain([TOLD_INACTIVE, TOLD_ADDED].iter()) {
            self.parts.store.write(key, Value::Null);
        }
        self.parts.store.write(RELISTED, Value::Null);
        self.contacts_forget();
        self.stop();
        self.made = None;
        self.keys = None;
        self.stuck = None;
        self.setup = None;
        self.replaces = None;
        self.set(EngineState::Starting);
        if let (true, Some(device)) = (unlisted, device) {
            if let Err(e) = api::delete_device(&device) {
                log::error!("[e2e] This device's registration stays for the user's other devices to take off: {e}");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_is_inactive_after_45_days_and_the_only_listed_one_is_told_apart() {
        let now = 100 * 24 * 3600 * 1000;
        assert!(inactive_device(&json!({ "last_seen_at": "1970-01-01T00:00:00Z" }), now));
        assert!(!inactive_device(&json!({ "last_seen_at": "1970-03-20T00:00:00Z" }), now));
        let only = vec![json!({ "current": true, "listed": true }), json!({ "current": false, "listed": false })];
        assert!(only_device(&only));
        let two = vec![json!({ "current": true, "listed": true }), json!({ "current": false, "listed": true })];
        assert!(!only_device(&two));
    }

    #[test]
    fn drops_name_each_device_once_and_never_the_one_asked() {
        let d = Drops { along: vec!["a".into(), "b".into()], away: vec!["b".into(), "c".into()], known: HashMap::new() };
        assert_eq!(d.dropped(Some("a")), vec!["b".to_string(), "c".to_string()]);
        assert!(shown_all(&["a".into()], &["a".into()]).is_ok());
        assert!(shown_all(&["x".into()], &["a".into()]).is_err());
    }
}
