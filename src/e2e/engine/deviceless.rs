//! Members without a device (engine/deviceless.ts; decision 14): a member with no identity, none of whose listed devices
//! connected in 45 days, or none of whose devices is in the group (#537), can't read what's sent meanwhile. The core is
//! told who they are as the person opens the conversation, at each IDENTITY_UPDATE and once its group's members change,
//! notes for them what this device sends, and names them in apply's catch_up_due once they have a device again: this
//! device then hands them what it noted as a catch-up, its parts up, its key to each of their devices' inbox, and only
//! then confirmed (catch_up_delivered). One at a time for each member of each conversation. A try that failed waits: as
//! long as a 429 says (a day without a Retry-After), else a minute, then twice as long each time, up to an hour.
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::identity::{observe_users, with_identities};
use super::legacy::member_users;
use super::members::{Held, joined_users};
use super::{Engine, Parts};
use crate::e2e::api::{self, retry_after_ms, status_of};
use crate::e2e::core::CoreError;

const DAY_MS: u64 = 24 * 3600 * 1000;
const RETRY_MS: u64 = 60_000;
const RETRY_MOST_MS: u64 = 3_600_000;

/// Answers that say nothing of the package itself (a session's renewal, a full inbox, a rate limit, the server).
fn passing(status: u16) -> bool {
    [401, 408, 409, 429].contains(&status) || status >= 500
}

/// The conversation's members without a device, as the API serves their identities and as the group holds their
/// devices, told to the core: of those its group holds, all but this user.
pub fn without_devices(p: &Parts, conv: &Value, held: &Held) -> anyhow::Result<Vec<String>> {
    let members: Vec<String> = member_users(conv).into_iter().filter(|u| *u != p.user && held.members.contains(u)).collect();
    let mut active: HashMap<String, bool> = HashMap::new();
    for chunk in members.chunks(50) {
        for identity in api::identities(chunk)?.as_array().cloned().unwrap_or_default() {
            if let Some(u) = identity.get("user_id").and_then(Value::as_str) {
                active.insert(u.to_string(), identity.get("active").and_then(Value::as_bool).unwrap_or(false));
            }
        }
    }
    let joined = joined_users(held);
    let users: Vec<String> = members.into_iter().filter(|u| active.get(u) != Some(&true) || !joined.contains(u)).collect();
    p.core().handle(&json!({ "cmd": "without_devices", "conversation_id": conv.get("id"), "users": users }))?;
    Ok(users)
}

/// One member's catch-up in a conversation, from the apply that named them due to its confirmation.
#[derive(Clone, Debug, Default)]
struct CatchUp {
    /// The package made for them, which the core's host keeps until it's delivered or refused.
    made: Option<Value>,
    taken: bool,
    parts_up: usize,
    keys_sent: HashSet<String>,
    up: bool,
    tries: u32,
    /// Its wait's turn: a newer one calls it off.
    timer: Option<u64>,
}

/// The catch-ups due, by conversation and member.
#[derive(Default)]
pub struct CatchUps {
    due: HashMap<(String, String), CatchUp>,
    turns: u64,
}

impl Engine {
    /// apply named these members of the conversation due a catch-up: one goes for each that has none going.
    pub(super) fn catch_ups_due(&mut self, conversation: &str, users: Vec<String>) {
        for user in users {
            let key = (conversation.to_string(), user);
            if self.catch_ups.due.contains_key(&key) {
                continue;
            }
            self.catch_ups.due.insert(key.clone(), CatchUp::default());
            self.catch_up_soon(key);
        }
    }

    /// A conversation this device is no longer in: its catch-ups go, their packages with them.
    pub(super) fn catch_ups_forget(&mut self, conversation: &str) {
        let keys: Vec<(String, String)> = self.catch_ups.due.keys().filter(|(c, _)| c == conversation).cloned().collect();
        for key in keys {
            self.catch_up_done(&key);
        }
    }

    fn catch_up_soon(&self, key: (String, String)) {
        let _ = self.jobs.send(Box::new(move |e: &mut Engine| {
            if !e.stopped && e.catch_ups.due.contains_key(&key) {
                e.catch_up_step(&key);
            }
        }));
    }

    /// The package made (once), its upload, then its confirmation.
    fn catch_up_step(&mut self, key: &(String, String)) {
        let r = (|| -> anyhow::Result<bool> {
            let Some(mut c) = self.catch_ups.due.get(key).cloned() else { return Ok(false) };
            if !c.up {
                if c.made.is_none() {
                    c.made = make_catch_up(self, &key.0, &key.1)?;
                    if let Some(entry) = self.catch_ups.due.get_mut(key) {
                        entry.made = c.made.clone();
                    }
                }
                let Some(made) = c.made.clone() else { return Ok(false) };
                self.catch_up_upload(key, &made)?;
            }
            self.catch_up_confirm(key)?;
            Ok(true)
        })();
        match r {
            Ok(true) => {}
            Ok(false) => self.catch_up_done(key),
            Err(e) => self.catch_up_failed(key, e),
        }
    }

    /// The package, the parts not up yet, its keys, then its completion, as a share goes.
    fn catch_up_upload(&mut self, key: &(String, String), made: &Value) -> anyhow::Result<()> {
        let (conversation, user) = key;
        let share = made.get("share_id").and_then(Value::as_str).unwrap_or_default().to_string();
        let parts = made.get("parts").and_then(Value::as_u64).unwrap_or(0) as usize;
        let start = made.get("start").and_then(Value::as_i64).unwrap_or(0);
        // As Date.toISOString writes it, with its milliseconds.
        let starts_at = crate::i18n::iso_utc(start.div_euclid(1000)).replace(".000Z", &format!(".{:03}Z", start.rem_euclid(1000)));
        if !self.catch_ups.due.get(key).is_some_and(|c| c.taken) {
            api::put_share(conversation, &share, json!({ "to_user_id": user, "kind": "catch_up", "range": "", "starts_at": starts_at, "size": made.get("size"), "parts": parts }))?;
            if let Some(c) = self.catch_ups.due.get_mut(key) {
                c.taken = true;
            }
        }
        loop {
            let n = self.catch_ups.due.get(key).map(|c| c.parts_up).unwrap_or(parts);
            if n >= parts {
                break;
            }
            let part = self.parts.core().share_part(&share, n)?;
            let bytes = STANDARD.decode(part.as_bytes())?;
            api::put_share_part(conversation, &share, n, &bytes)?;
            if let Some(c) = self.catch_ups.due.get_mut(key) {
                c.parts_up = n + 1;
            }
        }
        for k in made.get("keys").and_then(Value::as_array).cloned().unwrap_or_default() {
            let device = k.get("device_id").and_then(Value::as_str).unwrap_or_default().to_string();
            if self.catch_ups.due.get(key).is_some_and(|c| c.keys_sent.contains(&device)) {
                continue;
            }
            if let Err(e) = api::send_to_device(&device, k.get("message").and_then(Value::as_str).unwrap_or_default()) {
                if !matches!(status_of(&e), Some(403) | Some(404)) {
                    return Err(e);
                }
            }
            if let Some(c) = self.catch_ups.due.get_mut(key) {
                c.keys_sent.insert(device);
            }
        }
        api::complete_share(conversation, &share)?;
        if let Some(c) = self.catch_ups.due.get_mut(key) {
            c.up = true;
        }
        Ok(())
    }

    /// The member observed again, so the core holds the list it was sealed to, then done.
    fn catch_up_confirm(&mut self, key: &(String, String)) -> anyhow::Result<()> {
        let (conversation, user) = key;
        let share = self.catch_ups.due.get(key).and_then(|c| c.made.as_ref()).and_then(|m| m.get("share_id")).cloned().unwrap_or(Value::Null);
        observe_users(&self.parts, std::slice::from_ref(user))?;
        if let Err(e) = self.parts.core().handle(&json!({ "cmd": "catch_up_delivered", "conversation_id": conversation, "user_id": user, "share_id": share })) {
            if e.code != "not_found" {
                return Err(e.into());
            }
        }
        self.catch_up_done(key);
        Ok(())
    }

    /// A try that failed waits for the next. The package goes when the API refused it, a 429 came before the API took
    /// it, or the host lost it.
    fn catch_up_failed(&mut self, key: &(String, String), err: anyhow::Error) {
        let Some(c) = self.catch_ups.due.get(key).cloned() else { return };
        let status = status_of(&err);
        let refused = status.is_some_and(|s| s != 0 && !passing(s));
        let lost = err.downcast_ref::<CoreError>().is_some_and(|e| e.code == "not_found") && c.made.is_some() && !c.up;
        if refused || lost || (status == Some(429) && !c.taken) {
            self.catch_up_let_go(key);
        }
        let asked = (status == Some(429)).then(|| retry_after_ms(&err).unwrap_or(DAY_MS));
        let wait = asked.unwrap_or_else(|| RETRY_MOST_MS.min(RETRY_MS.saturating_mul(1u64 << c.tries.min(10))));
        log::error!("[e2e] A catch-up waits for its next try: {err}");
        self.catch_ups.turns += 1;
        let turn = self.catch_ups.turns;
        if let Some(c) = self.catch_ups.due.get_mut(key) {
            c.tries += 1;
            c.timer = Some(turn);
        }
        let key = key.clone();
        self.later(Duration::from_millis(wait), Box::new(move |e: &mut Engine| {
            if e.catch_ups.due.get(&key).and_then(|c| c.timer) == Some(turn) {
                e.catch_up_soon(key);
            }
        }));
    }

    /// The package goes from the host, and the next try makes another, with what's noted then.
    fn catch_up_let_go(&mut self, key: &(String, String)) {
        let Some(c) = self.catch_ups.due.get_mut(key) else { return };
        let Some(made) = c.made.take() else { return };
        c.taken = false;
        c.parts_up = 0;
        c.up = false;
        c.keys_sent.clear();
        if let Some(share) = made.get("share_id").and_then(Value::as_str) {
            self.parts.core_mut().drop_share(share);
        }
    }

    fn catch_up_done(&mut self, key: &(String, String)) {
        self.catch_up_let_go(key);
        self.catch_ups.due.remove(key);
    }
}

/// What this device noted for the member in the conversation, made into a catch-up sealed to their listed devices as
/// the API serves them, the member observed first: none when there's nothing to hand them.
fn make_catch_up(e: &mut Engine, conversation: &str, user: &str) -> anyhow::Result<Option<Value>> {
    let identity = match api::identity(user) {
        Ok(i) => i,
        Err(err) if matches!(status_of(&err), Some(403) | Some(404)) => return Ok(None),
        Err(err) => return Err(err),
    };
    observe_users(&e.parts, &[user.to_string()])?;
    let devices = identity.get("certificates").cloned().unwrap_or(json!([]));
    let made = with_identities(&e.parts, || e.parts.core_mut().share(&json!({ "cmd": "catch_up", "conversation_id": conversation, "user_id": user, "devices": devices })));
    match made {
        Ok(m) => Ok(Some(m)),
        Err(err) if err.downcast_ref::<CoreError>().is_some_and(|c| c.code == "not_found" && c.extra.get("what").and_then(Value::as_str) == Some("catch_up")) => Ok(None),
        Err(err) => Err(err),
    }
}
