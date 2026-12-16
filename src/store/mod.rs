//! The store: the app's state as a GPUI entity (lib/stores.svelte.ts), fed by the gateway connection
//! (lib/api/ws/connection.ts) and the API. Views read `State` and are told of each change with `cx.notify()`.
pub mod bans;
pub mod calls;
pub mod member_pages;
pub mod messages;
pub mod state;

use std::time::{Duration, Instant};

use gpui::{App, AppContext, AsyncApp, Context, Entity, EventEmitter, Global, WeakEntity};
use serde_json::Value;

use crate::common::{client_platform, duvet_client, ws_host_url};
use crate::gateway::connection::{self, Handle, IdentifyState, Incoming, Outgoing};
use state::{Effect, State};

/// What views hear of besides a change.
#[derive(Debug, Clone)]
pub enum StoreEvent {
    /// The session ended: the window goes to sign in.
    SignedOut,
    /// A gateway event, for the views that act on it themselves.
    Gateway(String),
    /// STORAGE_TRANSFER_UPDATE's transfer.
    Transfer(Value),
    /// TEAM_UPDATE's team, as saved once its owner hands it on: Settings' Teams keep their own list.
    TeamUpdate(Value),
    /// A message that may notify (notifyMessage), from its create or its mention.
    Notify(crate::shell::notices::Notify),
    /// A deleted message: its notice goes (dropMentionNotice).
    NoticeGone(String),
    /// A voice event with its data, for the voice engine (VoiceChat's handlers).
    Voice(String, Value),
    /// A notice for the user, as a toast.
    Toast(String),
}

/// The events VoiceChat takes (connection.ts hands them on).
pub const VOICE_EVENTS: [&str; 7] = ["VOICE_JOINED", "WEBRTC_ICE_CANDIDATE", "WEBRTC_RENEGOTIATE", "WEBRTC_RENEGOTIATE_ANSWER", "VOICE_SESSION_REPLACED", "VOICE_VIDEO_REFUSED", "VOICE_MOVE"];

/// What a gateway event hands the notifications: a message that may notify, or a deleted one.
fn notify_of(kind: &str, data: &Value) -> Option<StoreEvent> {
    let s = |k: &str| data.get(k).and_then(Value::as_str).map(str::to_string);
    let notify = |room: Option<String>, conversation: Option<String>, id: Option<String>, author: Option<String>, mention: bool, message: Option<crate::chat::model::GatewayMessage>, notice: bool| {
        id.map(|message_id| StoreEvent::Notify(crate::shell::notices::Notify { room, conversation, message_id, author, mention, message, notice }))
    };
    match kind {
        "MESSAGE_CREATE" => {
            let m = serde_json::from_value::<crate::chat::model::GatewayMessage>(data.clone()).ok()?;
            notify(m.room_id.clone(), None, Some(m.id.clone()), m.author_id.clone(), false, Some(m), false)
        }
        "MENTION_CREATE" => notify(s("room_id"), None, s("message_id"), s("author_id"), true, None, false),
        // A conversation's notices: a pin's (2), a call's (3), a shared history's (4).
        "DM_MESSAGE_CREATE" => {
            let notice = matches!(data.get("type").and_then(Value::as_u64), Some(2..=4));
            notify(None, s("conversation_id"), s("id"), s("author_id"), false, None, notice)
        }
        "DM_MENTION_CREATE" => notify(None, s("conversation_id"), s("message_id"), s("author_id"), true, None, false),
        "MESSAGE_DELETE" | "DM_MESSAGE_DELETE" => s("id").or_else(|| s("message_id")).map(StoreEvent::NoticeGone),
        _ => None,
    }
}

pub struct Store {
    /// Shared with the views that read it as they render, so their copy is a count, not the whole state (every
    /// loaded message of every room, cloned once per view each frame before). It changes through `state_mut`, which
    /// copies it only while a view still holds the one before.
    pub state: std::sync::Arc<State>,
    gateway: Option<Handle>,
    last_seq: u64,
    fresh_session_wanted: bool,
    /// The device the gateway session identified with (its READY's identify).
    session_device: Option<String>,
    resume_probe: bool,
    /// When the gateway last said anything, and how long it had been quiet before that (a sleep).
    last_heard: Option<Instant>,
    pub silence_before_last: Duration,
    pub connection: u64,
    /// failedNonces: the sends that failed, whose copies show Retry and Dismiss.
    pub failed_nonces: std::collections::HashSet<String>,
    /// The chats the user is typing in, for their own row of the members list.
    pub own_typing: crate::shell::typing::OwnTyping,
    /// What each send took, by its nonce, for a Retry (retryData): kept while it may be asked again.
    pub retry_data: std::collections::HashMap<String, (String, crate::store::messages::Outgoing)>,
    /// The Spaces whose first page of members this session loaded.
    members_loaded: std::collections::HashSet<String>,
    /// The Spaces' pagers of members (stores/member-pages.svelte.ts).
    pub pages: member_pages::MemberPages,
    /// Each Space's bans as far as they're loaded (lib/bans.ts).
    pub bans: bans::Bans,
}

impl EventEmitter<StoreEvent> for Store {}

pub struct GlobalStore(pub Entity<Store>);
impl Global for GlobalStore {}

pub fn store(cx: &App) -> Entity<Store> {
    cx.global::<GlobalStore>().0.clone()
}

impl Store {
    pub fn new() -> Self {
        Store {
            state: Default::default(),
            gateway: None,
            last_seq: 0,
            fresh_session_wanted: false,
            session_device: None,
            resume_probe: false,
            last_heard: None,
            silence_before_last: Duration::ZERO,
            connection: 0,
            failed_nonces: Default::default(),
            own_typing: Default::default(),
            retry_data: Default::default(),
            members_loaded: Default::default(),
            pages: Default::default(),
            bans: Default::default(),
        }
    }

    /// The state to change. A view that still holds the state it drew from (`Arc` clones taken in a render) makes this
    /// copy it whole, so render code reads `state` and changes it only through `cx.defer` or a handler.
    pub fn state_mut(&mut self) -> &mut State {
        std::sync::Arc::make_mut(&mut self.state)
    }

    /// Opens the gateway connection (the app page's start): at once, unless the tokens are in their last hour, which
    /// the gateway would refuse; then once they're renewed.
    pub fn connect(&mut self, cx: &mut Context<Self>) {
        if self.gateway.is_some() {
            return;
        }
        let first = crate::session::renewal_first(crate::session::refreshed_at(), crate::common::now_ms());
        cx.spawn(async move |this: WeakEntity<Store>, cx: &mut AsyncApp| {
            if first {
                cx.background_spawn(async { crate::session::check(crate::session::Check::Start) }).await;
            }
            let handle = connection::start(IdentifyState {
                url: format!("{}/gateway", ws_host_url()),
                token: crate::session::token(),
                platform: client_platform().into(),
                client: duvet_client(),
                device_id: crate::e2e::store::identify_device(),
                resume: None,
            });
            let incoming = handle.incoming.clone();
            if this.update(cx, |this, _| this.gateway = Some(handle)).is_err() {
                return;
            }
            // keepSessionFresh: the 10-minute tick.
            cx.spawn({
                let this = this.clone();
                async move |cx: &mut AsyncApp| loop {
                    cx.background_executor().timer(Duration::from_secs(600)).await;
                    if this.upgrade().is_none() {
                        break;
                    }
                    cx.background_spawn(async { crate::session::check(crate::session::Check::Tick) }).await;
                }
            })
            .detach();
            while let Ok(msg) = incoming.recv().await {
                if this.update(cx, |this, cx| this.take(msg, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Whether a gateway connection is there to send on.
    pub fn connected(&self) -> bool {
        self.gateway.is_some()
    }

    pub fn send(&self, kind: &str, data: Value) {
        if let Some(g) = &self.gateway {
            if g.out.try_send(Outgoing::Message(kind.into(), data)).is_err() {
                log::warn!("[WS] {kind} not sent: the connection is gone");
            }
        }
    }

    /// placeCall (startConversationCall): CALL_INITIATE, and "Calling…" until someone answers. Nothing while the user is
    /// in a call, places one or one rings them, nor while their own call there still rings from another device. A
    /// video call rings as any call: the camera turns on as its voice joins.
    pub fn start_call(&mut self, conversation: &str, member_ids: Vec<String>, video: bool) {
        use crate::store::calls::{ActiveCall, CallState, calling_from_another_device};
        let Some(me) = self.state.current_user.clone() else { return };
        if self.state.active_call.is_some() || calling_from_another_device(conversation, &self.state.own_calls_ringing, None) {
            return;
        }
        self.state_mut().placed_call = Some((conversation.to_string(), member_ids.clone(), self.connection, false));
        self.send("CALL_INITIATE", serde_json::json!({ "conversation_id": conversation, "member_ids": member_ids }));
        self.state_mut().active_call = Some(ActiveCall {
            conversation_id: conversation.to_string(),
            initiator_id: me.id.clone(),
            initiator_name: me.name().to_string(),
            initiator_avatar: me.avatar.clone(),
            state: CallState::Calling,
            member_ids,
            video,
        });
        self.state_mut().conversations_with_calls.insert(conversation.to_string());
    }

    /// acceptCall: a CALL_ACCEPT, kept until the gateway's CALL_ACCEPTED for this user answers it.
    fn send_accept(&mut self, conversation: &str) {
        self.state_mut().pending_accept = Some((conversation.to_string(), self.connection));
        self.send("CALL_ACCEPT", serde_json::json!({ "conversation_id": conversation }));
    }

    /// The call card's Accept: the call answered, and its voice joined.
    pub fn accept_call(&mut self) {
        let Some(conv) = self.state.active_call.as_ref().map(|c| c.conversation_id.clone()) else { return };
        self.send_accept(&conv);
        if let Some(c) = self.state_mut().active_call.as_mut() {
            c.state = crate::store::calls::CallState::Connected;
        }
        crate::voice::join_call(&conv);
    }

    /// The call card's Decline.
    pub fn decline_call(&mut self) {
        let Some(conv) = self.state_mut().active_call.take().map(|c| c.conversation_id) else { return };
        self.send("CALL_DECLINE", serde_json::json!({ "conversation_id": conv }));
    }

    /// cancelCall: the call this client places stops ringing; the gateway decides the rest.
    pub fn cancel_call(&mut self) {
        let Some(conv) = self.state_mut().active_call.take().map(|c| c.conversation_id) else { return };
        self.send("CALL_CANCEL", serde_json::json!({ "conversation_id": conv }));
        self.state_mut().own_calls_ringing.remove(&conv);
        if self.state.placed_call.as_ref().is_some_and(|(c, ..)| *c == conv) {
            self.state_mut().placed_call = None;
        }
    }

    /// joinConversationCall: joins the call going on in a conversation (its banner's Join).
    pub fn join_conversation_call(&mut self, conversation: &str, member_ids: Vec<String>) {
        use crate::store::calls::{ActiveCall, CallState};
        let Some(me) = self.state.current_user.clone() else { return };
        self.send("CALL_INITIATE", serde_json::json!({ "conversation_id": conversation, "member_ids": member_ids }));
        self.send_accept(conversation);
        self.state_mut().active_call = Some(ActiveCall {
            conversation_id: conversation.to_string(),
            initiator_id: me.id.clone(),
            initiator_name: me.name().to_string(),
            initiator_avatar: me.avatar.clone(),
            state: CallState::Connected,
            member_ids,
            video: false,
        });
        crate::voice::join_call(conversation);
    }

    /// disconnectVoice: leaves the voice room or the call the user is in; a call's CALL_LEAVE first, its others staying
    /// in it.
    pub fn disconnect_voice(&mut self) {
        if let Some(c) = self.state.active_call.clone().filter(|c| c.state == crate::store::calls::CallState::Connected) {
            if crate::voice::snapshot().room.as_deref() == Some(c.conversation_id.as_str()) {
                self.send("CALL_LEAVE", serde_json::json!({ "conversation_id": c.conversation_id }));
                self.state_mut().active_call = None;
                let me = self.state.me().map(str::to_string);
                self.state_mut().call_voice_states.retain(|v| !(v.room_id == c.conversation_id && Some(v.user_id.as_str()) == me.as_deref()));
            }
        }
        crate::voice::leave();
    }

    /// sendAgain: a CALL_ACCEPT or CALL_INITIATE that went out on an earlier connection, for the call this client is
    /// still in or places, goes again on the session now known (resumed, or READY's).
    fn resend_calls(&mut self) {
        use crate::store::calls::CallState;
        let call = self.state.active_call.clone();
        if let Some((conv, on)) = self.state.pending_accept.clone() {
            if call.as_ref().map(|c| &c.conversation_id) != Some(&conv) {
                self.state_mut().pending_accept = None;
            } else if on != self.connection {
                self.send_accept(&conv);
            }
        }
        if let Some((conv, members, on, answered)) = self.state.placed_call.clone() {
            if call.as_ref().is_none_or(|c| c.conversation_id != conv || c.state != CallState::Calling) {
                self.state_mut().placed_call = None;
            } else if !answered && on != self.connection {
                self.state_mut().placed_call = Some((conv.clone(), members.clone(), self.connection, false));
                self.send("CALL_INITIATE", serde_json::json!({ "conversation_id": conv, "member_ids": members }));
            }
        }
    }

    /// nameDevice: the engine registered this installation's device, or bound this session to it: every identify names
    /// it from now on, and a gateway session identified without it starts again, once, to name it.
    pub fn name_device(&mut self) {
        let device = crate::e2e::store::identify_device();
        if device.is_none() || device == self.session_device {
            return;
        }
        self.want_fresh_session();
        self.refresh_identify();
        if let Some(g) = &self.gateway {
            let _ = g.out.try_send(Outgoing::Reconnect);
        }
    }

    /// wantFreshSession: identify skips the resume until a READY comes.
    pub fn want_fresh_session(&mut self) {
        self.fresh_session_wanted = true;
    }

    pub fn disconnect(&mut self) {
        if let Some(g) = self.gateway.take() {
            let _destroyed = g.out.try_send(Outgoing::Destroy);
        }
    }

    /// What the next identify sends: the current token, and the session to resume while there's one.
    fn refresh_identify(&self) {
        if let Some(g) = &self.gateway {
            if let Ok(mut id) = g.identify.lock() {
                id.token = crate::session::token();
                id.device_id = crate::e2e::store::identify_device();
                id.resume = match (&self.state.ws_session_token, self.last_seq > 0 && !self.fresh_session_wanted) {
                    (Some(s), true) => Some((self.last_seq, s.clone())),
                    _ => None,
                };
            }
        }
    }

    fn heard(&mut self) {
        let now = Instant::now();
        self.silence_before_last = self.last_heard.map(|t| now - t).unwrap_or_default();
        self.last_heard = Some(now);
    }

    fn take(&mut self, msg: Incoming, cx: &mut Context<Self>) {
        match msg {
            Incoming::Opened { connection, resuming } => {
                self.connection = connection;
                self.resume_probe = resuming;
            }
            Incoming::HeartbeatAck => {
                self.heard();
                // No READY before it: the session resumed, and its replay has been handled.
                if self.resume_probe {
                    self.resume_probe = false;
                    self.resend_calls();
                    cx.emit(StoreEvent::Gateway("RESUMED".into()));
                }
            }
            Incoming::CloseWithReason { code, reason } => {
                log::info!("[WS] closed by the gateway: {code} {reason}");
                // 4004: ask the API about the session now; a dead one gets a 401 there, which signs out.
                if code == 4004 {
                    cx.background_spawn(async {
                        if let Err(err) = crate::api::get::<Value>("/api/users/@me") {
                            log::warn!("[WS] Session check after a 4004 failed: {err}");
                        }
                    })
                    .detach();
                }
            }
            Incoming::Closed { attempt, failed_to_open, .. } => {
                if crate::session::token().is_none() {
                    self.disconnect();
                    cx.emit(StoreEvent::SignedOut);
                    return;
                }
                // On the first failure and every few after it, ask the API about the session.
                if failed_to_open && (attempt - 1) % connection::RECONNECTS_PER_SESSION_CHECK == 0 {
                    cx.background_spawn(async {
                        if let Err(err) = crate::api::get::<Value>("/api/users/@me") {
                            log::warn!("[WS] Session check while reconnecting failed: {err}");
                        }
                    })
                    .detach();
                }
                self.refresh_identify();
            }
            Incoming::Payload { seq, kind, data } => {
                self.heard();
                if let Some(s) = seq {
                    self.last_seq = s;
                }
                if kind == "READY" {
                    self.resume_probe = false;
                    self.last_seq = 0;
                    self.fresh_session_wanted = false;
                    // The device this session identified with: a READY after an identify that named it.
                    self.session_device = self.gateway.as_ref().and_then(|g| g.identify.lock().ok().and_then(|i| i.device_id.clone()));
                }
                // The engine hears its events first: a DM's entry reaches the core before the views ask for its text.
                crate::e2e::app::heard(&kind, &data);
                self.state_mut().silence_ms = self.silence_before_last.as_millis();
                self.state_mut().connection = self.connection;
                // A resumed session's replay, until the heartbeat's answer behind it or a READY: its messages came while
                // the connection was down, and none fades up as its list draws it (#781).
                self.state_mut().replaying = self.resume_probe;
                let effects = self.state_mut().apply(&kind, &data);
                for fx in effects {
                    self.run(fx, cx);
                }
                self.after_event(&kind, &data);
                if kind.starts_with("CONVERSATION_") {
                    self.draw_conversations();
                }
                if kind == "READY" {
                    // A CALL_ACCEPT the old session may never have got goes to this one, for a call that goes on.
                    self.resend_calls();
                }
                self.refresh_identify();
                if kind == "STORAGE_TRANSFER_UPDATE" {
                    cx.emit(StoreEvent::Transfer(data.clone()));
                }
                if kind == "TEAM_UPDATE" {
                    cx.emit(StoreEvent::TeamUpdate(data.clone()));
                }
                if let Some(ev) = notify_of(&kind, &data) {
                    cx.emit(ev);
                }
                if VOICE_EVENTS.contains(&kind.as_str()) || kind == "READY" {
                    cx.emit(StoreEvent::Voice(kind.clone(), data.clone()));
                }
                cx.emit(StoreEvent::Gateway(kind));
                cx.notify();
            }
        }
    }

    /// The API's conversations as the encryption engine just listed them: the list the views draw, which the engine
    /// reads back as what the person sees (Parts.shown).
    pub fn conversations_listed(&mut self, list: Vec<Value>, cx: &mut Context<Self>) {
        let parsed: Vec<crate::model::Conversation> = list.into_iter().filter_map(|c| serde_json::from_value(c).ok()).collect();
        self.state_mut().remember_conversation_statuses(&parsed);
        self.state_mut().conversations = parsed;
        self.draw_conversations();
        cx.notify();
    }

    /// The conversations as the views draw them, for the encryption engine (Parts.shown).
    pub fn draw_conversations(&self) {
        let drawn: Vec<Value> = self.state.conversations.iter().filter_map(|c| serde_json::to_value(c).ok()).collect();
        crate::e2e::app::draw(&drawn);
    }

    /// The person's message the API took, by the nonce they sent it with: its conversation's list has the API's copy in
    /// the place of the one being sent.
    pub fn dm_sent(&mut self, conversation: &str, nonce: &str, message: &Value, cx: &mut Context<Self>) {
        self.state_mut().dm_sent(conversation, nonce, message);
        cx.notify();
    }

    /// A change this client made and the API took, applied as its gateway event will be (a Space saved or deleted from
    /// its settings): the app shows it at once, and the event, when it comes, changes nothing more.
    pub fn apply_local(&mut self, kind: &str, data: &Value, cx: &mut Context<Self>) {
        let effects = self.state_mut().apply(kind, data);
        for fx in effects {
            self.run(fx, cx);
        }
        self.after_event(kind, data);
        cx.emit(StoreEvent::Gateway(kind.to_string()));
        cx.notify();
    }

    /// What an event does outside the state. To the member pagers: a new session forgets them all, a Space left its own,
    /// and a member joining means more to load (forgetMemberPages, memberJoined). To the user's typing: their own message
    /// ends it in its chat (endOwnTyping).
    fn after_event(&mut self, kind: &str, data: &Value) {
        self.bans_event(kind, data);
        match kind {
            "READY" => {
                self.forget_member_pages(None);
                self.forget_bans(None);
            }
            "SPACE_DELETE" => {
                if let Some(id) = data.get("id").and_then(Value::as_str) {
                    self.forget_member_pages(Some(id));
                    self.forget_bans(Some(id));
                }
            }
            "SPACE_MEMBER_ADD" => {
                if let Some(space) = data.get("space_id").and_then(Value::as_str) {
                    self.member_joined(space);
                }
            }
            "MESSAGE_CREATE" | "DM_MESSAGE_CREATE" => {
                let field = |key: &str| data.get(key).and_then(Value::as_str);
                if let Some(chat) = field("room_id").or_else(|| field("conversation_id")).filter(|_| field("author_id").is_some() && field("author_id") == self.state.me()) {
                    self.own_typing.end(chat);
                }
            }
            _ => {}
        }
    }

    fn run(&mut self, fx: Effect, cx: &mut Context<Self>) {
        use crate::api::lists;
        match fx {
            // The join and leave sounds of the room the user is in voice in (connection.ts's VOICE_STATE_UPDATE).
            Effect::VoiceComeOrGo { room, joined } => {
                if crate::voice::snapshot().room.as_deref() == Some(room.as_str()) {
                    crate::sounds::play(if joined { crate::sounds::Sound::JoinVc } else { crate::sounds::Sound::LeaveVc });
                }
            }
            Effect::Toast(text) => cx.emit(StoreEvent::Toast(text)),
            Effect::JoinCallVoice(conv) => crate::voice::join_call(&conv),
            Effect::LeaveCallVoice(conv) => {
                if crate::voice::snapshot().room.as_deref() == Some(conv.as_str()) {
                    crate::voice::leave();
                }
            }
            Effect::LoadLists => {
                // The app shows once the friends, the requests, the conversations and the levels are in, failed or not.
                cx.spawn(async move |this: WeakEntity<Store>, cx: &mut AsyncApp| {
                    let (levels, pending, sent, friends, convs) = cx
                        .background_spawn(async {
                            (
                                lists::notification_settings(),
                                lists::pending_requests(),
                                lists::sent_requests(),
                                lists::friends(),
                                lists::conversations(),
                            )
                        })
                        .await;
                    this.update(cx, |this, cx| {
                        let st = this.state_mut();
                        match levels {
                            Ok(l) => st.notification_levels = l.into_iter().map(|s| (s.target_id, s.level)).collect(),
                            Err(e) => log::error!("[WS] Failed to load notification levels on READY: {e}"),
                        }
                        match pending {
                            Ok(p) => st.pending = p,
                            Err(e) => log::error!("[WS] Failed to load friend requests on READY: {e}"),
                        }
                        match sent {
                            Ok(p) => st.sent = p,
                            Err(e) => log::error!("[WS] Failed to load sent friend requests on READY: {e}"),
                        }
                        match friends {
                            Ok(f) => {
                                st.remember_friend_statuses(&f);
                                st.friends = f;
                            }
                            Err(e) => log::error!("[WS] Failed to load friends on READY: {e}"),
                        }
                        match convs {
                            Ok(c) => {
                                st.remember_conversation_statuses(&c);
                                st.conversations = c;
                                let drawn: Vec<Value> = st.conversations.iter().filter_map(|c| serde_json::to_value(c).ok()).collect();
                                crate::e2e::app::draw(&drawn);
                            }
                            Err(e) => log::error!("[WS] Failed to load conversations on READY: {e}"),
                        }
                        st.friends_ready = true;
                        cx.notify();
                    })
                    .ok();
                    // The default stickers that gave up are tried again as they're next drawn, and Duvet's links' cards
                    // are all asked for again.
                    crate::chat::default_stickers::forget_failed();
                    crate::chat::duvet_cards::forget();
                    let (emojis, stickers, invites, _buckets) = cx
                        .background_spawn(async { (lists::my_emojis(), lists::my_stickers(), lists::team_invites(), lists::buckets()) })
                        .await;
                    this.update(cx, |this, cx| {
                        let by_space = |all: Vec<Value>| {
                            let mut m: std::collections::BTreeMap<String, Vec<Value>> = Default::default();
                            for e in all {
                                let sp = e.get("space_id").and_then(Value::as_str).unwrap_or("").to_string();
                                m.entry(sp).or_default().push(e);
                            }
                            m
                        };
                        if let Ok(e) = emojis {
                            this.state_mut().emojis = by_space(e);
                        }
                        if let Ok(s) = stickers {
                            this.state_mut().stickers = by_space(s);
                        }
                        match invites {
                            Ok(i) => this.state_mut().team_invites = i,
                            Err(e) => log::error!("[WS] Failed to load team invites on READY: {e}"),
                        }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
            Effect::MentionCounts => {
                cx.spawn(async move |this: WeakEntity<Store>, cx: &mut AsyncApp| {
                    if let Ok(c) = cx.background_spawn(async { lists::mention_counts() }).await {
                        this.update(cx, |this, cx| {
                            this.state_mut().mention_counts = c;
                            cx.notify();
                        })
                        .ok();
                    }
                })
                .detach();
            }
            Effect::FetchPending | Effect::FetchSent | Effect::FetchFriends => {
                cx.spawn(async move |this: WeakEntity<Store>, cx: &mut AsyncApp| {
                    let which = fx.clone();
                    let got = cx
                        .background_spawn(async move {
                            match which {
                                Effect::FetchPending => lists::pending_requests().map(|v| (Some(v), None, None)),
                                Effect::FetchSent => lists::sent_requests().map(|v| (None, Some(v), None)),
                                _ => lists::friends().map(|v| (None, None, Some(v))),
                            }
                        })
                        .await;
                    match got {
                        Ok((p, s, f)) => {
                            this.update(cx, |this, cx| {
                                if let Some(p) = p {
                                    this.state_mut().pending = p;
                                }
                                if let Some(s) = s {
                                    this.state_mut().sent = s;
                                }
                                if let Some(f) = f {
                                    this.state_mut().remember_friend_statuses(&f);
                                    this.state_mut().friends = f;
                                }
                                cx.notify();
                            })
                            .ok();
                        }
                        Err(e) => log::error!("[WS] Failed to refresh {fx:?}: {e}"),
                    }
                })
                .detach();
            }
            Effect::FetchConversationsFor(id) => {
                cx.spawn(async move |this: WeakEntity<Store>, cx: &mut AsyncApp| {
                    match cx.background_spawn(async { lists::conversations() }).await {
                        Ok(list) => {
                            this.update(cx, |this, cx| {
                                if let Some(conv) = list.into_iter().find(|c| c.id == id) {
                                    this.state_mut().remember_conversation_statuses(std::slice::from_ref(&conv));
                                    if !this.state.conversations.iter().any(|c| c.id == conv.id) {
                                        this.state_mut().conversations.insert(0, conv);
                                    }
                                    cx.notify();
                                }
                            })
                            .ok();
                        }
                        Err(e) => log::error!("[WS] Failed to load the group the user was added to: {e}"),
                    }
                })
                .detach();
            }
            Effect::WaitMemberRole { space, member, role, has } => self.wait_for_member_role(&space, &member, &role, has),
            Effect::LoadSpaceMembers(space) => {
                cx.spawn(async move |this: WeakEntity<Store>, cx: &mut AsyncApp| {
                    let sp = space.clone();
                    match cx.background_spawn(async move { lists::space_members(&sp) }).await {
                        Ok(rows) => {
                            this.update(cx, |this, cx| {
                                this.add_members(&space, rows);
                                cx.notify();
                            })
                            .ok();
                        }
                        Err(e) => log::error!("[WS] Failed to load a space's members: {e}"),
                    }
                })
                .detach();
            }
            Effect::LoadSpaceAssets(space) => {
                cx.spawn(async move |this: WeakEntity<Store>, cx: &mut AsyncApp| {
                    let sp = space.clone();
                    let (e, s) = cx.background_spawn(async move { (lists::space_emojis(&sp), lists::space_stickers(&sp)) }).await;
                    this.update(cx, |this, cx| {
                        if let Ok(e) = e {
                            this.state_mut().emojis.insert(space.clone(), e);
                        }
                        if let Ok(s) = s {
                            this.state_mut().stickers.insert(space.clone(), s);
                        }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
        }
    }

    /// withMemberPage: a page of members with their users joins the Space's loaded ones.
    /// loadSpaceMembers: a Space's first page of members, once a gateway session.
    pub fn load_space_members_once(&mut self, space: &str, cx: &mut Context<Self>) {
        if self.members_loaded.insert(format!("{}:{space}", self.connection)) {
            self.run(Effect::LoadSpaceMembers(space.to_string()), cx);
        }
    }

    pub fn add_members(&mut self, space: &str, rows: Vec<Value>) {
        let mut waited = vec![];
        let Some(sp) = self.state_mut().spaces.iter_mut().find(|s| s.id == space) else { return };
        for row in rows {
            let member: crate::model::GatewayMember = serde_json::from_value(row.clone()).unwrap_or_default();
            if member.id.is_empty() {
                continue;
            }
            if let Some(user) = row.get("user").and_then(|u| serde_json::from_value::<crate::model::GatewayUser>(u.clone()).ok()) {
                match sp.users.iter_mut().find(|u| u.id == user.id) {
                    Some(u) => *u = user,
                    None => sp.users.push(user),
                }
            }
            if let Some(roles) = row.get("roles").and_then(|r| serde_json::from_value::<Vec<String>>(r.clone()).ok()) {
                sp.member_roles.insert(member.user_id.clone(), roles);
            }
            let (member_id, user_id) = (member.id.clone(), member.user_id.clone());
            match sp.members.iter_mut().find(|m| m.id == member.id || m.user_id == member.user_id) {
                Some(m) => *m = member,
                None => sp.members.push(member),
            }
            waited.push((member_id, user_id));
        }
        // The role changes that waited for these members (withWaitingRoles).
        for (member, user) in waited {
            self.apply_waiting_roles(space, &member, &user);
        }
    }
}

pub fn init(cx: &mut App) {
    let s = cx.new(|_| Store::new());
    cx.set_global(GlobalStore(s));
}

#[cfg(test)]
mod tests {
    use super::*;

    // #509: the user's message ends their typing in its chat, a room or a conversation; someone else's doesn't.
    #[test]
    fn ones_own_message_ends_ones_typing_in_its_chat() {
        let mut s = Store::new();
        s.state_mut().current_user = Some(crate::model::GatewayUser { id: "me".into(), ..Default::default() });
        s.own_typing.note("room", false, 0);
        s.own_typing.note("dm", true, 0);
        let mut came = |author: &str| {
            s.after_event("MESSAGE_CREATE", &serde_json::json!({ "room_id": "room", "author_id": author }));
            s.after_event("DM_MESSAGE_CREATE", &serde_json::json!({ "conversation_id": "dm", "author_id": author }));
            (s.own_typing.recording("room", 1), s.own_typing.recording("dm", 1))
        };
        assert_eq!(came("ana"), (Some(false), Some(true)));
        assert_eq!(came("me"), (None, None));
    }
}
