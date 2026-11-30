//! A new device set up with the recovery key (engine/recover.ts; decisions 22 and 24): the key checked as the core reads
//! it before anything is asked of the API, then what the API keeps for recovery opened with it. Then the device puts up
//! its first list, with itself on it and its certificate, as a device another one approved does too.
use serde_json::{Value, json};

use super::Parts;
use super::bootstrap::core_status;
use super::identity::{observe_own, served_identity};
use crate::e2e::api::{self, status_of};
use crate::e2e::cbor::list_devices;
use crate::e2e::core::CoreError;
use crate::e2e::store::LISTED;

/// checkRecoveryKey: `recover` with nothing to open throws a mistyped key's `bad_command` (`recovery_key`) before the
/// API is asked for anything; a key that reads gets as far as the nothing it was given to open.
pub fn check_recovery_key(p: &Parts, key: &str) -> Result<(), CoreError> {
    match p.core().handle(&json!({ "cmd": "recover", "recovery_key": key, "wrapped_backup_key": "", "encrypted_identity": "", "device_list": "" })) {
        Err(e) if e.code == "bad_command" && e.extra.get("field").and_then(Value::as_str) == Some("recovery_key") => Err(e),
        _ => Ok(()),
    }
}

/// withPreviousKeys: a command given the backup keys from before a change of keys, run again without them when they
/// don't open with the backup key.
pub fn with_previous_keys<T>(previous: Option<&str>, mut run: impl FnMut(Option<&str>) -> Result<T, CoreError>) -> Result<T, CoreError> {
    let Some(prev) = previous.filter(|p| !p.is_empty()) else { return run(None) };
    match run(Some(prev)) {
        Err(e) if e.code == "decrypt_failed" && e.extra.get("kind").and_then(Value::as_str) == Some("previous_backup_keys") => run(None),
        other => other,
    }
}

/// This device takes the user's identity: what the API keeps for recovery, opened with the recovery key.
pub fn recover_identity(p: &Parts, key: &str) -> anyhow::Result<()> {
    let backup = api::identity_backup()?;
    let previous = backup.get("wrapped_previous_backup_keys").and_then(Value::as_str);
    with_previous_keys(previous, |prev| {
        let mut cmd = json!({ "cmd": "recover", "recovery_key": key, "device_list": backup.get("device_list"), "encrypted_identity": backup.get("encrypted_identity"), "wrapped_backup_key": backup.get("wrapped_backup_key") });
        if let Some(prev) = prev {
            cmd["wrapped_previous_backup_keys"] = json!(prev);
        }
        p.core().handle(&cmd)
    })?;
    Ok(())
}

/// takenAway: the devices a list holds that the API no longer has (a new password's remove_devices), this one aside.
pub fn taken_away(held: &[String], me: Option<&str>) -> anyhow::Result<Vec<String>> {
    let devices = api::devices()?;
    let registered: Vec<String> = devices.as_array().map(|a| a.iter().filter_map(|d| d.get("id")?.as_str().map(str::to_string)).collect()).unwrap_or_default();
    Ok(held.iter().filter(|id| Some(id.as_str()) != me && !registered.contains(id)).cloned().collect())
}

/// How a device's first list went.
pub enum FirstList {
    Listed,
    /// Another list there first: this device can't be listed any more.
    Lost,
    /// Waiting for the person's Finish to leave these devices out.
    LeavingOut(Vec<String>),
}

/// putFirstList: the list this device holds, with itself on it, signed again without the devices the API took away,
/// goes up with its certificate on top of the version served, and is confirmed only after its 200.
pub fn put_first_list(p: &Parts, sign_off: bool) -> anyhow::Result<FirstList> {
    let served = served_identity(p)?.ok_or_else(|| anyhow::anyhow!("this user has no identity to list this device under"))?;
    let mut status = core_status(p)?;
    let held = status.device_list.as_deref().and_then(list_devices).unwrap_or_default();
    let off = taken_away(&held, status.device_id.as_deref())?;
    if !off.is_empty() {
        if !sign_off {
            return Ok(FirstList::LeavingOut(off));
        }
        p.core().handle(&json!({ "cmd": "sign_device_list", "remove": off }))?;
        status = core_status(p)?;
    }
    let raw = p.core().handle(&json!({ "cmd": "status" }))?;
    let (Some(list), Some(certificate)) = (status.device_list.clone(), raw.get("certificate").and_then(Value::as_str).map(str::to_string)) else {
        anyhow::bail!("this device holds no list or certificate of its user's");
    };
    let base = served.get("device_list_version").and_then(Value::as_i64).unwrap_or(0);
    let version = match api::put_device_list(json!({ "device_list": list, "base_version": base, "certificate": certificate })) {
        Ok(v) => v.get("version").and_then(Value::as_i64).unwrap_or(0),
        Err(e) if status_of(&e) == Some(409) => return Ok(FirstList::Lost),
        Err(e) => return Err(e),
    };
    if let Err(e) = p.core().handle(&json!({ "cmd": "device_list_uploaded", "version": version })) {
        if !(e.code == "not_found" && e.extra.get("what").and_then(Value::as_str) == Some("upload")) {
            return Err(e.into());
        }
    }
    if let Some(d) = &status.device_id {
        p.store.write(LISTED, json!(d));
    }
    let now = served_identity(p)?.unwrap_or(served);
    observe_own(p, &now)?;
    Ok(FirstList::Listed)
}
