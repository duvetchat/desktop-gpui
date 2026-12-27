//! What this device sends to a conversation (engine/send.ts; «Enviar», «Qué se manda»): the person's messages, their
//! edits and their deletions. The core encrypts a message and keeps it as pending, its bytes with it, until `sent` binds
//! it to the API's ID: the same nonce gives the same bytes again, so one whose answer was lost goes again as it was,
//! and the API answers it with the message it posted. What waits in a conversation goes first, in the order it was
//! made; once one's bytes are of a group that moved, or no member can open them any more, the queue is read and it and
//! each one after it are encrypted again, in their order, under new nonces, each still known by the nonce the person
//! sent it with. What goes is made after the look at its group (R-C1). An edit and a deletion the core makes anew each
//! time: a message's go one after the other, each kept until its answer comes. Only the core keeps text: the record
//! keeps what goes with each message in the clear.
//!
//! The desktop app runs one page: whoever wrote what waits is always this one (the source's Writer `here`).
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::content::{pending_rows, shown_messages};
use super::identity::with_identities;
use super::inbox::AGAIN;
use super::{Engine, Out};
use crate::e2e::api::{self, body_of, retry_after_ms, status_of, update_required};
use crate::e2e::core::CoreError;
use crate::e2e::store::{PENDING_CHANGES, PENDING_SENDS};

/// The most users a message names: the API takes 20.
const MENTIONS_MOST: usize = 20;
/// A change without an answer goes again after 2 s, then twice as long each time, up to a minute apart.
const RETRY_MS: u64 = 2_000;
const RETRY_MOST_MS: u64 = 60_000;
/// The rows a conversation can have waiting (#510).
const WAITING_MOST: usize = 99;

/// A message as the person sends it: its nonce, its text (none for a sticker), and what goes with it in the clear.
#[derive(Clone, Debug, Default)]
pub struct Outgoing {
    pub conversation: String,
    pub nonce: String,
    pub text: Option<String>,
    /// What goes in the clear: message_reference, allowed_mentions, sticker_attachment_id or default_sticker_id.
    pub clear: Map<String, Value>,
    /// The person's files, sealed as the message is made.
    pub files: Vec<crate::e2e::files::OutgoingFile>,
    /// Whether it mentions nobody, whoever its text names: a copy of another message (a forward, #375), as the API's own
    /// forwards mention nobody.
    pub mentions_nobody: bool,
    /// Whether it goes only when the person asks (a forward's, whose dialog says how it went, #375): one that failed never
    /// goes by itself, with what waits in its conversation (send_asked).
    pub asked: bool,
    /// The person's Cancel while it's sent: set, it isn't sent any more, and an upload under way is given up.
    pub stop: Option<Arc<AtomicBool>>,
}

/// An edit or a deletion of the person's: its bytes, sent again as they are until an answer comes, while the group is
/// the one they were made for; made again once it moved.
#[derive(Clone, Debug)]
struct Change {
    conversation: String,
    message: String,
    /// "edit" or "delete".
    kind: &'static str,
    text: Option<String>,
    made: Option<Made>,
    remade: bool,
}

#[derive(Clone, Debug)]
struct Made {
    ciphertext: String,
    generation: i64,
    epoch: i64,
}

impl Made {
    fn of(v: &Value) -> Made {
        Made { ciphertext: v.get("ciphertext").and_then(Value::as_str).unwrap_or_default().to_string(), generation: v.get("generation").and_then(Value::as_i64).unwrap_or(0), epoch: v.get("epoch").and_then(Value::as_i64).unwrap_or(0) }
    }
}

#[derive(Default)]
struct Changes {
    list: Vec<Change>,
    tries: u32,
    paused: bool,
    timer: Option<u64>,
}

/// What's between the engine's turns for what's sent.
#[derive(Default)]
pub struct Sends {
    changes: HashMap<String, Changes>,
    /// Conversations whose messages wait for the pause to end, by the wait's turn.
    paused: HashMap<String, u64>,
    /// The person's messages made again that went, by the nonce they sent each with: its new nonce and the API's ID.
    went: HashMap<String, (String, String)>,
    /// This run's newest remake of each message, by the nonce the person sent it with.
    remakes: HashMap<String, String>,
    refused: HashSet<String>,
    turns: u64,
    /// The sealed bytes of each message's files, by the nonce the person sent it with, until it goes: in memory only,
    /// so a message whose files the app no longer has after a start can only go (FilesGone).
    sealed: HashMap<String, crate::e2e::files::SealedFiles>,
    /// The Cancel of the message being sent now, by the nonce the person sent it with.
    stop: Option<(String, Arc<AtomicBool>)>,
    /// The messages sent only when the person asks (Outgoing.asked) whose Try again is still theirs to press, by the nonce
    /// they sent each with. One that waits and isn't here, as after the app closed, is let go of.
    asking: HashSet<String>,
}

/// Whether a message that waits goes only when the person asks (Outgoing.asked).
fn asked_only(kept: &Value) -> bool {
    kept.get("asked").and_then(Value::as_bool) == Some(true)
}

/// Whether the API may have taken a message whose send ended in `e`: no word came on it, and it wasn't the pause's.
fn may_have_gone(e: &anyhow::Error) -> bool {
    unanswered(e) && paused(e).is_none()
}

/// Whom a message that waits tells they were mentioned: whom its text names, and nobody for a copy of another message.
fn mentioned(kept: &Value, text: Option<&str>) -> Vec<String> {
    if kept.get("mentions_nobody").and_then(Value::as_bool) == Some(true) {
        return vec![];
    }
    text.map(mentions_in).unwrap_or_default()
}

/// Whom a message's text names: each `<@id>` outside code, once, 20 at most.
pub fn mentions_in(text: &str) -> Vec<String> {
    let outside = strip(&strip(text, "```", "```"), "`", "`");
    let mut found: Vec<String> = Vec::new();
    let mut rest = outside.as_str();
    while let Some(at) = rest.find("<@") {
        rest = &rest[at + 2..];
        let id: String = rest.chars().take(36).collect();
        if rest[id.len()..].starts_with('>') && is_uuid(&id) && !found.contains(&id) {
            found.push(id);
        }
    }
    found.truncate(MENTIONS_MOST);
    found
}

/// The text without what's between `open` and `close` (its code blocks, then its inline code).
fn strip(text: &str, open: &str, close: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(open) {
        let after = &rest[start + open.len()..];
        // Inline code holds at least one character and no newline-free limit; a block holds anything.
        let Some(end) = after.find(close).filter(|e| open.len() == 3 || *e > 0) else { break };
        out.push_str(&rest[..start]);
        rest = &after[end + close.len()..];
    }
    out.push_str(rest);
    out
}

fn is_uuid(s: &str) -> bool {
    s.len() == 36 && s.char_indices().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_digit() || ('a'..='f').contains(&c) })
}

fn core_err<'a>(e: &'a anyhow::Error) -> Option<&'a CoreError> {
    e.downcast_ref::<CoreError>()
}

/// No word on the message itself: a lost connection, a session's renewal, a rate limit, the server, the pause; and of
/// the core's errors, those a later try may get past.
fn unanswered(e: &anyhow::Error) -> bool {
    if let Some(c) = core_err(e) {
        return AGAIN.contains(&c.code.as_str());
    }
    matches!(status_of(e), None | Some(0) | Some(401) | Some(408) | Some(429)) || status_of(e).is_some_and(|s| s >= 500)
}

/// The core's word that no member could open the message's bytes any more.
fn stale_bytes(e: &anyhow::Error) -> bool {
    core_err(e).is_some_and(|c| c.code == "rule_violation" && c.extra.get("rule").and_then(Value::as_str) == Some("stale_message"))
}

/// A message held for the person's yes (a verified contact's key changed), or while its group holds others.
fn held(e: &anyhow::Error) -> bool {
    core_err(e).is_some_and(|c| ["key_changed", "other_members", "other_tab"].contains(&c.code.as_str()))
}

/// The API's 409: the bytes are of another generation of the group, or too many epochs behind it.
fn stale_answer(e: &anyhow::Error) -> bool {
    status_of(e) == Some(409) && body_of(e).and_then(|b| b.get("error").and_then(Value::as_str).map(str::to_string)).as_deref() == Some("stale message")
}

/// The pause's 503, with what its Retry-After asks (60 s without one).
pub(crate) fn paused(e: &anyhow::Error) -> Option<u64> {
    (status_of(e) == Some(503)).then(|| retry_after_ms(e).unwrap_or(60_000))
}

fn others_held() -> anyhow::Error {
    CoreError::new("other_members", "this conversation's group holds people the conversation doesn't show").into()
}

/// What waits for the person's yes: a verified contact's changed key (decision 25), naming whom.
fn keys_changed(users: &[String]) -> anyhow::Error {
    let mut e = CoreError::new("key_changed", "a verified contact's key changed: the person says whether to send");
    e.extra = json!({ "users": users });
    e.into()
}

fn made_before() -> anyhow::Error {
    let mut e = CoreError::new("rule_violation", "the message's bytes are of a group that moved since");
    e.extra = json!({ "rule": "stale_message" });
    e.into()
}

fn nonce_of(row: &Value) -> Option<String> {
    row.get("nonce").and_then(Value::as_str).filter(|n| !n.is_empty()).map(str::to_string)
}

fn change_key(conversation: &str, message: &str) -> String {
    format!("{conversation}:{message}")
}

/// What delivery came to.
enum Delivered {
    /// It no longer waits (a Dismiss let it go, or the queue brought its copy back).
    Gone,
    Sent(Value),
}

impl Engine {
    /// What the record keeps by each nonce: what goes with the message in the clear, `first` (the nonce the person sent
    /// it with, once made again) and `place`.
    fn send_record(&self) -> Map<String, Value> {
        self.parts.store.read(PENDING_SENDS).and_then(|v| v.as_object().cloned()).unwrap_or_default().into_iter().filter(|(_, k)| k.get("conversation_id").and_then(Value::as_str).is_some()).collect()
    }

    fn first_of(record: &Map<String, Value>, nonce: &str) -> String {
        record.get(nonce).and_then(|k| k.get("first")).and_then(Value::as_str).unwrap_or(nonce).to_string()
    }

    /// A message kept by its nonce, in its place: a new one after every message that waits.
    fn keep_send(&self, nonce: &str, mut kept: Value) {
        let mut record = self.send_record();
        if kept.get("place").and_then(Value::as_i64).is_none() {
            let place = 1 + record.values().filter_map(|k| k.get("place").and_then(Value::as_i64)).max().unwrap_or(0);
            kept["place"] = json!(place);
        }
        kept["here"] = json!(true);
        record.insert(nonce.to_string(), kept);
        self.parts.store.write(PENDING_SENDS, Value::Object(record));
    }

    fn forget_send(&self, nonce: &str) {
        let mut record = self.send_record();
        record.remove(nonce);
        self.parts.store.write(PENDING_SENDS, if record.is_empty() { Value::Null } else { Value::Object(record) });
    }

    /// What waits in the conversation: one row per message, the newest of its rows, in the person's order; and the older
    /// rows of messages a newer row carries, which go unsent.
    fn waiting(&self, id: &str) -> anyhow::Result<(Vec<Value>, Vec<Value>)> {
        let record = self.send_record();
        let all = pending_rows(&self.parts, id)?;
        let mut newest: Vec<(String, Value)> = Vec::new();
        for (at, row) in all.iter().enumerate() {
            let key = nonce_of(row).map(|n| Self::first_of(&record, &n)).unwrap_or_else(|| format!("#{at}"));
            if let Some(slot) = newest.iter_mut().find(|(k, _)| *k == key) {
                slot.1 = row.clone();
            } else {
                newest.push((key, row.clone()));
            }
        }
        let place = |row: &Value| nonce_of(row).and_then(|n| record.get(&n).and_then(|k| k.get("place")).and_then(Value::as_i64)).unwrap_or(0);
        let mut rows: Vec<Value> = newest.into_iter().map(|(_, r)| r).collect();
        rows.sort_by_key(place);
        let older = all.into_iter().filter(|r| !rows.contains(r)).collect();
        Ok((rows, older))
    }

    /// A message the person dismissed, or made again: the core lets it go, and the record what went with it.
    fn drop_send(&self, nonce: &str) -> anyhow::Result<()> {
        if let Err(e) = self.parts.core().handle(&json!({ "cmd": "discard", "nonce": nonce })) {
            if e.code != "not_found" {
                return Err(e.into());
            }
        }
        self.forget_send(nonce);
        Ok(())
    }

    /// The person's messages the core bound to the API's IDs, by nonce, as its newest page shows them.
    fn bound(&self, id: &str) -> anyhow::Result<HashMap<String, String>> {
        let r = self.parts.core().handle(&json!({ "cmd": "messages", "conversation_id": id, "limit": 100 }))?;
        Ok(r.get("messages").and_then(Value::as_array).cloned().unwrap_or_default().iter().filter_map(|m| Some((nonce_of(m)?, m.get("message_id")?.as_str()?.to_string()))).collect())
    }

    /// What the record keeps of the conversation's messages that no longer wait goes. One whose copy the queue brought
    /// back went: a Retry or a Dismiss of it says so.
    fn prune(&mut self, id: &str, rows: &[Value]) -> anyhow::Result<()> {
        let waiting: HashSet<String> = rows.iter().filter_map(nonce_of).collect();
        let gone: Vec<(String, Value)> = self.send_record().into_iter().filter(|(n, k)| k.get("conversation_id").and_then(Value::as_str) == Some(id) && !waiting.contains(n)).collect();
        if gone.is_empty() {
            return Ok(());
        }
        let bound = self.bound(id)?;
        for (nonce, kept) in gone {
            let first = kept.get("first").and_then(Value::as_str).unwrap_or(&nonce).to_string();
            if let Some(message) = bound.get(&nonce) {
                self.sends.went.insert(first.clone(), (nonce.clone(), message.clone()));
            }
            self.forget_send(&nonce);
            self.sends.refused.remove(&first);
        }
        Ok(())
    }

    fn nonce_now(&self, rows: &[Value], first: &str) -> Option<String> {
        let record = self.send_record();
        rows.iter().filter_map(nonce_of).find(|n| n == first || Self::first_of(&record, n) == first)
    }

    /// The person's message, sent after what waits in its conversation: the API's message, or none when it was sent
    /// already. What fails leaves it waiting, for the person's Retry or Dismiss; a new one is refused once 99 wait.
    pub fn send_message(&mut self, out: Outgoing) -> anyhow::Result<Option<Value>> {
        let id = out.conversation.clone();
        let nonce = out.nonce.clone();
        self.conversation_current(&id)?;
        let (rows, older) = self.waiting(&id)?;
        self.prune(&id, &[rows.clone(), older.clone()].concat())?;
        let went = if self.nonce_now(&rows, &nonce).is_some() {
            None
        } else if let Some((_, message)) = self.sends.went.remove(&nonce) {
            Some(Some(message))
        } else if self.sends.remakes.contains_key(&nonce) {
            Some(None)
        } else {
            if rows.len() + older.len() >= WAITING_MOST {
                return Err(CoreError::new("too_many_waiting", &format!("{WAITING_MOST} messages wait to be sent in this conversation")).into());
            }
            let mut kept = Value::Object(out.clear.clone());
            kept["conversation_id"] = json!(id);
            if out.mentions_nobody {
                kept["mentions_nobody"] = json!(true);
            }
            if out.asked {
                kept["asked"] = json!(true);
            }
            self.keep_send(&nonce, kept);
            // Its files sealed, each under a key of its own, before the message is made of what they are.
            let files = if out.files.is_empty() { None } else { Some(crate::e2e::files::SealedFiles::of(&self.parts.core(), &out.files)?) };
            let attachments = files.as_ref().map(|f| f.attachments.clone()).unwrap_or_default();
            if let Some(files) = files {
                self.sends.sealed.insert(nonce.clone(), files);
            }
            match self.encrypt(&id, &nonce, out.text.as_deref(), &attachments) {
                Ok(_) => None,
                // Its copy came back from the queue: it went.
                Err(e) if core_err(&e).is_some_and(|c| c.code == "exists") => {
                    self.forget_send(&nonce);
                    Some(None)
                }
                Err(e) => return Err(e),
            }
        };
        if let Some(went) = went {
            return Ok(went.and_then(|m| api::message(&id, &m).ok()));
        }
        self.sends.refused.remove(&nonce);
        self.sends.stop = out.stop.map(|stop| (nonce.clone(), stop));
        let sent = self.flush(&id, Some(&nonce));
        self.sends.stop = None;
        sent
    }

    /// A message that goes only when the person asks (#375): the API's message, or none when it went already. What fails
    /// doesn't wait to go by itself: it's let go of in this same turn, so nothing sends it after its dialog said it failed,
    /// and Try again makes it anew under its nonce. But one that may have reached the API with its answer lost keeps its
    /// bytes until the conversation's queue can be read: Try again sends those, which the API posts once.
    pub fn send_asked(&mut self, out: Outgoing) -> anyhow::Result<Option<Value>> {
        if out.stop.as_ref().is_some_and(|stop| stop.load(Ordering::SeqCst)) {
            // Cancelled while it waited for its turn: nothing of it is made.
            anyhow::bail!("the person cancelled the message");
        }
        let (id, nonce) = (out.conversation.clone(), out.nonce.clone());
        self.sends.asking.insert(nonce.clone());
        let e = match self.send_message(Outgoing { asked: true, ..out }) {
            Ok(message) => {
                self.sends.asking.remove(&nonce);
                return Ok(message);
            }
            Err(e) => e,
        };
        match self.settle_send(&id, &nonce, may_have_gone(&e)) {
            // It went, its answer lost.
            Ok(Some(_)) => Ok(None),
            Ok(None) => Err(e),
            Err(unread) => {
                log::warn!("[e2e] Whether a message went isn't known yet: {unread}");
                Err(e)
            }
        }
    }

    /// The person is done with a message that goes only when they ask, by the nonce they sent it with: whether it went after
    /// all. One not known to have gone or not (the queue can't be read) is settled at the next READY, or the next start.
    pub fn let_go(&mut self, id: &str, nonce: &str) -> anyhow::Result<bool> {
        self.sends.asking.remove(nonce);
        Ok(self.settle_send(id, nonce, true)?.is_some())
    }

    /// What became of a message whose send failed: the API's ID of it when it went, else none, and it's dropped. The queue
    /// is read first; when it can't be, one that `may_have_gone` stays as it is, and this fails.
    fn settle_send(&mut self, id: &str, nonce: &str, may_have_gone: bool) -> anyhow::Result<Option<String>> {
        let record = self.send_record();
        let waits = record.keys().any(|n| n == nonce || Self::first_of(&record, n) == nonce);
        if waits {
            if let Err(e) = self.sync(id, true) {
                if may_have_gone {
                    return Err(e);
                }
            }
        }
        let went = self.discard_message(id, nonce, false)?;
        self.sends.asking.remove(nonce);
        Ok(went)
    }

    /// What waits in the conversation, in its order, each by the nonce the person sent it with and its clear parts: the
    /// conversation's own, whose Retry and Dismiss it shows (none that goes only when asked).
    pub fn pending_messages(&self, id: &str) -> anyhow::Result<Vec<Value>> {
        let record = self.send_record();
        Ok(self
            .waiting(id)?
            .0
            .into_iter()
            .filter(|row| !nonce_of(row).and_then(|n| record.get(&n)).is_some_and(asked_only))
            .map(|mut row| {
                if let Some(n) = nonce_of(&row) {
                    if let Some(kept) = record.get(&n).and_then(Value::as_object) {
                        for (k, v) in kept {
                            if !["first", "place", "drawn", "here", "conversation_id"].contains(&k.as_str()) {
                                row[k] = v.clone();
                            }
                        }
                    }
                    row["nonce"] = json!(Self::first_of(&record, &n));
                }
                row
            })
            .collect())
    }

    /// The gateway's copy of a message of the conversation: one of the person's made again carries its new nonce, which
    /// no view knows. It's the message they sent under the first.
    pub(super) fn sends_heard(&mut self, message: &Value) {
        let Some(nonce) = message.get("nonce").and_then(Value::as_str) else { return };
        let record = self.send_record();
        let Some(kept) = record.get(nonce) else { return };
        let Some(first) = kept.get("first").and_then(Value::as_str) else { return };
        if kept.get("conversation_id") != message.get("conversation_id") || message.get("author_id").and_then(Value::as_str) != Some(self.parts.user.as_str()) {
            return;
        }
        let id = message.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        self.sends.went.insert(first.to_string(), (nonce.to_string(), id));
        let conversation = kept.get("conversation_id").and_then(Value::as_str).unwrap_or_default().to_string();
        (self.out)(Out::Sent { conversation, nonce: first.to_string(), message: message.clone() });
    }

    /// The person's Dismiss, by the nonce they sent the message with. The conversation's queue is read first: a message
    /// it settles went, and stays, and this gives the API's ID of it. One the API never took goes: none.
    pub fn discard_message(&mut self, id: &str, first: &str, read: bool) -> anyhow::Result<Option<String>> {
        if read {
            if let Err(e) = self.sync(id, true) {
                log::warn!("[e2e] A conversation's queue wasn't read before a Dismiss: {e}");
            }
        }
        let (rows, older) = self.waiting(id)?;
        let record = self.send_record();
        let its: Vec<String> = rows.iter().chain(older.iter()).filter_map(nonce_of).filter(|n| n == first || Self::first_of(&record, n) == first).collect();
        for n in &its {
            self.drop_send(n)?;
        }
        self.prune(id, &[rows, older].concat())?;
        self.sends.refused.remove(first);
        self.sends.remakes.remove(first);
        self.sends.sealed.remove(first);
        let went = self.sends.went.remove(first);
        Ok(if its.is_empty() { went.map(|(_, m)| m) } else { None })
    }

    /// At the start and at each READY, the queues applied: what waits, in each conversation, and the changes.
    pub(super) fn resend_all(&mut self) {
        let record = self.send_record();
        for (nonce, kept) in record.iter().filter(|(_, kept)| asked_only(kept)) {
            let (first, id) = (Self::first_of(&record, nonce), kept.get("conversation_id").and_then(Value::as_str).unwrap_or_default());
            if !self.sends.asking.contains(&first) {
                if let Err(e) = self.settle_send(id, &first, true) {
                    log::warn!("[e2e] Whether a message went isn't known yet: {e}");
                }
            }
        }
        let conversations: HashSet<String> = self.send_record().values().filter_map(|k| k.get("conversation_id").and_then(Value::as_str).map(str::to_string)).collect();
        for id in conversations {
            if !self.sends.paused.contains_key(&id) {
                if let Err(e) = self.flush(&id, None) {
                    log::error!("[e2e] What waits to be sent waits again: {e}");
                }
            }
        }
        for (key, kept) in self.kept_changes() {
            if !self.sends.changes.contains_key(&key) {
                if let Err(e) = self.remake_change(&key, &kept) {
                    log::error!("[e2e] What waits to be sent waits again: {e}");
                }
            }
        }
        let keys: Vec<String> = self.sends.changes.iter().filter(|(_, c)| !c.paused).map(|(k, _)| k.clone()).collect();
        for key in keys {
            if let Err(e) = self.drain(&key) {
                log::error!("[e2e] What waits to be sent waits again: {e}");
            }
        }
    }

    /// An edit (with its text) or a deletion (none) of the user's message: made by the core, which shows it here at
    /// once, kept, and sent once the message's changes before it are answered.
    pub fn change_message(&mut self, id: &str, message: &str, text: Option<String>) -> anyhow::Result<()> {
        self.conversation_current(id)?;
        if self.holds_others(id)? {
            return Err(others_held());
        }
        let kind = if text.is_none() { "delete" } else { "edit" };
        let mut change = Change { conversation: id.to_string(), message: message.to_string(), kind, text, made: None, remade: false };
        change.made = Some(self.make_change(&change)?);
        let key = change_key(id, message);
        self.keep_change(&key, &change);
        (self.out)(Out::Messages { conversation: id.to_string(), ids: Some(vec![message.to_string()]), through: None, deleted: vec![] });
        let changes = self.sends.changes.entry(key.clone()).or_default();
        changes.list.push(change);
        if changes.list.len() == 1 {
            let _ = self.jobs.send(Box::new(move |e: &mut Engine| {
                if let Err(err) = e.drain(&key) {
                    log::error!("[e2e] A change of the person's message goes again later: {err}");
                }
            }));
        }
        Ok(())
    }

    /// The conversation's group was let go (#553): the bytes kept for its changes are of it. Each change's next try
    /// makes its own.
    pub(super) fn sends_forgot(&mut self, id: &str) {
        for changes in self.sends.changes.values_mut() {
            for change in changes.list.iter_mut().filter(|c| c.conversation == id) {
                change.made = None;
            }
        }
    }

    /// What waits in the conversation, in its order (`wanted`: the nonce the person sent theirs with, whose message this
    /// gives). An older one the API refused stays; one without an answer stops them all. Once one's bytes no member can
    /// open any more, it and each one after it are made again.
    fn flush(&mut self, id: &str, wanted: Option<&str>) -> anyhow::Result<Option<Value>> {
        let (rows, older) = self.waiting(id)?;
        for row in &older {
            if let Some(n) = nonce_of(row) {
                self.drop_send(&n)?;
            }
        }
        self.prune(id, &rows)?;
        let mut rows = rows;
        let mut message = None;
        let mut remade = false;
        let mut at = 0;
        while at < rows.len() {
            let row = rows[at].clone();
            at += 1;
            let Some(nonce) = nonce_of(&row) else { continue };
            let record = self.send_record();
            let kept = record.get(&nonce).cloned();
            let first = Self::first_of(&record, &nonce);
            let text = row.get("text").and_then(Value::as_str).map(str::to_string);
            let mine = Some(first.as_str()) == wanted;
            if !mine && kept.is_none() && text.is_none() {
                continue;
            }
            if !mine && (self.sends.refused.contains(&first) || kept.as_ref().is_some_and(asked_only)) {
                continue;
            }
            match self.deliver(id, &row, kept.unwrap_or_else(|| json!({ "conversation_id": id }))) {
                Ok(Delivered::Sent(m)) => {
                    if mine {
                        message = Some(m);
                    }
                }
                Ok(Delivered::Gone) => {}
                Err(e) => {
                    if stale_bytes(&e) || stale_answer(&e) {
                        if remade {
                            if message.is_some() {
                                return Ok(message);
                            }
                            return Err(e);
                        }
                        // The queue first: the core learns the epochs the API is at, and binds the copy of one the API
                        // took after all.
                        self.sync(id, true)?;
                        let now: HashSet<String> = self.waiting(id)?.0.iter().filter_map(nonce_of).collect();
                        let tail: Vec<Value> = rows[at - 1..].iter().filter(|r| nonce_of(r).is_some_and(|n| now.contains(&n))).cloned().collect();
                        let made = self.again(id, &tail)?;
                        rows.truncate(at - 1);
                        rows.extend(made);
                        at -= 1;
                        remade = true;
                        continue;
                    }
                    let passing = update_required(&e).is_some() || unanswered(&e) || held(&e);
                    if mine {
                        return Err(e);
                    }
                    if passing {
                        if message.is_some() {
                            return Ok(message);
                        }
                        return Err(e);
                    }
                    log::warn!("[e2e] A message that waits was refused: it stays, to send again or dismiss. {e}");
                }
            }
        }
        Ok(message)
    }

    /// One message that waits: its bytes (the same as before, or new ones) and `sent` once the API took it.
    fn deliver(&mut self, id: &str, row: &Value, kept: Value) -> anyhow::Result<Delivered> {
        let nonce = nonce_of(row).unwrap_or_default();
        let text = row.get("text").and_then(Value::as_str).map(str::to_string);
        let attachments: Vec<Value> = row.get("attachments").and_then(Value::as_array).cloned().unwrap_or_default();
        if !pending_rows(&self.parts, id)?.iter().any(|r| nonce_of(r).as_deref() == Some(nonce.as_str())) {
            return Ok(Delivered::Gone);
        }
        // The look, before its bytes (R-C1).
        // One that holds someone the conversation doesn't show waits, for the person's yes first where a changed key
        // asks it.
        if self.holds_others(id)? {
            let holding = self.holding_here(id);
            return Err(if holding.is_empty() { others_held() } else { keys_changed(&holding) });
        }
        let made = self.encrypt(id, &nonce, text.as_deref(), &attachments)?;
        if self.epoch_of(id)? != Some((made.generation, made.epoch)) {
            return Err(made_before());
        }
        // Whom it reaches whose changed key waits for the person's yes, known by now (its encrypt may have just
        // observed them).
        let holding = self.holding_here(id);
        if holding.is_empty() && self.differs(id)? {
            return Err(others_held());
        }
        // A verified contact's changed key: it waits for the person's yes, its bytes kept (decision 25).
        if !holding.is_empty() {
            return Err(keys_changed(&holding));
        }
        let mut sent = json!({ "ciphertext": made.ciphertext, "nonce": nonce });
        let mentions = mentioned(&kept, text.as_deref());
        if !mentions.is_empty() {
            sent["mentions"] = json!(mentions);
        }
        // Its sticker in the clear too, a Space's or a default one, as the record keeps it.
        for k in ["message_reference", "allowed_mentions", "sticker_attachment_id", "default_sticker_id"] {
            if let Some(v) = kept.get(k).filter(|v| !v.is_null()) {
                sent[k] = v.clone();
            }
        }
        // Its files' sealed bytes, as this run sealed them: a message with files this run doesn't have can only go.
        let first_nonce = kept.get("first").and_then(Value::as_str).unwrap_or(&nonce).to_string();
        let mut blobs = vec![];
        if !attachments.is_empty() {
            let Some(files) = self.sends.sealed.get(&first_nonce).or_else(|| self.sends.sealed.get(&nonce)) else {
                return Err(CoreError::new("files_gone", "this message's files aren't on this device any more").into());
            };
            sent["attachment_ids"] = json!(files.ids);
            blobs = files.blobs.clone();
        }
        let stop = self.sends.stop.as_ref().filter(|(n, _)| *n == first_nonce).map(|(_, stop)| stop.clone()).unwrap_or_default();
        if stop.load(Ordering::SeqCst) {
            return Err(anyhow::anyhow!("the person cancelled the message"));
        }
        let message = match api::send_message(id, &sent, blobs, &stop) {
            Ok(m) => m,
            Err(e) => {
                if let Some(ms) = paused(&e) {
                    self.after_pause(id, ms);
                }
                return Err(e);
            }
        };
        let mut cmd = json!({ "cmd": "sent", "conversation_id": id, "nonce": nonce, "message_id": message.get("id"), "seq": message.get("seq") });
        if let Some(reply) = kept.pointer("/message_reference/message_id") {
            cmd["reply_to"] = reply.clone();
        }
        if let Err(e) = self.parts.core().handle(&cmd) {
            if e.code != "not_found" {
                return Err(e.into());
            }
        }
        let first = kept.get("first").and_then(Value::as_str).unwrap_or(&nonce).to_string();
        self.sends.sealed.remove(&first);
        self.sends.sealed.remove(&nonce);
        self.forget_send(&nonce);
        self.sends.refused.remove(&first);
        let message_id = message.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        if kept.get("first").is_some() {
            self.sends.went.insert(first.clone(), (nonce.clone(), message_id.clone()));
        }
        (self.out)(Out::Messages { conversation: id.to_string(), ids: Some(vec![message_id]), through: None, deleted: vec![] });
        (self.out)(Out::Sent { conversation: id.to_string(), nonce: first, message: message.clone() });
        Ok(Delivered::Sent(message))
    }

    /// Messages no member could open any more: each encrypted again under a new nonce, in their order, then its old row
    /// dropped. Each keeps the nonce the person sent it with, and its place.
    fn again(&mut self, id: &str, rows: &[Value]) -> anyhow::Result<Vec<Value>> {
        let mut made = Vec::new();
        for row in rows {
            let record = self.send_record();
            let Some(old) = nonce_of(row) else {
                made.push(row.clone());
                continue;
            };
            let kept = record.get(&old).cloned();
            let text = row.get("text").and_then(Value::as_str).map(str::to_string);
            if kept.is_none() && text.is_none() {
                made.push(row.clone());
                continue;
            }
            let nonce = uuid_v4();
            let first = Self::first_of(&record, &old);
            let mut next = kept.unwrap_or_else(|| json!({ "conversation_id": id }));
            next["first"] = json!(first);
            self.keep_send(&nonce, next);
            let attachments: Vec<Value> = row.get("attachments").and_then(Value::as_array).cloned().unwrap_or_default();
            if let Err(e) = self.encrypt(id, &nonce, text.as_deref(), &attachments) {
                self.forget_send(&nonce);
                return Err(e);
            }
            self.sends.remakes.insert(first, nonce.clone());
            self.drop_send(&old)?;
            let mut r = row.clone();
            r["nonce"] = json!(nonce);
            made.push(r);
        }
        Ok(made)
    }

    /// The core's encrypt: the message kept as pending, or, for a nonce it has, its bytes again. What keeps this device
    /// from sending there is dealt with once.
    fn encrypt(&mut self, id: &str, nonce: &str, text: Option<&str>, attachments: &[Value]) -> anyhow::Result<Made> {
        let mut envelope = Map::new();
        if let Some(t) = text.filter(|t| !t.is_empty()) {
            envelope.insert("text".into(), json!(t));
        }
        if !attachments.is_empty() {
            envelope.insert("attachments".into(), json!(attachments));
        }
        let cmd = json!({ "cmd": "encrypt", "conversation_id": id, "nonce": nonce, "envelope": envelope });
        let run = |e: &Engine| with_identities(&e.parts, || e.parts.core().handle(&cmd));
        match run(self) {
            Ok(v) => Ok(Made::of(&v)),
            Err(err) => {
                let Some(c) = core_err(&err) else { return Err(err) };
                match c.code.as_str() {
                    "pending_proposals" => self.commit_due(id)?,
                    "pending_commit" => self.settle_commit(id)?,
                    "not_found" if c.extra.get("what").and_then(Value::as_str) == Some("group") => self.conversation_current(id)?,
                    _ => return Err(err),
                }
                Ok(Made::of(&run(self)?))
            }
        }
    }

    /// The messages of a conversation the pause held, sent once it ends.
    fn after_pause(&mut self, id: &str, ms: u64) {
        if self.sends.paused.contains_key(id) {
            return;
        }
        self.sends.turns += 1;
        let turn = self.sends.turns;
        self.sends.paused.insert(id.to_string(), turn);
        let id = id.to_string();
        self.later(Duration::from_millis(ms), Box::new(move |e: &mut Engine| {
            if e.sends.paused.get(&id) != Some(&turn) {
                return;
            }
            e.sends.paused.remove(&id);
            if let Err(err) = e.flush(&id, None) {
                log::error!("[e2e] What waited for the pause's end waits again: {err}");
            }
        }));
    }

    fn make_change(&self, change: &Change) -> anyhow::Result<Made> {
        let mut cmd = json!({ "cmd": change.kind, "conversation_id": change.conversation, "message_id": change.message });
        if let Some(t) = &change.text {
            cmd["text"] = json!(t);
        }
        Ok(Made::of(&with_identities(&self.parts, || self.parts.core().handle(&cmd))?))
    }

    /// A change the record kept from an earlier start, made again: a deletion as it was, an edit from the row's text.
    fn remake_change(&mut self, key: &str, kept: &Value) -> anyhow::Result<()> {
        let id = kept.get("conversation_id").and_then(Value::as_str).unwrap_or_default().to_string();
        let message = kept.get("message_id").and_then(Value::as_str).unwrap_or_default().to_string();
        let kind = if kept.get("kind").and_then(Value::as_str) == Some("delete") { "delete" } else { "edit" };
        let mut text = None;
        if kind == "edit" {
            let rows = shown_messages(&self.parts, &id, std::slice::from_ref(&message))?;
            match rows.first().filter(|r| r.get("status").and_then(Value::as_str) == Some("ok")) {
                Some(r) => text = Some(r.get("text").and_then(Value::as_str).unwrap_or_default().to_string()),
                None => {
                    self.forget_change(key);
                    return Ok(());
                }
            }
        }
        let mut change = Change { conversation: id.clone(), message, kind, text, made: None, remade: false };
        match self.holds_others(&id) {
            Ok(false) => match self.make_change(&change) {
                Ok(m) => change.made = Some(m),
                Err(e) => {
                    if core_err(&e).is_some_and(|c| c.code == "not_found") {
                        if core_err(&e).and_then(|c| c.extra.get("what")).and_then(Value::as_str) == Some("message") {
                            self.forget_change(key);
                        }
                        return Ok(());
                    }
                    return Err(e);
                }
            },
            Ok(true) => {}
            Err(e) => {
                if core_err(&e).is_some_and(|c| c.code == "not_found") {
                    return Ok(());
                }
                return Err(e);
            }
        }
        self.sends.changes.entry(key.to_string()).or_default().list.push(change);
        Ok(())
    }

    /// A message's changes, one after the other, each once the one before it is answered.
    fn drain(&mut self, key: &str) -> anyhow::Result<()> {
        if !self.sends.changes.contains_key(key) {
            return Ok(());
        }
        if let Some(c) = self.sends.changes.get_mut(key) {
            c.timer = None;
            c.paused = false;
        }
        while let Some(change) = self.sends.changes.get(key).and_then(|c| c.list.first().cloned()) {
            let wait = match self.send_change(key, change) {
                Ok(w) => w,
                Err(e) => {
                    if update_required(&e).is_some() {
                        return Err(e);
                    }
                    log::warn!("[e2e] A change of the person's message goes again later: {e}");
                    Some(self.backoff(key))
                }
            };
            if let Some(ms) = wait {
                self.change_later(key, ms);
                return Ok(());
            }
            if let Some(c) = self.sends.changes.get_mut(key) {
                c.list.remove(0);
                c.tries = 0;
            }
        }
        self.sends.changes.remove(key);
        self.forget_change(key);
        Ok(())
    }

    /// An edit's or a deletion's request: none once answered, else how long to wait before it goes again.
    fn send_change(&mut self, key: &str, mut change: Change) -> anyhow::Result<Option<u64>> {
        let id = change.conversation.clone();
        // An edit is new text: while a verified contact's changed key waits for the person's yes it waits, and the yes
        // sends it; a deletion carries no text.
        if (change.kind == "edit" && !self.holding_here(&id).is_empty()) || self.holds_others(&id)? {
            return Ok(Some(self.backoff(key)));
        }
        let fresh = match &change.made {
            Some(m) => self.epoch_of(&id)? != Some((m.generation, m.epoch)),
            None => true,
        };
        if fresh {
            match self.make_change(&change) {
                Ok(m) => change.made = Some(m),
                Err(e) if core_err(&e).is_some_and(|c| c.code == "not_found" && c.extra.get("what").and_then(Value::as_str) == Some("message")) => return Ok(None),
                Err(e) => return Err(e),
            }
            if let Some(c) = self.sends.changes.get_mut(key).and_then(|c| c.list.first_mut()) {
                c.made = change.made.clone();
            }
        }
        if self.differs(&id)? {
            return Ok(Some(self.backoff(key)));
        }
        let made = change.made.clone().unwrap_or(Made { ciphertext: String::new(), generation: 0, epoch: 0 });
        let answer = if change.kind == "edit" { api::edit_message(&id, &change.message, &made.ciphertext) } else { api::delete_message(&id, &change.message, &made.ciphertext) };
        let entry = match answer {
            Ok(a) => a.get("entry").cloned(),
            Err(e) => {
                if update_required(&e).is_some() {
                    return Err(e);
                }
                if let Some(ms) = paused(&e) {
                    if let Some(c) = self.sends.changes.get_mut(key) {
                        c.paused = true;
                    }
                    return Ok(Some(ms));
                }
                if unanswered(&e) {
                    return Ok(Some(self.backoff(key)));
                }
                if stale_answer(&e) && !change.remade {
                    self.sync(&id, true)?;
                    change.made = None;
                    change.remade = true;
                    if let Some(c) = self.sends.changes.get_mut(key).and_then(|c| c.list.first_mut()) {
                        c.made = None;
                        c.remade = true;
                    }
                    return self.send_change(key, change);
                }
                if change.kind == "delete" && status_of(&e) == Some(404) {
                    return Ok(None);
                }
                log::warn!("[e2e] The API refused a change of the person's message: {e}");
                (self.out)(Out::ChangeRefused { conversation: id.clone(), message: change.message.clone(), kind: change.kind });
                return Ok(None);
            }
        };
        (self.out)(Out::Messages { conversation: id.clone(), ids: Some(vec![change.message.clone()]), through: None, deleted: vec![] });
        if let Some(entry) = entry {
            if let Err(e) = self.conversation_take(&id, vec![entry]) {
                log::error!("[e2e] A change's entry waits for its conversation's next turn: {e}");
            }
        }
        Ok(None)
    }

    fn backoff(&mut self, key: &str) -> u64 {
        let c = self.sends.changes.entry(key.to_string()).or_default();
        let ms = RETRY_MOST_MS.min(RETRY_MS.saturating_mul(1u64 << c.tries.min(10)));
        c.tries += 1;
        ms
    }

    fn change_later(&mut self, key: &str, ms: u64) {
        self.sends.turns += 1;
        let turn = self.sends.turns;
        if let Some(c) = self.sends.changes.get_mut(key) {
            c.timer = Some(turn);
        }
        let key = key.to_string();
        self.later(Duration::from_millis(ms), Box::new(move |e: &mut Engine| {
            if e.sends.changes.get(&key).and_then(|c| c.timer) != Some(turn) {
                return;
            }
            if let Err(err) = e.drain(&key) {
                log::error!("[e2e] A change of the person's message goes again later: {err}");
            }
        }));
    }

    fn kept_changes(&self) -> Vec<(String, Value)> {
        self.parts
            .store
            .read(PENDING_CHANGES)
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, c)| c.get("conversation_id").and_then(Value::as_str).is_some() && c.get("message_id").and_then(Value::as_str).is_some() && matches!(c.get("kind").and_then(Value::as_str), Some("edit") | Some("delete")))
            .collect()
    }

    /// A change made: the record keeps its message's, a deletion over an edit.
    fn keep_change(&self, key: &str, change: &Change) {
        let mut kept: Map<String, Value> = self.kept_changes().into_iter().collect();
        let kind = if kept.get(key).and_then(|k| k.get("kind")).and_then(Value::as_str) == Some("delete") { "delete" } else { change.kind };
        kept.insert(key.to_string(), json!({ "conversation_id": change.conversation, "message_id": change.message, "kind": kind, "here": true }));
        self.parts.store.write(PENDING_CHANGES, Value::Object(kept));
    }

    fn forget_change(&self, key: &str) {
        let mut kept: Map<String, Value> = self.kept_changes().into_iter().collect();
        kept.remove(key);
        self.parts.store.write(PENDING_CHANGES, if kept.is_empty() { Value::Null } else { Value::Object(kept) });
    }
}

/// A UUIDv4, as a message's nonce («Convenciones entre clientes»).
pub fn uuid_v4() -> String {
    let mut b = [0u8; 16];
    if getrandom::fill(&mut b).is_err() {
        b = std::array::from_fn(|_| fastrand::u8(..));
    }
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mentions_are_read_outside_code() {
        let a = "01234567-89ab-cdef-0123-456789abcdef";
        let b = "11234567-89ab-cdef-0123-456789abcdef";
        let text = format!("hi <@{a}> and `<@{b}>` and ```\n<@{b}>\n``` and <@{a}>");
        assert_eq!(mentions_in(&text), vec![a.to_string()]);
        assert_eq!(mentions_in("<@nope>"), Vec::<String>::new());
    }

    /// #375: a forward's copy names whom the first message did, and tells none of them, as the API's own forwards.
    #[test]
    fn a_copy_of_another_message_mentions_nobody() {
        let a = "01234567-89ab-cdef-0123-456789abcdef";
        let text = format!("the plan, <@{a}>");
        assert_eq!(mentioned(&json!({ "conversation_id": "c" }), Some(&text)), vec![a.to_string()]);
        assert_eq!(mentioned(&json!({ "conversation_id": "c", "mentions_nobody": true }), Some(&text)), Vec::<String>::new());
        assert_eq!(mentioned(&json!({}), None), Vec::<String>::new());
    }

    /// #375: a forward that failed goes when the person says, and what waits in its conversation goes without it.
    #[test]
    fn a_message_that_goes_only_when_asked_stays_out_of_what_goes_by_itself() {
        assert!(asked_only(&json!({ "conversation_id": "c", "asked": true })));
        assert!(!asked_only(&json!({ "conversation_id": "c" })));
        let send = include_str!("send.rs").replace("\r\n", "\n");
        let of = |name: &str| send[send.find(&format!("fn {name}(")).unwrap()..].split_once("\n    }\n").unwrap().0.to_string();
        assert!(of("flush").contains("if !mine && (self.sends.refused.contains(&first) || kept.as_ref().is_some_and(asked_only)) {\n                continue;"));
        // One left by a closed app, or by a dialog that closed without a word on it, is settled before anything goes.
        let all = of("resend_all");
        assert!(all.find("if !self.sends.asking.contains(&first)").unwrap() < all.find("self.flush(&id, None)").unwrap());
        // Its end is settled in the turn that sent it, so nothing goes in between.
        assert!(of("send_asked").contains("match self.settle_send(&id, &nonce, may_have_gone(&e))"));
    }

    /// One whose answer may be lost keeps its bytes for the retry, which the API then posts once.
    #[test]
    fn only_a_message_without_a_word_on_it_may_have_gone() {
        assert!(may_have_gone(&anyhow::anyhow!("the connection was lost")));
        assert!(!may_have_gone(&keys_changed(&["ana".into()])));
        assert!(!may_have_gone(&CoreError::new("not_ready", "no group yet").into()));
        assert!(!may_have_gone(&CoreError::new("files_gone", "").into()));
    }

    #[test]
    fn nonces_are_v4() {
        let n = uuid_v4();
        assert_eq!(&n[14..15], "4");
        assert!(is_uuid(&n));
    }
}
