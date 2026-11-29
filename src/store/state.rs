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
    /// A Space's emojis and stickers, for one joined after READY (loadSpaceAssets).
    LoadSpaceAssets(String),
    /// The lists a new session asks for (askForLists), once READY has come.
    LoadLists,
    MentionCounts,
}

#[derive(Debug, Default, Clone)]
pub struct State {
    pub current_user: Option<GatewayUser>,
    pub ws_session_token: Option<String>,
    pub spaces: Vec<Space>,
    /// userStatusCache: a user's presence by their ID, a bot's in a Space by `<user>:<space>`.
    pub statuses: HashMap<String, Presence>,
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
                    if let Some(v) = data.get("description").filter(|v| !v.is_null()) {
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
