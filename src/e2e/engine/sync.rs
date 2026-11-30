//! A conversation's queue and group (engine/sync.ts; «La cola de una conversación», «Entrar a un grupo», «Un commit sin
//! respuesta», «Lo periódico»). What the API numbers in each conversation goes to the core by its number, from the
//! gateway's events and from the queue: a repeat is skipped, and a gap or an entry without its data reads the queue from
//! where the core is, 50 entries an apply. A device out of the group comes in by its welcome or an external commit, and
//! makes the group where it may; its commits go through commits.rs, their bytes kept until an answer comes. A group the
//! API doesn't hold is let go for the API's (#553). A conversation gone, or its user out of it, is let go. The engine
//! runs this work in its turn, one conversation at a time: `Conversations` keeps what's between turns.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use serde_json::{Value, json};

use super::commits::{Sent, send_commit};
use super::failures::{EntryResult, failed_kinds};
use super::groups::{join_group, make_group, may_make, may_restart, restart_group};
use super::identity::{observe_users, with_identities};
use super::legacy::{Record, forget_record, is_record, keep_chosen, keep_forgotten, legacy_record, member_users, people_of, record_made};
use super::members::{Drawn, Held, addition, check_addition, held_beyond, joined_users, left_out, removal, same_members, same_users};
use super::{Engine, Out};
use crate::e2e::api::{self, status_of};
use crate::e2e::core::CoreError;
use crate::e2e::store::{ANOTHER_GROUPS, REFUSED_GENERATIONS};

/// Entries an apply takes at most.
const APPLY_MOST: usize = 50;
/// A due commit waits a random while, up to this long, so the members it's due on don't all make it at once.
const DUE_WAIT_MS: u64 = 5_000;
/// A commit whose bytes went with the app is said to be refused only with the queue read whole this long after the
/// start (Ruling 25).
const SETTLE_MS: u64 = 60_000;
/// What failed goes again after 2 s, then twice as long each time, up to a minute apart.
const RETRY_MS: u64 = 2_000;
const RETRY_MOST_MS: u64 = 60_000;
/// External commits that lost their epoch in a row before this device waits for the conversation's next event.
const JOINS_LOST_MOST: u32 = 3;
/// Rules a join refuses for whatever the device observes; any other is observed for, then tried once more.
const FINAL_RULES: [&str; 4] = ["member_list_mismatch", "external_sender_mismatch", "group_blocked", "stale_group_info"];
/// The entries that are a conversation's messages, and what an apply did to one that changes what it shows.
const MESSAGE_KINDS: [&str; 3] = ["message", "edit", "delete"];
const CHANGES: [&str; 3] = ["applied", "own", "undecryptable"];
/// What a welcome is refused for when its members aren't the ones this device holds.
const MEMBERS_REFUSED: [&str; 2] = ["member_list_mismatch", "members_changed_by_non_owner"];
/// How many times an addition or a removal is made again after another commit took its epoch.
const CHANGE_TRIES: u32 = 3;

/// What a commit of this device's is for: it says what follows its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Make,
    Restart,
    Join,
    Renew,
    RenewAgain,
    Due,
    Add,
    Remove,
}

impl Purpose {
    /// A member's commits, which the core keeps staged when the API doesn't take them: the queue settles them.
    fn member_commit(self) -> bool {
        matches!(self, Purpose::Renew | Purpose::RenewAgain | Purpose::Due | Purpose::Add | Purpose::Remove)
    }
}

/// A commit whose request goes on: its bytes, sent again as they are until an answer comes, by its route (a member's
/// addition or removal, with its user; …/mls/commits without one).
#[derive(Clone, Debug)]
struct InFlight {
    purpose: Purpose,
    commit: Value,
    tries: u32,
    /// Its resend's wait, by its turn.
    timer: Option<u64>,
    user: Option<String>,
}

/// What the core holds of a conversation's group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holding {
    Group,
    Row,
}

/// Where the core is after applying: the entry it has through (none out of the group), the first one missing, and
/// whether a commit of its own is due.
#[derive(Clone, Copy, Debug, Default)]
struct Where {
    through: Option<i64>,
    gap: Option<i64>,
    due: bool,
}

/// What a conversation says over its message box of its group (ConversationState), as JSON the views read.
pub type State = Value;

/// What's between the engine's turns for the conversations.
#[derive(Default)]
pub struct Conversations {
    through: HashMap<String, Option<i64>>,
    sender: String,
    known: HashMap<String, Value>,
    rereading: HashSet<String>,
    heard: HashMap<String, BTreeMap<i64, Value>>,
    pub(super) states: HashMap<String, State>,
    in_flight: HashMap<String, InFlight>,
    settling: HashSet<String>,
    due: HashMap<String, u64>,
    retries: HashMap<String, (u32, u64)>,
    joins_lost: HashMap<String, u32>,
    removed: HashSet<String>,
    other_sender: HashSet<String>,
    another: HashMap<String, i64>,
    cant_restart: HashMap<String, i64>,
    refused: HashMap<String, i64>,
    accepted: HashMap<String, (i64, Record)>,
    deviceless: HashMap<String, (Vec<String>, Vec<String>, Vec<String>)>,
    settled: bool,
    settle_started: bool,
    turns: u64,
}

fn kept_generations(v: Option<Value>) -> HashMap<String, i64> {
    v.and_then(|v| v.as_object().cloned()).map(|o| o.into_iter().filter_map(|(k, g)| g.as_i64().filter(|g| *g >= 0).map(|g| (k, g))).collect()).unwrap_or_default()
}

fn id_of(conv: &Value) -> String {
    conv.get("id").and_then(Value::as_str).unwrap_or_default().to_string()
}

fn mls_i(conv: &Value, k: &str) -> Option<i64> {
    conv.get("mls").and_then(|m| m.get(k)).and_then(Value::as_i64)
}

fn has_mls(conv: &Value) -> bool {
    conv.get("mls").is_some_and(|m| m.is_object())
}

fn core_code<'a>(e: &'a anyhow::Error) -> Option<&'a CoreError> {
    e.downcast_ref::<CoreError>()
}

fn extra<'a>(e: &'a CoreError, k: &str) -> Option<&'a str> {
    e.extra.get(k).and_then(Value::as_str)
}

fn unanswered_err() -> anyhow::Error {
    CoreError::new("unanswered", "no answer came yet: the change goes again on its own").into()
}

/// A message as its queue's entry: its ciphertext the data, its ID the message's, its author and device the sender's.
/// None of a notice's, which has no number, nor of what isn't one.
pub fn message_entry(message: &Value) -> Option<(String, Value)> {
    let conv = message.get("conversation_id").and_then(Value::as_str).filter(|s| !s.is_empty())?;
    let count = |k: &str| message.get(k).and_then(Value::as_i64).filter(|n| *n >= 0);
    let (seq, generation, epoch) = (count("seq")?, count("generation")?, count("epoch")?);
    let sent_at = message.get("sent_at").and_then(Value::as_i64)?;
    let mut entry = json!({ "seq": seq, "kind": "message", "data": message.get("ciphertext").cloned().unwrap_or(Value::Null), "sent_at": sent_at, "generation": generation, "epoch": epoch, "message_id": message.get("id"), "sender_user": message.get("author_id"), "sender_device": message.get("sender_device_id") });
    if let Some(m) = message.get("mentions").and_then(Value::as_array).filter(|m| !m.is_empty()) {
        entry["mentions"] = json!(m);
    }
    if let Some(reply) = message.pointer("/referenced_message/message_id").and_then(Value::as_str) {
        entry["reply_to"] = json!(reply);
    }
    Some((conv.to_string(), entry))
}

/// The entry an event carries, with its conversation and, of a group's own events, its generation.
pub fn entry_of(kind: &str, data: &Value) -> Option<(String, Value, Option<i64>)> {
    let with = |given: Option<&Value>| -> Option<(String, Value, Option<i64>)> {
        let id = data.get("conversation_id").and_then(Value::as_str).filter(|s| !s.is_empty())?.to_string();
        let entry = data.get("entry").filter(|e| e.is_object() && e.get("seq").and_then(Value::as_i64).is_some_and(|s| s >= 0))?.clone();
        match given {
            None => Some((id, entry, None)),
            Some(g) => g.as_i64().filter(|g| *g >= 0).map(|g| (id, entry, Some(g))),
        }
    };
    match kind {
        "MLS_COMMIT" | "MLS_WELCOME" | "MLS_PROPOSAL" => with(Some(data.get("generation").unwrap_or(&Value::Null))),
        "DM_MESSAGE_UPDATE" => with(None),
        "DM_MESSAGE_DELETE" if data.get("entry").is_some_and(|e| !e.is_null()) => with(None),
        "DM_MESSAGE_CREATE" => message_entry(data).map(|(id, e)| (id, e, None)),
        _ => None,
    }
}

fn has_data(entry: &Value) -> bool {
    entry.get("data").is_some_and(Value::is_string)
}

/// An entry as the core gets it: without the `expected` it came with, which only this device's own record sets.
fn without_expected(entry: &Value) -> Value {
    let mut e = entry.clone();
    if let Some(o) = e.as_object_mut() {
        o.remove("expected");
    }
    e
}

impl Engine {
    fn conv_soon(&self, job: impl FnOnce(&mut Engine) + Send + 'static) {
        let _ = self.jobs.send(Box::new(move |e: &mut Engine| {
            // Only while ready, as the source's #whenReady.
            if !e.stopped && e.state().name() == "ready" {
                job(e);
            }
        }));
    }

    fn conv_later(&self, ms: u64, job: impl FnOnce(&mut Engine) + Send + 'static) {
        self.later(Duration::from_millis(ms), Box::new(move |e: &mut Engine| {
            if !e.stopped {
                job(e);
            }
        }));
    }

    fn next_turn(&mut self) -> u64 {
        self.conversations.turns += 1;
        self.conversations.turns
    }

    /// Begins with the pinned external sender: the minute a commit whose bytes were lost waits for starts now.
    pub(super) fn conversations_start(&mut self, sender: &str) {
        self.conversations.sender = sender.to_string();
        if self.conversations.refused.is_empty() {
            self.conversations.refused = kept_generations(self.parts.store.read(REFUSED_GENERATIONS));
        }
        if self.conversations.another.is_empty() {
            self.conversations.another = kept_generations(self.parts.store.read(ANOTHER_GROUPS));
        }
        if self.conversations.settle_started {
            return;
        }
        self.conversations.settle_started = true;
        self.conv_later(SETTLE_MS, |e| {
            e.conversations.settled = true;
            let settling: Vec<String> = e.conversations.settling.iter().cloned().collect();
            for id in settling {
                e.conv_soon(move |e| e.sync_logged(&id, false));
            }
        });
    }

    /// Everything this device knew of its conversations goes, their states said to be none: it starts over.
    pub(super) fn conversations_forget(&mut self) {
        let ids: Vec<String> = self.conversations.states.keys().cloned().collect();
        for id in ids {
            self.conv_set(&id, None);
        }
        self.conversations = Conversations::default();
        self.keep_refusals();
        self.keep_another();
    }

    /// The conversation's state, as the views read it.
    pub fn conversation_state(&self, id: &str) -> Option<State> {
        self.conversations.states.get(id).cloned()
    }

    /// An event of a conversation's: its entry kept by its number, and the conversation's turn asked for.
    pub(super) fn conversation_heard(&mut self, kind: &str, data: &Value) {
        let Some((id, entry, generation)) = entry_of(kind, data) else { return };
        self.hear(&id, entry, generation);
        self.conv_soon(move |e| e.sync_logged(&id, false));
    }

    /// Entries an answer gave (an edit's, a deletion's): applied now, as heard ones are.
    pub(super) fn conversation_take(&mut self, id: &str, entries: Vec<Value>) -> anyhow::Result<()> {
        for entry in entries {
            self.hear(id, entry, None);
        }
        self.sync(id, false)
    }

    fn hear(&mut self, id: &str, entry: Value, generation: Option<i64>) {
        let seq = entry.get("seq").and_then(Value::as_i64).unwrap_or(0);
        self.conversations.heard.entry(id.to_string()).or_default().insert(seq, entry);
        if let Some(mls) = self.conversations.known.get_mut(id).and_then(|c| c.get_mut("mls")).filter(|m| m.is_object()) {
            let last = mls.get("last_seq").and_then(Value::as_i64).unwrap_or(0).max(seq);
            mls["last_seq"] = json!(last);
            let newest = mls.get("generation").and_then(Value::as_i64).unwrap_or(0).max(generation.unwrap_or(0));
            mls["generation"] = json!(newest);
        }
    }

    /// Before this device sends there: the conversation's group as it is now, its queue applied, joined or made where it
    /// has none. Without it, or blocked, nothing can be sent.
    pub(super) fn conversation_current(&mut self, id: &str) -> anyhow::Result<()> {
        self.conversation_open(id)?;
        match self.held_group(id)? {
            Some(h) if !h.blocked => Ok(()),
            _ => Err(CoreError::new("blocked", "this device can't send in this conversation now").into()),
        }
    }

    /// The proposals and leaves off their lists that keep this device from sending, committed.
    pub(super) fn commit_due(&mut self, id: &str) -> anyhow::Result<()> {
        let conv = match self.conversations.known.get(id).cloned() {
            Some(c) => Some(c),
            None => self.fresh(id)?,
        };
        if let Some(conv) = conv {
            if !self.conversations.in_flight.contains_key(id) {
                self.own_commit(&conv, "commit_pending", Purpose::Due)?;
            }
        }
        Ok(())
    }

    /// At a start, before anything can bring a group back: each record the core keeps of a group it let go, taken back
    /// by the forget's path, over an older one the engine kept.
    pub(super) fn take_back_forgotten(&mut self) -> anyhow::Result<()> {
        let kept = self.parts.core().handle(&json!({ "cmd": "forgotten" }))?;
        for r in kept.get("records").and_then(Value::as_array).cloned().unwrap_or_default() {
            if let (Some(id), Some(record)) = (r.get("conversation_id").and_then(Value::as_str), r.get("expected").and_then(Record::of)) {
                keep_forgotten(self.parts.store.as_ref(), id, &record);
            }
        }
        // Another group's welcome, marked by the core (duvetchat/e2e#66): over a note of the engine's own.
        for a in kept.get("another_groups").and_then(Value::as_array).cloned().unwrap_or_default() {
            if let (Some(id), Some(g)) = (a.get("conversation_id").and_then(Value::as_str), a.get("generation").and_then(Value::as_i64)) {
                self.note_another(id, Some(g));
            }
        }
        Ok(())
    }

    /// At the start and at each READY: the API's conversations, each one's record made the first time it's seen, the
    /// queue of each with a group, those without one as `groupless` says, and the commits whose requests had no answer
    /// sent again.
    pub(super) fn conversations_all(&mut self) -> anyhow::Result<()> {
        self.list()?;
        let known: Vec<Value> = self.conversations.known.values().cloned().collect();
        for conv in known {
            legacy_record(self.parts.store.as_ref(), &conv);
            let id = id_of(&conv);
            let r = if has_mls(&conv) { self.sync(&id, false) } else { self.groupless(&conv, true) };
            if let Err(e) = r {
                log::error!("[e2e] A conversation's group waits for its next turn: {e}");
            }
        }
        let flying: Vec<String> = self.conversations.in_flight.keys().cloned().collect();
        for id in flying {
            if let Err(e) = self.resend(&id) {
                log::error!("[e2e] A commit waits for its answer again: {e}");
            }
        }
        Ok(())
    }

    /// The person opened the conversation: without a group, this user makes it where they may; the others wait for its
    /// owner. With one, its turn.
    pub fn conversation_open(&mut self, id: &str) -> anyhow::Result<()> {
        let mut conv = self.conversations.known.get(id).cloned();
        if !conv.as_ref().is_some_and(has_mls) {
            conv = self.fresh(id)?;
        }
        let Some(conv) = conv else { return Ok(()) };
        if has_mls(&conv) {
            return self.sync(id, false);
        }
        if !may_make(&conv, &self.parts.user) {
            return self.groupless(&conv, true);
        }
        if !self.conversations.in_flight.contains_key(id) {
            self.make(&conv)?;
        }
        Ok(())
    }

    /// The person's restart of the conversation's blocked group, which only its owner (in a DM, either member) makes.
    /// Whom it leaves out the person confirms first: while `leaving` isn't them, nothing is made, and they're what this
    /// answers.
    pub fn conversation_restart(&mut self, id: &str, leaving: &[String]) -> anyhow::Result<Vec<String>> {
        if self.conversations.in_flight.contains_key(id) || self.conversations.other_sender.contains(id) {
            return Ok(vec![]);
        }
        let conv = self.fresh(id)?;
        let held = self.held_group(id)?;
        let (Some(conv), Some(held)) = (conv, held) else { return Ok(vec![]) };
        if !held.blocked || !may_restart(&conv, &self.parts.user) || self.restart_refused(&conv) {
            return Ok(vec![]);
        }
        let out = left_out(&held, &member_users(&conv));
        if !same_users(&out, leaving) {
            return Ok(out);
        }
        let commit = match restart_group(&self.parts, &conv) {
            Ok(c) => c,
            Err(e) => {
                if core_code(&e).is_some_and(|c| c.code == "rule_violation") {
                    self.refuse_restart(&conv);
                }
                return Err(e);
            }
        };
        if self.commit(&conv, Purpose::Restart, commit, None)? == Sent::Invalid {
            self.refuse_restart(&conv);
            let mut e = CoreError::new("rule_violation", "the API refused the restart");
            e.extra = json!({ "rule": "restart_refused" });
            return Err(e.into());
        }
        Ok(vec![])
    }

    fn refuse_restart(&mut self, conv: &Value) {
        let id = id_of(conv);
        self.conversations.cant_restart.insert(id.clone(), mls_i(conv, "last_seq").unwrap_or(0));
        let state = self.blocked(conv);
        self.conv_set(&id, Some(state));
    }

    /// The person's yes to the people its question named, in the generation refused: exactly they are the record from
    /// now on, which the founding and the welcome or join this device goes in by are held to.
    pub fn conversation_accept(&mut self, id: &str, people: &Record) -> anyhow::Result<()> {
        let Some(&generation) = self.conversations.refused.get(id) else { return Ok(()) };
        let asked = self.conversations.states.get(id).cloned();
        let same = asked.as_ref().is_some_and(|a| a.get("name").and_then(Value::as_str) == Some("members_changed") && a.get("people").and_then(Record::of).is_some_and(|p| p.owner == people.owner && same_users(&p.members, &people.members)));
        if !same {
            return Ok(());
        }
        let Some(conv) = self.fresh(id)? else {
            self.drop_conversation(id);
            return Ok(());
        };
        keep_chosen(self.parts.store.as_ref(), id, people);
        if let Err(e) = self.parts.core().handle(&json!({ "cmd": "drop_forgotten", "conversation_id": id })) {
            log::error!("[e2e] A forgotten group's record waits to go: {e}");
        }
        self.unrefuse(id);
        self.conversations.accepted.insert(id.to_string(), (generation, people.clone()));
        self.conv_set(id, None);
        if !has_mls(&conv) {
            return self.conversation_open(id);
        }
        self.join(&conv)
    }

    /// The owner's addition of a user: one commit of exactly that user, with a key package of each of their devices,
    /// to POST …/members. One whose epoch another commit took is made again on top of it. The member, as the API answered
    /// or lists them.
    pub fn conversation_add(&mut self, id: &str, user: &str) -> anyhow::Result<Value> {
        let mut tries = 1;
        loop {
            let conv = self.member_change(id)?;
            if let Some(m) = conv.get("members").and_then(Value::as_array).and_then(|a| a.iter().find(|m| m.get("user_id").and_then(Value::as_str) == Some(user))) {
                return Ok(m.clone());
            }
            check_addition(&conv, &self.parts.user, user)?;
            let Some(held) = self.changeable(&conv)? else { continue };
            let made = addition(&self.parts, id, user, &held)?;
            let (sent, answer, refusal) = self.change(&conv, Purpose::Add, user, made)?;
            if sent == Sent::Accepted {
                if let Some(a) = answer {
                    let mut member = a.clone();
                    if let Some(o) = member.as_object_mut() {
                        o.remove("commit");
                    }
                    return Ok(member);
                }
            }
            let give_up = sent != Sent::Lost || tries >= CHANGE_TRIES;
            tries += 1;
            if give_up {
                return Err(refusal.unwrap_or_else(unanswered_err));
            }
        }
    }

    /// The owner's removal of a member: one commit that takes them out, every device of theirs with them.
    pub fn conversation_remove(&mut self, id: &str, user: &str) -> anyhow::Result<()> {
        let mut tries = 1;
        loop {
            let conv = self.member_change(id)?;
            if !member_users(&conv).iter().any(|u| u == user) {
                return Ok(());
            }
            let Some(held) = self.changeable(&conv)? else { continue };
            let made = removal(&self.parts, id, user, &held)?;
            let (sent, _, refusal) = self.change(&conv, Purpose::Remove, user, made)?;
            if sent == Sent::Accepted {
                return Ok(());
            }
            let give_up = sent != Sent::Lost || tries >= CHANGE_TRIES;
            tries += 1;
            if give_up {
                return Err(refusal.unwrap_or_else(unanswered_err));
            }
        }
    }

    /// The user leaves the conversation: with their statement, which this device signs on its group as it is now. A
    /// leave sent again after its answer was lost is a 403 or a 404, which the list says is the leave.
    pub fn conversation_leave(&mut self, id: &str) -> anyhow::Result<()> {
        let Some(conv) = self.fresh(id)? else {
            self.drop_conversation(id);
            return Ok(());
        };
        let statement = self.leave_statement(&conv)?;
        if let Err(e) = api::leave(id, statement.as_deref()) {
            let status = status_of(&e);
            if !matches!(status, Some(403) | Some(404)) || self.fresh(id)?.is_some() {
                return Err(e);
            }
        }
        self.drop_conversation(id);
        Ok(())
    }

    /// The user's leave statement of each of these groups, signed as a leave signs it, without leaving: what the
    /// account's deletion carries (api#315), which leaves them all at once. A conversation the user's list doesn't have,
    /// or that has no group there, has none; a group this device isn't in refuses them all.
    pub fn leave_statements(&mut self, ids: &[String]) -> anyhow::Result<Vec<(String, String)>> {
        self.list()?;
        let mut signed = vec![];
        for id in ids {
            let Some(conv) = self.conversations.known.get(id).cloned() else { continue };
            if let Some(statement) = self.leave_statement(&conv)? {
                signed.push((id.clone(), statement));
            }
        }
        Ok(signed)
    }

    /// The user's statement leaving the conversation's group, none where it has none: of the group's generation and an
    /// epoch it reached, so the queue goes first. The API takes it only from a device in the group as it is now: one out
    /// of it, or on an older generation, says so (task 23's review, M6), and the user leaves from another device.
    fn leave_statement(&mut self, conv: &Value) -> anyhow::Result<Option<String>> {
        if !has_mls(conv) {
            return Ok(None);
        }
        let id = conv.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        self.sync(&id, false)?;
        let held = self.held_group(&id)?;
        let generation = self.conversations.known.get(&id).and_then(|c| mls_i(c, "generation")).or(mls_i(conv, "generation")).unwrap_or(0);
        if !held.is_some_and(|h| h.generation >= generation) {
            return Err(CoreError::new("not_in_group", "this device isn't in the conversation's group: leave from another one").into());
        }
        let made = self.parts.core().handle(&json!({ "cmd": "leave", "conversation_id": id }))?;
        Ok(made.get("statement").and_then(Value::as_str).map(str::to_string))
    }

    /// As the person opens the conversation, and once the core's members changed since: its members without a device,
    /// told to the core; while the group goes on, the conversation says who they are.
    pub fn check_devices(&mut self, id: &str) -> anyhow::Result<()> {
        let Some(conv) = self.conversations.known.get(id).cloned() else { return Ok(()) };
        if !has_mls(&conv) {
            return Ok(());
        }
        let Some(held) = self.held_group(id)? else { return Ok(()) };
        let users = super::deviceless::without_devices(&self.parts, &conv, &held)?;
        self.conversations.deviceless.insert(id.to_string(), (users, held.members.clone(), joined_users(&held)));
        let now = self.conversations.states.get(id).and_then(|s| s.get("name")).and_then(Value::as_str).map(str::to_string);
        if now.is_none() || now.as_deref() == Some("no_device") {
            let going = self.going_on(id);
            self.conv_set(id, going);
        }
        Ok(())
    }

    /// Whom what goes to the conversation reaches: the users its group holds on this device, with those the API lists.
    pub fn conversation_people(&mut self, id: &str) -> anyhow::Result<Vec<String>> {
        let held = self.held_group(id)?;
        let mut users = self.conversation_members(id);
        for u in held.map(|h| [h.members, h.devices].concat()).unwrap_or_default() {
            if !users.contains(&u) {
                users.push(u);
            }
        }
        Ok(users)
    }

    /// The conversation's members as the API listed them last.
    pub fn conversation_members(&self, id: &str) -> Vec<String> {
        self.conversations.known.get(id).map(member_users).unwrap_or_default()
    }

    /// The API changed a conversation this device knows (CONVERSATION_UPDATE): listed again, and its turn.
    pub(super) fn conversation_changed(&mut self, id: &str) -> anyhow::Result<()> {
        if !self.conversations.known.contains_key(id) {
            return Ok(());
        }
        if self.fresh(id)?.is_none() {
            self.drop_conversation(id);
            return Ok(());
        }
        self.sync(id, false)
    }

    /// A user's identity changed: their conversations' members without a device are asked again.
    pub(super) fn conversations_identity_changed(&mut self, user: &str) {
        let ids: Vec<String> = self.conversations.known.values().filter(|c| member_users(c).iter().any(|u| u == user)).map(id_of).collect();
        for id in ids {
            if let Err(e) = self.check_devices(&id) {
                log::error!("[e2e] Who has no device waits for the conversation's next open: {e}");
            }
        }
    }

    /// The leaf renewals due (refresh_due): a commit in each conversation it names.
    pub(super) fn conversations_renew(&mut self) -> anyhow::Result<()> {
        let due = self.parts.core().handle(&json!({ "cmd": "refresh_due" }))?;
        for id in due.get("conversations").and_then(Value::as_array).cloned().unwrap_or_default().iter().filter_map(Value::as_str) {
            let r = (|| -> anyhow::Result<()> {
                let conv = match self.conversations.known.get(id).cloned() {
                    Some(c) => Some(c),
                    None => self.fresh(id)?,
                };
                if let Some(conv) = conv {
                    if !self.conversations.in_flight.contains_key(id) {
                        self.own_commit(&conv, "refresh", Purpose::Renew)?;
                    }
                }
                Ok(())
            })();
            if let Err(e) = r {
                log::error!("[e2e] A leaf renewal waits for the next day's: {e}");
            }
        }
        Ok(())
    }

    fn sync_logged(&mut self, id: &str, read: bool) {
        if let Err(e) = self.sync(id, read) {
            log::error!("[e2e] A conversation's turn failed: {e}");
        }
    }

    /// The conversation's turn (`read`: its queue read even when the core seems to have it all). A turn that fails goes
    /// again later; one the API refused as the conversation is gone ends there.
    pub fn sync(&mut self, id: &str, read: bool) -> anyhow::Result<()> {
        let conv = match self.conversations.known.get(id).cloned() {
            Some(c) => Some(c),
            None => self.fresh(id)?,
        };
        let Some(conv) = conv else {
            self.drop_conversation(id);
            return Ok(());
        };
        if let Err(e) = self.sync_conv(conv, read) {
            if self.gone(id, &e) {
                return Ok(());
            }
            self.retry_later(id);
            return Err(e);
        }
        self.conversations.retries.remove(id);
        Ok(())
    }

    /// How far the conversation's queue is applied on this device: none before this session's first apply, Some(None)
    /// while this device is out of its group.
    pub fn conversation_through(&self, id: &str) -> Option<Option<i64>> {
        self.conversations.through.get(id).copied()
    }

    /// From which number this device has had a leaf in the conversation's group (its joined_seq).
    pub fn conversation_joined(&self, id: &str) -> Option<i64> {
        self.conversations.known.get(id).and_then(|c| mls_i(c, "joined_seq"))
    }

    /// A commit of this device's waits for its word: its bytes go again, or, gone with the app, the queue is read.
    pub(super) fn settle_commit(&mut self, id: &str) -> anyhow::Result<()> {
        if self.conversations.in_flight.contains_key(id) {
            self.resend(id)
        } else {
            self.sync(id, true)
        }
    }

    fn retry_later(&mut self, id: &str) {
        let tries = self.conversations.retries.get(id).map(|(t, _)| *t).unwrap_or(0);
        let ms = RETRY_MOST_MS.min(RETRY_MS.saturating_mul(1u64 << tries.min(10)));
        let turn = self.next_turn();
        self.conversations.retries.insert(id.to_string(), (tries + 1, turn));
        let id = id.to_string();
        self.conv_later(ms, move |e| {
            if e.conversations.retries.get(&id).map(|(_, t)| *t) == Some(turn) {
                e.conv_soon(move |e| e.sync_logged(&id, false));
            }
        });
    }

    /// A conversation without a group: nothing for whoever may make it, else waiting for its owner.
    fn waiting_state(&self, conv: &Value) -> Option<State> {
        (!may_make(conv, &self.parts.user)).then(|| json!({ "name": "wait_owner", "owner": conv.get("owner_id") }))
    }

    /// A conversation the API lists without a group: it waits for whoever makes it. What this device's core holds of it
    /// isn't the API's (#553): the maker makes it again; anyone else lets go of a group the core confirmed.
    fn groupless(&mut self, conv: &Value, make: bool) -> anyhow::Result<()> {
        let id = id_of(conv);
        let waiting = self.waiting_state(conv);
        self.conv_set(&id, waiting);
        if self.conversations.in_flight.contains_key(&id) {
            return Ok(());
        }
        let Some(held) = self.holding(&id)? else { return Ok(()) };
        let maker = may_make(conv, &self.parts.user);
        if maker && make {
            return self.make(conv);
        }
        if held == Holding::Group {
            self.forget_group(&id, !maker)?;
        } else if maker {
            self.conv_set(&id, Some(json!({ "name": "wait_rejoin" })));
        }
        Ok(())
    }

    /// Makes the group of a conversation the API lists without one, but only with the people this device can account
    /// for (#founding); any others, and the person says whether to go on with those listed.
    fn make(&mut self, conv: &Value) -> anyhow::Result<()> {
        let id = id_of(conv);
        let generation = mls_i(conv, "generation").unwrap_or(0);
        let mut founding = match self.founding(conv)? {
            None => return Ok(()),
            Some(None) => return Ok(self.members_changed(conv, generation)),
            Some(Some(f)) => f,
        };
        if !is_record(conv, &founding) {
            return Ok(self.members_changed(conv, generation));
        }
        let mut held = self.holding(&id)?;
        if held == Some(Holding::Group) {
            if let Err(e) = self.parts.core().handle(&json!({ "cmd": "commit_result", "conversation_id": id, "accepted": false })) {
                if e.code != "not_found" {
                    return Err(e.into());
                }
            }
            held = self.holding(&id)?;
        }
        if held == Some(Holding::Group) && self.forget_group(&id, true)? == "forgotten" {
            founding = legacy_record(self.parts.store.as_ref(), conv).unwrap_or(founding);
            if !is_record(conv, &founding) {
                return Ok(self.members_changed(conv, 0));
            }
            held = None;
        }
        if held == Some(Holding::Row) {
            self.conv_set(&id, Some(json!({ "name": "wait_rejoin" })));
            return Ok(());
        }
        let commit = match make_group(&self.parts, conv, &self.conversations.sender.clone(), Some(&founding)) {
            Ok(c) => c,
            Err(e) => {
                if core_code(&e).and_then(|c| extra(c, "rule")) == Some("member_list_mismatch") {
                    return Ok(self.members_changed(conv, generation));
                }
                return Err(e);
            }
        };
        self.commit(conv, Purpose::Make, commit, None)?;
        Ok(())
    }

    /// Whom this device founds the conversation's group with (#574): the person's own record, else the conversation as
    /// the views draw it, read again when it differs from the API's. None while it isn't drawn; Some(None) when it
    /// differs from a record made from a listing.
    fn founding(&mut self, conv: &Value) -> anyhow::Result<Option<Option<Record>>> {
        let id = id_of(conv);
        let store = self.parts.store.as_ref();
        let record = legacy_record(store, conv);
        if let Some(r) = &record {
            if record_made(store, &id) {
                return Ok(Some(Some(r.clone())));
            }
        }
        let mut drawn = self.shown(&id, false)?;
        if drawn.as_ref().is_some_and(|d| !is_record(conv, &drawn_people(d))) {
            drawn = self.shown(&id, true)?;
        }
        let Some(drawn) = drawn else { return Ok(None) };
        let people = drawn_people(&drawn);
        if let Some(r) = record {
            if !(people.owner == r.owner && same_users(&people.members, &r.members) && (drawn.kind == 2) == r.owner.is_some()) {
                return Ok(Some(None));
            }
        }
        Ok(Some(Some(people)))
    }

    /// The entries heard, in order; the queue when they don't follow on what the core has; then what the group is now.
    fn sync_conv(&mut self, given: Value, read: bool) -> anyhow::Result<()> {
        let id = id_of(&given);
        let conv = if has_mls(&given) { Some(given) } else { self.fresh(&id)? };
        let Some(conv) = conv else {
            self.drop_conversation(&id);
            return Ok(());
        };
        if !has_mls(&conv) {
            return self.groupless(&conv, false);
        }
        if self.conversations.in_flight.contains_key(&id) {
            return Ok(());
        }
        let heard: Vec<Value> = self.conversations.heard.remove(&id).map(|m| m.into_values().collect()).unwrap_or_default();
        let with_data: Vec<Value> = heard.iter().filter(|e| has_data(e)).cloned().collect();
        let mut at = self.apply_all(&conv, &with_data)?;
        let from = match at.gap {
            Some(g) => Some(g - 1),
            None => at.through,
        };
        let last = mls_i(&conv, "last_seq").unwrap_or(0);
        let behind = read || at.gap.is_some() || heard.iter().any(|e| !has_data(e)) || self.conversations.settling.contains(&id) || last > at.through.unwrap_or(0);
        let whole = behind && from.is_some() && !self.conversations.another.contains_key(&id);
        if whole {
            match self.read_queue(&conv, from.unwrap_or(0))? {
                None => return self.join(&conv),
                Some(done) => at = done,
            }
            self.settle_dropped(&id)?;
        }
        self.after(conv, at, whole)
    }

    /// Applies entries in order, 50 an apply (once with none, which says where the core is).
    fn apply_all(&mut self, conv: &Value, entries: &[Value]) -> anyhow::Result<Where> {
        let id = id_of(conv);
        let mut at = Where::default();
        let mut told = false;
        let mut start = 0;
        loop {
            let chunk: Vec<Value> = entries.iter().skip(start).take(APPLY_MOST).cloned().collect();
            let applied = match self.apply(conv, &chunk) {
                Ok(a) => a,
                Err(e) => {
                    let Some(c) = core_code(&e) else { return Err(e) };
                    if c.code == "gap" {
                        return Ok(Where { gap: c.extra.get("from").and_then(Value::as_i64), ..at });
                    }
                    if c.code != "pending_commit" || told {
                        return Err(e);
                    }
                    // A commit of this device's whose bytes went with the app: the core is told no answer came, and the
                    // queue settles it.
                    let r = self.parts.core().handle(&json!({ "cmd": "commit_result", "conversation_id": id, "accepted": false }))?;
                    if r.get("epoch").is_some_and(|e| !e.is_null()) {
                        self.conversations.settling.insert(id.clone());
                    }
                    told = true;
                    continue;
                }
            };
            at = Where { through: applied.get("applied_through").and_then(Value::as_i64), gap: None, due: applied.get("commit_due").and_then(Value::as_bool).unwrap_or(false) };
            start += APPLY_MOST;
            if start >= entries.len() || self.conversations.another.contains_key(&id) {
                return Ok(at);
            }
        }
    }

    /// One apply, the users it asks for observed first, the welcomes of a conversation with a record held to it; what
    /// its results say is noted.
    fn apply(&mut self, conv: &Value, entries: &[Value]) -> anyhow::Result<Value> {
        let id = id_of(conv);
        let record = legacy_record(self.parts.store.as_ref(), conv);
        let given: Vec<Value> = entries
            .iter()
            .map(|e| {
                let mut own = without_expected(e);
                if let (Some(r), Some("welcome")) = (&record, own.get("kind").and_then(Value::as_str)) {
                    own["expected"] = r.to_value();
                }
                own
            })
            .collect();
        let sender = self.conversations.sender.clone();
        let applied = with_identities(&self.parts, || self.parts.core().handle(&json!({ "cmd": "apply", "conversation_id": id, "entries": given, "external_sender": sender })))?;
        let results: Vec<EntryResult> = applied.get("results").and_then(Value::as_array).map(|a| a.iter().map(EntryResult::of).collect()).unwrap_or_default();
        let deleted: Vec<i64> = entries.iter().filter(|e| e.get("deleted").and_then(Value::as_bool) == Some(true)).filter_map(|e| e.get("seq").and_then(Value::as_i64)).collect();
        for kind in failed_kinds(&results, &deleted) {
            self.note_failure(kind);
        }
        let ids: HashMap<i64, String> = entries.iter().filter_map(|e| Some((e.get("seq")?.as_i64()?, e.get("message_id")?.as_str()?.to_string()))).collect();
        let touched: Vec<String> = results.iter().filter(|r| MESSAGE_KINDS.contains(&r.kind.as_str()) && CHANGES.contains(&r.result.as_str())).filter_map(|r| ids.get(&r.seq).cloned()).collect();
        let gone: Vec<String> = results.iter().filter(|r| (r.kind == "delete" && CHANGES.contains(&r.result.as_str())) || deleted.contains(&r.seq)).filter_map(|r| ids.get(&r.seq).cloned()).collect();
        let through = applied.get("applied_through").and_then(Value::as_i64);
        let moved = self.conversations.through.get(&id) != Some(&through);
        self.conversations.through.insert(id.clone(), through);
        if !touched.is_empty() || moved || !gone.is_empty() {
            (self.out)(Out::Messages { conversation: id.clone(), ids: Some(touched), through: Some(through), deleted: gone });
        }
        let generations: HashMap<i64, i64> = entries.iter().filter_map(|e| Some((e.get("seq")?.as_i64()?, e.get("generation")?.as_i64()?))).collect();
        let fallback = mls_i(conv, "generation").unwrap_or(0);
        for r in &results {
            let refused = r.kind == "welcome" && r.result == "rejected";
            let rule = r.rule.as_deref().unwrap_or_default();
            if refused && rule == "external_sender_mismatch" {
                self.conversations.other_sender.insert(id.clone());
            }
            if refused && rule == "another_group" {
                self.note_another(&id, Some(*generations.get(&r.seq).unwrap_or(&fallback)));
            }
            if refused && MEMBERS_REFUSED.contains(&rule) {
                self.refuse(&id, *generations.get(&r.seq).unwrap_or(&fallback));
            }
            if r.kind == "commit" && r.result != "ignored" {
                self.conversations.settling.remove(&id);
            }
            if r.result == "removed" {
                self.conversations.removed.insert(id.clone());
            }
        }
        if let Some(due) = applied.get("catch_up_due").and_then(Value::as_array).filter(|d| !d.is_empty()) {
            let users: Vec<String> = due.iter().filter_map(|u| u.as_str().map(str::to_string)).collect();
            self.catch_ups_due(&id, users);
        }
        Ok(applied)
    }

    /// The queue after `after`, to its end, each page applied as it comes: where the core then is; None for a queue
    /// that doesn't go back that far (410).
    fn read_queue(&mut self, conv: &Value, after: i64) -> anyhow::Result<Option<Where>> {
        let id = id_of(conv);
        let mut conv = conv.clone();
        let mut from = after;
        loop {
            let page = match api::queue(&id, from, None) {
                Ok(p) => p,
                Err(e) if status_of(&e) == Some(410) => return Ok(None),
                Err(e) => return Err(e),
            };
            if let Some(mls) = conv.get_mut("mls").filter(|m| m.is_object()) {
                for k in ["generation", "epoch", "last_seq", "floor_seq"] {
                    if let Some(v) = page.get(k) {
                        mls[k] = v.clone();
                    }
                }
            }
            if let Some(known) = self.conversations.known.get_mut(&id).and_then(|c| c.get_mut("mls")).filter(|m| m.is_object()) {
                for k in ["generation", "epoch", "last_seq", "floor_seq"] {
                    if let Some(v) = page.get(k) {
                        known[k] = v.clone();
                    }
                }
            }
            let entries: Vec<Value> = page.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
            let at = self.apply_all(&conv, &entries)?;
            if self.conversations.another.contains_key(&id) {
                return Ok(Some(at));
            }
            if let Some(gap) = at.gap {
                if gap - 1 >= from {
                    anyhow::bail!("the queue of {id} skips entry {gap}");
                }
                from = gap - 1;
                continue;
            }
            let last = entries.last().and_then(|e| e.get("seq")).and_then(Value::as_i64);
            let page_last = page.get("last_seq").and_then(Value::as_i64).unwrap_or(0);
            let Some(last) = last.filter(|l| *l < page_last) else { return Ok(Some(at)) };
            if last <= from {
                anyhow::bail!("the queue of {id} doesn't go past entry {from}");
            }
            from = last;
        }
    }

    /// A commit of this device's whose bytes went with the app: with the queue read whole and a minute past the start,
    /// the API doesn't have it, and the core is told it was refused.
    fn settle_dropped(&mut self, id: &str) -> anyhow::Result<()> {
        if !self.conversations.settling.contains(id) || !self.conversations.settled {
            return Ok(());
        }
        if let Err(e) = self.parts.core().handle(&json!({ "cmd": "commit_result", "conversation_id": id, "accepted": false, "invalid": true })) {
            if e.code != "not_found" {
                return Err(e.into());
            }
        }
        self.conversations.settling.remove(id);
        Ok(())
    }

    /// What the core holds of the conversation's group: the group, its row alone, or nothing.
    fn holding(&self, id: &str) -> anyhow::Result<Option<Holding>> {
        match self.parts.core().handle(&json!({ "cmd": "group", "conversation_id": id })) {
            Ok(_) => Ok(Some(Holding::Group)),
            Err(e) if e.code == "not_found" => Ok((extra(&e, "what") == Some("membership")).then_some(Holding::Row)),
            Err(e) => Err(e.into()),
        }
    }

    /// Lets go of the group the core holds of a conversation whose API holds none, or another one (#553), and keeps its
    /// record. `drop` drops a commit of its own kept there first. "forgotten", "nothing" or "waits".
    fn forget_group(&mut self, id: &str, drop: bool) -> anyhow::Result<&'static str> {
        let forget = |e: &Engine| e.parts.core().handle(&json!({ "cmd": "forget_group", "conversation_id": id }));
        let forgotten = match forget(self) {
            Ok(f) => f,
            Err(e) if drop && e.code == "pending_commit" => {
                self.parts.core().handle(&json!({ "cmd": "commit_result", "conversation_id": id, "accepted": false, "invalid": true }))?;
                match forget(self) {
                    Ok(f) => f,
                    Err(e) if e.code == "not_found" => return Ok("nothing"),
                    Err(e) if e.code == "pending_commit" => return Ok("waits"),
                    Err(e) => return Err(e.into()),
                }
            }
            Err(e) if e.code == "not_found" => return Ok("nothing"),
            Err(e) if e.code == "pending_commit" => return Ok("waits"),
            Err(e) => return Err(e.into()),
        };
        self.conversations.settling.remove(id);
        self.note_another(id, None);
        if let Some(record) = forgotten.get("expected").and_then(Record::of) {
            keep_forgotten(self.parts.store.as_ref(), id, &record);
        }
        self.sends_forgot(id);
        Ok("forgotten")
    }

    /// The group as the core holds it, or none without one.
    /// The conversation as the API listed it last, for one this device knows.
    pub(super) fn known_conversation(&self, id: &str) -> Option<Value> {
        self.conversations.known.get(id).cloned()
    }

    pub(super) fn held_group(&self, id: &str) -> anyhow::Result<Option<Held>> {
        match self.parts.core().handle(&json!({ "cmd": "group", "conversation_id": id })) {
            Ok(v) => Ok(Some(Held::of(&v))),
            Err(e) if e.code == "not_found" => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// What the group is once the entries are in (`read`: the queue was read to its end in this turn).
    fn after(&mut self, given: Value, at: Where, read: bool) -> anyhow::Result<()> {
        let id = id_of(&given);
        if let Some(&note) = self.conversations.another.get(&id) {
            if self.held_group(&id)?.map(|h| h.generation) != Some(note) {
                self.note_another(&id, None);
            } else if self.forget_group(&id, true)? == "forgotten" {
                return self.join(&given);
            }
        }
        let mut conv = given;
        let held = self.held_group(&id)?;
        if let Some(h) = &held {
            self.behind(&id, h.generation);
        }
        if let Some(h) = held.as_ref().filter(|h| h.generation >= mls_i(&conv, "generation").unwrap_or(0)) {
            self.conversations.other_sender.remove(&id);
            self.conversations.removed.remove(&id);
            self.conversations.joins_lost.remove(&id);
            forget_record(self.parts.store.as_ref(), &id);
            if !h.blocked {
                self.devices_again(&id, h);
                let others = self.others_in(&id, h, at.due, None)?;
                if others.is_some() && !read && !self.conversations.rereading.contains(&id) {
                    return self.reread(conv);
                }
                let state = others.or_else(|| self.going_on(&id));
                self.conv_set(&id, state);
                if at.due {
                    self.due_later(&id);
                }
                return Ok(());
            }
            let Some(listed) = self.fresh(&id)? else {
                self.drop_conversation(&id);
                return Ok(());
            };
            let state = self.blocked(&listed);
            self.conv_set(&id, Some(state));
            return Ok(());
        }
        if self.conversations.removed.contains(&id) {
            let listed = self.fresh(&id)?;
            self.conversations.removed.remove(&id);
            let Some(listed) = listed else {
                self.drop_conversation(&id);
                return Ok(());
            };
            conv = listed;
        }
        if !has_mls(&conv) || !member_users(&conv).contains(&self.parts.user) {
            return Ok(());
        }
        let refused = self.conversations.other_sender.contains(&id) || self.conversations.refused.contains_key(&id);
        let leaf = if self.conversations.joins_lost.contains_key(&id) { None } else { mls_i(&conv, "joined_seq").map(|j| j - 1) };
        let from = if read || refused { None } else { at.through.or(leaf) };
        if let Some(from) = from {
            let done = self.read_queue(&conv, from)?;
            if let Some(done) = done {
                if self.held_group(&id)?.is_some_and(|now| now.generation >= mls_i(&conv, "generation").unwrap_or(0)) {
                    return self.after(conv, done, true);
                }
            }
        }
        self.join(&conv)
    }

    fn blocked(&self, conv: &Value) -> State {
        let mine = may_restart(conv, &self.parts.user);
        let id = id_of(conv);
        let restart = if self.conversations.other_sender.contains(&id) || (mine && self.restart_refused(conv)) {
            "none"
        } else if mine {
            "mine"
        } else {
            "owner"
        };
        let owner = if conv.get("type").and_then(Value::as_i64) == Some(2) { conv.get("owner_id").cloned().unwrap_or(Value::Null) } else { Value::Null };
        json!({ "name": "blocked", "restart": restart, "owner": owner })
    }

    fn restart_refused(&self, conv: &Value) -> bool {
        self.conversations.cant_restart.get(&id_of(conv)).is_some_and(|at| mls_i(conv, "last_seq").unwrap_or(0) <= *at)
    }

    /// Whom the group holds that the conversation doesn't show (#574): its core's users, when it holds a user, a kind
    /// or an owner the conversation as the views draw it doesn't, drawn again from a new listing first.
    fn others_in(&mut self, id: &str, held: &Held, due: bool, carried: Option<Option<&Drawn>>) -> anyhow::Result<Option<State>> {
        if due {
            return Ok(None);
        }
        let users = json!({ "name": "other_members", "users": held.members });
        if let Some(carried) = carried {
            if carried.is_none_or(|d| held_beyond(held, d, &self.parts.user)) {
                return Ok(Some(users));
            }
        }
        if self.shown(id, false)?.is_some_and(|d| !held_beyond(held, &d, &self.parts.user)) {
            return Ok(None);
        }
        if self.shown(id, true)?.is_some_and(|d| !held_beyond(held, &d, &self.parts.user)) {
            return Ok(None);
        }
        Ok(Some(users))
    }

    /// Before anything more goes to the conversation (#574): whether its core's group holds someone the conversation as
    /// drawn doesn't, which the conversation then says. A removal that's due is committed here first.
    pub(super) fn holds_others(&mut self, id: &str) -> anyhow::Result<bool> {
        let Some(mut held) = self.held_group(id)? else { return Ok(false) };
        let mut others = self.others_in(id, &held, false, None)?;
        if others.is_some() {
            self.sync(id, true)?;
            self.commit_due(id)?;
            others = match self.held_group(id)? {
                Some(h) => {
                    held = h;
                    self.others_in(id, &held, false, None)?
                }
                None => None,
            };
        }
        Ok(self.say(id, others))
    }

    /// After bytes are made: holdsOthers' comparison, with no read of the queue.
    pub(super) fn differs(&mut self, id: &str) -> anyhow::Result<bool> {
        let others = match self.held_group(id)? {
            Some(h) => self.others_in(id, &h, false, None)?,
            None => None,
        };
        Ok(self.say(id, others))
    }

    /// The generation and epoch of the conversation's group as the core holds it.
    pub(super) fn epoch_of(&self, id: &str) -> anyhow::Result<Option<(i64, i64)>> {
        Ok(self.held_group(id)?.map(|h| (h.generation, h.epoch)))
    }

    fn say(&mut self, id: &str, others: Option<State>) -> bool {
        let some = others.is_some();
        if let Some(o) = others {
            self.conv_set(id, Some(o));
        } else if self.conversations.states.get(id).and_then(|s| s.get("name")).and_then(Value::as_str) == Some("other_members") {
            let going = self.going_on(id);
            self.conv_set(id, going);
        }
        some
    }

    fn reread(&mut self, conv: Value) -> anyhow::Result<()> {
        let id = id_of(&conv);
        self.conversations.rereading.insert(id.clone());
        let r = self.sync_conv(conv, true);
        self.conversations.rereading.remove(&id);
        r
    }

    fn going_on(&self, id: &str) -> Option<State> {
        let users = self.conversations.deviceless.get(id).map(|(u, _, _)| u.clone()).unwrap_or_default();
        (!users.is_empty()).then(|| json!({ "name": "no_device", "users": users }))
    }

    fn devices_again(&mut self, id: &str, held: &Held) {
        let Some((_, from, joined)) = self.conversations.deviceless.get(id).cloned() else { return };
        if same_users(&from, &held.members) && same_users(&joined, &joined_users(held)) {
            return;
        }
        let r = self.fresh(id).and_then(|_| self.check_devices(id));
        if let Err(e) = r {
            log::error!("[e2e] Who has no device waits for the conversation's next turn: {e}");
        }
    }

    fn members_changed(&mut self, conv: &Value, generation: i64) {
        let id = id_of(conv);
        self.refuse(&id, generation);
        self.conv_set(&id, Some(json!({ "name": "members_changed", "people": people_of(conv).to_value() })));
    }

    fn refuse(&mut self, id: &str, generation: i64) {
        let g = generation.max(*self.conversations.refused.get(id).unwrap_or(&0));
        self.conversations.refused.insert(id.to_string(), g);
        self.keep_refusals();
    }

    fn unrefuse(&mut self, id: &str) {
        if self.conversations.refused.remove(id).is_some() {
            self.keep_refusals();
        }
    }

    fn behind(&mut self, id: &str, generation: i64) {
        if self.conversations.refused.get(id).is_some_and(|r| generation >= *r) {
            self.unrefuse(id);
        }
        if self.conversations.accepted.get(id).is_some_and(|(g, _)| generation >= *g) {
            self.conversations.accepted.remove(id);
        }
    }

    fn keep_refusals(&self) {
        let r = &self.conversations.refused;
        self.parts.store.write(REFUSED_GENERATIONS, if r.is_empty() { Value::Null } else { json!(r) });
    }

    fn note_another(&mut self, id: &str, generation: Option<i64>) {
        if self.conversations.another.get(id).copied() == generation {
            return;
        }
        match generation {
            None => {
                self.conversations.another.remove(id);
            }
            Some(g) => {
                self.conversations.another.insert(id.to_string(), g);
            }
        }
        self.keep_another();
    }

    fn keep_another(&self) {
        let a = &self.conversations.another;
        self.parts.store.write(ANOTHER_GROUPS, if a.is_empty() { Value::Null } else { json!(a) });
    }

    /// Whether this device would join, without a welcome, a newer generation with members other than those it holds.
    fn newer_with_others(&mut self, conv: &Value, generation: i64) -> anyhow::Result<Option<Value>> {
        let id = id_of(conv);
        let Some(held) = self.held_group(&id)?.filter(|h| h.generation < generation) else { return Ok(None) };
        let Some(listed) = self.fresh(&id)? else { return Ok(None) };
        if let Some((g, people)) = self.conversations.accepted.get(&id) {
            if *g == generation && is_record(&listed, people) {
                return Ok(None);
            }
        }
        Ok((!same_members(&held, &listed)).then_some(listed))
    }

    fn member_change(&mut self, id: &str) -> anyhow::Result<Value> {
        match self.fresh(id)? {
            Some(c) => Ok(c),
            None => {
                let mut e = CoreError::new("not_found", "the user isn't in this conversation");
                e.extra = json!({ "what": "conversation" });
                Err(e.into())
            }
        }
    }

    /// The group a change of its members goes on, as it is now. A commit of this device's still waiting there is sent
    /// again first, which one left unanswered refuses; once it went, none, as the members may be others now.
    fn changeable(&mut self, conv: &Value) -> anyhow::Result<Option<Held>> {
        let id = id_of(conv);
        if self.conversations.in_flight.contains_key(&id) {
            self.resend(&id)?;
            if self.conversations.in_flight.contains_key(&id) {
                return Err(unanswered_err());
            }
            return Ok(None);
        }
        self.conversation_current(&id)?;
        match self.held_group(&id)? {
            Some(h) => Ok(Some(h)),
            None => Err(CoreError::new("blocked", "this device holds no group here").into()),
        }
    }

    /// A members route's commit: what came of it, the API's answer, and what it refused it with.
    fn change(&mut self, conv: &Value, purpose: Purpose, user: &str, commit: Value) -> anyhow::Result<(Sent, Option<Value>, Option<anyhow::Error>)> {
        let id = id_of(conv);
        self.conversations.in_flight.insert(id.clone(), InFlight { purpose, commit: commit.clone(), tries: 0, timer: None, user: Some(user.to_string()) });
        let mut refusal = None;
        let mut answer = None;
        let sent = self.commit_sent(conv, &mut refusal, &mut answer)?;
        Ok((sent, answer, if sent == Sent::Unanswered { Some(unanswered_err()) } else { refusal }))
    }

    /// This device into the group by an external commit, the identities the core asks for observed first. Refused for a
    /// rule, the members are observed and it's tried once more; still refused, the conversation says why.
    fn join(&mut self, conv: &Value) -> anyhow::Result<()> {
        let id = id_of(conv);
        if self.conversations.other_sender.contains(&id) {
            let state = self.blocked(conv);
            self.conv_set(&id, Some(state));
            return Ok(());
        }
        if self.conversations.refused.contains_key(&id) {
            self.conv_set(&id, Some(json!({ "name": "members_changed", "people": people_of(conv).to_value() })));
            return Ok(());
        }
        if self.conversations.in_flight.contains_key(&id) {
            return Ok(());
        }
        if self.conversations.joins_lost.get(&id).copied().unwrap_or(0) >= JOINS_LOST_MOST {
            self.conversations.joins_lost.insert(id, 0);
            return Ok(());
        }
        self.conversations.settling.remove(&id);
        let info = match api::group_info(&id) {
            Ok(i) => i,
            Err(e) => {
                if !matches!(status_of(&e), Some(403) | Some(404)) {
                    return Err(e);
                }
                self.gone(&id, &e);
                return Ok(());
            }
        };
        let generation = info.get("generation").and_then(Value::as_i64).unwrap_or(0);
        if let Some(newer) = self.newer_with_others(conv, generation)? {
            self.members_changed(&newer, generation);
            return Ok(());
        }
        let sender = self.conversations.sender.clone();
        let record = legacy_record(self.parts.store.as_ref(), conv);
        let mut tried = join_group(&self.parts, &id, &info, &sender, record.as_ref());
        if let Err(e) = &tried {
            if core_code(e).is_some_and(|c| c.code == "rule_violation" && !FINAL_RULES.contains(&extra(c, "rule").unwrap_or_default())) {
                observe_users(&self.parts, &member_users(conv))?;
                tried = join_group(&self.parts, &id, &info, &sender, record.as_ref());
            }
        }
        let commit = match tried {
            Ok(c) => c,
            Err(e) => {
                if core_code(&e).is_some_and(|c| c.code == "pending_commit") {
                    return Ok(());
                }
                if matches!(status_of(&e), Some(403) | Some(404)) {
                    self.gone(&id, &e);
                    return Ok(());
                }
                let Some(c) = core_code(&e).filter(|c| c.code == "rule_violation") else { return Err(e) };
                let rule = extra(c, "rule").unwrap_or_default().to_string();
                if rule == "stale_group_info" {
                    if self.holding(&id)? == Some(Holding::Row) {
                        self.conv_set(&id, Some(json!({ "name": "wait_rejoin" })));
                    }
                    return Ok(());
                }
                if rule == "member_list_mismatch" {
                    self.members_changed(conv, generation);
                    return Ok(());
                }
                if rule == "external_sender_mismatch" {
                    self.conversations.other_sender.insert(id.clone());
                }
                let state = if rule == "external_sender_mismatch" || rule == "group_blocked" { self.blocked(conv) } else { json!({ "name": "wait_rejoin" }) };
                self.conv_set(&id, Some(state));
                return Ok(());
            }
        };
        self.commit(conv, Purpose::Join, commit, None)?;
        Ok(())
    }

    /// A commit of this device's own on the group it holds (commit_pending, refresh), sent: none when there's nothing.
    fn own_commit(&mut self, conv: &Value, cmd: &str, purpose: Purpose) -> anyhow::Result<()> {
        let id = id_of(conv);
        let Some(held) = self.held_group(&id)?.filter(|h| !h.blocked) else { return Ok(()) };
        let made = match with_identities(&self.parts, || self.parts.core().handle(&json!({ "cmd": cmd, "conversation_id": id }))) {
            Ok(m) => m,
            Err(e) if core_code(&e).is_some_and(|c| c.code == "not_found" || c.code == "pending_commit") => return Ok(()),
            Err(e) => return Err(e),
        };
        let commit = json!({ "generation": held.generation, "epoch": held.epoch, "commit": made.get("commit"), "group_info": made.get("group_info") });
        self.commit(conv, purpose, commit, None)?;
        Ok(())
    }

    /// A due commit, after a random wait of up to 5 s: whoever loses the race finds it done.
    fn due_later(&mut self, id: &str) {
        if self.conversations.due.contains_key(id) {
            return;
        }
        let turn = self.next_turn();
        self.conversations.due.insert(id.to_string(), turn);
        let wait = fastrand::u64(0..DUE_WAIT_MS);
        let id = id.to_string();
        self.conv_later(wait, move |e| {
            if e.conversations.due.get(&id) != Some(&turn) {
                return;
            }
            e.conversations.due.remove(&id);
            e.conv_soon(move |e| {
                let Some(conv) = e.conversations.known.get(&id).cloned() else { return };
                if !e.conversations.in_flight.contains_key(&id) {
                    if let Err(err) = e.own_commit(&conv, "commit_pending", Purpose::Due) {
                        log::error!("[e2e] A due commit waits: {err}");
                    }
                }
            });
        });
    }

    /// A commit of this device's to the API, its bytes kept until an answer comes: without one, the same bytes go again
    /// later and at each READY. Answered, the conversation's turn follows.
    fn commit(&mut self, conv: &Value, purpose: Purpose, commit: Value, user: Option<&str>) -> anyhow::Result<Sent> {
        let id = id_of(conv);
        self.conversations.in_flight.entry(id).or_insert(InFlight { purpose, commit, tries: 0, timer: None, user: user.map(str::to_string) });
        let (mut refusal, mut answer) = (None, None);
        self.commit_sent(conv, &mut refusal, &mut answer)
    }

    /// The flight in its conversation, sent: what came of it.
    fn commit_sent(&mut self, conv: &Value, refusal: &mut Option<anyhow::Error>, answer: &mut Option<Value>) -> anyhow::Result<Sent> {
        let id = id_of(conv);
        let Some(flight) = self.conversations.in_flight.get(&id).cloned() else { return Ok(Sent::Unanswered) };
        let route = |c: &Value| -> anyhow::Result<Value> {
            match (flight.purpose, flight.user.as_deref()) {
                (Purpose::Add, Some(u)) => api::add_member(&id, u, c.clone()),
                (Purpose::Remove, Some(u)) => api::remove_member(&id, u, c.clone()),
                _ => api::commit(&id, c.clone()),
            }
        };
        let mut last_err = None;
        let sent = send_commit(&self.parts, &id, &mut || {
            route(&flight.commit).inspect_err(|e| last_err = Some(anyhow::anyhow!("{e:#}")))
        });
        let (sent, taken) = match sent {
            Ok(s) => s,
            Err(e) => {
                self.resend_later(&id);
                return Err(e);
            }
        };
        *refusal = last_err;
        *answer = taken.clone();
        if sent == Sent::Unanswered {
            self.resend_later(&id);
            return Ok(sent);
        }
        self.conversations.in_flight.remove(&id);
        if sent == Sent::Invalid {
            log::warn!("[e2e] The API refused a commit of this device's ({:?}).", flight.purpose);
            if flight.purpose == Purpose::Join {
                self.conv_set(&id, Some(json!({ "name": "wait_rejoin" })));
            }
            return Ok(sent);
        }
        if flight.purpose == Purpose::Join {
            if sent != Sent::Accepted {
                *self.conversations.joins_lost.entry(id.clone()).or_default() += 1;
            } else {
                self.conversations.joins_lost.remove(&id);
                if let Some(seq) = taken.as_ref().and_then(|t| t.get("seq")).and_then(Value::as_i64) {
                    self.joined_from(&id, seq);
                }
            }
        }
        if sent == Sent::Refused && flight.purpose.member_commit() {
            self.conversations.settling.insert(id.clone());
        }
        self.sync(&id, sent != Sent::Accepted)?;
        if sent == Sent::Lost && flight.purpose == Purpose::Renew {
            if let Some(now) = self.conversations.known.get(&id).cloned() {
                if !self.conversations.in_flight.contains_key(&id) {
                    self.own_commit(&now, "refresh", Purpose::RenewAgain)?;
                }
            }
        }
        Ok(sent)
    }

    fn resend_later(&mut self, id: &str) {
        let turn = self.next_turn();
        let Some(flight) = self.conversations.in_flight.get_mut(id) else { return };
        let ms = RETRY_MOST_MS.min(RETRY_MS.saturating_mul(1u64 << flight.tries.min(10)));
        flight.tries += 1;
        flight.timer = Some(turn);
        let id = id.to_string();
        self.conv_later(ms, move |e| {
            if e.conversations.in_flight.get(&id).and_then(|f| f.timer) == Some(turn) {
                if let Some(f) = e.conversations.in_flight.get_mut(&id) {
                    f.timer = None;
                }
                e.conv_soon(move |e| {
                    if let Err(err) = e.resend(&id) {
                        log::error!("[e2e] A commit waits for its answer again: {err}");
                    }
                });
            }
        });
    }

    /// A commit whose answer didn't come, sent again with its bytes; let go with a conversation the API no longer lists.
    /// An addition or a removal another commit beat meanwhile is made again on top of it.
    fn resend(&mut self, id: &str) -> anyhow::Result<()> {
        let Some(flight) = self.conversations.in_flight.get(id).cloned() else { return Ok(()) };
        let Some(conv) = self.conversations.known.get(id).cloned() else {
            self.drop_conversation(id);
            return Ok(());
        };
        if let Some(f) = self.conversations.in_flight.get_mut(id) {
            f.timer = None;
        }
        let (mut refusal, mut answer) = (None, None);
        let sent = self.commit_sent(&conv, &mut refusal, &mut answer)?;
        let (Sent::Lost, Some(user)) = (sent, flight.user) else { return Ok(()) };
        let r = match flight.purpose {
            Purpose::Add => self.conversation_add(id, &user).map(|_| ()),
            Purpose::Remove => self.conversation_remove(id, &user),
            _ => Ok(()),
        };
        if let Err(e) = r {
            log::error!("[e2e] A change of the members that another commit beat wasn't made again: {e}");
        }
        Ok(())
    }

    /// The API's conversations, which this device knows from now on; the states of those it's no longer in go.
    fn list(&mut self) -> anyhow::Result<()> {
        let listed = api::conversations()?;
        let listed: Vec<Value> = listed.as_array().cloned().unwrap_or_default();
        let joined: HashMap<String, Option<i64>> = self.conversations.known.iter().map(|(id, c)| (id.clone(), mls_i(c, "joined_seq"))).collect();
        self.conversations.known = listed.iter().map(|c| (id_of(c), c.clone())).collect();
        let gone: Vec<String> = self.conversations.states.keys().filter(|id| !self.conversations.known.contains_key(*id)).cloned().collect();
        for id in gone {
            self.conv_set(&id, None);
        }
        for c in &listed {
            let id = id_of(c);
            if mls_i(c, "joined_seq") != joined.get(&id).copied().flatten() {
                (self.out)(Out::Messages { conversation: id, ids: None, through: None, deleted: vec![] });
            }
        }
        (self.out)(Out::Listed(listed));
        Ok(())
    }

    fn joined_from(&mut self, id: &str, seq: i64) {
        let Some(mls) = self.conversations.known.get_mut(id).and_then(|c| c.get_mut("mls")).filter(|m| m.is_object()) else { return };
        if mls.get("joined_seq").and_then(Value::as_i64) == Some(seq) {
            return;
        }
        mls["joined_seq"] = json!(seq);
        (self.out)(Out::Messages { conversation: id.to_string(), ids: None, through: None, deleted: vec![] });
    }

    /// The conversation as the API lists it now: none for one the user isn't in.
    pub(super) fn fresh(&mut self, id: &str) -> anyhow::Result<Option<Value>> {
        self.list()?;
        Ok(self.conversations.known.get(id).cloned())
    }

    /// The conversation as the views draw it (Parts.shown): the drawing the app keeps, or, `fresh`, the API's listing,
    /// which the app takes too.
    fn shown(&mut self, id: &str, fresh: bool) -> anyhow::Result<Option<Drawn>> {
        if fresh {
            return Ok(self.fresh(id)?.as_ref().map(Drawn::of));
        }
        Ok(self.parts.drawn(id))
    }

    /// Whether the API refused a request as the conversation is gone or its user out of it: listed again, one gone is
    /// let go.
    fn gone(&mut self, id: &str, err: &anyhow::Error) -> bool {
        if !matches!(status_of(err), Some(403) | Some(404)) {
            return false;
        }
        match self.fresh(id) {
            Ok(None) => {
                self.drop_conversation(id);
                true
            }
            _ => false,
        }
    }

    /// A conversation this device is no longer in: nothing waits for it. Its records stay.
    pub(super) fn drop_conversation(&mut self, id: &str) {
        let c = &mut self.conversations;
        c.retries.remove(id);
        c.in_flight.remove(id);
        c.due.remove(id);
        c.heard.remove(id);
        c.joins_lost.remove(id);
        c.through.remove(id);
        c.settling.remove(id);
        c.removed.remove(id);
        c.other_sender.remove(id);
        c.cant_restart.remove(id);
        c.accepted.remove(id);
        c.deviceless.remove(id);
        self.note_another(id, None);
        self.unrefuse(id);
        self.catch_ups_forget(id);
        self.received_forget(id);
        self.conv_set(id, None);
    }

    fn conv_set(&mut self, id: &str, state: Option<State>) {
        if self.conversations.states.get(id) == state.as_ref() {
            return;
        }
        match &state {
            Some(s) => {
                self.conversations.states.insert(id.to_string(), s.clone());
            }
            None => {
                self.conversations.states.remove(id);
            }
        }
        let states = self.conversations.states.clone();
        self.with_shown(|s| s.conversations = states);
    }
}

/// A drawing's people as a record holds them.
fn drawn_people(d: &Drawn) -> Record {
    Record { owner: (d.kind == 2).then(|| d.owner.clone()), members: d.members.clone(), exact: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_carry_their_entries() {
        let commit = json!({ "conversation_id": "c", "generation": 2, "entry": { "seq": 5, "kind": "commit", "data": "AA==" } });
        let (id, entry, generation) = entry_of("MLS_COMMIT", &commit).unwrap();
        assert_eq!((id.as_str(), entry["seq"].as_i64(), generation), ("c", Some(5), Some(2)));
        assert!(entry_of("MLS_COMMIT", &json!({ "conversation_id": "c", "generation": -1, "entry": { "seq": 5 } })).is_none());
        let message = json!({ "id": "m", "conversation_id": "c", "seq": 7, "generation": 0, "epoch": 3, "sent_at": 9, "ciphertext": "AQ==", "author_id": "u", "sender_device_id": "d", "referenced_message": { "message_id": "r" } });
        let (_, entry, _) = entry_of("DM_MESSAGE_CREATE", &message).unwrap();
        assert_eq!((entry["kind"].as_str(), entry["reply_to"].as_str(), entry["message_id"].as_str()), (Some("message"), Some("r"), Some("m")));
        // A notice has no number: no entry.
        assert!(entry_of("DM_MESSAGE_CREATE", &json!({ "id": "n", "conversation_id": "c", "type": 3 })).is_none());
        assert!(entry_of("DM_MESSAGE_DELETE", &json!({ "conversation_id": "c", "id": "m" })).is_none());
    }
}
