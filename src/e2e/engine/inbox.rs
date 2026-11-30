//! The inbox (engine/inbox.ts): what other devices sent this one, read oldest first at start, at each READY and on
//! DEVICE_MESSAGE. Each message is handled, then deleted with every one before it (DELETE …?through=): one that can't
//! be handled yet ends the round, and waits with those after it for the next one.
use std::collections::HashMap;

use serde_json::{Value, json};

use super::Parts;
use super::identity::with_identities;
use crate::e2e::api::{self, status_of};
use crate::e2e::cbor::{certificate_device, is_approval_frame};
use crate::e2e::core::CoreError;
use crate::e2e::store::{KEPT_APPROVALS, KEPT_LATER};

/// The most messages a page of the inbox has (the API's most).
const PAGE: usize = 100;
/// The most messages the record keeps of each kind.
const KEPT: usize = 20;
/// What a later round may get past: a cut call, the database, another instance; five rounds a message at most.
pub const AGAIN: [&str; 3] = ["internal", "storage", "locked"];
const MOST_TRIES: u32 = 5;

fn kept_in(p: &Parts, key: &str) -> Vec<Value> {
    p.store.read(key).and_then(|v| v.as_array().cloned()).unwrap_or_default()
}

fn id_of(m: &Value) -> &str {
    m.get("id").and_then(Value::as_str).unwrap_or_default()
}

/// Keeps a message in the record under `key`, once, with the newest of those before it: whether the record holds it.
fn keep(p: &Parts, key: &str, message: &Value) -> bool {
    let mut others: Vec<Value> = kept_in(p, key).into_iter().filter(|o| id_of(o) != id_of(message)).collect();
    others.push(message.clone());
    let n = others.len();
    p.store.write(key, json!(others.into_iter().skip(n.saturating_sub(KEPT)).collect::<Vec<_>>()));
    kept_in(p, key).iter().any(|o| id_of(o) == id_of(message))
}

/// A message the core can't take with what the inbox gives it yet: a field it lacks, or the users to observe first.
fn for_later(e: &CoreError) -> bool {
    let field = e.extra.get("field").and_then(Value::as_str);
    (e.code == "bad_command" && field.is_some() && field != Some("message")) || e.code == "needs_identities"
}

/// What the engine does with what the inbox brings beside the core: a package's key (Task 30), a refused transfer.
pub struct Hooks<'a> {
    pub on_key: &'a mut dyn FnMut(&Value) -> bool,
    pub relisted: &'a mut dyn FnMut(),
    pub failed_direct: &'a mut dyn FnMut(),
}

/// takeInbox: reads the inbox and handles each message. True when it brought a rotation's transfer.
pub fn take_inbox(p: &Parts, tries: &mut HashMap<String, u32>, hooks: &mut Hooks) -> anyhow::Result<bool> {
    let mut rotated = false;
    let mut identities: HashMap<String, Option<Value>> = HashMap::new();
    let mut identity_of = |of: &str| -> anyhow::Result<Option<Value>> {
        if let Some(v) = identities.get(of) {
            return Ok(v.clone());
        }
        let read = match api::identity(of) {
            Ok(v) => Some(v),
            Err(e) if matches!(status_of(&e), Some(403) | Some(404)) => None,
            Err(e) => return Err(e),
        };
        identities.insert(of.to_string(), read.clone());
        Ok(read)
    };
    let mut later = false;
    let mut handle = |message: &Value, later: &mut bool| -> anyhow::Result<bool> {
        *later = false;
        let text = message.get("message").and_then(Value::as_str).unwrap_or_default();
        let from_user = message.get("from_user_id").and_then(Value::as_str).unwrap_or_default();
        let from_device = message.get("from_device_id").and_then(Value::as_str).unwrap_or_default();
        let id = id_of(message).to_string();
        let result = (|| -> anyhow::Result<Option<bool>> {
            if is_approval_frame(text) {
                log::debug!("[e2e] an approval frame in the inbox, from {from_device}");
                // Approvals are between the user's own devices.
                return Ok(Some(from_user != p.user || keep(p, KEPT_APPROVALS, message)));
            }
            let own = identity_of(&p.user)?;
            let sender = identity_of(from_user)?;
            let certificate = sender.as_ref().and_then(|s| s.get("certificates").and_then(Value::as_array).and_then(|c| c.iter().find(|one| one.as_str().and_then(certificate_device).as_deref() == Some(from_device)).cloned()));
            let received = with_identities(p, || {
                let mut cmd = json!({ "cmd": "receive_direct", "message": text });
                if let Some(o) = &own {
                    cmd["identity_key"] = o.get("identity_key").cloned().unwrap_or(Value::Null);
                }
                if let Some(c) = &certificate {
                    cmd["from_certificate"] = c.clone();
                }
                p.core().handle(&cmd)
            })?;
            let kind = received.get("type").and_then(Value::as_str).unwrap_or_default();
            if kind == "rotation.transfer" {
                rotated = true;
            }
            if (kind == "history.key" || kind == "catch_up.key") && !(hooks.on_key)(&received) {
                return Ok(Some(false));
            }
            Ok(None)
        })();
        match result {
            Ok(Some(done)) => {
                if done {
                    tries.remove(&id);
                }
                return Ok(done);
            }
            Ok(None) => {}
            Err(err) => {
                let Some(e) = err.downcast_ref::<CoreError>() else {
                    log::error!("[e2e] The inbox waits for its next round: {err}");
                    return Ok(false);
                };
                if AGAIN.contains(&e.code.as_str()) {
                    let tried = tries.get(&id).copied().unwrap_or(0) + 1;
                    tries.insert(id.clone(), tried);
                    if tried < MOST_TRIES {
                        log::error!("[e2e] The inbox waits for its next round ({}).", e.code);
                        return Ok(false);
                    }
                    log::warn!("[e2e] A message from another device failed {tried} times ({}), and goes.", e.code);
                } else if for_later(e) {
                    if !keep(p, KEPT_LATER, message) {
                        return Ok(false);
                    }
                    *later = true;
                } else if e.code == "rule_violation" && e.extra.get("rule").and_then(Value::as_str) == Some("removed_device_listed") {
                    log::warn!("[e2e] Another device's change of keys keeps a device this one's change takes off, and goes.");
                    (hooks.relisted)();
                } else {
                    if e.code == "decrypt_failed" {
                        (hooks.failed_direct)();
                    }
                    log::warn!("[e2e] A message from another device can't be read here ({}), and goes.", e.code);
                }
            }
        }
        tries.remove(&id);
        Ok(true)
    };
    // What the core couldn't take before, first: one done with leaves the record.
    for message in kept_in(p, KEPT_LATER) {
        if !handle(&message, &mut later)? || later {
            continue;
        }
        let left: Vec<Value> = kept_in(p, KEPT_LATER).into_iter().filter(|o| id_of(o) != id_of(&message)).collect();
        p.store.write(KEPT_LATER, json!(left));
    }
    let mut after: Option<String> = None;
    loop {
        let page = api::inbox(after.as_deref())?.as_array().cloned().unwrap_or_default();
        let last = page.last().map(|m| id_of(m).to_string());
        // A page that doesn't go past where this read began would come again as it is: the round ends.
        if let Some(a) = &after {
            if !last.as_ref().is_some_and(|l| l > a) {
                return Ok(rotated);
            }
        }
        let mut handled: Option<String> = None;
        for message in &page {
            if !handle(message, &mut later)? {
                break;
            }
            handled = Some(id_of(message).to_string());
        }
        if let Some(h) = &handled {
            api::clear_inbox(h)?;
        }
        if page.len() < PAGE || handled != last {
            return Ok(rotated);
        }
        after = handled;
    }
}
