//! A device's key packages (engine/key-packages.ts): the core's whole live set goes up in place of the one the API
//! keeps; the answer names those of it handed out already, which the core takes as spent, making others in their
//! place, which go up once more.
use serde_json::{Value, json};

use super::Parts;
use crate::e2e::api;

fn live_set(p: &Parts, spent: Option<&Value>) -> anyhow::Result<Value> {
    let mut cmd = json!({ "cmd": "key_packages" });
    if let Some(s) = spent {
        cmd["spent"] = s.clone();
    }
    match p.core().handle(&cmd) {
        Ok(made) => Ok(made.get("key_packages").cloned().unwrap_or(json!([]))),
        // A spent list the core refuses goes without it.
        Err(e) if spent.is_some() && (e.code == "bad_command" || e.code == "too_large") => live_set(p, None),
        Err(e) => Err(e.into()),
    }
}

/// An upload the client started: the set, then once more what the core makes in place of those handed out.
pub fn upload(p: &Parts) -> anyhow::Result<()> {
    let answered = api::put_key_packages(live_set(p, None)?)?;
    let handed = answered.get("handed_out").cloned().unwrap_or(json!([]));
    if handed.as_array().is_some_and(|a| !a.is_empty()) {
        api::put_key_packages(live_set(p, Some(&handed))?)?;
    }
    Ok(())
}
