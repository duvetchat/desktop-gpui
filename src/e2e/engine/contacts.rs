//! Contacts (engine/contacts.ts; Task 28, decision 25): other users as this device's core pins them. A changed key is
//! what observe_user says once for each new identity of theirs: its notice shows in every conversation with them until
//! the person closes it, and when the identity it replaced was one the person had verified, what goes to those
//! conversations waits for the person's yes first. Each change has an ID of its own, which a yes or a close names, so
//! neither reaches one that came after what the person was shown. The marks are the core's alone, from its answers to
//! observe_user and verify_user. Whom the person verified is kept too, from their tap, so a change the record never took
//! is found again.
use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use super::identity::{observe_users, with_identities};
use super::{Engine, Out};
use crate::e2e::store::{EngineStore, KEY_CHANGES, VERIFIED_CONTACTS};

/// A contact's changed key, until the person is done with it.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyChange {
    /// The identity it replaced was one the person had verified: the strong notice, and what goes waits for their yes.
    pub verified: bool,
    pub closed: bool,
    pub confirmed: bool,
    /// Which change it is, a new ID each time.
    pub change: String,
}

impl KeyChange {
    fn done_with(&self) -> bool {
        self.closed && (!self.verified || self.confirmed)
    }

    fn to_json(&self) -> Value {
        let mut v = json!({ "verified": self.verified, "change": self.change });
        if self.closed {
            v["closed"] = json!(true);
        }
        if self.confirmed {
            v["confirmed"] = json!(true);
        }
        v
    }
}

/// What the views show of the person's contacts: each changed key the person isn't done with, and whether they verified
/// each contact this device saw this session.
#[derive(Clone, Debug, Default)]
pub struct ContactsShown {
    pub changes: HashMap<String, KeyChange>,
    pub verified: HashMap<String, bool>,
}

/// Of a conversation's people, those whose changed key's notice shows there.
pub fn changed_in(changes: &HashMap<String, KeyChange>, members: &[String]) -> Vec<String> {
    members.iter().filter(|u| changes.get(*u).is_some_and(|c| !c.closed)).cloned().collect()
}

/// Of a conversation's people, those whose changed key makes what goes there wait for the person's yes.
pub fn waiting_for_yes(changes: &HashMap<String, KeyChange>, members: &[String]) -> Vec<String> {
    members.iter().filter(|u| changes.get(*u).is_some_and(|c| c.verified && !c.confirmed)).cloned().collect()
}

fn new_id() -> String {
    super::send::uuid_v4()
}

pub struct Contacts {
    own: String,
    verified: HashMap<String, bool>,
    changes: HashMap<String, KeyChange>,
    listed: HashSet<String>,
}

impl Contacts {
    pub fn new(store: &dyn EngineStore, own: &str) -> Self {
        Contacts { own: own.to_string(), verified: HashMap::new(), changes: kept(store), listed: listed(store).into_iter().collect() }
    }

    pub fn verified_users(&self) -> Vec<String> {
        self.listed.iter().cloned().collect()
    }

    /// What the core answered of a user's observation: whether what the views show changed.
    pub fn observed(&mut self, store: &dyn EngineStore, user: &str, seen: &Value) -> bool {
        if user == self.own {
            return false;
        }
        let verified = seen.get("verified").and_then(Value::as_bool).unwrap_or(false);
        let mut news = self.verified.get(user) != Some(&verified);
        self.verified.insert(user.to_string(), verified);
        if verified {
            self.list(store, user, true);
        }
        let before = self.changes.get(user).cloned();
        // A change before the person was done with a verified one's keeps it strong; and so is one of a contact they
        // verified whose earlier change the record never took.
        let strong = before.as_ref().is_some_and(|b| b.verified && !b.confirmed) || self.listed.contains(user);
        if seen.get("state").and_then(Value::as_str) == Some("changed") {
            let was = seen.get("was_verified").and_then(Value::as_bool) == Some(true);
            self.changes.insert(user.to_string(), KeyChange { verified: was || strong, closed: false, confirmed: false, change: new_id() });
            self.write(store);
            news = true;
        } else if !verified && before.is_none() && self.listed.contains(user) {
            self.changes.insert(user.to_string(), KeyChange { verified: true, closed: false, confirmed: false, change: new_id() });
            self.write(store);
            news = true;
        }
        news
    }

    /// What the core answered of the person's verification: once they verified a contact, their change is done with.
    pub fn verified_now(&mut self, store: &dyn EngineStore, user: &str, verified: bool) {
        self.verified.insert(user.to_string(), verified);
        if verified {
            self.list(store, user, true);
            if self.changes.remove(user).is_some() {
                self.write(store);
            }
        }
    }

    /// The person closed the notice of the user's change they were shown.
    pub fn close(&mut self, store: &dyn EngineStore, user: &str, change: &str) {
        self.change(store, user, change, true, false);
    }

    /// The person's yes to sending, these changes known: none that came since they were shown.
    pub fn confirm(&mut self, store: &dyn EngineStore, shown: &[(String, String)]) {
        for (user, change) in shown {
            self.change(store, user, change, false, true);
        }
    }

    /// Of these users, those whose changed key makes what goes to them wait for the person's yes.
    pub fn holding(&self, users: &[String]) -> Vec<String> {
        waiting_for_yes(&self.changes, users)
    }

    pub fn shown(&self) -> ContactsShown {
        ContactsShown { changes: self.changes.clone(), verified: self.verified.clone() }
    }

    /// This device starts again with nothing: what it pinned and noted goes with it.
    pub fn forget(&mut self, store: &dyn EngineStore) {
        self.verified.clear();
        self.listed.clear();
        store.write(VERIFIED_CONTACTS, Value::Null);
        self.changes.clear();
        self.write(store);
    }

    fn change(&mut self, store: &dyn EngineStore, user: &str, change: &str, closed: bool, confirmed: bool) {
        let Some(now) = self.changes.get(user).cloned().filter(|c| c.change == change) else { return };
        let next = KeyChange { closed: now.closed || closed, confirmed: now.confirmed || confirmed, ..now };
        if confirmed || next.done_with() {
            self.list(store, user, false);
        }
        if next.done_with() {
            self.changes.remove(user);
        } else {
            self.changes.insert(user.to_string(), next);
        }
        self.write(store);
    }

    fn write(&self, store: &dyn EngineStore) {
        if self.changes.is_empty() {
            store.write(KEY_CHANGES, Value::Null);
        } else {
            store.write(KEY_CHANGES, Value::Object(self.changes.iter().map(|(u, c)| (u.clone(), c.to_json())).collect()));
        }
    }

    fn list(&mut self, store: &dyn EngineStore, user: &str, on: bool) {
        if self.listed.contains(user) == on {
            return;
        }
        if on {
            self.listed.insert(user.to_string());
        } else {
            self.listed.remove(user);
        }
        store.write(VERIFIED_CONTACTS, if self.listed.is_empty() { Value::Null } else { json!(self.listed.iter().collect::<Vec<_>>()) });
    }
}

/// The changes the record keeps, checked as they're read.
fn kept(store: &dyn EngineStore) -> HashMap<String, KeyChange> {
    let Some(Value::Object(record)) = store.read(KEY_CHANGES) else { return HashMap::new() };
    record
        .into_iter()
        .filter_map(|(user, c)| {
            let verified = c.get("verified")?.as_bool()?;
            Some((user, KeyChange { verified, closed: c.get("closed") == Some(&json!(true)), confirmed: c.get("confirmed") == Some(&json!(true)), change: c.get("change").and_then(Value::as_str).map(str::to_string).unwrap_or_else(new_id) }))
        })
        .collect()
}

/// Whom the record says the person verified.
fn listed(store: &dyn EngineStore) -> Vec<String> {
    store.read(VERIFIED_CONTACTS).and_then(|v| v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())).unwrap_or_default()
}

/// The security number with a contact (the core's safety_number): its 60 digits in 12 groups of 5, and its QR's text.
#[derive(Clone, Debug)]
pub struct SafetyNumber {
    pub digits: String,
    pub qr: String,
}

impl Engine {
    /// What the core answered of the users it observed since: into the contacts, and the views told when it changed.
    pub fn contacts_take(&mut self) {
        let seen: Vec<(String, Value)> = std::mem::take(&mut *self.seen.lock().unwrap_or_else(|e| e.into_inner()));
        if seen.is_empty() {
            return;
        }
        let mut news = false;
        for (user, v) in seen {
            news |= self.contacts.observed(self.parts.store.as_ref(), &user, &v);
        }
        if news {
            self.contacts_shown();
        }
    }

    pub(super) fn contacts_shown(&self) {
        let shown = self.contacts.shown();
        self.with_shown(|s| s.contacts = shown);
    }

    /// Whom what goes to the conversation reaches: the users its group holds on this device, with those the API lists.
    fn people(&mut self, id: &str) -> Vec<String> {
        let mut users: Vec<String> = self.known_conversation(id).map(|c| super::legacy::member_users(&c)).unwrap_or_default();
        if let Ok(Some(held)) = self.held_group(id) {
            for u in held.members.iter().chain(held.devices.iter()) {
                if !users.contains(u) {
                    users.push(u.clone());
                }
            }
        }
        users
    }

    /// Of the conversation's people, those whose changed key makes what goes there wait for the person's yes.
    pub(super) fn holding_here(&mut self, id: &str) -> Vec<String> {
        self.contacts_take();
        let people = self.people(id);
        self.contacts.holding(&people)
    }

    /// Whether the person verified the user, once this device observed them as the API serves them now.
    pub fn contact(&mut self, user: &str) -> bool {
        if self.state().name() == "ready" {
            if let Err(e) = observe_users(&self.parts, &[user.to_string()]) {
                log::warn!("[e2e] A contact wasn't observed: {e}");
            }
        }
        self.contacts_take();
        self.contacts.shown().verified.get(user).copied().unwrap_or(false)
    }

    fn safety_number_now(&self, user: &str) -> anyhow::Result<SafetyNumber> {
        let v = with_identities(&self.parts, || self.parts.core().handle(&json!({ "cmd": "safety_number", "user_id": user })))?;
        Ok(SafetyNumber { digits: v.get("digits").and_then(Value::as_str).unwrap_or_default().to_string(), qr: v.get("qr").and_then(Value::as_str).unwrap_or_default().to_string() })
    }

    /// The security number with a contact, observed as the API serves them first.
    pub fn safety_number(&mut self, user: &str) -> anyhow::Result<SafetyNumber> {
        if self.state().name() != "ready" {
            return Err(crate::e2e::core::CoreError::new("not_ready", "this device's encrypted conversations aren't ready").into());
        }
        if let Err(e) = observe_users(&self.parts, &[user.to_string()]) {
            log::warn!("[e2e] A contact wasn't observed before their security number: {e}");
        }
        self.contacts_take();
        self.safety_number_now(user)
    }

    /// The person marks the contact verified, having compared these digits: only while they're still the number the
    /// core holds. Whether they're verified now.
    pub fn verify_contact(&mut self, user: &str, digits: &str) -> anyhow::Result<bool> {
        if self.safety_number_now(user)?.digits != digits {
            return Ok(false);
        }
        let v = self.parts.core().handle(&json!({ "cmd": "verify_user", "user_id": user, "digits": digits }))?;
        let verified = v.get("verified").and_then(Value::as_bool).unwrap_or(false);
        self.contacts.verified_now(self.parts.store.as_ref(), user, verified);
        self.contacts_shown();
        if verified {
            self.released();
        }
        Ok(verified)
    }

    /// The changed keys of the conversation's people.
    pub fn key_changes_in(&mut self, id: &str) -> HashMap<String, KeyChange> {
        self.contacts_take();
        let changes = self.contacts.shown().changes;
        self.people(id).into_iter().filter_map(|u| changes.get(&u).map(|c| (u, c.clone()))).collect()
    }

    /// The person closes the notice of the contact's change they were shown.
    pub fn close_key_change(&mut self, user: &str, change: &str) {
        self.contacts.close(self.parts.store.as_ref(), user, change);
        self.contacts_shown();
    }

    /// The person's yes to sending, the changes they were shown known: what waited for it goes.
    pub fn confirm_key_changes(&mut self, shown: &[(String, String)]) {
        self.contacts.confirm(self.parts.store.as_ref(), shown);
        self.contacts_shown();
        self.released();
    }

    /// What waited for the person's yes goes: messages and edits, as at a READY.
    fn released(&mut self) {
        let _ = self.jobs.send(Box::new(|e: &mut Engine| {
            if e.state().name() == "ready" {
                e.resend_all();
            }
            e.shares_again();
        }));
        (self.out)(Out::Changed);
    }

    /// Whom the person verified, looked at again at the start: a change of theirs the record never took holds from the
    /// start.
    pub(super) fn observe_verified(&mut self) {
        let users = self.contacts.verified_users();
        if users.is_empty() {
            return;
        }
        if let Err(e) = observe_users(&self.parts, &users) {
            log::warn!("[e2e] The verified contacts weren't observed: {e}");
        }
        self.contacts_take();
    }

    pub(super) fn contacts_forget(&mut self) {
        self.contacts.forget(self.parts.store.as_ref());
        self.contacts_shown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e2e::store::MemoryStore;

    #[test]
    fn a_verified_contacts_changed_key_holds_until_the_yes_to_that_change() {
        let store = MemoryStore::default();
        let mut c = Contacts::new(&store, "me");
        assert!(c.observed(&store, "bob", &json!({ "state": "new", "verified": false })));
        assert!(c.observed(&store, "bob", &json!({ "state": "changed", "verified": false, "was_verified": true })));
        assert_eq!(c.holding(&["bob".into()]), vec!["bob".to_string()]);
        let change = c.shown().changes["bob"].change.clone();
        c.confirm(&store, &[("bob".into(), "another".into())]);
        assert_eq!(c.holding(&["bob".into()]).len(), 1);
        c.confirm(&store, &[("bob".into(), change.clone())]);
        assert!(c.holding(&["bob".into()]).is_empty());
        assert_eq!(changed_in(&c.shown().changes, &["bob".into()]), vec!["bob".to_string()]);
        c.close(&store, "bob", &change);
        assert!(c.shown().changes.is_empty());
        // The record keeps them for the next start.
        assert!(c.observed(&store, "carol", &json!({ "state": "changed", "verified": false })));
        assert!(Contacts::new(&store, "me").shown().changes.contains_key("carol"));
    }
}
