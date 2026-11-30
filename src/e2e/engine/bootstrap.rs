//! «Arranque» steps 2 and 3 (engine/bootstrap.ts): this installation's device in the user's database, made the first
//! time, and the session bound to it with a proof over the session's challenge (decision 13).
use serde_json::{Value, json};

use super::Parts;
use crate::e2e::api::{self, status_of};
use crate::e2e::store::DEVICE_KEYS;

/// What `status` answers: this device, the identity it holds, and what waits for its upload.
#[derive(Clone, Debug, Default)]
pub struct CoreStatus {
    pub device_id: Option<String>,
    pub identity_key: Option<String>,
    pub device_list: Option<String>,
    pub waiting_upload: Option<String>,
    pub waiting_remove: Vec<String>,
    pub has_identity: bool,
}

pub fn core_status(p: &Parts) -> anyhow::Result<CoreStatus> {
    let v = p.core().handle(&json!({ "cmd": "status" }))?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    Ok(CoreStatus {
        device_id: s("device_id"),
        identity_key: s("identity_key"),
        device_list: s("device_list"),
        waiting_upload: s("waiting_upload"),
        waiting_remove: v.get("waiting_remove").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(),
        has_identity: v.get("has_identity").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// A device's public keys, as create_device gives them: kept with its ID, as a sign-in registers them again.
#[derive(Clone, Debug)]
pub struct DeviceKeys {
    pub signature_key: String,
    pub hpke_key: String,
}

/// The keys the record kept for this device: never another device's, which would sign a proof they don't match.
fn keys_of(kept: Option<Value>, device: &str) -> Option<DeviceKeys> {
    let k = kept?;
    if k.get("device_id").and_then(Value::as_str) != Some(device) {
        return None;
    }
    Some(DeviceKeys { signature_key: k.get("signature_key")?.as_str()?.to_string(), hpke_key: k.get("hpke_key")?.as_str()?.to_string() })
}

/// The user's database's device, made the first time with an ID of the client's (a UUIDv7), and its keys.
pub fn own_device(p: &Parts) -> anyhow::Result<(CoreStatus, Option<DeviceKeys>)> {
    let status = core_status(p)?;
    if let Some(d) = &status.device_id {
        return Ok((status.clone(), keys_of(p.store.read(DEVICE_KEYS), d)));
    }
    let device_id = crate::e2e::uuidv7();
    let made = p.core().handle(&json!({ "cmd": "create_device", "user_id": p.user, "device_id": device_id }))?;
    let mut kept = made.clone();
    kept["device_id"] = json!(device_id);
    let keys = keys_of(Some(kept.clone()), &device_id);
    p.store.write(DEVICE_KEYS, if keys.is_some() { kept } else { Value::Null });
    Ok((core_status(p)?, keys))
}

/// Binds the session to the device: at once when the API says it is (`current`), else over a new challenge, by
/// registering its keys again (200 binds a device the API has, 201 registers one it hasn't). Without its keys, or with
/// its ID refused (409), by the bind route, whose 404 alone says the API took the device away: false.
pub fn bind_session(p: &Parts, device: &str, keys: Option<&DeviceKeys>) -> anyhow::Result<bool> {
    let listed = api::devices()?;
    if listed.as_array().is_some_and(|a| a.iter().any(|d| d.get("current").and_then(Value::as_bool) == Some(true) && d.get("id").and_then(Value::as_str) == Some(device))) {
        return Ok(true);
    }
    let challenge = api::device_challenge()?;
    let challenge = challenge.get("device_challenge").and_then(Value::as_str).unwrap_or_default().to_string();
    let proof = p.core().handle(&json!({ "cmd": "bind_proof", "challenge": challenge }))?;
    let proof = proof.get("proof").and_then(Value::as_str).unwrap_or_default().to_string();
    let bound = (|| -> anyhow::Result<()> {
        if let Some(k) = keys {
            match api::register_device(json!({ "device_id": device, "name": p.device_name, "signature_key": k.signature_key, "hpke_key": k.hpke_key, "proof": proof })) {
                Ok(_) => return Ok(()),
                // A refused registration spends no challenge: the same proof binds.
                Err(e) if status_of(&e) == Some(409) => {}
                Err(e) => return Err(e),
            }
        }
        api::bind_device(device, &proof).map(|_| ())
    })();
    match bound {
        Ok(()) => Ok(true),
        Err(e) if status_of(&e) == Some(404) => Ok(false),
        Err(e) => Err(e),
    }
}
