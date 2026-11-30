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
    pub last_msg_rooms: BTreeMap<String, String>,
    pub unread_conversations: HashSet<String>,
    /// None from a gateway without them.
    pub last_read_convs: Option<BTreeMap<String, String>>,
    pub last_msg_convs: BTreeMap<String, String>,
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
    /// activeTextRoomId: the text room on screen, whose new messages aren't unread.
    pub active_text_room: Option<String>,
    /// typingUsers: who said they're typing or recording in each chat, and when (ms).
    pub typing: BTreeMap<String, Vec<Typer>>,
    pub friends_ready: bool,
    pub all_spaces_ready: bool,
    expected_spaces: Option<HashSet<String>>,
    received_spaces: HashSet<String>,
    pub conversations_with_calls: HashSet<String>,
}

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

    fn apply_room_read_states(&mut self, states: &BTreeMap<String, RoomReadState>) {
        for (room, st) in states {
            if st.unread {
                self.unread_rooms.insert(room.clone());
            } else {
                self.unread_rooms.remove(room);
            }
            if let Some(r) = &st.last_read {
                self.last_read_rooms.insert(room.clone(), r.clone());
            }
            if let Some(m) = &st.last_msg {
                self.last_msg_rooms.insert(room.clone(), m.clone());
            }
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
                self.last_msg_convs = r.last_msg_convs.clone().unwrap_or_default();
                let calls = r.active_calls.clone().unwrap_or_default();
                self.conversations_with_calls = calls.iter().map(|c| c.conversation_id.clone()).collect();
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
                    if let Some(v) = s(data, "custom") {
                        u.custom = v;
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
                for c in self.conversations.iter_mut() {
                    for m in c.members.iter_mut().filter(|m| m.user_id == id) {
                        if let Some(v) = s(data, "username") {
                            m.user.username = v;
                        }
                        m.user.alias = s(data, "alias");
                        m.user.avatar = s(data, "avatar");
                        m.user.banner = s(data, "banner");
                        if let Some(v) = s(data, "custom") {
                            m.user.custom = Some(v);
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
                    if space.is_none() {
                        if let Some(me) = self.current_user.as_mut().filter(|me| me.id == user) {
                            me.status = Some(p.status_id);
                        }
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
                if self.active_text_room.as_deref() != Some(room.as_str()) && !message.is_ephemeral() {
                    self.unread_rooms.insert(room.clone());
                }
                self.last_msg_rooms.insert(room.clone(), message.id.clone());
                // Their message ends their notice.
                if let Some(list) = self.typing.get_mut(&room) {
                    list.retain(|t| Some(t.user_id.as_str()) != message.author_id.as_deref());
                }
                if let Some(list) = self.room_messages.get_mut(&room) {
                    if message.is_ephemeral() {
                        return fx;
                    }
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
                        None => list.messages.push(message),
                    }
                }
            }
            "MESSAGE_UPDATE" => {
                let Ok(updated) = serde_json::from_value::<crate::chat::model::GatewayMessage>(data.clone()) else { return fx };
                let Some(room) = updated.room_id.clone() else { return fx };
                if let Some(list) = self.room_messages.get_mut(&room) {
                    for m in list.messages.iter_mut() {
                        if m.id == updated.id {
                            let keep = m.clone();
                            *m = updated.clone();
                            if m.attachments.is_none() { m.attachments = keep.attachments; }
                            if m.reactions.is_none() { m.reactions = keep.reactions; }
                            if m.referenced_message.is_none() { m.referenced_message = keep.referenced_message; }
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
                if let Some(n) = serde_json::from_value::<crate::chat::calls::Notice>(data.clone()).ok().filter(|n| n.is_call()) {
                    if let Some(list) = self.call_history.as_mut() {
                        list.with_call(n);
                    }
                }
            }
            "DM_MESSAGE_DELETE" => {
                let id = s(data, "id").or_else(|| s(data, "message_id")).unwrap_or_default();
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
                    self.conversation_left(&conv);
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

    /// conversationLeft: the group goes from the list (its tabs close with it).
    pub fn conversation_left(&mut self, id: &str) {
        self.conversations.retain(|c| c.id != id);
        self.conversations_with_calls.remove(id);
        // conversationCallsGone: its calls leave the history, and stay out of the page on its way.
        if let Some(gone) = self.calls_on_the_way.as_mut() {
            gone.conversations.insert(id.to_string());
        }
        if let Some(list) = self.call_history.as_mut() {
            list.calls.retain(|c| c.conversation_id.as_deref() != Some(id));
        }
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

    #[test]
    fn friend_events() {
        let mut st = State::default();
        st.apply("READY", &ready("a", &[]));
        st.pending = vec![FriendRequest { id: "q".into(), sender_id: "c".into(), recipient_id: "a".into(), ..Default::default() }];
        assert_eq!(st.apply("FRIEND_REQUEST_CREATE", &json!({"sender_id": "a"})), vec![Effect::FetchSent]);
        st.apply("FRIEND_REQUEST_REJECT", &json!({"id": "q"}));
        assert!(st.pending.is_empty());
    }
}
