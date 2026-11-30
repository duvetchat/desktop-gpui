//! What this device's own database holds of a conversation's messages (engine/content.ts; «La vista de una
//! conversación»): the core's rows by the API's IDs, its own messages still being sent, and which of the API's rows a
//! conversation draws. The API lists a conversation's messages; their text and files come from here.
use serde_json::{Value, json};

use super::Parts;

/// The most IDs one `messages` takes.
const IDS_MOST: usize = 200;

/// The core's rows of these messages of the conversation: none for one it doesn't hold, or one deleted.
pub fn shown_messages(p: &Parts, conversation: &str, ids: &[String]) -> anyhow::Result<Vec<Value>> {
    let mut shown = Vec::new();
    for chunk in ids.chunks(IDS_MOST) {
        let r = p.core().handle(&json!({ "cmd": "messages", "conversation_id": conversation, "ids": chunk }))?;
        shown.extend(r.get("messages").and_then(Value::as_array).cloned().unwrap_or_default());
    }
    Ok(shown)
}

/// This device's own messages of the conversation still being sent, in the order they were made.
pub fn pending_rows(p: &Parts, conversation: &str) -> anyhow::Result<Vec<Value>> {
    let r = p.core().handle(&json!({ "cmd": "messages", "conversation_id": conversation, "limit": 100 }))?;
    let mut rows: Vec<Value> = r.get("messages").and_then(Value::as_array).cloned().unwrap_or_default().into_iter().filter(|m| m.get("status").and_then(Value::as_str) == Some("pending")).collect();
    rows.reverse();
    Ok(rows)
}

/// Whether the device holds a row of the conversation older than this number: the list pages on to it (Ruling 15).
pub fn held_before(p: &Parts, conversation: &str, seq: i64) -> anyhow::Result<bool> {
    let r = p.core().handle(&json!({ "cmd": "messages", "conversation_id": conversation, "before": seq, "limit": 1 }))?;
    Ok(r.get("messages").and_then(Value::as_array).is_some_and(|a| !a.is_empty()))
}

/// The server's notices, which a conversation draws by their own fields: a pin's (2), a call's (3), a share's (4).
const NOTICE_TYPES: [i64; 3] = [2, 3, 4];

/// Whether a conversation draws a row of the API's (#575): a message it numbered, a notice of the server's, or the
/// person's own being sent. Any other is no message a member sent: it draws nothing.
pub fn drawn_row(row: &Value, typed: bool) -> bool {
    row.get("seq").is_some_and(|s| !s.is_null()) || NOTICE_TYPES.contains(&row.get("type").and_then(Value::as_i64).unwrap_or(0)) || typed
}

/// The rows a conversation draws (Ruling 15): an encrypted row from before the user joined it that this device doesn't
/// hold goes, and the one notice above the chat says why (`before_joining`).
pub fn drawn_rows(rows: Vec<Value>, joined_as: Option<&str>, held: &dyn Fn(&str) -> bool, typed: &dyn Fn(&str, &str) -> bool) -> (Vec<Value>, bool) {
    let sent: Vec<Value> = rows.iter().filter(|r| drawn_row(r, typed(r.get("id").and_then(Value::as_str).unwrap_or_default(), r.get("author_id").and_then(Value::as_str).unwrap_or_default()))).cloned().collect();
    let Some(joined) = joined_as else { return (sent, false) };
    let drawn: Vec<Value> = sent
        .iter()
        .filter(|r| {
            let id = r.get("id").and_then(Value::as_str).unwrap_or_default();
            r.get("seq").is_none_or(Value::is_null) || id > joined || held(id)
        })
        .cloned()
        .collect();
    let before = drawn.len() < sent.len();
    (drawn, before)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_draws_numbered_rows_notices_and_its_own() {
        assert!(drawn_row(&json!({ "seq": 1 }), false));
        assert!(drawn_row(&json!({ "type": 3 }), false));
        assert!(!drawn_row(&json!({ "type": 0 }), false));
        assert!(drawn_row(&json!({}), true));
        let rows = vec![json!({ "id": "01", "seq": 1 }), json!({ "id": "05", "seq": 2 }), json!({ "id": "02", "type": 3 })];
        let (drawn, before) = drawn_rows(rows, Some("03"), &|_| false, &|_, _| false);
        assert_eq!(drawn.len(), 2);
        assert!(before);
    }
}
