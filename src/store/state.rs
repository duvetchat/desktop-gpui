//! The app's state (lib/stores.svelte.ts) and what each gateway event does to it (lib/api/ws/connection.ts's
//! takeEvent), as functions on `State`. What an event asks the network for comes back as `Effect`s, which the
//! store runs.
use std::collections::{BTreeMap, HashMap, HashSet};

use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::model::*;

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    FetchPending,
    FetchSent,
    FetchFriends,
    /// The conversations list again, for the one the user was added to.
    FetchConversationsFor(String),
    /// A Space's first page of members (loadSpaceMembers).
    LoadSpaceMembers(String),
    /// A role change for a member whose page hasn't come: it waits for it (withMemberRole).
    WaitMemberRole { space: String, member: String, role: String, has: bool },
    /// A Space's emojis and stickers, for one joined after READY (loadSpaceAssets).
    LoadSpaceAssets(String),
    /// The lists a new session asks for (askForLists), once READY has come.
    LoadLists,
    MentionCounts,
    /// Someone came into a voice room or left it: its sound plays when it's the room the user is in voice in.
    VoiceComeOrGo { room: String, joined: bool },
    /// A notice for the user (a call missed during another, a decline).
    Toast(String),
    /// The call's voice joins: the call was answered, or READY says it was.
    JoinCallVoice(String),
    /// The call's voice goes, where this client is in it: the call ended, or the user left its group.
    LeaveCallVoice(String),
}

/// Someone typing, or recording a voice note, in a chat.
#[derive(Debug, Clone, PartialEq)]
pub struct Typer {
    pub user_id: String,
    pub name: String,
    pub recording: bool,
    pub at: u128,
}

/// TYPING_TIMEOUT: how long a notice shows, as nothing ends one but the person's message.
pub const TYPING_TIMEOUT_MS: u128 = 5000;

/// A room's loaded messages, oldest first, and how its pages stand.
#[derive(Debug, Default, Clone)]
pub struct RoomList {
    pub messages: Vec<crate::chat::model::GatewayMessage>,
    /// Older messages are left to load.
    pub has_more: bool,
    pub loading: bool,
    /// Its first page failed (channelLoadFailed): the list says so, with Try again.
    pub failed: bool,
    /// After a jump: newer pages are left to load below, from `loaded_below_to` (channelHasMoreBelow,
    /// channelLoadedBelowTo); others' arrivals wait for the pages that reach them.
    pub has_more_below: bool,
    pub loaded_below_to: String,
    pub loading_below: bool,
    /// The message a jump went to, lit for 3 s (channelHighlightedMessage).
    pub highlighted: Option<String>,
    /// Once no pane shows the list (released): how many messages came since. At LIST_RELEASED_MAX it goes.
    pub released: Option<usize>,
    /// When the list last took a message or was let go of (ms since the epoch): past LISTS_MAX lists, those used least
    /// recently go first.
    pub touched: u64,
}

impl State {
    /// A message came to a chat's list: it's the list used last, and one no pane shows (released) goes once
    /// LIST_RELEASED_MAX came since it was let go of; the next pane to show its chat loads it again.
    pub(crate) fn came_to(&mut self, chat: &str) {
        let Some(list) = self.room_messages.get_mut(chat) else { return };
        list.touched = crate::common::now_ms() as u64;
        let Some(came) = list.released.as_mut() else { return };
        *came += 1;
        if *came >= crate::store::messages::LIST_RELEASED_MAX && !list.loading && !list.loading_below {
            self.room_messages.remove(chat);
        }
    }

    /// noteCame: a message the gateway brought into its list as one of its own, unless a resumed session's replay
    /// brings it: its row fades up as a list on screen draws it. Not the event that confirms the user's own send, which
    /// takes its copy's place.
    pub(crate) fn note_came(&mut self, id: &str) {
        if self.replaying {
            return;
        }
        let now = crate::common::now_ms();
        self.came.retain(|_, at| now.saturating_sub(*at) <= JUST_CAME_MS);
        self.came.insert(id.to_string(), now);
    }

    /// justCame: whether a message just came (note_came), at `now`.
    pub fn just_came(&self, id: &str, now: u128) -> bool {
        self.came.get(id).is_some_and(|at| now.saturating_sub(*at) <= JUST_CAME_MS)
    }

    /// keepEphemeral: an ephemeral message goes to the end of its room's, in the place of the one with its ID, and the
    /// room keeps its newest MAX_EPHEMERAL.
    fn keep_ephemeral(&mut self, room: &str, message: crate::chat::model::GatewayMessage) {
        let list = self.ephemeral.entry(room.to_string()).or_default();
        list.retain(|m| m.id != message.id);
        list.push(message);
        let over = list.len().saturating_sub(MAX_EPHEMERAL);
        list.drain(..over);
    }

    /// dropEphemeral: an ephemeral message goes, as its bot deleted it or the user dismissed it.
    pub(crate) fn drop_ephemeral(&mut self, room: &str, id: &str) {
        if let Some(list) = self.ephemeral.get_mut(room) {
            list.retain(|m| m.id != id);
            if list.is_empty() {
                self.ephemeral.remove(room);
            }
        }
    }

    /// The person's message the API took, by the nonce they sent it with (sendFollowed, a conversation's onSent): its
    /// list has the API's copy in the place of the one being sent, or after the newest when none shows.
    pub fn dm_sent(&mut self, conversation: &str, nonce: &str, message: &Value) {
        let Ok(mut sent) = serde_json::from_value::<crate::chat::model::GatewayMessage>(message.clone()) else { return };
        sent.room_id = Some(conversation.to_string());
        let Some(list) = self.room_messages.get_mut(conversation) else { return };
        if list.messages.iter().any(|m| m.id == sent.id) {
            list.messages.retain(|m| m.nonce.as_deref() != Some(nonce) || m.id == sent.id);
            return;
        }
        match list.messages.iter().position(|m| m.nonce.as_deref() == Some(nonce)) {
            Some(at) => list.messages[at] = sent,
            None => list.messages.push(sent),
        }
    }
}

/// deletedReference: what's left of a reference once its message is deleted.
fn deleted_reference(r: &crate::chat::model::ReferencedMessage) -> crate::chat::model::ReferencedMessage {
    crate::chat::model::ReferencedMessage { kind: r.kind, message_id: r.message_id.clone(), room_id: r.room_id.clone(), space_id: r.space_id.clone(), mention_author: r.mention_author, ..Default::default() }
}

/// withReaction: one user's reaction added to a message or taken back.
pub fn with_reaction(list: &mut Vec<crate::chat::model::MessageReaction>, emoji_name: &str, emoji_id: Option<&str>, user: &str, added: bool) {
    let key = emoji_id.map(str::to_string).unwrap_or_else(|| emoji_name.to_string());
    let at = list.iter().position(|r| r.key() == key);
    if added {
        match at {
            None => list.push(crate::chat::model::MessageReaction { emoji_name: emoji_name.into(), emoji_id: emoji_id.map(str::to_string), count: 1, users: vec![user.into()] }),
            Some(i) if !list[i].users.iter().any(|u| u == user) => {
                list[i].users.push(user.into());
                list[i].count = list[i].users.len() as u64;
            }
            _ => {}
        }
        return;
    }
    if let Some(i) = at {
        list[i].users.retain(|u| u != user);
        if list[i].users.is_empty() {
            list.remove(i);
        } else {
            list[i].count = list[i].users.len() as u64;
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct State {
    /// The call history once it started loading (lib/call-history.ts's callHistory), what went while its page was on
    /// its way, and the session it belongs to (forgetCalls bumps it).
    pub call_history: Option<crate::chat::calls::LoadedCalls>,
    pub calls_on_the_way: Option<crate::chat::calls::Gone>,
    pub calls_epoch: u64,
    pub current_user: Option<GatewayUser>,
    pub ws_session_token: Option<String>,
    pub spaces: Vec<Space>,
    /// userStatusCache: a user's presence by their ID, a bot's in a Space by `<user>:<space>`.
    pub statuses: HashMap<String, Presence>,
    /// The newest version of each voice state (`room:user`), whose older updates are dropped (isStaleVoiceState).
    pub voice_versions: HashMap<String, i64>,
    pub unread_rooms: HashSet<String>,
    pub last_read_rooms: BTreeMap<String, String>,
    /// lastMsgRooms: each room's newest message as READY or its read state last said (a newer one the client had loaded
    /// counts), which the line of a room with no read position goes after.
    pub last_msg_rooms: BTreeMap<String, String>,
    pub unread_conversations: HashSet<String>,
    /// None from a gateway without them.
    pub last_read_convs: Option<BTreeMap<String, String>>,
    /// newestKnownIn: the newest message the client knows of in each room and conversation: READY's, a room's read
    /// state's, and each that came since. Only a newer one moves it (knowMessage).
    pub newest_known: HashMap<String, String>,
    /// callAnswers: the conversations whose call going on the user answered from one of their devices, accepting or
    /// declining it: its notice leaves the conversation read for them, and uses the answer up.
    pub call_answers: HashSet<String>,
    pub friends: Vec<Friend>,
    pub pending: Vec<FriendRequest>,
    pub sent: Vec<FriendRequest>,
    pub conversations: Vec<Conversation>,
    pub notification_levels: BTreeMap<String, u8>,
    pub mention_counts: BTreeMap<String, u64>,
    pub activities: BTreeMap<String, Value>,
    pub emojis: BTreeMap<String, Vec<Value>>,
    pub stickers: BTreeMap<String, Vec<Value>>,
    /// Invites to developer teams waiting on the user (pendingTeamInvites).
    pub team_invites: Vec<Value>,
    /// channelMessages: each room's loaded messages, oldest first, for the rooms a view loaded.
    pub room_messages: BTreeMap<String, RoomList>,
    /// ephemeralMessages: the ephemeral messages bots sent this user, by room: only this user sees them, and they aren't
    /// the room's history, so they stay apart from it until dismissed or the app closes (keep_ephemeral).
    pub ephemeral: BTreeMap<String, Vec<crate::chat::model::GatewayMessage>>,
    /// activeTextRoomId and activeDMConvId: the text rooms and conversations the panes show while they show, whose new
    /// messages aren't unread (the app's view writes it as each frame starts: chat/reads.rs).
    pub reading: HashSet<String>,
    /// typingUsers: who said they're typing or recording in each chat, and when (ms).
    pub typing: BTreeMap<String, Vec<Typer>>,
    pub friends_ready: bool,
    pub all_spaces_ready: bool,
    expected_spaces: Option<HashSet<String>>,
    received_spaces: HashSet<String>,
    pub conversations_with_calls: HashSet<String>,
    /// activeCall: the call this client shows (ringing, placed, or connected).
    pub active_call: Option<crate::store::calls::ActiveCall>,
    /// ownCallsRinging: the user's own calls still ringing the others, which their other devices show as calling.
    pub own_calls_ringing: HashSet<String>,
    /// callVoiceStates: who is in the voice of each call this client knows of, by conversation (room_id).
    pub call_voice_states: Vec<crate::model::GatewayVoiceState>,
    /// The CALL_INITIATE of the call this client places, until the gateway shows it has the call: its conversation,
    /// whom it rings, the connection it went out on and whether its answer came (placedCall).
    pub placed_call: Option<(String, Vec<String>, u64, bool)>,
    /// The CALL_ACCEPT waiting for this user's CALL_ACCEPTED, and the connection it went out on (pendingAccept).
    pub pending_accept: Option<(String, u64)>,
    /// How long the gateway had been silent before the event being applied, and the connection it came on (set by the
    /// store before each event).
    pub silence_ms: u128,
    pub connection: u64,
    /// Whether the event being applied is a resumed session's replay, which came while the connection was down: from an
    /// identify that asks to resume until the answer to the heartbeat the gateway queues behind the replay, or a new
    /// session's READY (set by the store before each event).
    pub replaying: bool,
    /// The messages that just came (noteCame, lib/arrivals.ts, #781), by ID, and when (ms since the epoch): a gateway
    /// event's new message as it goes into its list, whose row fades up as a list on screen draws it.
    pub came: HashMap<String, u128>,
}

/// JUST_CAME_MS: how long a message counts as just come, long enough for every list on screen to draw it, and over
/// long before a list draws it again as history (a jump's pages, a page loaded above).
pub const JUST_CAME_MS: u128 = 1000;

/// MAX_EPHEMERAL: the ephemeral messages a room keeps, the newest: the API keeps 50 per person and bot, for 15 minutes.
const MAX_EPHEMERAL: usize = 50;

fn parse<T: DeserializeOwned>(data: &Value) -> Option<T> {
    match serde_json::from_value(data.clone()) {
        Ok(v) => Some(v),
        Err(err) => {
            log::warn!("[WS] event data didn't read: {err}");
            None
        }
    }
}

fn s(data: &Value, key: &str) -> Option<String> {
    data.get(key).and_then(Value::as_str).map(str::to_string)
}

pub fn space_status_key(user: &str, space: &str) -> String {
    format!("{user}:{space}")
}

/// keptPresence: offline keeps no client status.
fn kept(p: &Presence) -> Presence {
    Presence { status_id: p.status_id, client_status: if p.status_id != 0 { p.client_status.clone() } else { None } }
}

impl State {
    pub fn me(&self) -> Option<&str> {
        self.current_user.as_ref().map(|u| u.id.as_str())
    }

    /// onMemberAdded: the member the owner's addition answered, in the group's list, once.
    pub fn member_added(&mut self, conversation: &str, member: crate::model::ConversationMember) {
        for c in self.conversations.iter_mut().filter(|c| c.id == conversation) {
            if !c.members.iter().any(|m| m.id == member.id || m.user_id == member.user_id) {
                c.members.push(member.clone());
            }
        }
    }

    /// getUserOnlineStatus.
    pub fn status_of(&self, user: &str) -> u8 {
        self.statuses.get(user).map(|p| p.status_id).unwrap_or(0)
    }

    /// memberStatus: a bot's status in a Space is its entry there alone.
    pub fn member_status(&self, user: &str, space: &str, is_bot: bool) -> u8 {
        if is_bot {
            self.statuses.get(&space_status_key(user, space)).map(|p| p.status_id).unwrap_or(0)
        } else {
            self.status_of(user)
        }
    }

    pub fn mobile_only(&self, user: &str) -> bool {
        self.statuses
            .get(user)
            .and_then(|p| p.client_status.as_ref())
            .map(|c| c.platforms() == ["mobile"])
            .unwrap_or(false)
    }

    fn note_member_status(&mut self, user: &str, space: &str, p: &Presence, is_bot: Option<bool>) {
        let k = kept(p);
        if is_bot != Some(true) {
            self.statuses.insert(user.to_string(), k.clone());
        }
        if is_bot != Some(false) {
            self.statuses.insert(space_status_key(user, space), k);
        }
    }

    fn remember(&mut self, listed: Vec<(String, Option<u8>, Option<ClientStatus>)>) {
        for (user, status, client) in listed {
            if let Some(st) = status.filter(|s| *s != 0) {
                if !self.statuses.contains_key(&user) {
                    self.statuses.insert(user, kept(&Presence { status_id: st, client_status: client }));
                }
            }
        }
    }

    /// rememberFriendStatuses: only for users the gateway hasn't told the app about.
    pub fn remember_friend_statuses(&mut self, list: &[Friend]) {
        let me = self.me().map(str::to_string);
        let listed = list
            .iter()
            .map(|f| {
                let other = if Some(f.sender_id.as_str()) == me.as_deref() { &f.recipient_id } else { &f.sender_id };
                (other.clone(), Some(f.status_id), f.client_status.clone())
            })
            .collect();
        self.remember(listed);
    }

    pub fn remember_conversation_statuses(&mut self, list: &[Conversation]) {
        let me = self.me().map(str::to_string);
        let listed = list
            .iter()
            .flat_map(|c| c.members.iter())
            .filter(|m| Some(m.user_id.as_str()) != me.as_deref())
            .map(|m| (m.user_id.clone(), m.status_id, m.client_status.clone()))
            .collect();
        self.remember(listed);
    }

    /// withRoomReadStates: rooms' read states from the gateway (a ROOM_CREATE's, a SPACE_CREATE's) in place of what the
    /// client had of them: a newer message the client already has keeps its room unread, and is its newest.
    fn apply_room_read_states(&mut self, states: &BTreeMap<String, RoomReadState>) {
        for (room, st) in states {
            if let Some(m) = &st.last_msg {
                self.know(room, m);
            }
            let loaded = self.room_messages.get(room).and_then(|l| l.messages.iter().filter(|m| !m.is_pending()).map(|m| m.id.clone()).max());
            let newer = loaded.filter(|n| n.as_str() > st.last_msg.as_deref().unwrap_or(""));
            if st.unread || newer.is_some() {
                self.unread_rooms.insert(room.clone());
            } else {
                self.unread_rooms.remove(room);
            }
            match &st.last_read {
                Some(r) => self.last_read_rooms.insert(room.clone(), r.clone()),
                None => self.last_read_rooms.remove(room),
            };
            match newer.or_else(|| st.last_msg.clone()) {
                Some(m) => self.last_msg_rooms.insert(room.clone(), m),
                None => self.last_msg_rooms.remove(room),
            };
        }
    }

    /// knowMessage: a message of a room or conversation, by the API's ID, known there: only a newer one moves the mark.
    pub(crate) fn know(&mut self, chat: &str, id: &str) {
        if !id.is_empty() && self.newest_known.get(chat).is_none_or(|k| id > k.as_str()) {
            self.newest_known.insert(chat.to_string(), id.to_string());
        }
    }

    /// readCallNotice: a call notice that comes leaves its conversation read, up to it, for a user who saw the call (they
    /// were in it, or answered it from one of their devices); for one who missed it, it's news like any message. The
    /// conversation on screen (`open`) shows its own unread state: only its read position moves, which keeps the line off
    /// a call it saw.
    fn read_call_notice(&mut self, conv: &str, notice: &str, call: &crate::chat::calls::CallNotice, open: bool) {
        let answered = self.call_answers.remove(conv);
        let seen = self.me().is_some_and(|me| crate::chat::calls::call_notice_seen(call, me, answered));
        self.read_conversation_up_to(conv, notice, seen, open);
    }

    /// readConversationUpTo: a conversation's read state once a message comes that the user saw, or not: a call notice
    /// (read_call_notice), or one of their own, from any of their devices, which the API reads for them (api#473).
    fn read_conversation_up_to(&mut self, conv: &str, message: &str, seen: bool, open: bool) {
        let listed = self.room_messages.get(conv).map(|l| l.messages.as_slice()).unwrap_or_default();
        let newest = crate::chat::calls::newest_besides_notice(message, listed, self.newest_known.get(conv).map(String::as_str));
        let last_read = self.last_read_convs.as_ref().and_then(|p| p.get(conv)).cloned();
        let (unread, read_to) = crate::chat::calls::read_after_call_notice(self.unread_conversations.contains(conv), last_read.as_deref(), message, seen, newest.as_deref());
        if let (Some(positions), Some(to)) = (self.last_read_convs.as_mut(), read_to) {
            positions.insert(conv.to_string(), to);
        }
        if open {
            return;
        }
        if unread {
            self.unread_conversations.insert(conv.to_string());
        } else {
            self.unread_conversations.remove(conv);
            // Read, its mentions are too: the API counts only those after the read position.
            self.mention_counts.remove(conv);
        }
    }

    /// readOwnRoomMessage: a room's read state once a message of the user's own comes from another of their devices,
    /// which the API reads for them (api#473): read up to it, unread only for a newer message known there. For a room off
    /// screen: the one on screen acks as it shows, and keeps its line for the visit.
    fn read_own_room_message(&mut self, room: &str, message: &str) {
        let listed = self.room_messages.get(room).map(|l| l.messages.as_slice()).unwrap_or_default();
        let newest = crate::chat::calls::newest_besides_notice(message, listed, self.newest_known.get(room).map(String::as_str));
        let (unread, read_to) = crate::chat::calls::read_after_call_notice(self.unread_rooms.contains(room), self.last_read_rooms.get(room).map(String::as_str), message, true, newest.as_deref());
        if let Some(to) = read_to {
            self.last_read_rooms.insert(room.to_string(), to);
        }
        if unread {
            self.unread_rooms.insert(room.to_string());
        } else {
            self.unread_rooms.remove(room);
            self.mention_counts.remove(room);
        }
    }

    pub fn apply(&mut self, kind: &str, data: &Value) -> Vec<Effect> {
        let mut fx = vec![];
        match kind {
            "READY" => {
                let Some(r) = parse::<Ready>(data) else { return fx };
                self.current_user = Some(r.user.clone());
                self.ws_session_token = Some(r.session_token.clone());
                self.activities.clear();
                self.statuses.clear();
                self.unread_rooms = r.unread_rooms.clone().unwrap_or_default().into_iter().collect();
                self.last_read_rooms = r.last_read_rooms.clone().unwrap_or_default();
                self.last_msg_rooms = r.last_msg_rooms.clone().unwrap_or_default();
                self.unread_conversations = r.unread_convs.clone().unwrap_or_default().into_iter().collect();
                self.last_read_convs = r.last_read_convs.clone();
                for (chat, id) in r.last_msg_rooms.iter().chain(r.last_msg_convs.iter()).flatten() {
                    self.know(chat, id);
                }
                let calls: Vec<crate::store::calls::ListedCall> = data.get("active_calls").cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
                // A call it lists still ringing the user, they haven't answered: an answer kept there was to an earlier one.
                for call in calls.iter().filter(|c| c.ringing == Some(true)) {
                    self.call_answers.remove(&call.conversation_id);
                }
                let _ = &r.active_calls;
                fx.extend(self.calls_on_ready(&calls));
                self.spaces.clear();
                self.friends_ready = false;
                self.all_spaces_ready = false;
                self.expected_spaces = Some(r.guild_ids.iter().cloned().collect());
                self.received_spaces.clear();
                if r.guild_ids.is_empty() {
                    self.all_spaces_ready = true;
                }
                // forgetCalls: the time away's notices never came.
                self.call_history = None;
                self.calls_on_the_way = None;
                self.calls_epoch += 1;
                fx.push(Effect::LoadLists);
                fx.push(Effect::MentionCounts);
            }
            "SPACE_CREATE" => {
                let Some(p) = parse::<SpaceCreatePayload>(data) else { return fx };
                let me = self.current_user.clone();
                let self_member = me.as_ref().map(|u| GatewayMember {
                    id: u.id.clone(),
                    space_id: p.space.id.clone(),
                    user_id: u.id.clone(),
                    alias: None,
                    created_at: p.space.created_at.clone(),
                    updated_at: p.space.updated_at.clone(),
                });
                let space = Space {
                    id: p.space.id.clone(),
                    name: p.space.name.clone(),
                    description: p.space.description.clone(),
                    banner: p.space.banner.clone(),
                    icon: p.space.icon.clone(),
                    owner_id: p.space.owner_id.clone(),
                    locale: p.space.locale.clone(),
                    default_notifications: p.space.default_notifications,
                    member: self_member.clone(),
                    member_roles: p.member_roles.clone(),
                    room_overwrites: p.overwrites.clone().map(|o| o.into_values().flatten().collect()).unwrap_or_default(),
                    rooms: p.rooms.values().cloned().collect(),
                    members: self_member.into_iter().collect(),
                    roles: p.roles_permissions.values().cloned().collect(),
                    users: me.into_iter().collect(),
                    voice_states: p.voice_states.clone().unwrap_or_default(),
                    created_at: p.space.created_at.clone(),
                    updated_at: p.space.updated_at.clone(),
                };
                if let Some(acts) = &p.activities {
                    for (u, a) in acts {
                        self.activities.insert(u.clone(), a.clone());
                    }
                }
                if let Some(st) = &p.member_statuses {
                    for (uid, status) in st {
                        let client = p.member_client_status.as_ref().and_then(|c| c.get(uid)).cloned();
                        self.note_member_status(uid, &space.id, &Presence { status_id: *status, client_status: client }, None);
                    }
                }
                // withSpaceCreate: a later one replaces the earlier, keeping its loaded members and users.
                if let Some(at) = self.spaces.iter().position(|x| x.id == space.id) {
                    let old = &self.spaces[at];
                    let (member, members, users) = (old.member.clone(), old.members.clone(), old.users.clone());
                    self.spaces[at] = Space { member, members, users, ..space.clone() };
                } else {
                    self.spaces.push(space.clone());
                }
                if let Some(rs) = &p.read_states {
                    self.apply_room_read_states(rs);
                }
                let expected = self.expected_spaces.as_ref().map(|e| e.contains(&space.id)).unwrap_or(false);
                if !expected || self.received_spaces.contains(&space.id) {
                    fx.push(Effect::LoadSpaceAssets(space.id.clone()));
                }
                self.received_spaces.insert(space.id.clone());
                if let Some(e) = &self.expected_spaces {
                    if e.iter().all(|id| self.received_spaces.contains(id)) {
                        self.all_spaces_ready = true;
                    }
                }
            }
            "SPACE_DELETE" => {
                let Some(id) = s(data, "id") else { return fx };
                self.spaces.retain(|x| x.id != id);
                let suffix = space_status_key("", &id);
                self.statuses.retain(|k, _| !k.ends_with(&suffix));
                self.emojis.remove(&id);
                self.stickers.remove(&id);
            }
            "SPACE_UPDATE" => {
                let id = s(data, "id").unwrap_or_default();
                if let Some(sp) = self.spaces.iter_mut().find(|x| x.id == id) {
                    if let Some(n) = s(data, "name") {
                        sp.name = n;
                    }
                    if let Some(v) = data.get("description") {
                        sp.description = v.as_str().map(str::to_string);
                    }
                    for (key, field) in [("icon", &mut sp.icon), ("banner", &mut sp.banner), ("locale", &mut sp.locale)] {
                        if let Some(v) = data.get(key) {
                            *field = v.as_str().map(str::to_string);
                        }
                    }
                    if let Some(d) = data.get("default_notifications").and_then(Value::as_u64) {
                        sp.default_notifications = Some(d as u8);
                    }
                    if let Some(o) = s(data, "owner_id") {
                        sp.owner_id = o;
                    }
                    if let Some(u) = s(data, "updated_at") {
                        sp.updated_at = u;
                    }
                }
            }
            "ROOM_CREATE" => {
                let Some(room) = parse::<GatewayRoom>(data) else { return fx };
                if let Some(sp) = self.spaces.iter_mut().find(|x| Some(&x.id) == room.space_id.as_ref()) {
                    if !sp.rooms.iter().any(|r| r.id == room.id) {
                        sp.rooms.push(room.clone());
                    }
                }
                if let Some(rs) = data.get("read_state").and_then(|v| serde_json::from_value::<RoomReadState>(v.clone()).ok()) {
                    let mut m = BTreeMap::new();
                    m.insert(room.id.clone(), rs);
                    self.apply_room_read_states(&m);
                }
            }
            "ROOM_UPDATE" => {
                let Some(room) = parse::<GatewayRoom>(data) else { return fx };
                if let Some(sp) = self.spaces.iter_mut().find(|x| Some(&x.id) == room.space_id.as_ref()) {
                    for r in sp.rooms.iter_mut().filter(|r| r.id == room.id) {
                        *r = room.clone();
                    }
                }
            }
            "ROOM_DELETE" => {
                let (Some(id), Some(space)) = (s(data, "id"), s(data, "space_id")) else { return fx };
                if let Some(sp) = self.spaces.iter_mut().find(|x| x.id == space) {
                    // spaceWithoutRoom: its rooms move to the top level.
                    sp.rooms.retain(|r| r.id != id);
                    for r in sp.rooms.iter_mut().filter(|r| r.parent_id.as_deref() == Some(id.as_str())) {
                        r.parent_id = None;
                    }
                    sp.room_overwrites.retain(|o| o.room_id != id);
                    sp.voice_states.retain(|v| v.room_id != id);
                }
            }
            "ROOM_REORDER" => {
                let rooms: Vec<GatewayRoom> = data.get("rooms").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
                let Some(first) = rooms.first() else { return fx };
                let space = first.space_id.clone();
                if let Some(sp) = self.spaces.iter_mut().find(|x| Some(&x.id) == space.as_ref()) {
                    for r in sp.rooms.iter_mut() {
                        if let Some(u) = rooms.iter().find(|u| u.id == r.id) {
                            r.position = u.position;
                            r.parent_id = u.parent_id.clone();
                        }
                    }
                }
            }
            "ROOM_OVERWRITE_UPDATE" => {
                let Some(ow) = parse::<GatewayRoomOverwrite>(data) else { return fx };
                if let Some(sp) = self.spaces.iter_mut().find(|x| x.rooms.iter().any(|r| r.id == ow.room_id)) {
                    match sp.room_overwrites.iter().position(|o| o.room_id == ow.room_id && o.target_id == ow.target_id) {
                        Some(i) => sp.room_overwrites[i] = ow,
                        None => sp.room_overwrites.push(ow),
                    }
                }
            }
            "ROOM_OVERWRITE_DELETE" => {
                let (Some(room), Some(target)) = (s(data, "room_id"), s(data, "target_id")) else { return fx };
                if let Some(sp) = self.spaces.iter_mut().find(|x| x.rooms.iter().any(|r| r.id == room)) {
                    sp.room_overwrites.retain(|o| !(o.room_id == room && o.target_id == target));
                }
            }
            "ROLE_CREATE" => {
                let Some(role) = parse::<GatewayRole>(data) else { return fx };
                if let Some(sp) = self.spaces.iter_mut().find(|x| x.id == role.space_id) {
                    if !sp.roles.iter().any(|r| r.id == role.id) {
                        // withCreatedRole: every role from position 1 up moves up one.
                        for r in sp.roles.iter_mut().filter(|r| r.position >= 1) {
                            r.position += 1;
                        }
                        sp.roles.push(role);
                    }
                }
            }
            "ROLE_UPDATE" => {
                let Some(role) = parse::<GatewayRole>(data) else { return fx };
                if let Some(sp) = self.spaces.iter_mut().find(|x| x.id == role.space_id) {
                    for r in sp.roles.iter_mut().filter(|r| r.id == role.id) {
                        *r = role.clone();
                    }
                }
            }
            "ROLE_DELETE" => {
                let (Some(id), Some(space)) = (s(data, "id"), s(data, "space_id")) else { return fx };
                if let Some(sp) = self.spaces.iter_mut().find(|x| x.id == space) {
                    sp.roles.retain(|r| r.id != id);
                }
            }
            "MEMBER_ROLE_ADD" | "MEMBER_ROLE_REMOVE" => {
                let (Some(member), Some(role)) = (s(data, "member_id"), s(data, "role_id")) else { return fx };
                let has = kind == "MEMBER_ROLE_ADD";
                if let Some(sp) = self.spaces.iter_mut().find(|x| x.members.iter().any(|m| m.id == member)) {
                    let user = sp.members.iter().find(|m| m.id == member).map(|m| m.user_id.clone()).unwrap_or_default();
                    let held = sp.member_roles.entry(user).or_default();
                    if has && !held.contains(&role) {
                        held.push(role);
                    } else if !has {
                        held.retain(|r| r != &role);
                    }
                } else if let Some(sp) = self.spaces.iter().find(|x| x.roles.iter().any(|r| r.id == role)) {
                    fx.push(Effect::WaitMemberRole { space: sp.id.clone(), member, role, has });
                }
            }
            "SPACE_MEMBER_ADD" => {
                let (user, space) = (s(data, "user_id").unwrap_or_default(), s(data, "space_id").unwrap_or_default());
                let p: Presence = parse(data).unwrap_or_default();
                let is_bot = data.get("user").and_then(|u| u.get("is_bot")).and_then(Value::as_bool);
                self.note_member_status(&user, &space, &p, is_bot);
                fx.push(Effect::LoadSpaceMembers(space));
            }
            "SPACE_MEMBER_REMOVE" => {
                let (user, space, member) =
                    (s(data, "user_id").unwrap_or_default(), s(data, "space_id").unwrap_or_default(), s(data, "member_id").unwrap_or_default());
                self.statuses.remove(&space_status_key(&user, &space));
                if let Some(sp) = self.spaces.iter_mut().find(|x| x.id == space) {
                    let removed = sp.members.iter().find(|m| m.id == member).map(|m| m.user_id.clone());
                    sp.members.retain(|m| m.id != member);
                    if let Some(u) = removed {
                        sp.users.retain(|x| x.id != u);
                    }
                    sp.member_roles.remove(&user);
                }
            }
            "USER_UPDATE" => {
                let id = s(data, "id").unwrap_or_default();
                let patch = |u: &mut GatewayUser| {
                    if let Some(v) = s(data, "username") {
                        u.username = v;
                    }
                    u.alias = s(data, "alias");
                    u.avatar = s(data, "avatar");
                    u.banner = s(data, "banner");
                    if let Some(v) = data.get("flags").and_then(Value::as_i64) {
                        u.flags = v;
                    }
                    if let Some(v) = data.get("badges").and_then(Value::as_i64) {
                        u.badges = v;
                    }
                    // An API from before bios sends none, and the one shown stays; null clears it.
                    if let Some(v) = data.get("bio") {
                        u.bio = v.as_str().filter(|t| !t.is_empty()).map(str::to_string);
                    }
                    // An API from before custom statuses sends neither, and the status shown stays (customStatusPatch).
                    if let Some(v) = data.get("status_text") {
                        u.status_text = v.as_str().filter(|t| !t.is_empty()).map(str::to_string);
                    }
                    if let Some(v) = data.get("status_emoji") {
                        u.status_emoji = v.as_str().filter(|t| !t.is_empty()).map(str::to_string);
                    }
                };
                if let Some(u) = self.current_user.as_mut().filter(|u| u.id == id) {
                    patch(u);
                }
                for sp in self.spaces.iter_mut() {
                    for u in sp.users.iter_mut().filter(|u| u.id == id) {
                        patch(u);
                    }
                }
                // The messages' own copy of their author, a room's and a conversation's, follows them too: the emoji after
                // their name goes by it where the chat's members don't have them (author_status, desktop#845).
                for list in self.room_messages.values_mut() {
                    for u in list.messages.iter_mut().filter(|m| m.author_id.as_deref() == Some(id.as_str())).filter_map(|m| m.user.as_mut()) {
                        patch(u);
                    }
                }
                for c in self.conversations.iter_mut() {
                    for m in c.members.iter_mut().filter(|m| m.user_id == id) {
                        if let Some(v) = s(data, "username") {
                            m.user.username = v;
                        }
                        m.user.alias = s(data, "alias");
                        m.user.avatar = s(data, "avatar");
                        m.user.banner = s(data, "banner");
                        if let Some(v) = data.get("bio") {
                            m.user.bio = v.as_str().filter(|t| !t.is_empty()).map(str::to_string);
                        }
                        if let Some(v) = data.get("status_text") {
                            m.user.status_text = v.as_str().filter(|t| !t.is_empty()).map(str::to_string);
                        }
                        if let Some(v) = data.get("status_emoji") {
                            m.user.status_emoji = v.as_str().filter(|t| !t.is_empty()).map(str::to_string);
                        }
                    }
                }
                let me = self.me().map(str::to_string);
                for f in self.friends.iter_mut().filter(|f| f.other(me.as_deref()).id == id) {
                    f.user_username = s(data, "username").unwrap_or_default();
                    f.user_alias = s(data, "alias");
                    f.user_avatar = s(data, "avatar");
                    f.user_banner = s(data, "banner");
                    if let Some(u) = f.user.as_mut() {
                        patch(u);
                    }
                }
                for list in [&mut self.pending, &mut self.sent] {
                    for f in list.iter_mut().filter(|f| f.other(me.as_deref()).id == id) {
                        f.user_username = s(data, "username").unwrap_or_default();
                        f.user_alias = s(data, "alias");
                        f.user_avatar = s(data, "avatar");
                        f.user_banner = s(data, "banner");
                        if let Some(u) = f.user.as_mut() {
                            patch(u);
                        }
                    }
                }
            }
            "USER_STATUS_UPDATE" => {
                let user = s(data, "user_id").unwrap_or_default();
                let space = s(data, "space_id");
                let p: Presence = parse(data).unwrap_or_default();
                let key = match &space {
                    Some(sp) => space_status_key(&user, sp),
                    None => user.clone(),
                };
                if p.status_id == 0 {
                    self.statuses.remove(&key);
                    if space.is_none() {
                        self.activities.remove(&user);
                    }
                } else {
                    self.statuses.insert(key, kept(&p));
                }
                // Our own while we're connected is the status we chose, here or in another session; offline, invisible
                // (desktop#775).
                if space.is_none() {
                    if let Some(me) = self.current_user.as_mut().filter(|me| me.id == user) {
                        me.status = Some(crate::shell::status_menu::own_status(p.status_id));
                    }
                }
            }
            "NOTIFICATION_SETTINGS_UPDATE" => {
                let target = s(data, "target_id").unwrap_or_default();
                match data.get("level").and_then(Value::as_u64) {
                    Some(l) => {
                        self.notification_levels.insert(target, l as u8);
                    }
                    None => {
                        self.notification_levels.remove(&target);
                    }
                }
            }
            "USER_ACTIVITY_UPDATE" => {
                let user = s(data, "user_id").unwrap_or_default();
                self.activities.insert(user, data.get("activities").cloned().unwrap_or(Value::Array(vec![])));
            }
            "TYPING" | "RECORDING" | "DM_TYPING" | "DM_RECORDING" => {
                let key = if kind.starts_with("DM_") { "conversation_id" } else { "room_id" };
                let (Some(chat), Some(user)) = (data.get(key).and_then(Value::as_str), data.get("user_id").and_then(Value::as_str)) else { return fx };
                if Some(user) == self.me() {
                    return fx;
                }
                let name = data.get("alias").and_then(Value::as_str).filter(|a| !a.is_empty()).or_else(|| data.get("username").and_then(Value::as_str)).unwrap_or("").to_string();
                let list = self.typing.entry(chat.to_string()).or_default();
                list.retain(|t| t.user_id != user);
                list.push(Typer { user_id: user.to_string(), name, recording: kind.ends_with("RECORDING"), at: crate::common::now_ms() });
            }
            "MESSAGE_CREATE" => {
                let Ok(message) = serde_json::from_value::<crate::chat::model::GatewayMessage>(data.clone()) else { return fx };
                let Some(room) = message.room_id.clone() else { return fx };
                self.know(&room, &message.id);
                // An ephemeral message, which a bot sent this user alone, isn't one of the room's: it leaves the room read.
                if !self.reading.contains(&room) && !message.is_ephemeral() {
                    if message.author_id.is_some() && message.author_id.as_deref() == self.me() {
                        self.read_own_room_message(&room, &message.id);
                    } else {
                        self.unread_rooms.insert(room.clone());
                    }
                }
                // Their message ends their notice.
                if let Some(list) = self.typing.get_mut(&room) {
                    list.retain(|t| Some(t.user_id.as_str()) != message.author_id.as_deref());
                }
                // An ephemeral message, which a bot sent this user alone, isn't one of the room's: it stays apart from the
                // room's list, and comes as a room's message does.
                if message.is_ephemeral() {
                    self.note_came(&message.id);
                    self.keep_ephemeral(&room, message);
                    return fx;
                }
                if let Some(list) = self.room_messages.get_mut(&room) {
                    if let Some(nonce) = message.nonce.as_deref() {
                        if let Some(at) = list.messages.iter().position(|m| m.nonce.as_deref() == Some(nonce)) {
                            list.messages[at] = message.clone();
                            let id = message.id.clone();
                            let mut seen = false;
                            list.messages.retain(|m| if m.id == id { if seen { return false; } seen = true; true } else { true });
                            return fx;
                        }
                    }
                    match list.messages.iter().position(|m| m.id == message.id) {
                        Some(at) => list.messages[at] = message,
                        // Past a jump's pages, a message waits for the pages that reach it (#137).
                        None if list.has_more_below => {}
                        None => {
                            let id = message.id.clone();
                            list.messages.push(message);
                            self.came_to(&room);
                            self.note_came(&id);
                        }
                    }
                }
            }
            "MESSAGE_UPDATE" => {
                let Ok(updated) = serde_json::from_value::<crate::chat::model::GatewayMessage>(data.clone()) else { return fx };
                let Some(room) = updated.room_id.clone() else { return fx };
                // An ephemeral message stays so (its flag never changes), apart from the room's. One dismissed is gone.
                if updated.is_ephemeral() {
                    let shown = self.ephemeral.get(&room).and_then(|l| l.iter().find(|m| m.id == updated.id)).map(|m| m.interaction_metadata.clone());
                    if let Some(metadata) = shown {
                        let mut updated = updated;
                        updated.interaction_metadata = updated.interaction_metadata.or(metadata);
                        self.keep_ephemeral(&room, updated);
                    }
                    return fx;
                }
                if let Some(list) = self.room_messages.get_mut(&room) {
                    for m in list.messages.iter_mut() {
                        if m.id == updated.id {
                            let keep = m.clone();
                            *m = updated.clone();
                            if m.attachments.is_none() { m.attachments = keep.attachments; }
                            if m.reactions.is_none() { m.reactions = keep.reactions; }
                            if m.referenced_message.is_none() { m.referenced_message = keep.referenced_message; }
                            if m.forwarded_from.is_none() { m.forwarded_from = keep.forwarded_from; }
                            if m.interaction_metadata.is_none() { m.interaction_metadata = keep.interaction_metadata; }
                            m.pinned_at = keep.pinned_at;
                        } else if let Some(r) = m.referenced_message.as_mut().filter(|r| r.message_id.as_deref() == Some(updated.id.as_str())) {
                            r.content = updated.content.clone();
                        }
                    }
                }
            }
            "MESSAGE_DELETE" => {
                let (Some(id), Some(room)) = (data.get("id").and_then(Value::as_str), data.get("room_id").and_then(Value::as_str)) else { return fx };
                self.drop_ephemeral(room, id);
                if let Some(list) = self.room_messages.get_mut(room) {
                    list.messages.retain(|m| m.id != id);
                    for m in list.messages.iter_mut() {
                        if let Some(r) = m.referenced_message.as_ref().filter(|r| r.message_id.as_deref() == Some(id)) {
                            m.referenced_message = Some(deleted_reference(r));
                        }
                    }
                }
            }
            // VOICE_STATE_UPDATE: someone joining, changing or leaving a Space's voice room; an update older than
            // the newest the client has of that person there is dropped (each change has a new version).
            "VOICE_STATE_UPDATE" => {
                let (Some(room), Some(user)) = (s(data, "room_id"), s(data, "user_id")) else { return fx };
                let version = data.get("version").and_then(Value::as_i64);
                if let Some(v) = version {
                    let key = format!("{room}:{user}");
                    if self.voice_versions.get(&key).is_some_and(|last| v < *last) {
                        return fx;
                    }
                    self.voice_versions.insert(key, v);
                }
                let b = |k: &str| data.get(k).and_then(Value::as_bool).unwrap_or(false);
                let joined = b("joined");
                let watching: Vec<String> = data.get("watching").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
                // Who is in each call the user knows of; joins and leaves sound only in the call this client shows.
                let in_shown = self.active_call.as_ref().is_some_and(|c| c.conversation_id == room);
                if in_shown || self.conversations_with_calls.contains(&room) {
                    let at = self.call_voice_states.iter().position(|v| v.room_id == room && v.user_id == user);
                    let me = self.me().map(str::to_string);
                    if in_shown && me.as_deref() != Some(user.as_str()) && (!joined || at.is_none()) {
                        fx.push(Effect::VoiceComeOrGo { room: room.clone(), joined });
                    }
                    if joined {
                        let state = crate::model::GatewayVoiceState { room_id: room.clone(), user_id: user.clone(), muted: b("muted"), deafened: b("deafened"), screen_sharing: b("screen_sharing"), camera: b("camera"), version: version.unwrap_or(0), watching: watching.clone(), server_muted: b("server_muted"), server_deafened: b("server_deafened") };
                        match at {
                            Some(i) => self.call_voice_states[i] = state,
                            None => self.call_voice_states.push(state),
                        }
                    } else if let Some(i) = at {
                        self.call_voice_states.remove(i);
                    }
                }
                // What a moderator holds of the user's own voice there (serverVoice): the engine refuses their own toggles.
                if joined && self.me() == Some(user.as_str()) {
                    crate::voice::server_hold(&room, b("server_muted"), b("server_deafened"));
                }
                if let Some(space) = self.spaces.iter_mut().find(|sp| sp.rooms.iter().any(|r| r.id == room)) {
                    let at = space.voice_states.iter().position(|v| v.room_id == room && v.user_id == user);
                    if joined {
                        let state = crate::model::GatewayVoiceState {
                            room_id: room.clone(),
                            user_id: user.clone(),
                            muted: b("muted"),
                            deafened: b("deafened"),
                            screen_sharing: b("screen_sharing"),
                            camera: b("camera"),
                            version: version.unwrap_or(0),
                            watching,
                            server_muted: b("server_muted"),
                            server_deafened: b("server_deafened"),
                        };
                        match at {
                            Some(i) => space.voice_states[i] = state,
                            None => {
                                space.voice_states.push(state);
                                fx.push(Effect::VoiceComeOrGo { room: room.clone(), joined: true });
                            }
                        }
                    } else if let Some(i) = at {
                        space.voice_states.remove(i);
                        fx.push(Effect::VoiceComeOrGo { room: room.clone(), joined: false });
                    }
                }
            }
            "MESSAGE_PIN_UPDATE" => {
                let (Some(id), Some(room)) = (data.get("id").and_then(Value::as_str), data.get("room_id").and_then(Value::as_str)) else { return fx };
                let pinned = data.get("pinned_at").and_then(Value::as_str).map(str::to_string);
                if let Some(m) = self.room_messages.get_mut(room).and_then(|l| l.messages.iter_mut().find(|m| m.id == id)) {
                    m.pinned_at = pinned;
                }
            }
            "MENTION_CREATE" => {
                if let Some(room) = data.get("room_id").and_then(Value::as_str) {
                    *self.mention_counts.entry(room.to_string()).or_insert(0) += 1;
                }
            }
            "REACTION_ADD" | "REACTION_REMOVE" => {
                let added = kind == "REACTION_ADD";
                let (Some(mid), Some(user)) = (data.get("message_id").and_then(Value::as_str), data.get("user_id").and_then(Value::as_str)) else { return fx };
                let name = data.get("emoji_name").and_then(Value::as_str).unwrap_or("");
                let eid = data.get("emoji_id").and_then(Value::as_str);
                for list in self.room_messages.values_mut() {
                    if let Some(m) = list.messages.iter_mut().find(|m| m.id == mid) {
                        let mut r = m.reactions.take().unwrap_or_default();
                        with_reaction(&mut r, name, eid, user, added);
                        m.reactions = Some(r);
                    }
                }
            }
            "CALL_INCOMING" => {
                let conv = s(data, "conversation_id").unwrap_or_default();
                let name = s(data, "initiator_name").unwrap_or_default();
                // A new call: an answer of the user's heard before was to an earlier one.
                self.call_answers.remove(&conv);
                self.conversations_with_calls.insert(conv.clone());
                if let Some(text) = crate::store::calls::missed_notice(self.active_call.as_ref(), &conv, &name) {
                    fx.push(Effect::Toast(text));
                }
                if self.active_call.is_none() {
                    self.active_call = Some(crate::store::calls::ActiveCall {
                        conversation_id: conv,
                        initiator_id: s(data, "initiator_id").unwrap_or_default(),
                        initiator_name: name,
                        initiator_avatar: s(data, "initiator_avatar"),
                        state: crate::store::calls::CallState::Ringing,
                        member_ids: vec![],
                        video: false,
                    });
                }
            }
            // The user started a call, here or on another device: it rings none of theirs.
            "CALL_OUTGOING" => {
                let conv = s(data, "conversation_id").unwrap_or_default();
                self.conversations_with_calls.insert(conv.clone());
                self.own_calls_ringing.insert(conv.clone());
                self.gateway_has_call(&conv);
            }
            // A call goes on without ringing the user: it stops ringing here, and shows with who is in it.
            "CALL_ONGOING" => {
                let conv = s(data, "conversation_id").unwrap_or_default();
                self.conversations_with_calls.insert(conv.clone());
                let states: Vec<crate::model::GatewayVoiceState> = data.get("voice_states").cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
                self.call_voice_states.retain(|v| v.room_id != conv);
                self.call_voice_states.extend(states.into_iter().map(|mut v| {
                    v.room_id = conv.clone();
                    v
                }));
                if crate::store::calls::ongoing_action(self.active_call.as_ref(), &conv).is_some() {
                    self.active_call = None;
                }
            }
            "CALL_ACCEPTED" => {
                let conv = s(data, "conversation_id").unwrap_or_default();
                let by = s(data, "user_id").unwrap_or_default();
                let me = self.me().map(str::to_string);
                // The user answered it, here or on another device: its notice leaves the conversation read for them.
                if me.as_deref() == Some(by.as_str()) {
                    self.call_answers.insert(conv.clone());
                }
                if me.as_deref() == Some(by.as_str()) && self.pending_accept.as_ref().is_some_and(|(c, _)| *c == conv) {
                    self.pending_accept = None;
                }
                self.own_calls_ringing.remove(&conv);
                match crate::store::calls::accepted_action(self.active_call.as_ref(), &conv, &by, me.as_deref()) {
                    Some(crate::store::calls::Act::Join) => {
                        if let Some(c) = self.active_call.as_mut() {
                            c.state = crate::store::calls::CallState::Connected;
                        }
                        fx.push(Effect::JoinCallVoice(conv));
                    }
                    Some(crate::store::calls::Act::Dismiss) => self.active_call = None,
                    None => {}
                }
            }
            "CALL_DECLINED" => {
                let conv = s(data, "conversation_id").unwrap_or_default();
                let by = s(data, "user_id").unwrap_or_default();
                self.gateway_has_call(&conv);
                let me = self.me().map(str::to_string);
                // Declining it is answering it too (decision 143): its notice leaves the conversation read for them.
                if me.as_deref() == Some(by.as_str()) {
                    self.call_answers.insert(conv.clone());
                }
                let name = self.conversations.iter().find(|c| c.id == conv).and_then(|c| c.members.iter().find(|m| m.user_id == by)).map(|m| m.user.alias.clone().unwrap_or_else(|| m.user.username.clone()));
                if let Some(text) = crate::store::calls::declined_notice(self.active_call.as_ref(), &conv, &by, me.as_deref(), name.as_deref()) {
                    fx.push(Effect::Toast(text));
                }
                if crate::store::calls::declined_action(self.active_call.as_ref(), &conv, &by, me.as_deref()).is_some() {
                    self.active_call = None;
                }
            }
            // A call's voice that moved to another device takes the call there: this client is out of it, and can join
            // it again from its conversation.
            "VOICE_SESSION_REPLACED" => {
                let room = s(data, "room_id").unwrap_or_default();
                if self.active_call.as_ref().is_some_and(|c| c.conversation_id == room) && crate::voice::snapshot().room.as_deref() == Some(room.as_str()) {
                    self.active_call = None;
                }
            }
            "CALL_ENDED" => {
                let conv = s(data, "conversation_id").unwrap_or_default();
                fx.extend(self.call_over(&conv));
            }
            "TEAM_INVITE_CREATE" => {
                self.team_invites.push(data.clone());
            }
            "FRIEND_REQUEST_CREATE" => {
                if s(data, "sender_id").as_deref() == self.me() {
                    fx.push(Effect::FetchSent);
                } else {
                    fx.push(Effect::FetchPending);
                }
            }
            "FRIEND_REQUEST_ACCEPT" => {
                let req = s(data, "request_id").unwrap_or_default();
                fx.push(Effect::FetchFriends);
                self.sent.retain(|r| r.id != req);
                self.pending.retain(|r| r.id != req);
            }
            "FRIEND_REQUEST_REJECT" => {
                let id = s(data, "id").unwrap_or_default();
                self.sent.retain(|r| r.id != id);
                self.pending.retain(|r| r.id != id);
            }
            "FRIEND_REMOVE" => {
                let user = s(data, "user_id").unwrap_or_default();
                self.friends.retain(|f| f.sender_id != user && f.recipient_id != user);
            }
            "CONVERSATION_CREATE" => {
                let Some(conv) = parse::<Conversation>(data) else { return fx };
                let me = self.me().map(str::to_string);
                for m in conv.members.iter().filter(|m| Some(m.user_id.as_str()) != me.as_deref()) {
                    if let Some(st) = m.status_id {
                        let p = Presence { status_id: st, client_status: m.client_status.clone() };
                        if st == 0 {
                            self.statuses.remove(&m.user_id);
                        } else {
                            self.statuses.insert(m.user_id.clone(), kept(&p));
                        }
                    }
                }
                if !self.conversations.iter().any(|c| c.id == conv.id) {
                    self.conversations.insert(0, conv);
                }
            }
            "CONVERSATION_UPDATE" => {
                let id = s(data, "id").unwrap_or_default();
                for c in self.conversations.iter_mut().filter(|c| c.id == id) {
                    c.name = s(data, "name");
                    if let Some(o) = s(data, "owner_id") {
                        c.owner_id = o;
                    }
                }
            }
            "CONVERSATION_MEMBER_ADD" => {
                let conv = s(data, "conversation_id").unwrap_or_default();
                let user = s(data, "user_id").unwrap_or_default();
                if Some(user.as_str()) == self.me() && !self.conversations.iter().any(|c| c.id == conv) {
                    fx.push(Effect::FetchConversationsFor(conv));
                    return fx;
                }
                if Some(user.as_str()) != self.me() {
                    let p: Presence = parse(data).unwrap_or_default();
                    if p.status_id != 0 {
                        self.statuses.insert(user.clone(), kept(&p));
                    }
                }
                for c in self.conversations.iter_mut().filter(|c| c.id == conv && c.kind != 1) {
                    let member = s(data, "member_id").unwrap_or_default();
                    if c.members.iter().any(|m| m.id == member || m.user_id == user) {
                        continue;
                    }
                    c.members.push(ConversationMember {
                        id: member,
                        conversation_id: conv.clone(),
                        user_id: user.clone(),
                        user: MemberUser {
                            id: user.clone(),
                            username: s(data, "username").unwrap_or_default(),
                            alias: s(data, "alias"),
                            avatar: s(data, "avatar"),
                            banner: s(data, "banner"),
                            ..Default::default()
                        },
                        ..Default::default()
                    });
                }
            }
            // callNoticeCame and callNoticeDeleted: a conversation's call notice goes into the history, if it's loaded,
            // and a deleted one out of it and of the page on its way.
            "DM_MESSAGE_CREATE" => {
                let notice = serde_json::from_value::<crate::chat::calls::Notice>(data.clone()).ok().filter(|n| n.is_call());
                if let (Some(n), Some(list)) = (notice.clone(), self.call_history.as_mut()) {
                    list.with_call(n);
                }
                // The conversation's list, as a room's takes MESSAGE_CREATE: the person's own replaces the copy being sent
                // (by its nonce), and a new one comes after the others.
                let Ok(mut message) = serde_json::from_value::<crate::chat::model::GatewayMessage>(data.clone()) else { return fx };
                let Some(conv) = message.conversation_id.clone() else { return fx };
                message.room_id = Some(conv.clone());
                self.know(&conv, &message.id);
                let open = self.reading.contains(&conv);
                match notice.as_ref().and_then(|n| n.call.as_ref()) {
                    Some(call) => self.read_call_notice(&conv, &message.id, call, open),
                    None if message.author_id.is_some() && message.author_id.as_deref() == self.me() => self.read_conversation_up_to(&conv, &message.id, true, open),
                    None if !open => {
                        self.unread_conversations.insert(conv.clone());
                    }
                    None => {}
                }
                if let Some(list) = self.typing.get_mut(&conv) {
                    list.retain(|t| Some(t.user_id.as_str()) != message.author_id.as_deref());
                }
                if let Some(list) = self.room_messages.get_mut(&conv) {
                    if let Some(at) = message.nonce.as_deref().and_then(|n| list.messages.iter().position(|m| m.nonce.as_deref() == Some(n) && m.is_pending())) {
                        list.messages[at] = message;
                    } else {
                        match list.messages.iter().position(|m| m.id == message.id) {
                            Some(at) => list.messages[at] = message,
                            None if list.has_more_below => {}
                            None => {
                                // Before the person's own still being sent.
                                let at = list.messages.iter().position(|m| m.is_pending()).unwrap_or(list.messages.len());
                                let id = message.id.clone();
                                list.messages.insert(at, message);
                                self.came_to(&conv);
                                self.note_came(&id);
                            }
                        }
                    }
                }
            }
            "DM_MESSAGE_UPDATE" => {
                // Its text is the core's: the row only moves its date, which says it was edited.
                let (Some(id), Some(conv)) = (s(data, "id").or_else(|| s(data, "message_id")), s(data, "conversation_id")) else { return fx };
                if let Some(list) = self.room_messages.get_mut(&conv) {
                    for m in list.messages.iter_mut().filter(|m| m.id == id) {
                        if let Some(at) = s(data, "updated_at") {
                            m.updated_at = at;
                        }
                    }
                }
            }
            "DM_MESSAGE_DELETE" => {
                let id = s(data, "id").or_else(|| s(data, "message_id")).unwrap_or_default();
                if let Some(list) = s(data, "conversation_id").and_then(|c| self.room_messages.get_mut(&c)) {
                    list.messages.retain(|m| m.id != id);
                    for m in list.messages.iter_mut() {
                        if let Some(r) = m.referenced_message.as_ref().filter(|r| r.message_id.as_deref() == Some(id.as_str())) {
                            m.referenced_message = Some(deleted_reference(r));
                        }
                    }
                }
                if let Some(gone) = self.calls_on_the_way.as_mut() {
                    gone.ids.insert(id.clone());
                }
                if let Some(list) = self.call_history.as_mut() {
                    list.calls.retain(|c| c.id != id);
                }
            }
            "CONVERSATION_MEMBER_REMOVE" => {
                let conv = s(data, "conversation_id").unwrap_or_default();
                let user = s(data, "user_id").unwrap_or_default();
                if Some(user.as_str()) == self.me() {
                    fx.extend(self.conversation_left(&conv));
                } else {
                    for c in self.conversations.iter_mut().filter(|c| c.id == conv) {
                        c.members.retain(|m| m.user_id != user);
                    }
                }
            }
            "SPACE_EMOJI_CREATE" | "SPACE_EMOJI_UPDATE" | "SPACE_EMOJI_DELETE" => {
                Self::apply_asset(&mut self.emojis, kind.ends_with("DELETE"), data);
            }
            "SPACE_STICKER_CREATE" | "SPACE_STICKER_UPDATE" | "SPACE_STICKER_DELETE" => {
                Self::apply_asset(&mut self.stickers, kind.ends_with("DELETE"), data);
            }
            _ => {}
        }
        fx
    }

    fn apply_asset(map: &mut BTreeMap<String, Vec<Value>>, delete: bool, data: &Value) {
        let space = s(data, "space_id").unwrap_or_default();
        let id = s(data, "id").unwrap_or_default();
        let list = map.entry(space).or_default();
        list.retain(|e| e.get("id").and_then(Value::as_str) != Some(id.as_str()));
        if !delete {
            list.push(data.clone());
        }
    }

    /// conversationLeft: the group goes from the list (its tabs close with it), and its call ends here at once.
    pub fn conversation_left(&mut self, id: &str) -> Vec<Effect> {
        self.conversations.retain(|c| c.id != id);
        // Its unread mark, which nothing could clear any more, and an answer kept there, whose notices no longer come.
        self.unread_conversations.remove(id);
        self.call_answers.remove(id);
        let fx = self.call_over(id);
        // conversationCallsGone: its calls leave the history, and stay out of the page on its way.
        if let Some(gone) = self.calls_on_the_way.as_mut() {
            gone.conversations.insert(id.to_string());
        }
        if let Some(list) = self.call_history.as_mut() {
            list.calls.retain(|c| c.conversation_id.as_deref() != Some(id));
        }
        fx
    }

    /// callOver: the call in that conversation is over, or it is for the user, who left its group: whatever it rang,
    /// placed or connected here ends.
    pub fn call_over(&mut self, id: &str) -> Vec<Effect> {
        if self.pending_accept.as_ref().is_some_and(|(c, _)| c == id) {
            self.pending_accept = None;
        }
        if self.placed_call.as_ref().is_some_and(|(c, ..)| c == id) {
            self.placed_call = None;
        }
        self.conversations_with_calls.remove(id);
        self.own_calls_ringing.remove(id);
        self.call_voice_states.retain(|v| v.room_id != id);
        if self.active_call.as_ref().is_some_and(|c| c.conversation_id == id) {
            self.active_call = None;
            return vec![Effect::LeaveCallVoice(id.to_string())];
        }
        vec![]
    }

    /// The gateway has the call in this conversation: if it's the one this client places, its CALL_INITIATE got there.
    fn gateway_has_call(&mut self, id: &str) {
        if let Some(p) = self.placed_call.as_mut().filter(|(c, ..)| c == id) {
            p.3 = true;
        }
    }

    /// Whether this client's CALL_INITIATE or CALL_ACCEPT for that conversation's call went out on the open connection.
    fn sent_on_this_connection(&self, id: &str) -> bool {
        self.placed_call.as_ref().is_some_and(|(c, _, on, _)| c == id && *on == self.connection) || self.pending_accept.as_ref().is_some_and(|(c, on)| c == id && *on == self.connection)
    }

    /// READY's calls: those going on and who is in each, the user's own still ringing the others, and what becomes of
    /// the call this client shows (callOnReady), then one still ringing the user rings here.
    fn calls_on_ready(&mut self, listed: &[crate::store::calls::ListedCall]) -> Vec<Effect> {
        use crate::store::calls::{ActiveCall, CallState, OnReady, on_ready, own_ringing_on_ready, to_ring_on_ready};
        let mut fx = vec![];
        let me = self.me().map(str::to_string).unwrap_or_default();
        self.conversations_with_calls = listed.iter().map(|c| c.conversation_id.clone()).collect();
        self.own_calls_ringing = own_ringing_on_ready(listed, &me).into_iter().collect();
        self.call_voice_states = listed.iter().flat_map(|c| c.voice_states.clone().unwrap_or_default().into_iter().map(|mut v| {
            v.room_id = c.conversation_id.clone();
            v
        })).collect();
        let own = self.active_call.clone();
        let sent_here = own.as_ref().is_some_and(|c| self.sent_on_this_connection(&c.conversation_id));
        match (own, on_ready(self.active_call.as_ref(), listed, self.silence_ms, sent_here)) {
            (Some(c), Some(OnReady::End)) => {
                self.active_call = None;
                fx.push(Effect::LeaveCallVoice(c.conversation_id));
            }
            (Some(c), Some(OnReady::Keep)) => {
                self.conversations_with_calls.insert(c.conversation_id);
            }
            (_, Some(OnReady::Dismiss)) => self.active_call = None,
            (Some(c), Some(OnReady::Join)) => {
                if let Some(a) = self.active_call.as_mut() {
                    a.state = CallState::Connected;
                }
                fx.push(Effect::JoinCallVoice(c.conversation_id));
            }
            _ => {}
        }
        if self.active_call.is_none() {
            if let Some(r) = to_ring_on_ready(listed) {
                self.active_call = Some(ActiveCall {
                    conversation_id: r.conversation_id.clone(),
                    initiator_id: r.initiator_id.clone(),
                    initiator_name: r.initiator_name.clone().unwrap_or_default(),
                    initiator_avatar: r.initiator_avatar.clone(),
                    state: CallState::Ringing,
                    member_ids: vec![],
                    video: false,
                });
            }
        }
        for c in listed {
            self.gateway_has_call(&c.conversation_id);
        }
        fx
    }

    /// The Spaces in the gateway's order, for the column.
    pub fn space(&self, id: &str) -> Option<&Space> {
        self.spaces.iter().find(|x| x.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ready(me: &str, guilds: &[&str]) -> Value {
        json!({"user": {"id": me, "username": "alice"}, "sessionToken": "s", "guild_ids": guilds, "unread_rooms": ["r1"]})
    }

    fn space_create(id: &str) -> Value {
        json!({"space": {"id": id, "name": "Duvet Club", "owner_id": "a"}, "rooms": {"r1": {"id": "r1", "space_id": id, "type": 1, "name": "general", "position": 0}}, "roles_permissions": {}, "member_roles": {}, "owner_id": "a", "member_statuses": {"b": 1}})
    }

    #[test]
    fn ready_then_spaces() {
        let mut st = State::default();
        let fx = st.apply("READY", &ready("a", &["s1"]));
        assert!(fx.contains(&Effect::LoadLists));
        assert!(!st.all_spaces_ready);
        assert!(st.unread_rooms.contains("r1"));
        st.apply("SPACE_CREATE", &space_create("s1"));
        assert!(st.all_spaces_ready);
        assert_eq!(st.spaces.len(), 1);
        assert_eq!(st.status_of("b"), 1);
        // A second SPACE_CREATE of it replaces it and keeps its users.
        st.apply("SPACE_CREATE", &space_create("s1"));
        assert_eq!(st.spaces.len(), 1);
        assert_eq!(st.spaces[0].users.len(), 1);
    }

    #[test]
    fn voice_states_follow_their_updates_by_version() {
        let mut st = State::default();
        st.apply("READY", &ready("a", &[]));
        st.apply("SPACE_CREATE", &space_create("s1"));
        let up = |muted: bool, joined: bool, version: i64| json!({"room_id": "r1", "user_id": "b", "joined": joined, "muted": muted, "deafened": false, "screen_sharing": false, "camera": false, "version": version});
        st.apply("VOICE_STATE_UPDATE", &up(false, true, 10));
        assert_eq!(st.space("s1").unwrap().voice_states.len(), 1);
        // A newer one changes it; an older one is dropped.
        st.apply("VOICE_STATE_UPDATE", &up(true, true, 11));
        st.apply("VOICE_STATE_UPDATE", &up(false, true, 9));
        assert!(st.space("s1").unwrap().voice_states[0].muted);
        // Leaving takes them out; a room no Space has changes nothing.
        st.apply("VOICE_STATE_UPDATE", &up(true, false, 12));
        assert!(st.space("s1").unwrap().voice_states.is_empty());
        st.apply("VOICE_STATE_UPDATE", &json!({"room_id": "elsewhere", "user_id": "b", "joined": true, "version": 1}));
        assert!(st.space("s1").unwrap().voice_states.is_empty());
    }

    #[test]
    fn rooms_and_roles() {
        let mut st = State::default();
        st.apply("READY", &ready("a", &[]));
        st.apply("SPACE_CREATE", &space_create("s1"));
        st.apply("ROOM_CREATE", &json!({"id": "cat", "space_id": "s1", "type": 3, "name": "Projects", "position": 1}));
        st.apply("ROOM_CREATE", &json!({"id": "r2", "space_id": "s1", "parent_id": "cat", "type": 1, "name": "design", "position": 0}));
        st.apply("ROOM_DELETE", &json!({"id": "cat", "space_id": "s1"}));
        let sp = st.space("s1").unwrap();
        assert_eq!(sp.rooms.len(), 2);
        assert!(sp.rooms.iter().all(|r| r.parent_id.is_none()));
        st.apply("ROLE_CREATE", &json!({"id": "x", "space_id": "s1", "position": 1}));
        st.apply("ROLE_CREATE", &json!({"id": "y", "space_id": "s1", "position": 1}));
        let sp = st.space("s1").unwrap();
        assert_eq!(sp.roles.iter().find(|r| r.id == "x").unwrap().position, 2);
    }

    #[test]
    fn statuses() {
        let mut st = State::default();
        st.apply("READY", &ready("a", &[]));
        st.apply("USER_STATUS_UPDATE", &json!({"user_id": "b", "status_id": 2, "client_status": {"mobile": 2}}));
        assert_eq!(st.status_of("b"), 2);
        assert!(st.mobile_only("b"));
        st.apply("USER_STATUS_UPDATE", &json!({"user_id": "bot", "space_id": "s1", "status_id": 1}));
        assert_eq!(st.member_status("bot", "s1", true), 1);
        assert_eq!(st.member_status("bot", "s2", true), 0);
        st.apply("USER_STATUS_UPDATE", &json!({"user_id": "b", "status_id": 0}));
        assert_eq!(st.status_of("b"), 0);
    }

    // desktop#775: the status the user chose, from READY and from an update about them in any of their sessions.
    // Everyone sees an invisible user offline, the user too, so offline about them, while they're connected, says
    // they're invisible; a Space's update (a bot's there) leaves it alone.
    #[test]
    fn the_users_own_status() {
        let mut st = State::default();
        st.apply("READY", &json!({"user": {"id": "a", "username": "alice", "status": 4}, "sessionToken": "s", "guild_ids": []}));
        let status = |st: &State| st.current_user.as_ref().and_then(|u| u.status);
        assert_eq!(status(&st), Some(4));
        for chosen in [3, 2, 1] {
            st.apply("USER_STATUS_UPDATE", &json!({"user_id": "a", "status_id": chosen}));
            assert_eq!(status(&st), Some(chosen));
        }
        st.apply("USER_STATUS_UPDATE", &json!({"user_id": "a", "status_id": 0}));
        assert_eq!(status(&st), Some(4));
        assert_eq!(st.status_of("a"), 0);
        st.apply("USER_STATUS_UPDATE", &json!({"user_id": "a", "space_id": "s1", "status_id": 1}));
        assert_eq!(status(&st), Some(4));
        // Someone else's offline is theirs alone.
        st.apply("USER_STATUS_UPDATE", &json!({"user_id": "b", "status_id": 0}));
        assert_eq!(status(&st), Some(4));
    }

    #[test]
    fn friend_events() {
        let mut st = State::default();
        st.apply("READY", &ready("a", &[]));
        st.pending = vec![FriendRequest { id: "q".into(), sender_id: "c".into(), recipient_id: "a".into(), ..Default::default() }];
        assert_eq!(st.apply("FRIEND_REQUEST_CREATE", &json!({"sender_id": "a"})), vec![Effect::FetchSent]);
        st.apply("FRIEND_REQUEST_REJECT", &json!({"id": "q"}));
        assert!(st.pending.is_empty());
    }

    // desktop#845: USER_UPDATE comes to the messages' own copy of their author, a room's and a conversation's, which the
    // emoji after their name goes by where the chat's members don't have them; an API from before custom statuses sends
    // neither, and the status shown stays.
    #[test]
    fn a_user_update_comes_to_their_messages() {
        let mut st = State::default();
        let user = GatewayUser { id: "ana".into(), username: "ana".into(), ..Default::default() };
        let sent = |id: &str, author: &str| crate::chat::model::GatewayMessage { id: id.into(), author_id: Some(author.into()), user: Some(GatewayUser { id: author.into(), ..user.clone() }), ..Default::default() };
        st.room_messages.insert("room".into(), RoomList { messages: vec![sent("m1", "ana"), sent("m2", "bob")], ..Default::default() });
        st.room_messages.insert("dm".into(), RoomList { messages: vec![sent("m3", "ana")], ..Default::default() });
        let status = |st: &State, chat: &str, i: usize| st.room_messages[chat].messages[i].user.as_ref().map(|u| (u.alias.clone(), u.status_text.clone(), u.status_emoji.clone()));
        let away = Some((None, Some("Away".to_string()), Some("🌴".to_string())));
        st.apply("USER_UPDATE", &json!({"id": "ana", "username": "ana", "status_text": "Away", "status_emoji": "🌴"}));
        assert_eq!([status(&st, "room", 0), status(&st, "dm", 0)], [away.clone(), away]);
        assert_eq!(status(&st, "room", 1), Some((None, None, None)));
        st.apply("USER_UPDATE", &json!({"id": "ana", "username": "ana", "alias": "Ana"}));
        assert_eq!(status(&st, "room", 0), Some((Some("Ana".to_string()), Some("Away".to_string()), Some("🌴".to_string()))));
    }

    #[test]
    fn a_user_update_sets_keeps_or_clears_the_bio() {
        let mut st = State::default();
        st.apply("READY", &json!({"user": {"id": "a", "username": "alice", "bio": "From READY"}, "sessionToken": "s", "guild_ids": []}));
        let bio = |st: &State| st.current_user.as_ref().and_then(|u| u.bio.clone());
        assert_eq!(bio(&st).as_deref(), Some("From READY"));
        st.apply("USER_UPDATE", &json!({"id": "a", "username": "alice", "bio": "Hello"}));
        assert_eq!(bio(&st).as_deref(), Some("Hello"));
        // No bio, as from an API before bios, keeps the one shown; custom isn't one.
        st.apply("USER_UPDATE", &json!({"id": "a", "username": "alice", "custom": "Old"}));
        assert_eq!(bio(&st).as_deref(), Some("Hello"));
        st.apply("USER_UPDATE", &json!({"id": "a", "username": "alice", "bio": null}));
        assert_eq!(bio(&st), None);
    }

    // desktop#781: a message the gateway brings into its list, a room's or a conversation's, just came, so its row fades up
    // as a list on screen draws it; not the event that confirms the user's own send, which takes its copy's place, nor
    // one listed already, nor what a resumed session's replay brings, which came while the connection was down.
    #[test]
    fn a_message_that_comes_just_came_but_not_a_sends_confirmation_nor_a_replays() {
        let mut st = State::default();
        st.apply("READY", &ready("a", &[]));
        for chat in ["r1", "c1"] {
            st.room_messages.insert(chat.into(), RoomList::default());
        }
        let now = crate::common::now_ms;
        let listed = |st: &State, chat: &str, id: &str| st.room_messages[chat].messages.iter().any(|m| m.id == id);
        st.apply("MESSAGE_CREATE", &json!({"id": "m1", "room_id": "r1", "author_id": "b"}));
        st.apply("DM_MESSAGE_CREATE", &json!({"id": "m2", "conversation_id": "c1", "author_id": "b", "seq": 1}));
        assert!(st.just_came("m1", now()) && st.just_came("m2", now()));
        // The user's own: the API's copy takes the place of the one being sent.
        let sending = |nonce: &str| crate::chat::model::GatewayMessage { id: nonce.into(), nonce: Some(nonce.into()), author_id: Some("a".into()), ..Default::default() };
        st.room_messages.get_mut("r1").unwrap().messages.push(sending("n1"));
        st.room_messages.get_mut("c1").unwrap().messages.push(sending("n2"));
        st.apply("MESSAGE_CREATE", &json!({"id": "m3", "room_id": "r1", "author_id": "a", "nonce": "n1"}));
        st.apply("DM_MESSAGE_CREATE", &json!({"id": "m4", "conversation_id": "c1", "author_id": "a", "nonce": "n2", "seq": 2}));
        assert!(listed(&st, "r1", "m3") && listed(&st, "c1", "m4"));
        assert!(!st.just_came("m3", now()) && !st.just_came("m4", now()));
        // One listed already: the event's copy takes its place.
        st.room_messages.get_mut("r1").unwrap().messages.push(crate::chat::model::GatewayMessage { id: "m5".into(), ..Default::default() });
        st.apply("MESSAGE_CREATE", &json!({"id": "m5", "room_id": "r1", "author_id": "b"}));
        assert!(!st.just_came("m5", now()));
        // A resumed session's replay; what comes after it, again.
        st.replaying = true;
        st.apply("MESSAGE_CREATE", &json!({"id": "m6", "room_id": "r1", "author_id": "b"}));
        st.apply("DM_MESSAGE_CREATE", &json!({"id": "m7", "conversation_id": "c1", "author_id": "b", "seq": 3}));
        assert!(listed(&st, "r1", "m6") && listed(&st, "c1", "m7"));
        assert!(!st.just_came("m6", now()) && !st.just_came("m7", now()));
        st.replaying = false;
        st.apply("MESSAGE_CREATE", &json!({"id": "m8", "room_id": "r1", "author_id": "b"}));
        assert!(st.just_came("m8", now()));
        // For a moment.
        assert!(!st.just_came("m8", now() + JUST_CAME_MS + 1));
        // The store marks the replay from the identify that asks to resume until the heartbeat's answer behind it, or a
        // READY, before each event is applied.
        let store = include_str!("mod.rs").replace("\r\n", "\n");
        let ready = store.find("self.resume_probe = false;\n                    self.last_seq = 0;").unwrap();
        let marked = store.find("self.state_mut().replaying = self.resume_probe;\n                let effects = self.state_mut().apply(&kind, &data);").unwrap();
        assert!(ready < marked);
    }

    // desktop#342: a bot's ephemeral message, to this user alone, isn't one of its room's: it stays apart from the room's
    // list, loaded or not, comes as a message does and leaves the room read. Its update keeps what it answered, one after
    // it went brings nothing back, the bot's deletion takes it away, and a room keeps its newest 50.
    // The API reads a message for its author (api#473): one of the user's own that comes from another of their devices
    // leaves its chat read, as the API has it, never unread; someone else's makes it unread.
    #[test]
    fn the_users_own_message_from_another_device_leaves_its_chat_read() {
        let mut st = State::default();
        st.apply(
            "READY",
            &json!({"user": {"id": "a", "username": "alice"}, "sessionToken": "s", "guild_ids": [],
                "unread_rooms": ["r1", "r2"], "last_read_rooms": {"r1": "m10", "r2": "m10", "r3": "m10"}, "last_msg_rooms": {"r1": "m20", "r2": "m40"},
                "unread_convs": ["c1"], "last_read_convs": {"c1": "m10", "c2": "m10"}, "last_msg_convs": {"c1": "m20"}}),
        );
        st.mention_counts.insert("r1".into(), 2);
        st.mention_counts.insert("c1".into(), 1);
        // Read up to it, its mentions with it.
        st.apply("MESSAGE_CREATE", &json!({"id": "m30", "room_id": "r1", "author_id": "a", "content": "mine"}));
        assert!(!st.unread_rooms.contains("r1"));
        assert_eq!(st.last_read_rooms["r1"], "m30");
        assert!(!st.mention_counts.contains_key("r1"));
        // But for a newer message known there: one whose files took their time comes after newer ones.
        st.apply("MESSAGE_CREATE", &json!({"id": "m31", "room_id": "r2", "author_id": "a", "content": "mine"}));
        assert!(st.unread_rooms.contains("r2"));
        assert_eq!(st.last_read_rooms["r2"], "m31");
        // A conversation too.
        st.apply("DM_MESSAGE_CREATE", &json!({"id": "m32", "conversation_id": "c1", "author_id": "a", "content": ""}));
        assert!(!st.unread_conversations.contains("c1"));
        assert_eq!(st.last_read_convs.as_ref().unwrap()["c1"], "m32");
        assert!(!st.mention_counts.contains_key("c1"));
        // Someone else's makes the chat unread.
        st.apply("MESSAGE_CREATE", &json!({"id": "m33", "room_id": "r3", "author_id": "b", "content": "hi"}));
        st.apply("DM_MESSAGE_CREATE", &json!({"id": "m34", "conversation_id": "c2", "author_id": "b", "content": "hi"}));
        assert!(st.unread_rooms.contains("r3"));
        assert!(st.unread_conversations.contains("c2"));
        assert_eq!(st.last_read_rooms["r3"], "m10");
    }

    // #375: MESSAGE_UPDATE has no forwarded_from, and an update of a forward (its previews' copies) would take its label
    // away.
    #[test]
    fn an_update_of_a_forward_leaves_it_one() {
        let mut st = State::default();
        st.apply("READY", &ready("a", &[]));
        st.room_messages.insert("r1".into(), RoomList::default());
        st.apply("MESSAGE_CREATE", &json!({"id": "m1", "room_id": "r1", "author_id": "a", "content": "hi", "forwarded_from": {"message_id": "m0", "room_id": "r2", "space_id": "s2", "author_id": "b"}}));
        st.apply("MESSAGE_UPDATE", &json!({"id": "m1", "room_id": "r1", "author_id": "a", "content": "hi", "embeds": [{"type": "rich", "title": "A page"}]}));
        let forward = &st.room_messages["r1"].messages[0];
        assert_eq!(forward.embeds.as_ref().map(Vec::len), Some(1));
        let from = forward.forwarded_from.as_ref().unwrap();
        assert_eq!((from.message_id.as_str(), from.room_id.as_str(), from.space_id.as_str(), from.author_id.as_deref()), ("m0", "r2", "s2", Some("b")));
    }

    #[test]
    fn a_bots_ephemeral_message_stays_apart_from_its_rooms_list() {
        use crate::chat::model::flags::{EPHEMERAL, LOADING};
        let mut st = State::default();
        st.apply("READY", &json!({"user": {"id": "a", "username": "alice"}, "sessionToken": "s", "guild_ids": []}));
        st.room_messages.insert("r1".into(), RoomList::default());
        let ephemeral = |id: &str, flags: u64, used: Option<&str>| json!({"id": id, "room_id": "r1", "author_id": "bot", "content": "only you", "flags": flags, "interaction_metadata": used.map(|u| json!({"id": u}))});
        // A deferred response: the bot thinking, for this user alone.
        st.apply("MESSAGE_CREATE", &ephemeral("e1", EPHEMERAL | LOADING, Some("i1")));
        assert!(st.room_messages["r1"].messages.is_empty());
        assert!(!st.unread_rooms.contains("r1"));
        assert_eq!(st.ephemeral["r1"].iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["e1"]);
        assert!(st.just_came("e1", crate::common::now_ms()));
        // Its answer comes as its update, which keeps what it answered.
        st.apply("MESSAGE_UPDATE", &ephemeral("e1", EPHEMERAL, None));
        let e1 = &st.ephemeral["r1"][0];
        assert_eq!(e1.flags, Some(EPHEMERAL));
        assert_eq!(e1.interaction_metadata, Some(json!({"id": "i1"})));
        // A room no view loaded keeps its own.
        st.apply("MESSAGE_CREATE", &json!({"id": "e2", "room_id": "r2", "author_id": "bot", "flags": EPHEMERAL}));
        assert!(st.ephemeral.contains_key("r2") && !st.room_messages.contains_key("r2"));
        // The bot's deletion takes it away, and an update after it brings nothing back.
        st.apply("MESSAGE_DELETE", &json!({"id": "e1", "room_id": "r1"}));
        st.apply("MESSAGE_UPDATE", &ephemeral("e1", EPHEMERAL, None));
        assert!(!st.ephemeral.contains_key("r1"));
        // A room keeps its newest 50.
        for i in 0..60 {
            st.apply("MESSAGE_CREATE", &ephemeral(format!("e{i:02}").as_str(), EPHEMERAL, None));
        }
        assert_eq!(st.ephemeral["r1"].len(), MAX_EPHEMERAL);
        assert_eq!(st.ephemeral["r1"][0].id, "e10");
        assert!(st.room_messages["r1"].messages.is_empty());
    }
}
