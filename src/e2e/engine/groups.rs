//! Making and joining a conversation's group, and restarting a blocked one (engine/groups.ts): who may make or restart
//! it, and the first commit each way in gives. The key packages of every member's devices are claimed for it; the core
//! takes the members in the API's order, and holds a conversation from before the cutover to this device's record.
use serde_json::{Value, json};

use super::Parts;
use super::identity::with_identities;
use super::legacy::{Record, member_users};
use crate::e2e::api;

fn kind(conv: &Value) -> i64 {
    conv.get("type").and_then(Value::as_i64).unwrap_or(1)
}

/// Whether the user may make the conversation's group: any member of one from before the cutover, either member of a
/// DM, a group's owner.
pub fn may_make(conv: &Value, user: &str) -> bool {
    conv.get("legacy") == Some(&json!(true)) || kind(conv) == 1 || conv.get("owner_id").and_then(Value::as_str) == Some(user)
}

/// Whether the user may restart its blocked group: either member of a DM, a group's owner.
pub fn may_restart(conv: &Value, user: &str) -> bool {
    kind(conv) == 1 || conv.get("owner_id").and_then(Value::as_str) == Some(user)
}

/// Every member's key packages, by user.
fn key_packages_of(conv: &Value) -> anyhow::Result<Value> {
    let mut packages = serde_json::Map::new();
    for user in member_users(conv) {
        let claimed = api::claim_key_packages(&user)?;
        let data: Vec<Value> = claimed.get("key_packages").and_then(Value::as_array).map(|a| a.iter().filter_map(|k| k.get("data").cloned()).collect()).unwrap_or_default();
        packages.insert(user, json!(data));
    }
    Ok(Value::Object(packages))
}

/// What create_group and reset_group make, as its request goes up.
fn founding(made: &Value) -> Value {
    let mut c = json!({ "generation": made.get("generation"), "epoch": 0, "commit": made.get("commit"), "group_info": made.get("group_info"), "initial_group_info": made.get("initial_group_info") });
    if let Some(w) = made.get("welcome").filter(|w| w.as_str().is_some_and(|s| !s.is_empty())) {
        c["welcome"] = w.clone();
    }
    c
}

/// The conversation's group from nothing (create_group), under the API's external sender as pinned.
pub fn make_group(p: &Parts, conv: &Value, external_sender: &str, expected: Option<&Record>) -> anyhow::Result<Value> {
    let key_packages = key_packages_of(conv)?;
    let id = conv.get("id").cloned().unwrap_or(Value::Null);
    let made = with_identities(p, || {
        let mut cmd = json!({ "cmd": "create_group", "conversation_id": id, "kind": if kind(conv) == 1 { "dm" } else { "group" }, "members": member_users(conv), "key_packages": key_packages, "external_sender": external_sender, "legacy": conv.get("legacy") == Some(&json!(true)) });
        if kind(conv) == 2 {
            cmd["owner"] = conv.get("owner_id").cloned().unwrap_or(Value::Null);
        }
        if let Some(e) = expected {
            cmd["expected"] = e.to_value();
        }
        p.core().handle(&cmd)
    })?;
    Ok(founding(&made))
}

/// The blocked group's next generation (reset_group), with the members and the owner the API has.
pub fn restart_group(p: &Parts, conv: &Value) -> anyhow::Result<Value> {
    let key_packages = key_packages_of(conv)?;
    let id = conv.get("id").cloned().unwrap_or(Value::Null);
    let made = with_identities(p, || {
        let mut cmd = json!({ "cmd": "reset_group", "conversation_id": id, "members": member_users(conv), "key_packages": key_packages });
        if kind(conv) == 2 {
            cmd["owner"] = conv.get("owner_id").cloned().unwrap_or(Value::Null);
        }
        p.core().handle(&cmd)
    })?;
    Ok(founding(&made))
}

/// The external commit that brings this device into the group as the API serves it (join_external), on the group info
/// of its latest epoch, held to the record of a conversation from before the cutover and to the pinned sender.
pub fn join_group(p: &Parts, conv_id: &str, info: &Value, external_sender: &str, expected: Option<&Record>) -> anyhow::Result<Value> {
    let (generation, epoch) = (info.get("generation").cloned().unwrap_or(json!(0)), info.get("epoch").cloned().unwrap_or(json!(0)));
    let made = with_identities(p, || {
        let mut cmd = json!({ "cmd": "join_external", "conversation_id": conv_id, "generation": generation, "group_info": info.get("group_info"), "external_sender": external_sender });
        if let Some(e) = expected {
            cmd["expected"] = e.to_value();
        }
        p.core().handle(&cmd)
    })?;
    Ok(json!({ "generation": generation, "epoch": epoch, "commit": made.get("commit"), "group_info": made.get("group_info") }))
}
