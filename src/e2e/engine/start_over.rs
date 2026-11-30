//! Starting over (engine/start-over.ts; decision 47): a new device with neither the recovery key nor another device
//! makes a new identity for the user (reset_identity), shows its recovery key until it's saved, and uploads it in the
//! place of the identity the API serves, with `reset`.
use serde_json::{Value, json};

use super::Parts;
use super::identity::IdentityMade;
use crate::e2e::core::CoreError;
use crate::e2e::store::KEPT_RESET;

/// The identity a start over under way replaces, as the record keeps it.
pub fn replaced_by_reset(p: &Parts) -> Option<String> {
    p.store.read(KEPT_RESET).and_then(|v| v.get("replaces").and_then(Value::as_str).map(str::to_string))
}

/// makeReset: the new identity in the place of `replaces`, kept in the record first, so a start that finds the core's
/// identity waiting for its upload knows it for a start over. Run again before its upload, the core gives the same
/// identity and key.
pub fn make_reset(p: &Parts, replaces: &str, again: bool) -> Result<IdentityMade, CoreError> {
    p.store.write(KEPT_RESET, json!({ "replaces": replaces }));
    match p.core().handle(&json!({ "cmd": "reset_identity" })) {
        Ok(v) => Ok(IdentityMade::of(v)),
        Err(e) => {
            if !again && e.code == "refused" {
                p.store.write(KEPT_RESET, Value::Null);
            }
            Err(e)
        }
    }
}
