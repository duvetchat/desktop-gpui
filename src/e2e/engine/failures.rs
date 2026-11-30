//! What a device fails to open, reported to the API by kind (engine/failures.ts; decision 40): counted, then sent with
//! the rest of its minute, one request per kind with its count. The route takes 60 an hour: its 429 stops the round, and
//! the next waits as long as it says. No ID and no content goes: only the kind.
use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::Value;

use super::Engine;
use crate::e2e::api::{self, retry_after_ms, status_of};

/// How long a failure waits for the others of its minute.
const WINDOW_MS: u64 = 60_000;
/// How long the reports wait after a 429 that doesn't say: the route's window.
const LIMITED_MS: u64 = 3_600_000;
/// The most one report counts: the rest go in the next.
const MOST: u64 = 1000;
/// What a message, an edit or a deletion that didn't open says of why: each is a kind of its own.
const UNREADABLE: [&str; 3] = ["message", "envelope", "too_large"];

/// What one entry of an apply did, as its results say.
#[derive(Clone, Debug, Default)]
pub struct EntryResult {
    pub seq: i64,
    pub kind: String,
    pub result: String,
    pub reason: Option<String>,
    pub rule: Option<String>,
}

impl EntryResult {
    pub fn of(v: &Value) -> EntryResult {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        EntryResult { seq: v.get("seq").and_then(Value::as_i64).unwrap_or(0), kind: s("kind").unwrap_or_default(), result: s("result").unwrap_or_default(), reason: s("reason"), rule: s("rule") }
    }
}

/// The kinds of what an apply's entries failed to open; never an entry the API marked deleted.
pub fn failed_kinds(results: &[EntryResult], deleted: &[i64]) -> Vec<&'static str> {
    results
        .iter()
        .filter(|r| !deleted.contains(&r.seq))
        .filter_map(|r| {
            let unread = UNREADABLE.iter().find(|k| r.reason.as_deref() == Some(**k)).copied();
            match (r.result.as_str(), r.rule.as_deref()) {
                ("undecryptable", _) => unread,
                ("rejected", Some("invalid_commit")) => Some("commit"),
                ("rejected", Some("invalid_welcome")) => Some("welcome"),
                _ => None,
            }
        })
        .collect()
}

/// The failures waiting for their report, by kind.
#[derive(Default)]
pub struct Failures {
    counts: BTreeMap<String, u64>,
    /// The wait under way, by its turn: a newer one calls it off.
    timer: Option<u64>,
    turns: u64,
}

impl Engine {
    /// One more of a kind, reported with the others of its minute.
    pub(super) fn note_failure(&mut self, kind: &str) {
        *self.failures.counts.entry(kind.to_string()).or_default() += 1;
        self.failures_wait(WINDOW_MS);
    }

    fn failures_wait(&mut self, ms: u64) {
        if self.stopped || self.failures.timer.is_some() {
            return;
        }
        self.failures.turns += 1;
        let turn = self.failures.turns;
        self.failures.timer = Some(turn);
        self.later(Duration::from_millis(ms), Box::new(move |e: &mut Engine| {
            if e.failures.timer == Some(turn) && !e.stopped {
                e.failures.timer = None;
                e.report_failures();
            }
        }));
    }

    /// Each kind's count in one request; what the API didn't take waits for the next minute. A 429 stops the round, and
    /// the next waits its Retry-After, an hour without one.
    fn report_failures(&mut self) {
        let kinds: Vec<(String, u64)> = self.failures.counts.iter().map(|(k, c)| (k.clone(), *c)).collect();
        for (kind, count) in kinds {
            let sent = count.min(MOST);
            if count == sent {
                self.failures.counts.remove(&kind);
            } else {
                self.failures.counts.insert(kind.clone(), count - sent);
            }
            if let Err(e) = api::report_decrypt_failure(&kind, Some(sent as u32)) {
                log::error!("[e2e] Failures to decrypt weren't reported ({kind}): {e}");
                *self.failures.counts.entry(kind).or_default() += sent;
                if status_of(&e) == Some(429) {
                    self.failures.timer = None;
                    return self.failures_wait(retry_after_ms(&e).unwrap_or(LIMITED_MS));
                }
            }
        }
        if !self.failures.counts.is_empty() {
            self.failures_wait(WINDOW_MS);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_counts_as_a_failure() {
        let r = |seq, result: &str, reason: Option<&str>, rule: Option<&str>| EntryResult::of(&json!({ "seq": seq, "kind": "message", "result": result, "reason": reason, "rule": rule }));
        let results = [r(1, "undecryptable", Some("message"), None), r(2, "undecryptable", Some("other"), None), r(3, "rejected", None, Some("invalid_commit")), r(4, "undecryptable", Some("envelope"), None)];
        assert_eq!(failed_kinds(&results, &[4]), ["message", "commit"]);
    }
}
