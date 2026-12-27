//! What this device's own database holds of the conversations' messages, by conversation and the API's IDs, as the
//! views draw them (conversation-content.svelte.ts; «La vista de una conversación»): the rows a view shows are asked
//! for together, in the next batch, and asked again when the engine says it touched them, with how far it applied the
//! conversation's queue and from which number this device has been in its group (#643). The person's own text, as
//! typed, waits beside them until its row is there: never in a message the API wrote. The text lives in memory alone,
//! and goes as its list lets it go or the engine stops.
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, OnceLock};

use serde_json::Value;

#[derive(Default)]
struct Content {
    /// By conversation, then message ID: its row, or none for one this device doesn't hold.
    held: HashMap<String, HashMap<String, Option<Value>>>,
    /// By conversation, then ID (a message's, or a nonce while it's being sent): the text the person typed.
    typed: HashMap<String, HashMap<String, String>>,
    /// By conversation: how far the engine applied its queue (None: out of its group), once a read or an apply said.
    through: HashMap<String, Option<i64>>,
    /// By conversation: from which number this device has had a leaf in its group; it only moves on.
    joined: HashMap<String, i64>,
    /// The IDs asked for, by conversation, which a change asks for again.
    asked: HashMap<String, HashSet<String>>,
    /// The IDs the next batch asks for, by conversation.
    next: HashMap<String, HashSet<String>>,
    scheduled: bool,
}

fn content() -> MutexGuard<'static, Content> {
    static C: OnceLock<Mutex<Content>> = OnceLock::new();
    C.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// What the device holds of a message: None while not asked, Some(None) when it holds none.
pub fn held_row(conversation: &str, id: &str) -> Option<Option<Value>> {
    content().held.get(conversation).and_then(|m| m.get(id)).cloned()
}

/// The row the core holds of a message, to draw as it: one sent by the author the API names, opened.
pub fn shown_row(conversation: &str, id: &str, author: &str) -> Option<Value> {
    held_row(conversation, id).flatten().filter(|row| readable(row, author))
}

/// Whether a row of the core's holds a message of `author`, whom the API names, opened.
pub fn readable(row: &Value, author: &str) -> bool {
    row.get("status").and_then(Value::as_str) == Some("ok") && row.get("user_id").and_then(Value::as_str) == Some(author)
}

/// The text the person typed of their own message, only for a row naming them its author (#575, N-M5).
pub fn typed(conversation: &str, id: &str, author: &str, user: &str) -> Option<String> {
    if author != user {
        return None;
    }
    content().typed.get(conversation).and_then(|m| m.get(id)).cloned()
}

/// How far the engine applied the conversation's queue: None before this session's first apply.
pub fn through(conversation: &str) -> Option<Option<i64>> {
    content().through.get(conversation).copied()
}

/// From which number this device has had a leaf in the conversation's group.
pub fn joined(conversation: &str) -> Option<i64> {
    content().joined.get(conversation).copied()
}

/// The text the person typed of their own message, until its row is there.
pub fn keep_typed(conversation: &str, id: &str, text: &str) {
    content().typed.entry(conversation.to_string()).or_default().insert(id.to_string(), text.to_string());
}

/// The person's own message just sent is known by its ID now, not its nonce: the text they typed goes with it.
pub fn sent(conversation: &str, nonce: &str, message: &Value) {
    let Some(id) = message.get("id").and_then(Value::as_str) else { return };
    let mut c = content();
    let Some(text) = c.typed.get_mut(conversation).and_then(|m| m.remove(nonce)) else { return };
    let ok = c.held.get(conversation).and_then(|m| m.get(id)).and_then(|r| r.as_ref()).is_some_and(|r| r.get("status").and_then(Value::as_str) == Some("ok"));
    if !ok {
        c.typed.entry(conversation.to_string()).or_default().insert(id.to_string(), text);
    }
}

/// Its pending row went: its typed text goes with it.
pub fn drop_typed(conversation: &str, id: &str) {
    if let Some(m) = content().typed.get_mut(conversation) {
        m.remove(id);
    }
}

/// A view shows these messages of the conversation: those not asked for yet go in the next batch.
pub fn want(conversation: &str, ids: impl IntoIterator<Item = String>) {
    let mut c = content();
    let mut fresh = vec![];
    for id in ids {
        if c.asked.entry(conversation.to_string()).or_default().insert(id.clone()) {
            fresh.push(id);
        }
    }
    if fresh.is_empty() {
        return;
    }
    c.next.entry(conversation.to_string()).or_default().extend(fresh);
    schedule(c);
}

/// The engine touched these messages of the conversation (all of them without `ids`), deleted these, and says how far
/// its queue is applied: those the views asked for are asked again.
pub fn changed(conversation: &str, ids: Option<&[String]>, applied: Option<Option<i64>>, deleted: &[String]) {
    let mut c = content();
    if let Some(applied) = applied {
        c.through.insert(conversation.to_string(), applied);
    }
    let Some(known) = c.asked.get(conversation).cloned() else { return };
    let again: Vec<String> = match ids {
        Some(ids) => ids.iter().chain(deleted.iter()).filter(|id| known.contains(*id)).cloned().collect(),
        None => known.into_iter().collect(),
    };
    if again.is_empty() {
        return;
    }
    c.next.entry(conversation.to_string()).or_default().extend(again);
    schedule(c);
}

/// Every conversation's rows asked for again: as the device becomes ready, they may be there now.
pub fn refresh_all() {
    let mut c = content();
    let asked: Vec<(String, HashSet<String>)> = c.asked.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    for (conv, ids) in asked {
        c.next.entry(conv).or_default().extend(ids);
    }
    schedule(c);
}

/// letGo: the conversation's list let go of its rows, all of them or those not in `keep` (a list cut back, its window):
/// so does this, to read them again if they show again.
pub fn let_go(conversation: &str, keep: Option<&HashSet<String>>) {
    let_go_in(&mut content(), conversation, keep);
}

fn let_go_in(c: &mut Content, conversation: &str, keep: Option<&HashSet<String>>) {
    let kept = |id: &String| keep.is_some_and(|k| k.contains(id));
    for ids in [&mut c.asked, &mut c.next] {
        if let Some(set) = ids.get_mut(conversation) {
            set.retain(|id| kept(id));
            if set.is_empty() {
                ids.remove(conversation);
            }
        }
    }
    if let Some(rows) = c.held.get_mut(conversation) {
        rows.retain(|id, _| kept(id));
        if rows.is_empty() {
            c.held.remove(conversation);
        }
    }
    if keep.is_none() {
        c.through.remove(conversation);
        c.joined.remove(conversation);
    }
}

/// Everything read and typed goes: the engine stopped.
pub fn forget() {
    *content() = Content::default();
}

fn schedule(mut c: MutexGuard<'static, Content>) {
    if c.scheduled || c.next.is_empty() {
        return;
    }
    c.scheduled = true;
    let next = std::mem::take(&mut c.next);
    drop(c);
    super::app::read_rows(next);
}

/// What a batch read: its rows, how far the queue is applied and from which number this device is in the group.
pub fn take_rows(conversation: &str, ids: &[String], rows: Vec<Value>, applied: Option<Option<i64>>, leaf: Option<i64>) {
    let mut c = content();
    c.scheduled = false;
    let by_id: HashMap<String, Value> = rows.into_iter().filter_map(|r| Some((r.get("message_id")?.as_str()?.to_string(), r))).collect();
    if let Some(now) = applied {
        // A read's number fills it in or moves it on: one taken before an apply never sets back what that apply said.
        let was = c.through.get(conversation).copied();
        let fills = match (was, now) {
            (None, _) => true,
            (Some(Some(w)), Some(n)) => n > w,
            _ => false,
        };
        if fills {
            c.through.insert(conversation.to_string(), now);
        }
    }
    if let Some(leaf) = leaf {
        if c.joined.get(conversation).is_none_or(|k| leaf > *k) {
            c.joined.insert(conversation.to_string(), leaf);
        }
    }
    for id in ids {
        if !c.asked.get(conversation).is_some_and(|a| a.contains(id)) {
            continue;
        }
        let row = by_id.get(id).cloned();
        if row.as_ref().is_some_and(|r| r.get("status").and_then(Value::as_str) == Some("ok")) {
            if let Some(t) = c.typed.get_mut(conversation) {
                t.remove(id);
            }
        }
        c.held.entry(conversation.to_string()).or_default().insert(id.clone(), row);
    }
    // What was asked meanwhile goes in the next batch.
    if !c.next.is_empty() {
        schedule(c);
    }
}

/// A batch that couldn't be read: asked for again with the next change, or as the device is ready.
pub fn read_failed() {
    content().scheduled = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    // letGo with what the list keeps: the rows, and the asks, of the messages it no longer has go; how far the queue is
    // applied stays, as the conversation's list is still there. Without `keep`, everything of the conversation goes.
    #[test]
    fn a_list_cut_lets_go_of_the_rows_it_no_longer_has() {
        let mut c = Content::default();
        let ids = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<HashSet<String>>();
        c.asked.insert("conv".into(), ids(&["a", "b", "c"]));
        c.next.insert("conv".into(), ids(&["c"]));
        c.held.insert("conv".into(), [("a".to_string(), None), ("b".to_string(), Some(serde_json::json!({"status": "ok"})))].into_iter().collect());
        c.through.insert("conv".into(), Some(7));
        c.asked.insert("other".into(), ids(&["z"]));
        let_go_in(&mut c, "conv", Some(&ids(&["b"])));
        assert_eq!(c.asked.get("conv"), Some(&ids(&["b"])));
        assert!(!c.next.contains_key("conv"));
        assert_eq!(c.held.get("conv").map(|r| r.keys().cloned().collect::<HashSet<_>>()), Some(ids(&["b"])));
        assert_eq!(c.through.get("conv"), Some(&Some(7)));
        assert_eq!(c.asked.get("other"), Some(&ids(&["z"])));
        let_go_in(&mut c, "conv", None);
        assert!(!c.asked.contains_key("conv") && !c.held.contains_key("conv") && !c.through.contains_key("conv"));
    }
}
