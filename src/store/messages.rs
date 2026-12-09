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

/// How many messages a list keeps on screen while its reader is at its bottom, before it's cut back to its newest page
/// (LIST_ON_SCREEN_MAX, #326): the rows above, out of sight, were drawn from every message the list held.
pub const LIST_ON_SCREEN_MAX: usize = 200;

/// How many chats' lists are kept, rooms and conversations together (capLists' 10, #866): past it, those used least
/// recently go, never one a pane shows.
pub const LISTS_MAX: usize = 10;

/// How many messages a list no pane shows takes before it goes (released, #326).
pub const LIST_RELEASED_MAX: usize = 100;

/// A list no pane shows any more: cut to its newest page when it's at the present (a jump's pages stay as they are, and
/// so does a list with a page on its way), then counting what comes to it.
pub fn let_go_of(list: &mut RoomList, now: u64) {
    if !list.has_more_below && !list.loading && !list.loading_below {
        let had = list.messages.len();
        newest_page(&mut list.messages);
        if list.messages.len() < had {
            list.has_more = true;
        }
    }
    list.released = Some(0);
    list.touched = now;
}

/// The lists that go for the rest to fit in `max`: those used least recently, never one a pane shows nor one with a
/// page on its way.
pub fn least_used(lists: &std::collections::BTreeMap<String, RoomList>, held: &std::collections::HashSet<String>, max: usize) -> Vec<String> {
    let Some(over) = lists.len().checked_sub(max).filter(|n| *n > 0) else { return vec![] };
    let mut idle: Vec<(u64, &String)> = lists.iter().filter(|(chat, l)| !held.contains(*chat) && !l.loading && !l.loading_below).map(|(c, l)| (l.touched, c)).collect();
    idle.sort();
    idle.into_iter().take(over).map(|(_, c)| c.clone()).collect()
}

/// newestPage: a list cut to its newest PAGE messages by ID, in its order, and those being sent (their ID is their
/// nonce). One of a page or less stays as it is.
pub fn newest_page(list: &mut Vec<GatewayMessage>) {
    let mut sent: Vec<String> = list.iter().filter(|m| !m.is_pending()).map(|m| m.id.clone()).collect();
    if sent.len() <= PAGE {
        return;
    }
    sent.sort();
    let oldest_kept = sent[sent.len() - PAGE].clone();
    list.retain(|m| m.is_pending() || m.id >= oldest_kept);
}
/// cut (#865): a list cut to its messages from `from` to `to` (by ID: UUIDv7s go by time), an open end where none, and
/// those being sent: its window (chat::message_window). What went before `from` loads again above (has_more), and what
/// went after `to` below, from the newest message kept (has_more_below, loaded_below_to), as a jump's pages load.
/// Whether it cut: not while a page is on its way, whose place the cut could take, nor when the newer messages would go
/// with none of the list's own kept to load them again after.
pub fn cut_list(list: &mut RoomList, from: Option<&str>, to: Option<&str>) -> bool {
    if list.loading || list.loading_below {
        return false;
    }
    let keeps = |m: &GatewayMessage| m.is_pending() || (from.is_none_or(|f| m.id.as_str() >= f) && to.is_none_or(|t| m.id.as_str() <= t));
    let older = from.is_some_and(|f| list.messages.iter().any(|m| !m.is_pending() && m.id.as_str() < f));
    let newer = to.is_some_and(|t| list.messages.iter().any(|m| !m.is_pending() && m.id.as_str() > t));
    let newest_kept = list.messages.iter().filter(|m| !m.is_pending() && keeps(*m)).map(|m| m.id.clone()).max();
    if (!older && !newer) || (newer && newest_kept.is_none()) {
        return false;
    }
    list.messages.retain(keeps);
    if older {
        list.has_more = true;
    }
    if let (true, Some(newest)) = (newer, newest_kept) {
        list.has_more_below = true;
        list.loaded_below_to = newest;
    }
    true
}

const ACK_INTERVAL: Duration = Duration::from_millis(3000);

fn page(path: &str) -> anyhow::Result<Vec<GatewayMessage>> {
    let v = api::request("GET", path, None, ANSWER_MS)?;
    let mut list: Vec<GatewayMessage> = serde_json::from_value(v)?;
    // A conversation's messages are kept under it, as a room's under the room.
    for m in list.iter_mut() {
        if m.room_id.is_none() {
            m.room_id = m.conversation_id.clone();
        }
    }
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
    /// Whether a chat is a conversation (its messages under /api/users/@me/conversations), not a room.
    pub fn is_conversation(&self, chat: &str) -> bool {
        self.state.conversations.iter().any(|c| c.id == chat)
    }

    /// The chat's routes: a conversation's or a room's.
    pub fn chat_base(&self, chat: &str) -> String {
        if self.is_conversation(chat) {
            format!("/api/users/@me/conversations/{chat}")
        } else {
            format!("/api/rooms/{chat}")
        }
    }

    /// The room's first page, unless it's loaded or on its way; a failed one is asked again.
    pub fn load_room(&mut self, room: &str, cx: &mut Context<Self>) {
        // A room loaded or on its way is only read: its view asks every frame, while other views still hold the state,
        // which a change would copy whole.
        if let Some(entry) = self.state.room_messages.get(room) {
            if entry.loading || (!entry.messages.is_empty() && !entry.failed) || (!entry.has_more && !entry.failed) {
                return;
            }
        }
        let entry = self.state_mut().room_messages.entry(room.to_string()).or_insert_with(|| RoomList { has_more: true, ..Default::default() });
        entry.loading = true;
        entry.failed = false;
        let base = self.chat_base(room);
        let room = room.to_string();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let path = format!("{base}/messages?count={PAGE}");
            let got = cx.background_spawn(async move { page(&path) }).await;
            let _ = this.update(cx, |this, cx| {
                let list = this.state_mut().room_messages.entry(room.clone()).or_default();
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

    /// trim (#326): a list cut back to its newest page once it holds more than `past` messages besides those being sent;
    /// the older ones load again from the API as the reader scrolls up to them (channelHasMore). Not while a page is on
    /// its way, whose place in the list the cut could take away, nor among a jump's pages.
    pub fn trim_room(&mut self, room: &str, past: usize, cx: &mut Context<Self>) {
        let Some(list) = self.state.room_messages.get(room) else { return };
        if list.loading || list.loading_below || list.has_more_below || list.messages.iter().filter(|m| !m.is_pending()).count() <= past {
            return;
        }
        let Some(list) = self.state_mut().room_messages.get_mut(room) else { return };
        newest_page(&mut list.messages);
        list.has_more = true;
        self.let_go_rows(room);
        cx.notify();
    }

    /// The chat's list cut to its window once its reader rests (cut_list, #865): read here and copied only when it cuts,
    /// as its view asks from its frame, while other views still hold the state.
    pub fn cut_room(&mut self, room: &str, from: Option<&str>, to: Option<&str>, cx: &mut Context<Self>) {
        let Some(mut list) = self.state.room_messages.get(room).cloned() else { return };
        if !cut_list(&mut list, from, to) {
            return;
        }
        self.state_mut().room_messages.insert(room.to_string(), list);
        self.let_go_rows(room);
        cx.notify();
    }

    /// letGo (#326, #865): a conversation's list that lost messages, cut back or to its window: the rows this device read
    /// of them go from memory too, read again if they show again.
    fn let_go_rows(&self, chat: &str) {
        if let Some(list) = self.state.room_messages.get(chat).filter(|_| self.is_conversation(chat)) {
            let kept: std::collections::HashSet<String> = list.messages.iter().map(|m| m.id.clone()).collect();
            crate::e2e::content::let_go(chat, Some(&kept));
        }
    }

    /// keep and release (#320, #326): the chats the panes show now. A list a pane let go of is cut to its newest page when
    /// it's at the present, as the source's view leaving it cuts it, and counts the messages that come to it until it
    /// goes (State::came_to); one a pane shows again is kept again. Past LISTS_MAX lists, those used least recently go.
    pub fn hold_lists(&mut self, held: &std::collections::HashSet<String>, cx: &mut Context<Self>) {
        let now = crate::common::now_ms() as u64;
        let let_go: Vec<String> = self.state.room_messages.iter().filter(|(chat, l)| !held.contains(*chat) && l.released.is_none()).map(|(c, _)| c.clone()).collect();
        let back: Vec<String> = self.state.room_messages.iter().filter(|(chat, l)| held.contains(*chat) && l.released.is_some()).map(|(c, _)| c.clone()).collect();
        if let_go.is_empty() && back.is_empty() && self.state.room_messages.len() <= LISTS_MAX {
            return;
        }
        let st = self.state_mut();
        for chat in let_go {
            if let Some(list) = st.room_messages.get_mut(&chat) {
                let_go_of(list, now);
            }
        }
        for chat in back {
            if let Some(list) = st.room_messages.get_mut(&chat) {
                list.released = None;
                list.touched = now;
            }
        }
        for chat in least_used(&st.room_messages, held, LISTS_MAX) {
            st.room_messages.remove(&chat);
        }
        cx.notify();
    }

    /// The page before the oldest message loaded, once at a time.
    /// The room's newest page again, keeping what's being sent (loadPresent).
    pub fn reload_room(&mut self, room: &str, cx: &mut Context<Self>) {
        if let Some(list) = self.state_mut().room_messages.get_mut(room) {
            list.failed = true;
            list.loading = false;
        }
        self.load_room(room, cx);
    }

    pub fn load_older(&mut self, room: &str, cx: &mut Context<Self>) {
        let Some(list) = self.state_mut().room_messages.get_mut(room) else { return };
        if list.loading || !list.has_more {
            return;
        }
        let Some(oldest) = list.messages.iter().find(|m| !m.is_pending()).map(|m| m.id.clone()) else { return };
        list.loading = true;
        let base = self.chat_base(room);
        let room = room.to_string();
        cx.spawn(async move |this, cx| {
            let path = format!("{base}/messages?count={PAGE}&before={oldest}");
            let got = cx.background_spawn(async move { page(&path) }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(list) = this.state_mut().room_messages.get_mut(&room) else { return };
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

    /// jumpToMessage: the message, the page before it and the page after it in place of the room's list, the message
    /// lit for 3 s; newer pages load as the list reaches its end.
    pub fn jump_to(&mut self, room: &str, message: &str, cx: &mut Context<Self>) {
        // An ephemeral message has no history around it to load: it's only in its room's list, where it's lit.
        if self.state.ephemeral.get(room).is_some_and(|l| l.iter().any(|m| m.id == message)) {
            if let Some(list) = self.state_mut().room_messages.get_mut(room) {
                list.highlighted = Some(message.to_string());
                cx.notify();
                self.unlight_later(room, message, cx);
            }
            return;
        }
        if let Some(list) = self.state_mut().room_messages.get_mut(room) {
            // A message the list already has, with nothing left below, is only lit.
            if !list.has_more_below && list.messages.iter().any(|m| m.id == message) {
                list.highlighted = Some(message.to_string());
                cx.notify();
                self.unlight_later(room, message, cx);
                return;
            }
        }
        let (base, conversation) = (self.chat_base(room), self.is_conversation(room));
        let (room, message) = (room.to_string(), message.to_string());
        cx.spawn(async move |this, cx| {
            let m = message.clone();
            let got = cx
                .background_spawn(async move {
                    let mut anchor: GatewayMessage = serde_json::from_value(api::request("GET", &format!("{base}/messages/{m}"), None, 10_000)?)?;
                    if anchor.room_id.is_none() {
                        anchor.room_id = anchor.conversation_id.clone();
                    }
                    let above = page(&format!("{base}/messages?count={PAGE}&before={}", anchor.id))?;
                    let below = page(&if conversation { format!("{base}/messages/after?count={PAGE}&after={}", anchor.id) } else { format!("{base}/messages?count={PAGE}&after={}&order=asc", anchor.id) })?;
                    anyhow::Ok((anchor, above, below))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match got {
                    Ok((anchor, above, below)) => {
                        let list = this.state_mut().room_messages.entry(room.clone()).or_default();
                        list.has_more = above.len() >= PAGE;
                        list.has_more_below = below.len() >= PAGE;
                        list.loaded_below_to = below.last().map(|m| m.id.clone()).unwrap_or_else(|| anchor.id.clone());
                        let mut combined: Vec<GatewayMessage> = vec![];
                        for m in above.into_iter().chain(std::iter::once(anchor)).chain(below) {
                            if !combined.iter().any(|x| x.id == m.id) {
                                combined.push(m);
                            }
                        }
                        // The messages still being sent stay.
                        combined.extend(list.messages.drain(..).filter(|m| m.is_pending()));
                        list.messages = combined;
                        list.loading = false;
                        list.failed = false;
                        list.highlighted = Some(message.clone());
                        this.unlight_later(&room, &message, cx);
                    }
                    Err(e) => log::warn!("[messages] jump in {room}: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn unlight_later(&mut self, room: &str, message: &str, cx: &mut Context<Self>) {
        let (room, message) = (room.to_string(), message.to_string());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(3)).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(list) = this.state_mut().room_messages.get_mut(&room) {
                    if list.highlighted.as_deref() == Some(message.as_str()) {
                        list.highlighted = None;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// The next page below a jump's, from the newest message its pages loaded (loadedBelowTo); a failed one is asked
    /// again 2 s later, never taken for the end.
    pub fn load_newer(&mut self, room: &str, cx: &mut Context<Self>) {
        let (base, conversation) = (self.chat_base(room), self.is_conversation(room));
        let Some(list) = self.state_mut().room_messages.get_mut(room) else { return };
        if !list.has_more_below || list.loading_below || list.loaded_below_to.is_empty() {
            return;
        }
        list.loading_below = true;
        let from = list.loaded_below_to.clone();
        let room = room.to_string();
        cx.spawn(async move |this, cx| {
            let path = if conversation { format!("{base}/messages/after?count={PAGE}&after={from}") } else { format!("{base}/messages?count={PAGE}&after={from}&order=asc") };
            let got = cx.background_spawn(async move { page(&path) }).await;
            let failed = got.is_err();
            if failed {
                cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
            }
            let _ = this.update(cx, |this, cx| {
                let Some(list) = this.state_mut().room_messages.get_mut(&room) else { return };
                list.loading_below = false;
                if let Ok(msgs) = got {
                    list.has_more_below = msgs.len() >= PAGE;
                    if let Some(last) = msgs.last() {
                        list.loaded_below_to = last.id.clone();
                    }
                    let at = list.messages.iter().position(|m| m.is_pending()).unwrap_or(list.messages.len());
                    let fresh: Vec<GatewayMessage> = msgs.into_iter().filter(|m| !list.messages.iter().any(|x| x.id == m.id)).collect();
                    list.messages.splice(at..at, fresh);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// handleSendMessage: the pending copy at the list's end, then the API's answer in its place. A failure leaves the
    /// copy with Retry and Dismiss (failedNonces).
    /// sendMessage: a pending copy under its nonce until the API's answer replaces it, then the request, JSON or, with
    /// files, a form. A send that fails keeps its copy, with Retry and Dismiss, and what it took for the Retry.
    pub fn send_room_message(&mut self, room: &str, out: Outgoing, cx: &mut Context<Self>) {
        let nonce = new_nonce();
        self.send_room_with(room, nonce, out, cx);
    }

    /// withPresent: a list on a jump's pages goes to the room's newest page, keeping the messages being sent; a list at
    /// the present stays as it is. A message sent from there and the jump to the newest message take it there.
    pub fn to_present(&mut self, room: &str, cx: &mut Context<Self>) {
        if !self.state.room_messages.get(room).is_some_and(|l| l.has_more_below) {
            return;
        }
        if let Some(list) = self.state_mut().room_messages.get_mut(room) {
            list.messages.retain(|m| m.is_pending());
            list.has_more = true;
            list.has_more_below = false;
            list.loaded_below_to.clear();
        }
        self.reload_room(room, cx);
    }

    fn send_room_with(&mut self, room: &str, nonce: String, out: Outgoing, cx: &mut Context<Self>) {
        // A message sent from a jump's pages takes the list to the room's newest page.
        self.to_present(room, cx);
        let me = self.state.current_user.clone();
        let reference = out.reply_to.as_ref().map(|(id, _)| ReferencedMessage { kind: Some(0), message_id: Some(id.clone()), room_id: Some(room.to_string()), ..Default::default() });
        let now = utc_now();
        let attachments = (!out.files.is_empty()).then(|| {
            out.files
                .iter()
                .enumerate()
                .map(|(i, f)| crate::chat::model::Attachment { id: format!("{nonce}-{i}"), filename: f.name.clone(), content_type: f.content_type.clone(), size_bytes: f.bytes.len() as u64, pending: true, ..Default::default() })
                .collect()
        });
        let pending = GatewayMessage {
            id: nonce.clone(),
            nonce: Some(nonce.clone()),
            room_id: Some(room.to_string()),
            author_id: me.as_ref().map(|u| u.id.clone()),
            user: me,
            content: Some(out.content.clone()),
            created_at: now.clone(),
            updated_at: now,
            referenced_message: reference,
            sticker_attachment_id: out.sticker.clone().filter(|s| !is_default_sticker_id(s)),
            default_sticker_id: out.sticker.clone().filter(|s| is_default_sticker_id(s)),
            attachments,
            kind: if out.voice { crate::chat::model::kind::VOICE } else { 0 },
            ..Default::default()
        };
        let list = &mut self.state_mut().room_messages.entry(room.to_string()).or_default().messages;
        list.retain(|m| m.id != nonce);
        list.push(pending);
        self.failed_nonces.remove(&nonce);
        self.retry_data.insert(nonce.clone(), (room.to_string(), out.clone()));
        cx.notify();
        if self.is_conversation(room) {
            return self.send_conversation_with(room, nonce, out, cx);
        }
        let room = room.to_string();
        cx.spawn(async move |this, cx| {
            let path = format!("/api/rooms/{room}/messages");
            let n = nonce.clone();
            let got = cx
                .background_spawn(async move {
                    if out.files.is_empty() {
                        let mut body = json!({ "content": out.content, "nonce": n });
                        if let Some((id, mention)) = &out.reply_to {
                            body["message_reference"] = json!({ "type": 0, "message_id": id });
                            body["allowed_mentions"] = json!({ "replied_user": mention });
                        }
                        if let Some(sticker) = &out.sticker {
                            body[sticker_field(sticker)] = json!(sticker);
                        }
                        api::request("POST", &path, Some(&body), ANSWER_MS)
                    } else {
                        // sendVoiceNote: its type, its nonce and its file alone.
                        let mut parts = if out.voice { vec![api::Part::Text("type".into(), "1".into()), api::Part::Text("nonce".into(), n)] } else { vec![api::Part::Text("content".into(), out.content.clone()), api::Part::Text("nonce".into(), n)] };
                        if let Some((id, mention)) = &out.reply_to {
                            parts.push(api::Part::Text("message_reference".into(), json!({ "type": 0, "message_id": id }).to_string()));
                            parts.push(api::Part::Text("allowed_mentions".into(), json!({ "replied_user": mention }).to_string()));
                        }
                        for f in &out.files {
                            parts.push(api::Part::File { name: "files".into(), filename: f.name.clone(), content_type: f.content_type.clone(), bytes: f.bytes.clone() });
                        }
                        api::send_form("POST", &path, &parts)
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match got.and_then(|v| Ok(serde_json::from_value::<GatewayMessage>(v)?)) {
                    Ok(sent) => {
                        this.retry_data.remove(&nonce);
                        if let Some(list) = this.state_mut().room_messages.get_mut(&room) {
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

    /// A conversation's message, sent through the encryption engine (ConversationView's send): only the core keeps its
    /// text, and the text the person typed shows until the core's row is there.
    fn send_conversation_with(&mut self, conversation: &str, nonce: String, out: Outgoing, cx: &mut Context<Self>) {
        crate::e2e::content::keep_typed(conversation, &nonce, &out.content);
        let mut clear = serde_json::Map::new();
        if let Some((id, mention)) = &out.reply_to {
            clear.insert("message_reference".into(), json!({ "type": 0, "message_id": id }));
            clear.insert("allowed_mentions".into(), json!({ "replied_user": mention }));
        }
        // Its sticker in the clear beside the empty envelope, a Space's or a default one (stickerFields).
        if let Some(sticker) = &out.sticker {
            clear.insert(sticker_field(sticker).into(), json!(sticker));
        }
        let text = (!out.content.is_empty()).then(|| out.content.clone());
        // Its files as the person picked them; a voice note's with its length and its waveform (voiceNoteFacts).
        let files: Vec<crate::e2e::files::OutgoingFile> = out
            .files
            .iter()
            .map(|f| {
                let mut one = crate::e2e::files::OutgoingFile { bytes: f.bytes.clone(), name: f.name.clone(), ..Default::default() };
                if out.voice {
                    if let Some((waveform, duration_ms)) = voice_note_facts(&f.bytes) {
                        one.waveform = Some(waveform);
                        one.duration_ms = Some(duration_ms);
                    }
                }
                if f.content_type.starts_with("image/") {
                    if let Some((w, h)) = crate::e2e::files::image_size(&f.bytes) {
                        one.width = Some(w as u64);
                        one.height = Some(h as u64);
                    }
                }
                one
            })
            .collect();
        let rx = crate::e2e::app::send_message(crate::e2e::engine::send::Outgoing { conversation: conversation.to_string(), nonce: nonce.clone(), text, clear, files });
        let conversation = conversation.to_string();
        cx.spawn(async move |this, cx| {
            let got = rx.recv().await.unwrap_or(Err("failed".into()));
            let _ = this.update(cx, |this, cx| {
                match got {
                    Ok(sent) => {
                        this.retry_data.remove(&nonce);
                        match sent {
                            Some(message) => this.state_mut().dm_sent(&conversation, &nonce, &message),
                            // It went already: its copy shows in its place.
                            None => {
                                if let Some(list) = this.state_mut().room_messages.get_mut(&conversation) {
                                    list.messages.retain(|m| m.id != nonce);
                                }
                            }
                        }
                    }
                    Err(code) => {
                        log::warn!("[messages] send to conversation {conversation}: {code}");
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
        if self.is_conversation(room) {
            crate::e2e::app::discard_message(room, nonce);
            crate::e2e::content::drop_typed(room, nonce);
        }
        if let Some(list) = self.state_mut().room_messages.get_mut(room) {
            list.messages.retain(|m| m.id != nonce);
        }
        self.failed_nonces.remove(nonce);
        self.retry_data.remove(nonce);
        cx.notify();
    }

    /// dropEphemeral from its note's or its menu's Dismiss: a bot's ephemeral message goes, until the app closes.
    pub fn dismiss_ephemeral(&mut self, room: &str, id: &str, cx: &mut Context<Self>) {
        self.state_mut().drop_ephemeral(room, id);
        cx.notify();
    }

    /// A failed send's Retry: its nonce again with the same text, files, reply and sticker, so the API answers with
    /// the message a first send that did go through posted (Message nonces).
    pub fn retry_failed(&mut self, room: &str, nonce: &str, cx: &mut Context<Self>) {
        let out = match self.retry_data.get(nonce) {
            Some((_, out)) => out.clone(),
            None => {
                let Some(m) = self.state.room_messages.get(room).and_then(|l| l.messages.iter().find(|m| m.id == nonce)).cloned() else { return };
                let sticker = m.sticker();
                Outgoing { content: m.content.unwrap_or_default(), reply_to: m.referenced_message.and_then(|r| r.message_id).map(|id| (id, true)), sticker, ..Default::default() }
            }
        };
        self.send_room_with(room, nonce.to_string(), out, cx);
    }

    /// ackRoom: the room read up to `message_id`; the unread mark and its mentions go now, the request at most every 3 s.
    pub fn ack_room(&mut self, room: &str, message_id: &str, cx: &mut Context<Self>) {
        let changed = self.state_mut().unread_rooms.remove(room) | self.state_mut().unread_conversations.remove(room) | self.state_mut().mention_counts.remove(room).is_some();
        if self.is_conversation(room) {
            // lastReadConvs: the conversation's read position, which acks update.
            if let Some(convs) = self.state_mut().last_read_convs.as_mut() {
                if convs.get(room).is_none_or(|r| r.as_str() < message_id) {
                    convs.insert(room.to_string(), message_id.to_string());
                }
            }
        } else if self.state.last_read_rooms.get(room).is_none_or(|r| r.as_str() < message_id) {
            self.state_mut().last_read_rooms.insert(room.to_string(), message_id.to_string());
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
        let base = self.chat_base(room);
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
            if let Err(e) = api::request("POST", &format!("{base}/ack"), Some(&json!({ "message_id": id })), ANSWER_MS) {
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

    fn message(id: &str, nonce: Option<&str>) -> GatewayMessage {
        GatewayMessage { id: id.into(), nonce: nonce.map(str::to_string), ..Default::default() }
    }

    #[test]
    fn a_list_cut_to_its_newest_page_keeps_what_is_being_sent() {
        // 250 messages the API has, in order, and two being sent (their ID is their nonce, not in time order).
        let mut list: Vec<GatewayMessage> = (0..250).map(|i| message(&format!("0193{i:04}"), None)).collect();
        list.insert(10, message("ffff-sending", Some("ffff-sending")));
        list.push(message("0000-sending", Some("0000-sending")));
        newest_page(&mut list);
        let sent: Vec<&str> = list.iter().filter(|m| !m.is_pending()).map(|m| m.id.as_str()).collect();
        assert_eq!(sent.len(), PAGE);
        assert_eq!((sent[0], sent[PAGE - 1]), ("01930150", "01930249"));
        assert_eq!(list.iter().filter(|m| m.is_pending()).count(), 2);
        // In the order the list had them.
        assert_eq!(list.last().map(|m| m.id.as_str()), Some("0000-sending"));
    }

    #[test]
    fn a_list_let_go_of_at_the_present_keeps_its_newest_page() {
        let mut list = RoomList { messages: (0..250).map(|i| message(&format!("0193{i:04}"), None)).collect(), ..Default::default() };
        let_go_of(&mut list, 7);
        assert_eq!((list.messages.len(), list.has_more, list.released, list.touched), (PAGE, true, Some(0), 7));
        // A jump's pages stay whole: the present is further down.
        let mut jumped = RoomList { messages: (0..250).map(|i| message(&format!("0193{i:04}"), None)).collect(), has_more_below: true, ..Default::default() };
        let_go_of(&mut jumped, 7);
        assert_eq!((jumped.messages.len(), jumped.released), (250, Some(0)));
    }

    // capLists (#866): the lists of the 10 chats used last, rooms and conversations together in the one map; a list a pane
    // shows never goes.
    #[test]
    fn the_lists_of_the_ten_chats_used_last_stay() {
        assert_eq!(LISTS_MAX, 10);
        let lists: std::collections::BTreeMap<String, RoomList> = (0..12u64).map(|i| (format!("chat{i:02}"), RoomList { touched: 100 - i, ..Default::default() })).collect();
        let held: std::collections::HashSet<String> = ["chat11".to_string()].into();
        // chat11 was used least recently but a pane shows it: the next two least used go.
        assert_eq!(least_used(&lists, &held, LISTS_MAX), vec!["chat10".to_string(), "chat09".to_string()]);
    }

    #[test]
    fn past_the_limit_the_lists_used_least_recently_go_never_a_shown_one() {
        let lists: std::collections::BTreeMap<String, RoomList> = [("a", 1), ("b", 5), ("c", 2), ("d", 9)].into_iter().map(|(c, t)| (c.to_string(), RoomList { touched: t, ..Default::default() })).collect();
        let held: std::collections::HashSet<String> = ["a".to_string()].into();
        // Two over: "a" is shown, so "c" and "b" go.
        assert_eq!(least_used(&lists, &held, 2), vec!["c".to_string(), "b".to_string()]);
        assert!(least_used(&lists, &held, 4).is_empty());
    }

    #[test]
    fn a_list_no_pane_shows_goes_once_enough_messages_came() {
        let mut st = crate::store::state::State::default();
        st.room_messages.insert("r".into(), RoomList { released: Some(LIST_RELEASED_MAX - 2), ..Default::default() });
        st.room_messages.insert("shown".into(), RoomList::default());
        st.came_to("r");
        assert!(st.room_messages.contains_key("r"));
        st.came_to("r");
        assert!(!st.room_messages.contains_key("r"));
        // One a pane shows counts nothing.
        for _ in 0..LIST_RELEASED_MAX {
            st.came_to("shown");
        }
        assert!(st.room_messages.contains_key("shown"));
    }

    // cut (#865): the window's messages and those being sent stay; older ones load again above, newer ones below from
    // the newest kept; nothing goes while a page is on its way, nor newer ones with no message of the list's kept.
    #[test]
    fn a_list_cut_to_its_window_loads_the_rest_again_from_its_ends() {
        let list_of = |n: usize| RoomList { messages: (0..n).map(|i| message(&format!("0193{i:04}"), None)).collect(), ..Default::default() };
        let mut list = list_of(300);
        list.messages.push(message("ffff-sending", Some("ffff-sending")));
        assert!(cut_list(&mut list, Some("01930100"), Some("01930150")));
        let sent: Vec<&str> = list.messages.iter().filter(|m| !m.is_pending()).map(|m| m.id.as_str()).collect();
        assert_eq!((sent.len(), sent[0], sent[50]), (51, "01930100", "01930150"));
        assert_eq!(list.messages.iter().filter(|m| m.is_pending()).count(), 1);
        assert_eq!((list.has_more, list.has_more_below, list.loaded_below_to.as_str()), (true, true, "01930150"));
        // Cut above alone: nothing newer goes, and the list stays at the present.
        let mut top = list_of(200);
        assert!(cut_list(&mut top, Some("01930120"), None));
        assert_eq!((top.messages.len(), top.has_more, top.has_more_below), (80, true, false));
        // Nothing to cut.
        let mut same = list_of(50);
        assert!(!cut_list(&mut same, Some("01930000"), Some("01930049")));
        assert!(!cut_list(&mut same, None, None));
        // Not while a page is on its way.
        let mut loading = RoomList { loading: true, ..list_of(300) };
        assert!(!cut_list(&mut loading, Some("01930100"), None));
        assert_eq!(loading.messages.len(), 300);
        // Newer ones never go with none of the list's own kept: nothing would load them again.
        let mut only_sending = list_of(3);
        only_sending.messages.push(message("ffff-sending", Some("ffff-sending")));
        assert!(!cut_list(&mut only_sending, None, Some("0192")));
        assert_eq!(only_sending.messages.len(), 4);
    }

    #[test]
    fn a_list_of_a_page_or_less_stays_as_it_is() {
        let mut list: Vec<GatewayMessage> = (0..PAGE).map(|i| message(&format!("0193{i:04}"), None)).collect();
        let before = list.clone();
        newest_page(&mut list);
        assert_eq!(list, before);
    }
}

/// A file of a message being written: its name, type and bytes (a File).
#[derive(Clone, Debug, PartialEq)]
pub struct DraftFile {
    pub name: String,
    pub content_type: String,
    pub bytes: Vec<u8>,
}

use crate::chat::default_stickers::{is_default_sticker_id, sticker_field};

/// What a send takes: the text, the reply and its @, a sticker (a default sticker's ID, or a Space's sticker's
/// attachment ID), the files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outgoing {
    /// A voice note (type 1): its one file and nothing else.
    pub voice: bool,
    pub content: String,
    pub reply_to: Option<(String, bool)>,
    pub sticker: Option<String>,
    pub files: Vec<DraftFile>,
}

/// A file's type as a browser gives a File one: by its name's extension.
pub fn content_type_of(name: &str) -> String {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "json" => "application/json",
        "txt" | "log" | "md" => "text/plain",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        _ => "application/octet-stream",
    }
    .to_string()
}

/// What a voice note's message says of it (voiceNoteFacts): its 64 peaks, a byte each, and its length.
pub fn voice_note_facts(bytes: &[u8]) -> Option<(Vec<u8>, u64)> {
    let decoded = crate::audio::decode::decode(bytes).ok()?;
    let samples = &decoded.samples;
    let duration_ms = (samples.len() as f64 * 1000. / crate::audio::decode::RATE as f64).round() as u64;
    let count = crate::e2e::files::WAVEFORM_SAMPLES;
    let waveform = (0..count)
        .map(|i| {
            let start = i * samples.len() / count;
            let end = ((i + 1) * samples.len() / count).max(start + 1);
            let peak = samples.get(start..end.min(samples.len())).map(|s| s.iter().fold(0f32, |m, x| m.max(x.abs()))).unwrap_or(0.);
            (peak.min(1.) * 255.).round() as u8
        })
        .collect();
    Some((waveform, duration_ms))
}
