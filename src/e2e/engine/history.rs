//! A conversation's history shared with a member (engine/history.ts; PLAN-E2E-CLIENTES.md, Task 30; decision 26), and
//! the packages this device is handed (PLAN-E2E-API.md, «Rutas», I).
//!
//! Sharing is the person's act, on another member, with how far back it goes: the core seals what this device holds of
//! the conversation from then on (`history_share`), the newest that fit in 64 MiB; the API takes the package (its PUT,
//! where the hour's ten shares are counted), its parts go up one by one, its key goes to each of the member's devices'
//! inbox, and last it's completed, which posts its notice (type 4) and lists it for the member. The person hears once
//! the API took it or why it didn't; the rest goes in turns of its own, and a try that failed waits and goes on with the
//! same package. One that ends for good after the person heard it went is told to them. A share to a verified contact
//! whose key changed (Task 28) is taken, and nothing more of it goes until the person's yes.
//!
//! Receiving, a package is listed (HISTORY_SHARE_CREATE, GET …/history-shares: the API's oldest 100 not acknowledged)
//! and its key comes by the inbox, in either order: the record keeps the key 30 days, stamped as it came. The key says
//! what it is, as its sender's device signs it: a member's share is offered, the newest three of a conversation at once,
//! added only on the person's word or let go on their Dismiss (Ruling 22); a catch-up is added by itself, unless its
//! import failed three times, after which it's offered too. One at a time: its parts come down, then the core takes
//! them, after the conversation's queue (its welcome). The record notes it in, then the API is told (its
//! acknowledgement, tried again alone until it lands). A package done with is kept by its ID for 30 days, so its key
//! coming again goes.
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;
use serde_json::{Value, json};

use super::identity::{observe_users, with_identities};
use crate::e2e::store::EngineStore;
use super::{Engine, EngineState, Out, Parts};
use crate::api::ApiError;
use crate::e2e::api::{self, retry_after_ms, status_of};
use crate::e2e::core::CoreError;
use crate::e2e::store::SHARE_KEYS;

/// How far back a share goes, as the core takes it.
pub const RANGES: [&str; 4] = ["day", "week", "month", "all"];

const DAY_MS: u64 = 24 * 3_600_000;
const RETRY_MS: u64 = 60_000;
const RETRY_MOST_MS: u64 = 3_600_000;
/// The API's page of the packages a device hasn't acknowledged.
pub const LIST_PAGE: usize = 100;
/// How long the record keeps a package's key, and the ID of one done with.
const KEPT_MS: u64 = 30 * DAY_MS;
/// The keys, and the IDs of packages done with, that the record keeps at most.
pub const KEPT_MOST: usize = 1000;
/// A catch-up whose import failed this many times isn't added by itself again: it's offered.
const MOST_STARTS: u32 = 3;
/// The offers a conversation shows at once, the newest first.
const OFFERS_SHOWN: usize = 3;
/// A package's parts at most, and a part's bytes at most (1 MiB and its tag).
const MAX_SHARE_PARTS: u64 = 64;
const SHARE_PART: u64 = 1_048_576 + 16;

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// A download past a part's size: what no try changes (the source's RangeError).
fn too_long(err: &anyhow::Error) -> bool {
    err.downcast_ref::<ApiError>().is_none() && err.to_string().contains("is larger than")
}

/// Answers a later try may get past: none (the network), a session's renewal, a slow answer, a limit, the server.
fn passing(status: Option<u16>) -> bool {
    match status {
        None | Some(0) => true,
        Some(s) => [401, 408, 429].contains(&s) || s >= 500,
    }
}

/// How long a try that failed waits: what a 429 says, a minute at least, else a minute, then twice as long each time,
/// up to an hour.
fn wait_after(err: &anyhow::Error, tries: u32) -> u64 {
    match (status_of(err) == Some(429)).then(|| retry_after_ms(err)).flatten() {
        Some(asked) => asked.max(RETRY_MS),
        None => RETRY_MOST_MS.min(RETRY_MS.saturating_mul(1u64 << tries.min(10))),
    }
}

/// The API's own words for a refusal, when it gave some.
fn api_words(err: &anyhow::Error) -> Option<String> {
    err.downcast_ref::<ApiError>().and_then(|e| e.said.clone()).filter(|s| !s.is_empty())
}

/// What the person's share came to: the API took the package, whether the core left out its oldest messages (holding
/// every one from `start` on, Unix ms); or why it didn't go.
#[derive(Clone, Debug, PartialEq)]
pub enum ShareOutcome {
    Sent { truncated: bool, start: i64 },
    Limit { retry_after_ms: u64 },
    NoDevice,
    Refused { error: Option<String> },
}

/// A package this device offers until the person adds or dismisses it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SharedOffer {
    pub share_id: String,
    pub conversation_id: String,
    pub from_user_id: String,
    /// How far back it goes, as the API lists it; none for a catch-up, or for what isn't one of the four.
    pub range: Option<String>,
    pub starts_at: String,
}

/// A package of the person's going up: what's done of it, so a try that failed goes on from there.
#[derive(Clone, Debug)]
struct Sharing {
    conversation: String,
    to: String,
    made: Value,
    /// The API took it (its PUT): the person was answered.
    taken: bool,
    step: &'static str,
    parts_up: usize,
    keys_sent: HashSet<String>,
    tries: u32,
    timer: Option<u64>,
    /// Its member's changed key waits for the person's yes: nothing more of it goes until shares_again.
    held: bool,
}

/// The person's shares going up, by package.
#[derive(Default)]
pub struct Shares {
    going: HashMap<String, Sharing>,
    turns: u64,
}

/// A package's key as the record keeps it (never the key itself, which the core keeps).
#[derive(Clone, Debug, PartialEq)]
pub struct KeptKey {
    pub kind: String,
    pub share_id: String,
    pub conversation_id: String,
    pub user_id: String,
    pub at: u64,
    pub starts: u32,
    /// What only its acknowledgement is left for: imported, dismissed or refused.
    pub owed: Option<String>,
}

/// What the record holds: the keys by package, and the packages done with, by ID, with when.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    pub keys: HashMap<String, KeptKey>,
    pub done: HashMap<String, u64>,
}

/// The record without what's past its 30 days, and past its most of each, the oldest first.
pub fn pruned(kept: Kept, now: u64) -> Kept {
    fn keep<T>(entries: HashMap<String, T>, now: u64, at: impl Fn(&T) -> u64) -> HashMap<String, T> {
        let mut v: Vec<(String, T)> = entries.into_iter().filter(|(_, x)| now.saturating_sub(at(x)) < KEPT_MS).collect();
        v.sort_by_key(|(_, x)| std::cmp::Reverse(at(x)));
        v.into_iter().take(KEPT_MOST).collect()
    }
    Kept { keys: keep(kept.keys, now, |k| k.at), done: keep(kept.done, now, |at| *at) }
}

/// The record as it reads now: what doesn't read as an entry is none, and one without its time came now.
fn read_kept(store: &dyn EngineStore, now: u64) -> Kept {
    let mut kept = Kept::default();
    for entry in store.read(SHARE_KEYS).and_then(|v| v.as_array().cloned()).unwrap_or_default() {
        let Some(share_id) = entry.get("share_id").and_then(Value::as_str).map(str::to_string) else { continue };
        if let Some(done) = entry.get("done").and_then(Value::as_u64) {
            kept.done.insert(share_id, done);
            continue;
        }
        let kind = entry.get("type").and_then(Value::as_str).unwrap_or_default();
        let (Some(conversation_id), Some(user_id)) = (entry.get("conversation_id").and_then(Value::as_str), entry.get("user_id").and_then(Value::as_str)) else { continue };
        if kind != "history.key" && kind != "catch_up.key" {
            continue;
        }
        let owed = entry.get("owed").and_then(Value::as_str).filter(|o| ["imported", "dismissed", "refused"].contains(o)).map(str::to_string);
        kept.keys.insert(
            share_id.clone(),
            KeptKey { kind: kind.into(), share_id, conversation_id: conversation_id.into(), user_id: user_id.into(), at: entry.get("at").and_then(Value::as_u64).unwrap_or(now), starts: entry.get("starts").and_then(Value::as_u64).unwrap_or(0) as u32, owed },
        );
    }
    pruned(kept, now)
}

/// The record written as it is now, its oldest past its most left out.
fn write_kept(store: &dyn EngineStore, kept: Kept, now: u64) {
    let Kept { keys, done } = pruned(kept, now);
    let mut out: Vec<Value> = keys
        .into_values()
        .map(|k| {
            let mut v = json!({ "type": k.kind, "share_id": k.share_id, "conversation_id": k.conversation_id, "user_id": k.user_id, "at": k.at });
            if k.starts > 0 {
                v["starts"] = json!(k.starts);
            }
            if let Some(o) = k.owed {
                v["owed"] = json!(o);
            }
            v
        })
        .collect();
    out.extend(done.into_iter().map(|(id, at)| json!({ "share_id": id, "done": at })));
    store.write(SHARE_KEYS, json!(out));
}

/// A package's key the inbox brought (receive_direct's answer), kept in the record, stamped as it came: whether the
/// record holds it (one it doesn't stays in the inbox for the next round). One of a package done with goes as it comes.
pub fn key_came(p: &Parts, key: &Value) -> bool {
    let now = now_ms();
    let mut kept = read_kept(p.store.as_ref(), now);
    let s = |f: &str| key.get(f).and_then(Value::as_str).unwrap_or_default().to_string();
    let share_id = s("share_id");
    if share_id.is_empty() || kept.done.contains_key(&share_id) {
        return true;
    }
    let had = kept.keys.get(&share_id).cloned();
    kept.keys.insert(
        share_id.clone(),
        KeptKey { kind: s("type"), share_id: share_id.clone(), conversation_id: s("conversation_id"), user_id: s("user_id"), at: had.as_ref().map_or(now, |h| h.at), starts: had.as_ref().map_or(0, |h| h.starts), owed: had.and_then(|h| h.owed) },
    );
    write_kept(p.store.as_ref(), kept, now);
    read_kept(p.store.as_ref(), now).keys.contains_key(&share_id)
}

/// The kind a package's key says, when it agrees with the API's listing (its conversation, sharer and kind).
fn kind_of(share: &Value, key: &KeptKey) -> Option<&'static str> {
    let kind = if key.kind == "catch_up.key" { "catch_up" } else { "share" };
    let s = |f: &str| share.get(f).and_then(Value::as_str).unwrap_or_default();
    (key.conversation_id == s("conversation_id") && key.user_id == s("from_user_id") && kind == s("kind")).then_some(kind)
}

/// Whether a package is offered: its key agrees, nothing is owed of it, and it's a share, or a catch-up past its tries.
fn offered(share: &Value, key: Option<&KeptKey>) -> bool {
    let Some(key) = key else { return false };
    match kind_of(share, key) {
        Some(kind) => key.owed.is_none() && (kind == "share" || key.starts >= MOST_STARTS),
        None => false,
    }
}

/// A package for this device, as the API lists it, and what's coming of it here.
#[derive(Clone, Debug)]
struct Incoming {
    share: Value,
    /// Its parts down so far, in order, base64.
    parts: Vec<String>,
    /// Its turn is asked for.
    queued: bool,
    tries: u32,
    timer: Option<u64>,
    /// When it was last listed or heard, in the order things came.
    seen: u64,
}

/// The packages this device receives.
#[derive(Default)]
pub struct Received {
    incoming: HashMap<String, Incoming>,
    mark: u64,
    /// The API's last list was a whole page: what's past it isn't listed until acknowledgements make room for it.
    full: bool,
    turns: u64,
}

fn share_id_of(share: &Value) -> String {
    share.get("id").and_then(Value::as_str).unwrap_or_default().to_string()
}

fn conversation_of(share: &Value) -> String {
    share.get("conversation_id").and_then(Value::as_str).unwrap_or_default().to_string()
}

impl Engine {
    // ---- Sharing ----

    /// The person's share of the conversation's history with another member, as far back as `range`, of what this
    /// device holds once the conversation's queue is applied: answered once the API took the package (or why it
    /// didn't go); its parts and keys go on up in turns of their own.
    pub fn share_history(&mut self, conversation: &str, to: &str, range: &str) -> anyhow::Result<ShareOutcome> {
        if self.state().name() != "ready" {
            return Err(CoreError::new("not_ready", "encrypted conversations aren't ready on this device").into());
        }
        self.sync(conversation, false)?;
        let identity = match api::identity(to) {
            Ok(i) => Some(i),
            Err(e) if matches!(status_of(&e), Some(403) | Some(404)) => None,
            Err(e) => return Err(e),
        };
        let devices = identity.as_ref().and_then(|i| i.get("certificates")).cloned().unwrap_or(json!([]));
        if devices.as_array().is_none_or(|a| a.is_empty()) {
            return Ok(ShareOutcome::NoDevice);
        }
        observe_users(&self.parts, &[to.to_string()])?;
        let command = json!({ "cmd": "history_share", "conversation_id": conversation, "to_user": to, "range": range, "devices": devices });
        let made = match with_identities(&self.parts, || self.parts.core_mut().share(&command)) {
            Ok(m) => m,
            Err(e) => {
                // A device the API serves that isn't on their list as this device holds it: the server's doing (M6).
                let listed = e.downcast_ref::<CoreError>().is_some_and(|c| c.extra.get("rule").and_then(Value::as_str) == Some("device_not_listed") || c.extra.get("field").and_then(Value::as_str) == Some("devices"));
                if listed {
                    log::error!("[e2e] A share's devices weren't the member's list: {e}");
                    return Ok(ShareOutcome::Refused { error: None });
                }
                return Err(e);
            }
        };
        let start = made.get("start").and_then(Value::as_i64).unwrap_or(0);
        let starts_at = crate::i18n::iso_utc(start.div_euclid(1000)).replace(".000Z", &format!(".{:03}Z", start.rem_euclid(1000)));
        let about = json!({ "to_user_id": to, "kind": "share", "range": range, "starts_at": starts_at, "size": made.get("size"), "parts": made.get("parts") });
        let id = made.get("share_id").and_then(Value::as_str).unwrap_or_default().to_string();
        let sharing = Sharing { conversation: conversation.into(), to: to.into(), made: made.clone(), taken: false, step: "put", parts_up: 0, keys_sent: HashSet::new(), tries: 0, timer: None, held: false };
        self.shares.going.insert(id.clone(), sharing);
        // The package first: the person hears how that went.
        if let Err(e) = api::put_share(conversation, &id, about) {
            log::error!("[e2e] A share of a conversation's history didn't go: {e}");
            let status = status_of(&e);
            self.share_done(&id);
            return Ok(match status {
                Some(429) => ShareOutcome::Limit { retry_after_ms: wait_after(&e, 0) },
                Some(s) if s != 0 && s < 500 => ShareOutcome::Refused { error: api_words(&e) },
                _ => ShareOutcome::Refused { error: None },
            });
        }
        if let Some(s) = self.shares.going.get_mut(&id) {
            s.taken = true;
        }
        self.share_soon(id);
        Ok(ShareOutcome::Sent { truncated: made.get("truncated").and_then(Value::as_bool).unwrap_or(false), start })
    }

    fn share_soon(&self, id: String) {
        let _ = self.jobs.send(Box::new(move |e: &mut Engine| {
            if !e.stopped && e.shares.going.contains_key(&id) {
                e.share_step(&id);
            }
        }));
    }

    /// Whether its member's changed key waits for the person's yes, which holds it, untried, until shares_again.
    fn share_held(&mut self, id: &str) -> bool {
        let Some(to) = self.shares.going.get(id).map(|s| s.to.clone()) else { return false };
        self.contacts_take();
        let held = !self.contacts.holding(&[to]).is_empty();
        if let Some(s) = self.shares.going.get_mut(id) {
            s.held = held;
        }
        held
    }

    /// From where it stopped: its parts, its key to each device (one the API no longer has, or no longer lets this
    /// user's reach, takes none), and last its completion.
    fn share_step(&mut self, id: &str) {
        let r = (|| -> anyhow::Result<bool> {
            if self.share_held(id) {
                return Ok(false);
            }
            let Some(s) = self.shares.going.get(id).cloned() else { return Ok(false) };
            let parts = s.made.get("parts").and_then(Value::as_u64).unwrap_or(0) as usize;
            if let Some(x) = self.shares.going.get_mut(id) {
                x.step = "parts";
            }
            for n in s.parts_up..parts {
                let part = self.parts.core().share_part(id, n)?;
                let bytes = STANDARD.decode(part.as_bytes())?;
                api::put_share_part(&s.conversation, id, n, &bytes)?;
                if let Some(x) = self.shares.going.get_mut(id) {
                    x.parts_up = n + 1;
                }
            }
            if self.share_held(id) {
                return Ok(false);
            }
            if let Some(x) = self.shares.going.get_mut(id) {
                x.step = "keys";
            }
            for k in s.made.get("keys").and_then(Value::as_array).cloned().unwrap_or_default() {
                let device = k.get("device_id").and_then(Value::as_str).unwrap_or_default().to_string();
                if self.shares.going.get(id).is_some_and(|x| x.keys_sent.contains(&device)) {
                    continue;
                }
                if let Err(e) = api::send_to_device(&device, k.get("message").and_then(Value::as_str).unwrap_or_default()) {
                    if !matches!(status_of(&e), Some(403) | Some(404)) {
                        return Err(e);
                    }
                }
                if let Some(x) = self.shares.going.get_mut(id) {
                    x.keys_sent.insert(device);
                }
            }
            if let Some(x) = self.shares.going.get_mut(id) {
                x.step = "complete";
            }
            api::complete_share(&s.conversation, id)?;
            Ok(true)
        })();
        match r {
            Ok(true) => self.share_done(id),
            Ok(false) => {}
            Err(e) => self.share_failed(id, e),
        }
    }

    /// A try that failed after the API took the package: one a later try may get past (the network, the server, a
    /// device's inbox full) waits and goes on with the same package, and a refusal ends it, told to the person.
    fn share_failed(&mut self, id: &str, err: anyhow::Error) {
        let Some(s) = self.shares.going.get(id).cloned() else { return };
        let status = status_of(&err);
        let full = status == Some(409) && s.step == "keys";
        if (!passing(status) && !full) || err.downcast_ref::<CoreError>().is_some() {
            log::error!("[e2e] A share of a conversation's history stopped: {err}");
            self.share_done(id);
            (self.out)(Out::ChangeRefused { conversation: s.conversation, message: id.to_string(), kind: "share" });
            return;
        }
        log::error!("[e2e] A share of a conversation's history waits for its next try: {err}");
        let wait = wait_after(&err, s.tries);
        self.shares.turns += 1;
        let turn = self.shares.turns;
        if let Some(x) = self.shares.going.get_mut(id) {
            x.tries += 1;
            x.timer = Some(turn);
        }
        let id = id.to_string();
        self.later(Duration::from_millis(wait), Box::new(move |e: &mut Engine| {
            if e.shares.going.get(&id).and_then(|s| s.timer) == Some(turn) {
                e.share_soon(id);
            }
        }));
    }

    /// It's over: the core's host lets the package go.
    fn share_done(&mut self, id: &str) {
        self.shares.going.remove(id);
        self.parts.core_mut().drop_share(id);
    }

    /// The person's yes to a contact's changed key, or their verification of the new number: the shares held go on.
    pub(super) fn shares_again(&mut self) {
        let held: Vec<String> = self.shares.going.iter().filter(|(_, s)| s.held).map(|(id, _)| id.clone()).collect();
        for id in held {
            if let Some(s) = self.shares.going.get_mut(&id) {
                s.held = false;
            }
            self.share_soon(id);
        }
    }

    /// Nothing more goes up, nor comes in.
    pub(super) fn history_stop(&mut self) {
        let ids: Vec<String> = self.shares.going.keys().cloned().collect();
        for id in ids {
            self.share_done(&id);
        }
        self.received = Received::default();
    }

    // ---- Receiving ----

    fn kept(&self) -> Kept {
        read_kept(self.parts.store.as_ref(), now_ms())
    }

    fn kept_update(&self, id: &str, change: impl FnOnce(&mut KeptKey)) {
        let now = now_ms();
        let mut kept = read_kept(self.parts.store.as_ref(), now);
        let Some(key) = kept.keys.get_mut(id) else { return };
        change(key);
        write_kept(self.parts.store.as_ref(), kept, now);
    }

    /// HISTORY_SHARE_CREATE: a package for this user, complete.
    pub(super) fn received_heard(&mut self, share: &Value) {
        let kept = self.kept();
        self.received_take(share.clone(), &kept, None);
    }

    /// At the start, at each READY, and after an acknowledgement while the API's page was whole: the API's packages for
    /// this device. One known before the list was asked that it no longer lists goes, but only from a list shorter than
    /// the API's page; the record keeps its key all the same, until its 30 days.
    pub(super) fn received_listed(&mut self) -> anyhow::Result<()> {
        let mark = self.received.mark;
        let listed = api::shares()?.as_array().cloned().unwrap_or_default();
        self.received.full = listed.len() >= LIST_PAGE;
        let ids: HashSet<String> = listed.iter().map(share_id_of).collect();
        let kept = self.kept();
        let mut told = HashSet::new();
        let gone: Vec<String> = self.received.incoming.iter().filter(|(id, i)| !self.received.full && !ids.contains(*id) && !i.queued && i.seen <= mark).map(|(id, _)| id.clone()).collect();
        for id in gone {
            self.received_let_go(&id, Some(&mut told));
        }
        for share in listed {
            self.received_take(share, &kept, Some(&mut told));
        }
        for conversation in told {
            self.offers_told(&conversation);
        }
        Ok(())
    }

    /// The keys the inbox just brought: their packages, known already, are offered or added.
    pub(super) fn received_keys(&mut self, ids: Vec<String>) {
        let kept = self.kept();
        for id in ids {
            if self.received.incoming.contains_key(&id) {
                self.received_ready(&id, &kept, None);
            }
        }
    }

    /// What the conversation offers: its newest three, by the IDs their senders made them with.
    pub fn offers_of(&self, conversation: &str) -> Vec<SharedOffer> {
        let keys = self.kept().keys;
        let mut shares: Vec<&Value> = self.received.incoming.values().map(|i| &i.share).filter(|s| conversation_of(s) == conversation && offered(s, keys.get(&share_id_of(s)))).collect();
        shares.sort_by_key(|s| std::cmp::Reverse(share_id_of(s)));
        shares
            .into_iter()
            .take(OFFERS_SHOWN)
            .map(|s| SharedOffer {
                share_id: share_id_of(s),
                conversation_id: conversation_of(s),
                from_user_id: s.get("from_user_id").and_then(Value::as_str).unwrap_or_default().into(),
                range: s.get("range").and_then(Value::as_str).filter(|r| RANGES.contains(r)).map(str::to_string),
                starts_at: s.get("starts_at").and_then(Value::as_str).unwrap_or_default().into(),
            })
            .collect()
    }

    /// What the conversation offers changed: the views read it again.
    fn offers_told(&mut self, conversation: &str) {
        let offers = self.offers_of(conversation);
        let c = conversation.to_string();
        self.with_shown(move |s| {
            if offers.is_empty() {
                s.offers.remove(&c);
            } else {
                s.offers.insert(c, offers);
            }
        });
    }

    /// The package of an offer this device shows, or the refusal of one it doesn't.
    fn received_offer(&self, id: &str) -> anyhow::Result<()> {
        let shown = self.received.incoming.get(id).is_some_and(|i| offered(&i.share, self.kept().keys.get(id)));
        if !shown {
            let mut e = CoreError::new("not_found", "this device offers no such share");
            e.extra = json!({ "what": "share" });
            return Err(e.into());
        }
        Ok(())
    }

    /// The person's yes to an offer: it comes in now. How many messages it brought; a refusal of the core's ends the
    /// offer, one a try may get past keeps it, for another yes.
    pub fn import_shared(&mut self, id: &str) -> anyhow::Result<u64> {
        if self.state().name() != "ready" {
            return Err(CoreError::new("not_ready", "encrypted conversations aren't ready on this device").into());
        }
        self.received_offer(id)?;
        match self.received_bring(id, false) {
            Ok(n) => Ok(n),
            Err(e) => {
                let words = e.to_string();
                self.received_failed(id, e);
                Err(anyhow::anyhow!(words))
            }
        }
    }

    /// The person's Dismiss of an offer: it shows no more, and the API is told this device is done with it.
    pub fn dismiss_shared(&mut self, id: &str) -> anyhow::Result<()> {
        self.received_offer(id)?;
        self.kept_update(id, |k| k.owed = Some("dismissed".into()));
        let kept = self.kept();
        self.received_ready(id, &kept, None);
        Ok(())
    }

    /// A conversation this device is no longer in: its packages go, offered or not.
    pub(super) fn received_forget(&mut self, conversation: &str) {
        let ids: Vec<String> = self.received.incoming.iter().filter(|(_, i)| conversation_of(&i.share) == conversation).map(|(id, _)| id.clone()).collect();
        for id in ids {
            self.received_let_go(&id, None);
        }
    }

    /// The device is ready again: what came meanwhile is offered, or comes in, now.
    pub(super) fn received_again(&mut self) {
        let kept = self.kept();
        let ids: Vec<String> = self.received.incoming.keys().cloned().collect();
        for id in ids {
            self.received_ready(&id, &kept, None);
        }
    }

    /// A package listed or heard: kept, and offered or added once its key is in. One done with, or past the API's
    /// caps, is never fetched.
    fn received_take(&mut self, share: Value, kept: &Kept, told: Option<&mut HashSet<String>>) {
        let id = share_id_of(&share);
        if id.is_empty() || kept.done.contains_key(&id) {
            return;
        }
        self.received.mark += 1;
        let seen = self.received.mark;
        if let Some(known) = self.received.incoming.get_mut(&id) {
            known.seen = seen;
            return self.received_ready(&id, kept, told);
        }
        let parts = share.get("parts").and_then(Value::as_u64).unwrap_or(0);
        if !(1..=MAX_SHARE_PARTS).contains(&parts) {
            return;
        }
        self.received.incoming.insert(id.clone(), Incoming { share, parts: vec![], queued: false, tries: 0, timer: None, seen });
        self.received_ready(&id, kept, told);
    }

    /// Its key is in: a share is offered; a catch-up comes in by itself while its imports failed fewer than three
    /// times, and is offered after; one whose acknowledgement is owed has it go, alone.
    fn received_ready(&mut self, id: &str, kept: &Kept, told: Option<&mut HashSet<String>>) {
        let Some(incoming) = self.received.incoming.get(id) else { return };
        let Some(key) = kept.keys.get(id) else { return };
        let Some(kind) = kind_of(&incoming.share, key) else { return };
        let conversation = conversation_of(&incoming.share);
        match told {
            Some(t) => {
                t.insert(conversation);
            }
            None => self.offers_told(&conversation),
        }
        let due = key.owed.is_some() || (kind == "catch_up" && key.starts < MOST_STARTS);
        let Some(incoming) = self.received.incoming.get_mut(id) else { return };
        if due && !incoming.queued && incoming.timer.is_none() {
            incoming.queued = true;
            let id = id.to_string();
            let _ = self.jobs.send(Box::new(move |e: &mut Engine| {
                let Some(i) = e.received.incoming.get_mut(&id) else { return };
                i.queued = false;
                if let Err(err) = e.received_bring(&id, true) {
                    e.received_failed(&id, err);
                }
            }));
        }
    }

    /// Its parts, from where an earlier try stopped; then the conversation's queue and the core's import, noted in the
    /// record before the API's acknowledgement; then that acknowledgement, which alone goes when it's all that's owed.
    /// How many messages it brought (0 once it was in already).
    fn received_bring(&mut self, id: &str, quiet: bool) -> anyhow::Result<u64> {
        let Some(incoming) = self.received.incoming.get(id).cloned() else { return Ok(0) };
        let Some(key) = self.kept().keys.get(id).cloned() else { return Ok(0) };
        if kind_of(&incoming.share, &key).is_none() {
            return Ok(0);
        }
        let conversation = conversation_of(&incoming.share);
        let mut imported = 0;
        if key.owed.is_none() {
            let total = incoming.share.get("parts").and_then(Value::as_u64).unwrap_or(0) as usize;
            for n in incoming.parts.len()..total {
                let url = api::share_part_url(id, n)?;
                let bytes = api::download(url.get("url").and_then(Value::as_str).unwrap_or_default(), SHARE_PART)?;
                if let Some(i) = self.received.incoming.get_mut(id) {
                    i.parts.push(STANDARD.encode(bytes));
                }
            }
            // Not ready now: a catch-up comes in at the next READY, which lists it again; the person's yes is refused,
            // as the source's turn refuses it.
            if self.state().name() != "ready" {
                if let Some(i) = self.received.incoming.get_mut(id) {
                    i.parts.clear();
                }
                if !quiet {
                    return Err(CoreError::new("not_ready", "encrypted conversations aren't ready on this device").into());
                }
                return Ok(0);
            }
            if let Err(e) = self.sync(&conversation, false) {
                log::error!("[e2e] A conversation's queue waits while a package comes in: {e}");
            }
            // Counted as begun before the core has it: one that fails, or never ends, counts.
            self.kept_update(id, |k| k.starts += 1);
            let parts = self.received.incoming.get_mut(id).map(|i| std::mem::take(&mut i.parts)).unwrap_or_default();
            let done = (|| -> Result<Value, CoreError> {
                let mut core = self.parts.core_mut();
                for (n, part) in parts.into_iter().enumerate() {
                    core.stash(id, n, part)?;
                }
                core.import_share(id)
            })();
            let done = match done {
                Ok(d) => d,
                // The core deletes a key once it imported its package: an import whose end wasn't noted (I2).
                Err(e) if e.code == "not_found" && e.extra.get("what").and_then(Value::as_str) == Some("share") => json!({ "imported": 0 }),
                Err(e) => return Err(e.into()),
            };
            imported = done.get("imported").and_then(Value::as_u64).unwrap_or(0);
            self.kept_update(id, |k| k.owed = Some("imported".into()));
            (self.out)(Out::Messages { conversation: conversation.clone(), ids: None, through: None, deleted: vec![] });
            self.offers_told(&conversation);
        }
        match api::ack_share(id) {
            Ok(_) => self.received_done(id),
            Err(e) if status_of(&e) == Some(404) => self.received_done(id),
            // Only the acknowledgement is left, which goes again by itself: what this try was for is done.
            Err(e) => self.received_failed(id, e),
        }
        Ok(imported)
    }

    /// A try that failed. What no try changes ends the package here, its acknowledgement owed; anything else waits, a
    /// catch-up going again by itself while its imports failed fewer than three times, a share for the person's next yes.
    fn received_failed(&mut self, id: &str, err: anyhow::Error) {
        let Some(incoming) = self.received.incoming.get(id).cloned() else { return };
        let key = self.kept().keys.get(id).cloned();
        let conversation = conversation_of(&incoming.share);
        let passes = match err.downcast_ref::<CoreError>() {
            Some(c) => ["internal", "storage", "locked", "not_ready"].contains(&c.code.as_str()) || (c.code == "not_found" && c.extra.get("what").and_then(Value::as_str) == Some("group")),
            None => !too_long(&err) && passing(status_of(&err)),
        };
        if !passes {
            log::error!("[e2e] A package of a conversation's history can't come in here: {err}");
            if key.as_ref().is_some_and(|k| k.owed.is_some()) || status_of(&err) == Some(404) {
                return self.received_done(id);
            }
            self.kept_update(id, |k| k.owed = Some("refused".into()));
            let kept = self.kept();
            return self.received_ready(id, &kept, None);
        }
        log::error!("[e2e] A package of a conversation's history waits for its next try: {err}");
        self.offers_told(&conversation);
        let again = key.as_ref().is_some_and(|k| k.owed.is_some() || (k.kind == "catch_up.key" && k.starts < MOST_STARTS));
        if !again {
            if let Some(i) = self.received.incoming.get_mut(id) {
                i.parts.clear();
            }
            return;
        }
        let wait = wait_after(&err, incoming.tries);
        self.received.turns += 1;
        let turn = self.received.turns;
        if let Some(i) = self.received.incoming.get_mut(id) {
            i.tries += 1;
            i.timer = Some(turn);
        }
        let id = id.to_string();
        self.later(Duration::from_millis(wait), Box::new(move |e: &mut Engine| {
            let Some(i) = e.received.incoming.get_mut(&id) else { return };
            if i.timer != Some(turn) {
                return;
            }
            i.timer = None;
            let kept = e.kept();
            e.received_ready(&id, &kept, None);
        }));
    }

    /// Done with: its key goes from the record and its ID stays 30 days; while the API's page was whole, the next ones
    /// are listed as its place frees.
    fn received_done(&mut self, id: &str) {
        let now = now_ms();
        let mut kept = read_kept(self.parts.store.as_ref(), now);
        kept.keys.remove(id);
        kept.done.insert(id.to_string(), now);
        write_kept(self.parts.store.as_ref(), kept, now);
        self.received_let_go(id, None);
        if self.received.full {
            let _ = self.jobs.send(Box::new(|e: &mut Engine| {
                if !e.stopped && e.state().name() == "ready" {
                    if let Err(err) = e.received_listed() {
                        log::error!("[e2e] The packages for this device wait for the next READY: {err}");
                    }
                }
            }));
        }
    }

    /// It goes from here, its parts and its wait with it: the record keeps its key.
    fn received_let_go(&mut self, id: &str, told: Option<&mut HashSet<String>>) {
        let Some(incoming) = self.received.incoming.remove(id) else { return };
        let conversation = conversation_of(&incoming.share);
        match told {
            Some(t) => {
                t.insert(conversation);
            }
            None => self.offers_told(&conversation),
        }
    }

    /// The packages of history for this device, logged when they wait.
    pub(super) fn received_listed_logged(&mut self) {
        if !matches!(self.state(), EngineState::Ready { .. }) {
            return;
        }
        if let Err(e) = self.received_listed() {
            log::error!("[e2e] The packages for this device wait for the next READY: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: &str, at: u64) -> KeptKey {
        KeptKey { kind: "history.key".into(), share_id: id.into(), conversation_id: "c".into(), user_id: "u".into(), at, starts: 0, owed: None }
    }

    #[test]
    fn the_record_keeps_30_days_and_its_most() {
        let now = 100 * DAY_MS;
        let mut kept = Kept::default();
        kept.keys.insert("old".into(), key("old", now - 31 * DAY_MS));
        kept.keys.insert("new".into(), key("new", now - DAY_MS));
        kept.done.insert("gone".into(), now - 40 * DAY_MS);
        kept.done.insert("recent".into(), now);
        let p = pruned(kept, now);
        assert!(p.keys.contains_key("new") && !p.keys.contains_key("old"));
        assert!(p.done.contains_key("recent") && !p.done.contains_key("gone"));
        let mut many = Kept::default();
        for n in 0..(KEPT_MOST + 5) {
            many.keys.insert(format!("{n}"), key(&format!("{n}"), now - n as u64));
        }
        let p = pruned(many, now);
        assert_eq!(p.keys.len(), KEPT_MOST);
        assert!(p.keys.contains_key("0") && !p.keys.contains_key(&format!("{}", KEPT_MOST + 4)));
    }

    #[test]
    fn a_key_counts_only_when_it_agrees_with_the_listing() {
        let share = json!({ "id": "s", "conversation_id": "c", "from_user_id": "u", "kind": "share", "parts": 1 });
        let k = key("s", 0);
        assert_eq!(kind_of(&share, &k), Some("share"));
        assert!(offered(&share, Some(&k)));
        let other = KeptKey { user_id: "x".into(), ..k.clone() };
        assert_eq!(kind_of(&share, &other), None);
        let catch_up = KeptKey { kind: "catch_up.key".into(), ..k.clone() };
        assert_eq!(kind_of(&share, &catch_up), None);
        let owed = KeptKey { owed: Some("dismissed".into()), ..k };
        assert!(!offered(&share, Some(&owed)));
        let cu = json!({ "id": "s", "conversation_id": "c", "from_user_id": "u", "kind": "catch_up", "parts": 1 });
        let cuk = KeptKey { kind: "catch_up.key".into(), starts: 2, ..key("s", 0) };
        assert!(!offered(&cu, Some(&cuk)));
        assert!(offered(&cu, Some(&KeptKey { starts: 3, ..cuk })));
    }

    #[test]
    fn waits_grow_to_an_hour() {
        let e = anyhow::anyhow!("no answer");
        assert_eq!(wait_after(&e, 0), RETRY_MS);
        assert_eq!(wait_after(&e, 1), 2 * RETRY_MS);
        assert_eq!(wait_after(&e, 30), RETRY_MOST_MS);
        assert!(passing(None) && passing(Some(0)) && passing(Some(503)) && passing(Some(429)) && !passing(Some(400)));
    }
}
