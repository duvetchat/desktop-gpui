//! The record of a conversation's people (engine/legacy.ts; Ruling 14; #574): who this device can account for in it,
//! which the group it founds and every welcome and external commit into it are held to (the core's `expected`). For a
//! conversation from before the cutover, its owner and members as this device first listed them, until the person says
//! yes to the members of today. For one the person made here, this user and those they picked, as it's made: it goes
//! once this device holds its group. For a group this device let go (#553), the core's record of it (`exact`), kept in
//! the place of what was kept, which is back once the device holds the group again. The session holds what it made or
//! let go, so a store that can't keep it still holds the conversation to it until the app closes.
use std::collections::BTreeMap;
use std::sync::Mutex;

use serde_json::{Map, Value, json};

use super::members::same_users;
use crate::e2e::store::{EngineStore, LEGACY_RECORDS};

/// A record as the core's `expected` takes it: a group's with its owner, a DM's without one; `exact` for a group this
/// device let go.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Record {
    pub owner: Option<String>,
    pub members: Vec<String>,
    pub exact: bool,
}

impl Record {
    pub fn to_value(&self) -> Value {
        let mut v = Map::new();
        if let Some(owner) = &self.owner {
            v.insert("owner".into(), json!(owner));
        }
        v.insert("members".into(), json!(self.members));
        if self.exact {
            v.insert("exact".into(), json!(true));
        }
        Value::Object(v)
    }

    /// The core's record (forget_group's `expected`), or one the views carry.
    pub fn of(v: &Value) -> Option<Record> {
        let members = v.get("members")?.as_array()?.iter().map(|m| m.as_str().map(str::to_string)).collect::<Option<Vec<_>>>()?;
        let owner = match v.get("owner") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => return None,
        };
        Some(Record { owner, members, exact: v.get("exact") == Some(&json!(true)) })
    }

    /// The record's people alone: its owner and members.
    fn alone(&self) -> Record {
        Record { owner: self.owner.clone(), members: self.members.clone(), exact: false }
    }
}

/// A record as the store keeps it: `made` (the person's own), `chosen` (their yes), `exact` with what it took the place
/// of (`under`).
#[derive(Clone, Debug, PartialEq)]
struct Kept {
    record: Record,
    made: bool,
    chosen: bool,
    under: Option<Box<Slot>>,
}

/// A record, or false for one whose record the person let go.
#[derive(Clone, Debug, PartialEq)]
enum Slot {
    Kept(Kept),
    Gone,
}

fn session() -> std::sync::MutexGuard<'static, BTreeMap<String, BTreeMap<String, Slot>>> {
    static S: Mutex<BTreeMap<String, BTreeMap<String, Slot>>> = Mutex::new(BTreeMap::new());
    S.lock().unwrap_or_else(|e| e.into_inner())
}

/// A record as the store kept it, or none for anything else.
fn slot_in(kept: &Value) -> Option<Slot> {
    if kept == &json!(false) {
        return Some(Slot::Gone);
    }
    let mut record = Record::of(kept)?;
    record.exact = false;
    let made = kept.get("made") == Some(&json!(true));
    let chosen = kept.get("chosen") == Some(&json!(true));
    let mut under = None;
    if kept.get("exact") == Some(&json!(true)) {
        record.exact = true;
        // What it took the place of: one from before the cutover, or one let go, as after_held leaves them.
        match kept.get("under").and_then(slot_in) {
            Some(Slot::Gone) => under = Some(Box::new(Slot::Gone)),
            Some(Slot::Kept(k)) if !k.record.exact && !k.made && !k.chosen => under = Some(Box::new(Slot::Kept(k))),
            _ => {}
        }
    }
    Some(Slot::Kept(Kept { record, made, chosen, under }))
}

fn slot_value(slot: &Slot) -> Value {
    match slot {
        Slot::Gone => json!(false),
        Slot::Kept(k) => {
            let mut v = k.record.to_value();
            if k.made {
                v["made"] = json!(true);
            }
            if k.chosen {
                v["chosen"] = json!(true);
            }
            if let Some(under) = &k.under {
                v["under"] = slot_value(under);
            }
            v
        }
    }
}

/// What holding the conversation's group leaves of its record: one from before the cutover stays, the person's yes is
/// let go (Gone), their own picks go (none), and a forgotten group's gives back what it took the place of.
fn after_held(kept: Option<&Slot>) -> Option<Slot> {
    match kept {
        None => None,
        Some(Slot::Gone) => Some(Slot::Gone),
        Some(Slot::Kept(k)) if k.record.exact => k.under.as_deref().cloned(),
        Some(Slot::Kept(k)) if k.chosen => Some(Slot::Gone),
        Some(Slot::Kept(k)) if k.made => None,
        Some(s) => Some(s.clone()),
    }
}

fn store_key(store: &dyn EngineStore) -> String {
    store.scope()
}

fn records(store: &dyn EngineStore) -> BTreeMap<String, Slot> {
    let mut read = BTreeMap::new();
    if let Some(Value::Object(kept)) = store.read(LEGACY_RECORDS) {
        for (id, value) in kept {
            if let Some(slot) = slot_in(&value) {
                read.insert(id, slot);
            }
        }
    }
    if let Some(held) = session().get(&store_key(store)) {
        for (id, slot) in held {
            read.insert(id.clone(), slot.clone());
        }
    }
    read
}

fn keep(store: &dyn EngineStore, id: &str, slot: Slot) {
    session().entry(store_key(store)).or_default().insert(id.to_string(), slot);
    let all: Map<String, Value> = records(store).iter().map(|(id, s)| (id.clone(), slot_value(s))).collect();
    store.write(LEGACY_RECORDS, Value::Object(all));
}

fn conv_type(conv: &Value) -> i64 {
    conv.get("type").and_then(Value::as_i64).unwrap_or(1)
}

fn conv_owner(conv: &Value) -> String {
    conv.get("owner_id").and_then(Value::as_str).unwrap_or_default().to_string()
}

/// A conversation's members' users, in the API's order.
pub fn member_users(conv: &Value) -> Vec<String> {
    conv.get("members").and_then(Value::as_array).map(|a| a.iter().filter_map(|m| m.get("user_id").and_then(Value::as_str).map(str::to_string)).collect()).unwrap_or_default()
}

/// A conversation's people as a record holds them: a group's owner and members, a DM's two users.
pub fn people_of(conv: &Value) -> Record {
    Record { owner: (conv_type(conv) == 2).then(|| conv_owner(conv)), members: member_users(conv), exact: false }
}

/// The conversation's record: the one kept; none for one whose record went; else, for a conversation from before the
/// cutover the first time this device sees it, its owner and members as listed now.
pub fn legacy_record(store: &dyn EngineStore, conv: &Value) -> Option<Record> {
    let id = conv.get("id").and_then(Value::as_str).unwrap_or_default();
    match records(store).get(id) {
        Some(Slot::Gone) => return None,
        Some(Slot::Kept(k)) => return Some(k.record.clone()),
        None => {}
    }
    if conv.get("legacy") != Some(&json!(true)) {
        return None;
    }
    let made = people_of(conv);
    keep(store, id, Slot::Kept(Kept { record: made.clone(), made: false, chosen: false, under: None }));
    Some(made)
}

/// The person made the conversation here: its record is this user and their picks. Where one is kept already, it stays.
pub fn keep_made(store: &dyn EngineStore, id: &str, record: &Record) {
    if !records(store).contains_key(id) {
        keep(store, id, Slot::Kept(Kept { record: record.alone(), made: true, chosen: false, under: None }));
    }
}

/// Whether the conversation's record founds as it is: the person's own, or the core's of a group this device let go.
pub fn record_made(store: &dyn EngineStore, id: &str) -> bool {
    matches!(records(store).get(id), Some(Slot::Kept(k)) if k.made || k.record.exact)
}

/// The person's yes to the people its question named: the record from now on, whatever was kept.
pub fn keep_chosen(store: &dyn EngineStore, id: &str, record: &Record) {
    keep(store, id, Slot::Kept(Kept { record: record.alone(), made: true, chosen: true, under: None }));
}

/// The core's record of a group this device let go, kept as it gave it, in the place of what was kept. Never over the
/// person's yes.
pub fn keep_forgotten(store: &dyn EngineStore, id: &str, record: &Record) {
    let all = records(store);
    let kept = all.get(id);
    if matches!(kept, Some(Slot::Kept(k)) if k.chosen) {
        return;
    }
    let under = after_held(kept).map(Box::new);
    let mut exact = record.alone();
    exact.exact = true;
    keep(store, id, Slot::Kept(Kept { record: exact, made: false, chosen: false, under }));
}

/// This device holds the conversation's group: a record the person made here goes; their yes is let go, none made
/// again; one from before the cutover stays; a forgotten group's gives back what it took the place of.
pub fn forget_record(store: &dyn EngineStore, id: &str) {
    let mut all = records(store);
    let Some(record) = all.get(id).cloned() else { return };
    let after = after_held(Some(&record));
    if after.as_ref() == Some(&record) {
        return;
    }
    if let Some(after) = after {
        return keep(store, id, after);
    }
    session().entry(store_key(store)).or_default().insert(id.to_string(), Slot::Gone);
    all.remove(id);
    let rest: Map<String, Value> = all.iter().map(|(id, s)| (id.clone(), slot_value(s))).collect();
    store.write(LEGACY_RECORDS, if rest.is_empty() { Value::Null } else { Value::Object(rest) });
}

/// Whether the conversation as the API lists it has the record's people: its kind, a group's owner exactly, and its
/// users whatever their order.
pub fn is_record(conv: &Value, record: &Record) -> bool {
    conv_type(conv) == if record.owner.is_none() { 1 } else { 2 } && record.owner.as_ref().is_none_or(|o| *o == conv_owner(conv)) && same_users(&member_users(conv), &record.members)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e2e::store::MemoryStore;

    fn conv(legacy: bool) -> Value {
        json!({ "id": "c1", "type": 2, "owner_id": "a", "legacy": legacy, "members": [{ "user_id": "a" }, { "user_id": "b" }] })
    }

    #[test]
    fn a_legacy_conversation_keeps_its_first_listing() {
        let store = MemoryStore::default();
        let first = legacy_record(&store, &conv(true)).unwrap();
        assert_eq!(first.members, ["a", "b"]);
        let mut later = conv(true);
        later["members"] = json!([{ "user_id": "a" }, { "user_id": "c" }]);
        assert_eq!(legacy_record(&store, &later), Some(first));
        assert!(!is_record(&later, &legacy_record(&store, &later).unwrap()));
        assert_eq!(legacy_record(&store, &json!({ "id": "c2", "type": 1, "members": [] })), None);
    }

    #[test]
    fn a_made_record_goes_once_held_and_a_forgotten_one_gives_back_what_it_replaced() {
        let store = MemoryStore::default();
        keep_made(&store, "c3", &Record { owner: None, members: vec!["a".into(), "b".into()], exact: false });
        assert!(record_made(&store, "c3"));
        forget_record(&store, "c3");
        assert!(!record_made(&store, "c3"));
        // A legacy record, then a forgotten group's over it: holding the group gives the legacy one back.
        let c = conv(true);
        let legacy = legacy_record(&store, &c).unwrap();
        keep_forgotten(&store, "c1", &Record { owner: Some("a".into()), members: vec!["a".into()], exact: true });
        assert!(record_made(&store, "c1"));
        forget_record(&store, "c1");
        assert_eq!(legacy_record(&store, &c), Some(legacy));
    }
}
