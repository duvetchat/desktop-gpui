//! A device's commits (engine/commits.ts): each goes to its route, and the core is told the API's word on it, only once
//! the API gave one. Taken (2xx) is `accepted`, with its number. Only the validator's refusal (422) is `invalid`. Any
//! other answer that didn't take it is `accepted: false`, which leaves the queue to settle it. A request without an
//! answer says nothing: its caller keeps the bytes and sends them again.
use serde_json::{Value, json};

use super::Parts;
use crate::e2e::api::{status_of, update_required};

/// What came of a commit's request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    Accepted,
    /// Another commit took its epoch (409).
    Lost,
    /// The validator refused it (422).
    Invalid,
    /// The API refused the request otherwise.
    Refused,
    Unanswered,
}

/// Answers that say nothing of the commit itself: a session's renewal, a rate limit, the pause, the server.
fn passing(status: Option<u16>) -> bool {
    matches!(status, None | Some(0) | Some(401) | Some(408) | Some(429)) || status.is_some_and(|s| s >= 500)
}

/// Sends a commit the core made (`send`: its request, always with the same bytes) and tells the core the API's word.
/// A client too old (426) is thrown, the commit kept for after the update. Unanswered, the core is told nothing.
pub fn send_commit(p: &Parts, conversation: &str, send: &mut dyn FnMut() -> anyhow::Result<Value>) -> anyhow::Result<(Sent, Option<Value>)> {
    let taken = match send() {
        Ok(t) => t,
        Err(e) => {
            if update_required(&e).is_some() {
                return Err(e);
            }
            let status = status_of(&e);
            if passing(status) {
                return Ok((Sent::Unanswered, None));
            }
            let invalid = status == Some(422);
            let mut cmd = json!({ "cmd": "commit_result", "conversation_id": conversation, "accepted": false });
            if invalid {
                cmd["invalid"] = json!(true);
            }
            p.core().handle(&cmd)?;
            return Ok((if invalid { Sent::Invalid } else if status == Some(409) { Sent::Lost } else { Sent::Refused }, None));
        }
    };
    // A members route answers the member with the commit's answer inside it (`commit`).
    let seq = taken.get("seq").or_else(|| taken.pointer("/commit/seq")).cloned().unwrap_or(Value::Null);
    p.core().handle(&json!({ "cmd": "commit_result", "conversation_id": conversation, "accepted": true, "seq": seq }))?;
    Ok((Sent::Accepted, Some(taken)))
}
