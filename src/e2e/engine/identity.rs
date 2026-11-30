//! The user's identity (engine/identity.ts): a first device publishes the one it made, once the person saved its
//! recovery key (decision 23), and confirms it only after the API took it; every device holds itself to the one the API
//! serves.
use serde_json::{Value, json};

use super::bootstrap::{CoreStatus, core_status};
use super::{EngineState, Parts};
use crate::e2e::api::{self, status_of};
use crate::e2e::cbor::list_devices;
use crate::e2e::core::CoreError;
use crate::e2e::store::{APPROVED_HERE, LISTED};

/// What create_identity answers: what goes up, and the recovery key the person saves first.
#[derive(Clone, Debug)]
pub struct IdentityMade {
    pub raw: Value,
    pub recovery_key: String,
}

impl IdentityMade {
    pub fn of(v: Value) -> Self {
        let recovery_key = v.get("recovery_key").and_then(Value::as_str).unwrap_or_default().to_string();
        Self { raw: v, recovery_key }
    }
}

/// The user's identity as the API serves it today, or none without one (404).
pub fn served_identity(p: &Parts) -> anyhow::Result<Option<Value>> {
    match api::identity(&p.user) {
        Ok(v) => Ok(Some(v)),
        Err(e) if status_of(&e) == Some(404) => Ok(None),
        Err(e) => Err(e),
    }
}

/// The most approvals the record keeps: the newest.
const APPROVED_KEPT: usize = 20;

/// The devices this one approved that no list the core took has named yet.
pub fn approved_here(p: &Parts) -> Vec<(String, i64)> {
    p.store
        .read(APPROVED_HERE)
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|o| Some((o.get("device")?.as_str()?.to_string(), o.get("at")?.as_i64()?)))
        .collect()
}

pub fn note_approved(p: &Parts, device: &str, at: i64) {
    let mut kept: Vec<(String, i64)> = approved_here(p).into_iter().filter(|(d, _)| d != device).collect();
    kept.push((device.to_string(), at));
    let n = kept.len();
    let kept: Vec<Value> = kept.into_iter().skip(n.saturating_sub(APPROVED_KEPT)).map(|(d, at)| json!({ "device": d, "at": at })).collect();
    p.store.write(APPROVED_HERE, json!(kept));
}

pub fn forget_approved(p: &Parts, devices: &[String]) {
    let kept = approved_here(p);
    let left: Vec<Value> = kept.iter().filter(|(d, _)| !devices.contains(d)).map(|(d, at)| json!({ "device": d, "at": at })).collect();
    if left.len() < kept.len() {
        p.store.write(APPROVED_HERE, if left.is_empty() { Value::Null } else { json!(left) });
    }
}

/// The own user's list, as the core just made of it: one it took (not refused) finishes the approvals it names.
fn own_list_seen(p: &Parts, device_list: &str, seen: &Value) {
    if seen.get("state").and_then(Value::as_str) != Some("rejected") {
        forget_approved(p, &list_devices(device_list).unwrap_or_default());
    }
}

/// observe_user of each user, as the API serves their identities, 50 at a time: one it doesn't serve stays as it was.
pub fn observe_users(p: &Parts, users: &[String]) -> anyhow::Result<()> {
    for chunk in users.chunks(50) {
        let served = api::identities(chunk)?;
        for one in served.as_array().cloned().unwrap_or_default() {
            let user = one.get("user_id").and_then(Value::as_str).unwrap_or_default().to_string();
            let list = one.get("device_list").and_then(Value::as_str).unwrap_or_default().to_string();
            let seen = p.core().handle(&json!({ "cmd": "observe_user", "user_id": user, "identity_key": one.get("identity_key"), "device_list": list, "certificates": one.get("certificates") }))?;
            if user == p.user {
                own_list_seen(p, &list, &seen);
            }
            (p.observed)(&user, &seen);
        }
    }
    Ok(())
}

/// A command that may first ask for users' identities (`needs_identities`): they're observed, and it runs again. Three
/// rounds at most.
pub fn with_identities<T>(p: &Parts, mut run: impl FnMut() -> Result<T, CoreError>) -> anyhow::Result<T> {
    let mut round = 1;
    loop {
        match run() {
            Ok(v) => return Ok(v),
            Err(e) => {
                let asked: Vec<String> = if e.code == "needs_identities" { e.extra.get("users").and_then(Value::as_array).map(|a| a.iter().filter_map(|u| u.as_str().map(str::to_string)).collect()).unwrap_or_default() } else { vec![] };
                if asked.is_empty() || round >= 3 {
                    return Err(e.into());
                }
                observe_users(p, &asked)?;
                round += 1;
            }
        }
    }
}

/// observe_user of the user's own identity, as served: what the core made of it (`not_own_identity`, an identity this
/// device doesn't hold).
pub fn observe_own(p: &Parts, served: &Value) -> anyhow::Result<Option<String>> {
    let list = served.get("device_list").and_then(Value::as_str).unwrap_or_default().to_string();
    let seen = p.core().handle(&json!({ "cmd": "observe_user", "user_id": p.user, "identity_key": served.get("identity_key"), "device_list": list, "certificates": served.get("certificates") }))?;
    own_list_seen(p, &list, &seen);
    Ok(seen.get("reason").and_then(Value::as_str).map(str::to_string))
}

/// firstListWaits: this device took the identity the API serves and the API's list doesn't name it yet, never once the
/// API listed it (`LISTED`).
pub fn first_list_waits(served: &Value, status: &CoreStatus, p: &Parts) -> bool {
    let Some(device) = &status.device_id else { return false };
    status.has_identity
        && p.store.read(LISTED).and_then(|v| v.as_str().map(str::to_string)).as_deref() != Some(device.as_str())
        && served.get("identity_key").and_then(Value::as_str) == status.identity_key.as_deref()
        && !list_devices(served.get("device_list").and_then(Value::as_str).unwrap_or_default()).unwrap_or_default().contains(device)
}

/// byHeldList: removed once the list the core holds leaves the device out, else ready.
fn by_held_list(status: &CoreStatus) -> EngineState {
    match list_devices(status.device_list.as_deref().unwrap_or_default()) {
        Some(held) if !held.contains(status.device_id.as_ref().unwrap_or(&String::new())) => EngineState::Removed,
        _ => EngineState::ready(),
    }
}

/// identityState (step 5): what the user's identity, as served, makes of this device.
pub fn identity_state(p: &Parts, take_inbox: &mut dyn FnMut() -> anyhow::Result<()>) -> anyhow::Result<EngineState> {
    let served = served_identity(p)?;
    let status = core_status(p)?;
    let Some(mut served) = served else {
        if status.has_identity && status.waiting_upload.as_deref() != Some("create_identity") {
            return Ok(by_held_list(&status));
        }
        return Ok(EngineState::FirstDevice { recovery_key: None, finishing: false });
    };
    if !status.has_identity {
        return Ok(EngineState::NewDevice { setup: None });
    }
    if status.waiting_upload.as_deref() == Some("rotate_keys") {
        return Ok(EngineState::ready());
    }
    if first_list_waits(&served, &status, p) {
        return Ok(EngineState::NewDevice { setup: None });
    }
    if observe_own(p, &served)?.as_deref() != Some("not_own_identity") {
        return Ok(by_held_list(&core_status(p)?));
    }
    take_inbox()?;
    if let Some(again) = served_identity(p)? {
        served = again;
    }
    if observe_own(p, &served)?.as_deref() == Some("not_own_identity") {
        return Ok(EngineState::Removed);
    }
    Ok(by_held_list(&core_status(p)?))
}

/// publishIdentity: the first device's identity goes up with the list naming this device alone (or a start over's in
/// the place of the one it `replaces`), and only after the API's 200 is it confirmed. False on a 409.
pub fn publish_identity(p: &Parts, made: &IdentityMade, replaces: Option<&str>) -> anyhow::Result<bool> {
    let m = &made.raw;
    let mut body = json!({
        "identity_key": m.get("identity_key"),
        "device_list": m.get("device_list"),
        "certificate": m.get("certificate"),
        "encrypted_identity": m.get("encrypted_identity"),
        "wrapped_backup_key": m.get("wrapped_backup_key"),
        "replaces": replaces,
    });
    if replaces.is_some() {
        body["reset"] = json!(true);
    }
    let version = match api::put_identity(body) {
        Ok(published) => published.get("device_list_version").and_then(Value::as_i64).unwrap_or(0),
        Err(e) if status_of(&e) == Some(409) => return Ok(false),
        Err(e) => return Err(e),
    };
    // Nothing kept for an upload: a confirmation cut after it took this one, before the list's.
    if let Err(e) = p.core().handle(&json!({ "cmd": "identity_uploaded" })) {
        if !(e.code == "not_found" && e.extra.get("what").and_then(Value::as_str) == Some("upload")) {
            return Err(e.into());
        }
    }
    p.core().handle(&json!({ "cmd": "device_list_uploaded", "version": version }))?;
    if let Some(served) = served_identity(p)? {
        observe_own(p, &served)?;
    }
    Ok(true)
}

/// The device list's IDs, as a status's.
pub fn held_status(p: &Parts) -> anyhow::Result<CoreStatus> {
    core_status(p)
}
