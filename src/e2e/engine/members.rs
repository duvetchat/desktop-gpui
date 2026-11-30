//! Who is in a conversation (engine/members.ts; decisions 16 and 17): a group's owner adds and removes one user a
//! request, each a commit of exactly that user, and a member leaves with a statement their device signs. A group has 20
//! members at most, its owner among them. And who a blocked group's restart leaves out, and whether the members of a
//! newer generation are the ones this device holds.
use serde_json::{Value, json};

use super::Parts;
use super::identity::with_identities;
use super::legacy::member_users;
use crate::e2e::api;
use crate::e2e::core::CoreError;

/// A group's members at most, its owner among them (decision 17).
pub const MAX_MEMBERS: usize = 20;

/// The group as the core holds it (its `group`): its generation and epoch, who's in it, its kind and owner, its devices.
#[derive(Clone, Debug, Default)]
pub struct Held {
    pub generation: i64,
    pub epoch: i64,
    pub kind: String,
    pub owner: Option<String>,
    pub members: Vec<String>,
    pub blocked: bool,
    /// The users with a device in the group, one per device.
    pub devices: Vec<String>,
}

impl Held {
    pub fn of(v: &Value) -> Held {
        let users = |k: &str| v.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(|m| m.get("user_id").and_then(Value::as_str).map(str::to_string)).collect()).unwrap_or_default();
        Held {
            generation: v.get("generation").and_then(Value::as_i64).unwrap_or(0),
            epoch: v.get("epoch").and_then(Value::as_i64).unwrap_or(0),
            kind: v.get("kind").and_then(Value::as_str).unwrap_or("dm").to_string(),
            owner: v.get("owner").and_then(Value::as_str).map(str::to_string),
            members: users("members"),
            blocked: v.get("blocked").and_then(Value::as_bool).unwrap_or(false),
            devices: users("devices"),
        }
    }
}

/// A conversation's people as a page draws them (#574): its kind, a group's owner, its members' users.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drawn {
    pub kind: i64,
    pub owner: String,
    pub members: Vec<String>,
}

impl Drawn {
    pub fn of(conv: &Value) -> Drawn {
        Drawn { kind: conv.get("type").and_then(Value::as_i64).unwrap_or(1), owner: conv.get("owner_id").and_then(Value::as_str).unwrap_or_default().to_string(), members: member_users(conv) }
    }
}

fn too_many() -> CoreError {
    let mut e = CoreError::new("too_many_members", &format!("a group can have {MAX_MEMBERS} members at most"));
    e.extra = json!({ "limit": MAX_MEMBERS });
    e
}

fn bad(message: &str, field: Option<&str>) -> CoreError {
    let mut e = CoreError::new("bad_command", message);
    if let Some(f) = field {
        e.extra = json!({ "field": f });
    }
    e
}

/// A group of `count` members, its owner among them, past the cap is refused here, before anything is asked.
pub fn check_room(count: usize) -> Result<(), CoreError> {
    if count > MAX_MEMBERS {
        return Err(too_many());
    }
    Ok(())
}

/// Whether the user may add `user` to the conversation: a group's owner adding someone else, while it has room.
pub fn check_addition(conv: &Value, owner: &str, user: &str) -> Result<(), CoreError> {
    if conv.get("type").and_then(Value::as_i64) != Some(2) {
        return Err(bad("a DM's members don't change", Some("conversation_id")));
    }
    if conv.get("owner_id").and_then(Value::as_str) != Some(owner) {
        return Err(bad("only the group's owner adds members", None));
    }
    if user == owner {
        return Err(bad("the owner is in the group already", Some("user_id")));
    }
    check_room(member_users(conv).len() + 1)
}

/// The commit that adds `user`, with a key package of each of their devices.
pub fn addition(p: &Parts, conv_id: &str, user: &str, at: &Held) -> anyhow::Result<Value> {
    let claimed = api::claim_key_packages(user)?;
    let packages: Vec<Value> = claimed.get("key_packages").and_then(Value::as_array).map(|a| a.iter().filter_map(|k| k.get("data").cloned()).collect()).unwrap_or_default();
    let made = with_identities(p, || p.core().handle(&json!({ "cmd": "add_members", "conversation_id": conv_id, "users": [{ "user_id": user, "key_packages": packages }] })))?;
    let mut commit = json!({ "generation": at.generation, "epoch": at.epoch, "commit": made.get("commit"), "group_info": made.get("group_info") });
    if let Some(w) = made.get("welcome").filter(|w| w.as_str().is_some_and(|s| !s.is_empty())) {
        commit["welcome"] = w.clone();
    }
    Ok(commit)
}

/// The commit that takes `user` out, every device of theirs with them.
pub fn removal(p: &Parts, conv_id: &str, user: &str, at: &Held) -> anyhow::Result<Value> {
    let made = with_identities(p, || p.core().handle(&json!({ "cmd": "remove_members", "conversation_id": conv_id, "users": [user] })))?;
    Ok(json!({ "generation": at.generation, "epoch": at.epoch, "commit": made.get("commit"), "group_info": made.get("group_info") }))
}

/// The users the core's group holds that the conversation doesn't list: whom a restart leaves out.
pub fn left_out(held: &Held, members: &[String]) -> Vec<String> {
    held.members.iter().filter(|u| !members.contains(u)).cloned().collect()
}

/// Whether the core's group holds a user, a kind or an owner the conversation as drawn doesn't (#574). For a DM, it's
/// exactly `user` and the one its view shows.
pub fn held_beyond(held: &Held, drawn: &Drawn, user: &str) -> bool {
    let kind = if drawn.kind == 1 { "dm" } else { "group" };
    held.kind != kind || (held.kind == "group" && held.owner.as_deref() != Some(drawn.owner.as_str())) || (drawn.kind == 1 && !two_people(drawn, user)) || !left_out(held, &drawn.members).is_empty()
}

/// A DM as drawn: two members, `user` and another.
fn two_people(drawn: &Drawn, user: &str) -> bool {
    let mut users = drawn.members.clone();
    users.sort();
    users.dedup();
    drawn.members.len() == 2 && users.len() == 2 && users.iter().any(|u| u == user)
}

/// Two lists of users, the same whatever their order.
pub fn same_users(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().all(|u| b.contains(u))
}

/// Whether the API's conversation has the members, and a group the owner, that the core's group holds.
pub fn same_members(held: &Held, conv: &Value) -> bool {
    same_users(&held.members, &member_users(conv)) && (conv.get("type").and_then(Value::as_i64) != Some(2) || held.owner.as_deref() == conv.get("owner_id").and_then(Value::as_str))
}

/// The users with a device in the group, each once.
pub fn joined_users(held: &Held) -> Vec<String> {
    let mut users: Vec<String> = Vec::new();
    for u in &held.devices {
        if !users.contains(u) {
            users.push(u.clone());
        }
    }
    users
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(kind: &str, owner: Option<&str>, members: &[&str]) -> Held {
        Held { kind: kind.into(), owner: owner.map(str::to_string), members: members.iter().map(|s| s.to_string()).collect(), ..Default::default() }
    }

    #[test]
    fn what_a_group_holds_beyond_its_drawing() {
        let drawn = Drawn { kind: 2, owner: "a".into(), members: vec!["a".into(), "b".into()] };
        assert!(!held_beyond(&held("group", Some("a"), &["a", "b"]), &drawn, "a"));
        assert!(held_beyond(&held("group", Some("a"), &["a", "b", "c"]), &drawn, "a"));
        assert!(held_beyond(&held("group", Some("b"), &["a", "b"]), &drawn, "a"));
        assert!(held_beyond(&held("dm", None, &["a", "b"]), &drawn, "a"));
        // An addition the queue hasn't brought isn't.
        let more = Drawn { kind: 2, owner: "a".into(), members: vec!["a".into(), "b".into(), "c".into()] };
        assert!(!held_beyond(&held("group", Some("a"), &["a", "b"]), &more, "a"));
        let dm = Drawn { kind: 1, owner: String::new(), members: vec!["a".into(), "b".into(), "c".into()] };
        assert!(held_beyond(&held("dm", None, &["a", "b"]), &dm, "a"));
    }

    #[test]
    fn additions_are_held_to_the_cap() {
        let conv = json!({ "type": 2, "owner_id": "a", "members": (0..20).map(|i| json!({ "user_id": format!("u{i}") })).collect::<Vec<_>>() });
        assert_eq!(check_addition(&conv, "a", "z").unwrap_err().code, "too_many_members");
        assert_eq!(check_addition(&json!({ "type": 1 }), "a", "z").unwrap_err().code, "bad_command");
    }
}
