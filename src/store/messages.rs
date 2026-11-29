//! lib/api/messages.ts and the room half of PaneView's loading: a room's first page and the older ones (100 a page),
//! sending with a nonce (the pending copy stands in until the API's answer or the gateway's copy replaces it), and the
//! ack, throttled to one every 3 s per room as lib/api/ack.ts sends it.
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::{AppContext, Context};
use serde_json::json;

use crate::api::{self, ANSWER_MS};
use crate::chat::model::{GatewayMessage, ReferencedMessage};
use crate::store::Store;
use crate::store::state::RoomList;

pub const PAGE: usize = 100;
const ACK_INTERVAL: Duration = Duration::from_millis(3000);

fn page(path: &str) -> anyhow::Result<Vec<GatewayMessage>> {
    let v = api::request("GET", path, None, ANSWER_MS)?;
    let mut list: Vec<GatewayMessage> = serde_json::from_value(v)?;
    // UUIDv7s sort by time: the list keeps the oldest first.
    list.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(list)
}

/// A new nonce: a UUIDv7-shaped string the API echoes back on the message it posts.
pub fn new_nonce() -> String {
    let ms = crate::common::now_ms() as u64;
    let r: u128 = fastrand::u128(..);
    let hex = format!("{:012x}{:020x}", ms & 0xffff_ffff_ffff, r & ((1u128 << 80) - 1));
    format!("{}-{}-7{}-{}-{}", &hex[0..8], &hex[8..12], &hex[13..16], &hex[16..20], &hex[20..32])
}

struct AckState {
    sent: Option<String>,
    sent_at: Option<Instant>,
    pending: Option<String>,
    waiting: bool,
}

fn acks() -> &'static Mutex<HashMap<String, AckState>> {
    static A: OnceLock<Mutex<HashMap<String, AckState>>> = OnceLock::new();
    A.get_or_init(Default::default)
}

impl Store {
    /// The room's first page, unless it's loaded or on its way; a failed one is asked again.
    pub fn load_room(&mut self, room: &str, cx: &mut Context<Self>) {
        let entry = self.state.room_messages.entry(room.to_string()).or_insert_with(|| RoomList { has_more: true, ..Default::default() });
        if entry.loading || (!entry.messages.is_empty() && !entry.failed) || (!entry.has_more && !entry.failed) {
            return;
        }
        entry.loading = true;
        entry.failed = false;
        let room = room.to_string();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let path = format!("/api/rooms/{room}/messages?count={PAGE}");
            let got = cx.background_spawn(async move { page(&path) }).await;
            let _ = this.update(cx, |this, cx| {
                let list = this.state.room_messages.entry(room.clone()).or_default();
                list.loading = false;
                match got {
                    Ok(msgs) => {
                        list.has_more = msgs.len() >= PAGE;
                        // Messages that came while the page was on its way, or are being sent, stay.
                        let mut merged = msgs;
                        for m in list.messages.drain(..) {
                            if !merged.iter().any(|x| x.id == m.id) {
                                merged.push(m);
                            }
                        }
                        merged.sort_by(|a, b| a.id.cmp(&b.id));
                        list.messages = merged;
                    }
                    Err(e) => {
                        log::warn!("[messages] first page of {room}: {e}");
                        list.failed = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The page before the oldest message loaded, once at a time.
    pub fn load_older(&mut self, room: &str, cx: &mut Context<Self>) {
        let Some(list) = self.state.room_messages.get_mut(room) else { return };
        if list.loading || !list.has_more {
            return;
        }
        let Some(oldest) = list.messages.iter().find(|m| !m.is_pending()).map(|m| m.id.clone()) else { return };
        list.loading = true;
        let room = room.to_string();
        cx.spawn(async move |this, cx| {
            let path = format!("/api/rooms/{room}/messages?count={PAGE}&before={oldest}");
            let got = cx.background_spawn(async move { page(&path) }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(list) = this.state.room_messages.get_mut(&room) else { return };
                list.loading = false;
                match got {
                    Ok(msgs) => {
                        list.has_more = msgs.len() >= PAGE;
                        let mut older: Vec<GatewayMessage> = msgs.into_iter().filter(|m| !list.messages.iter().any(|x| x.id == m.id)).collect();
                        older.append(&mut list.messages);
                        list.messages = older;
                    }
                    Err(e) => log::warn!("[messages] older page of {room}: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// handleSendMessage: the pending copy at the list's end, then the API's answer in its place. A failure leaves the
    /// copy with Retry and Dismiss (failedNonces).
    pub fn send_room_message(&mut self, room: &str, content: String, reply_to: Option<(String, bool)>, cx: &mut Context<Self>) {
        let nonce = new_nonce();
        let me = self.state.current_user.clone();
        let reference = reply_to.as_ref().map(|(id, _)| ReferencedMessage { kind: Some(0), message_id: Some(id.clone()), room_id: Some(room.to_string()), ..Default::default() });
        let now = utc_now();
        let pending = GatewayMessage {
            id: nonce.clone(),
            nonce: Some(nonce.clone()),
            room_id: Some(room.to_string()),
            author_id: me.as_ref().map(|u| u.id.clone()),
            user: me,
            content: Some(content.clone()),
            created_at: now.clone(),
            updated_at: now,
            referenced_message: reference,
            ..Default::default()
        };
        self.state.room_messages.entry(room.to_string()).or_default().messages.push(pending);
        self.failed_nonces.remove(&nonce);
        cx.notify();
        let mut body = json!({ "content": content, "nonce": nonce });
        if let Some((id, mention)) = reply_to {
            body["message_reference"] = json!({ "type": 0, "message_id": id });
            body["allowed_mentions"] = json!({ "replied_user": mention });
        }
        let room = room.to_string();
        cx.spawn(async move |this, cx| {
            let path = format!("/api/rooms/{room}/messages");
            let got = cx.background_spawn(async move { api::request("POST", &path, Some(&body), ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                match got.and_then(|v| Ok(serde_json::from_value::<GatewayMessage>(v)?)) {
                    Ok(sent) => {
                        if let Some(list) = this.state.room_messages.get_mut(&room) {
                            if let Some(at) = list.messages.iter().position(|m| m.id == nonce) {
                                if list.messages.iter().any(|m| m.id == sent.id) {
                                    list.messages.remove(at);
                                } else {
                                    list.messages[at] = sent;
                                }
                            }
                        }
                    }
                    Err(e) => {
                        log::warn!("[messages] send to {room}: {}", api::api_error(&e, "send failed"));
                        this.failed_nonces.insert(nonce.clone());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A failed send's Dismiss: its copy leaves the list.
    pub fn dismiss_failed(&mut self, room: &str, nonce: &str, cx: &mut Context<Self>) {
        if let Some(list) = self.state.room_messages.get_mut(room) {
            list.messages.retain(|m| m.id != nonce);
        }
        self.failed_nonces.remove(nonce);
        cx.notify();
    }

    /// A failed send's Retry: the same text again, under a new nonce.
    pub fn retry_failed(&mut self, room: &str, nonce: &str, cx: &mut Context<Self>) {
        let Some(m) = self.state.room_messages.get(room).and_then(|l| l.messages.iter().find(|m| m.id == nonce)).cloned() else { return };
        self.dismiss_failed(room, nonce, cx);
        let reply = m.referenced_message.and_then(|r| r.message_id).map(|id| (id, true));
        self.send_room_message(room, m.content.unwrap_or_default(), reply, cx);
    }

    /// ackRoom: the room read up to `message_id`; the unread mark and its mentions go now, the request at most every 3 s.
    pub fn ack_room(&mut self, room: &str, message_id: &str, cx: &mut Context<Self>) {
        let changed = self.state.unread_rooms.remove(room) | self.state.mention_counts.remove(room).is_some();
        if self.state.last_read_rooms.get(room).is_none_or(|r| r.as_str() < message_id) {
            self.state.last_read_rooms.insert(room.to_string(), message_id.to_string());
        }
        if changed {
            cx.notify();
        }
        let wait = {
            let mut all = acks().lock().unwrap_or_else(|e| e.into_inner());
            let st = all.entry(room.to_string()).or_insert(AckState { sent: None, sent_at: None, pending: None, waiting: false });
            if st.pending.as_deref().is_none_or(|p| message_id > p) {
                st.pending = Some(message_id.to_string());
            }
            if st.waiting {
                return;
            }
            st.waiting = true;
            st.sent_at.map(|at| ACK_INTERVAL.saturating_sub(at.elapsed())).unwrap_or_default()
        };
        let room = room.to_string();
        cx.background_spawn(async move {
            smol::Timer::after(wait).await;
            let id = {
                let mut all = acks().lock().unwrap_or_else(|e| e.into_inner());
                let Some(st) = all.get_mut(&room) else { return };
                st.waiting = false;
                match st.pending.take() {
                    Some(id) if st.sent.as_deref().is_none_or(|s| id.as_str() > s) => {
                        st.sent = Some(id.clone());
                        st.sent_at = Some(Instant::now());
                        id
                    }
                    _ => return,
                }
            };
            if let Err(e) = api::request("POST", &format!("/api/rooms/{room}/ack"), Some(&json!({ "message_id": id })), ANSWER_MS) {
                log::error!("[ack] failed for room={room} msg={id}: {e}");
            }
        })
        .detach();
    }
}

/// Now as RFC 3339 in UTC, a pending message's date.
pub fn utc_now() -> String {
    let secs = (crate::common::now_ms() / 1000) as i64;
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    // Civil from days (Howard Hinnant).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonces_are_uuid_shaped_and_now_reads_back() {
        let n = new_nonce();
        assert_eq!(n.len(), 36);
        assert_eq!(&n[14..15], "7");
        assert!(crate::i18n::parse_rfc3339(&utc_now()).is_some());
    }
}
