//! lib/types (and the API modules' own types) as the gateway and the API send them. Every field the clients may leave
//! out has a default, as the source reads them with `??`.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct GatewayUser {
    pub id: String,
    pub username: String,
    pub email_verified: bool,
    pub alias: Option<String>,
    pub avatar: Option<String>,
    pub banner: Option<String>,
    /// The bio, None when there's none.
    pub bio: Option<String>,
    /// The custom status (desktop#694, api#441): a line of text, and a Unicode emoji or a custom emoji's ID, each None
    /// when there's none. An API or a gateway from before custom statuses leaves both out.
    pub status_text: Option<String>,
    pub status_emoji: Option<String>,
    pub flags: i64,
    pub badges: i64,
    pub is_bot: bool,
    pub created_at: String,
    pub updated_at: String,
    /// The user's own choice (READY's user alone): 1 online, 2 do not disturb, 3 away, 4 invisible, which only its
    /// user sees, as everyone sees an invisible user offline (desktop#775).
    pub status: Option<u8>,
}

impl GatewayUser {
    /// The name the app shows: the alias, else the username.
    pub fn name(&self) -> &str {
        self.alias.as_deref().filter(|a| !a.is_empty()).unwrap_or(&self.username)
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct GatewayRoom {
    pub id: String,
    pub space_id: Option<String>,
    pub parent_id: Option<String>,
    /// 1 text, 2 voice, 3 category.
    #[serde(rename = "type")]
    pub kind: u8,
    pub name: String,
    pub description: Option<String>,
    pub position: i64,
    pub nsfw: bool,
    pub created_at: String,
    pub updated_at: String,
}

pub const ROOM_TEXT: u8 = 1;
pub const ROOM_VOICE: u8 = 2;
pub const ROOM_CATEGORY: u8 = 3;

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct GatewayMember {
    pub id: String,
    pub space_id: String,
    pub user_id: String,
    pub alias: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct GatewayRole {
    pub id: String,
    pub space_id: String,
    pub name: String,
    pub color_from: Option<i64>,
    pub color_via: Option<i64>,
    pub color_to: Option<i64>,
    pub flags: i64,
    pub permissions: i64,
    pub created_at: String,
    pub updated_at: String,
    pub hoisted: bool,
    pub position: i64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct GatewayRoomOverwrite {
    pub id: String,
    pub room_id: String,
    pub target_id: String,
    pub target_type: i64,
    pub deny_flags: i64,
    pub allow_flags: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct GatewayVoiceState {
    pub room_id: String,
    pub user_id: String,
    pub muted: bool,
    pub deafened: bool,
    pub screen_sharing: bool,
    pub camera: bool,
    pub version: i64,
    pub watching: Vec<String>,
    /// A moderator muted or deafened them (MuteMembers, desktop#672): `muted` and `deafened` say so too, as they're
    /// what everyone sees. A gateway from before leaves them out.
    pub server_muted: bool,
    pub server_deafened: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct RoomReadState {
    pub unread: bool,
    pub last_read: Option<String>,
    pub last_msg: Option<String>,
}

/// A Space as the app keeps it (GatewaySpace), built from a SPACE_CREATE.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Space {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub banner: Option<String>,
    pub icon: Option<String>,
    pub owner_id: String,
    pub locale: Option<String>,
    pub default_notifications: Option<u8>,
    pub member: Option<GatewayMember>,
    pub member_roles: BTreeMap<String, Vec<String>>,
    pub room_overwrites: Vec<GatewayRoomOverwrite>,
    pub rooms: Vec<GatewayRoom>,
    pub members: Vec<GatewayMember>,
    pub roles: Vec<GatewayRole>,
    pub users: Vec<GatewayUser>,
    pub voice_states: Vec<GatewayVoiceState>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct SpaceCreateSpace {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub owner_id: String,
    pub banner: Option<String>,
    pub locale: Option<String>,
    pub icon: Option<String>,
    pub default_notifications: Option<u8>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ClientStatus {
    pub desktop: Option<u8>,
    pub web: Option<u8>,
    pub mobile: Option<u8>,
}

impl ClientStatus {
    pub fn platforms(&self) -> Vec<&'static str> {
        let mut v = vec![];
        if self.desktop.is_some() {
            v.push("desktop");
        }
        if self.web.is_some() {
            v.push("web");
        }
        if self.mobile.is_some() {
            v.push("mobile");
        }
        v
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SpaceCreatePayload {
    pub space: SpaceCreateSpace,
    pub rooms: BTreeMap<String, GatewayRoom>,
    pub roles_permissions: BTreeMap<String, GatewayRole>,
    pub member_roles: BTreeMap<String, Vec<String>>,
    pub overwrites: Option<BTreeMap<String, Vec<GatewayRoomOverwrite>>>,
    pub owner_id: String,
    pub voice_states: Option<Vec<GatewayVoiceState>>,
    pub activities: Option<BTreeMap<String, serde_json::Value>>,
    pub member_statuses: Option<BTreeMap<String, u8>>,
    pub member_client_status: Option<BTreeMap<String, ClientStatus>>,
    pub read_states: Option<BTreeMap<String, RoomReadState>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ReadyActiveCall {
    pub conversation_id: String,
    pub initiator_id: String,
    pub initiator_name: Option<String>,
    pub initiator_avatar: Option<String>,
    pub voice_states: Option<Vec<serde_json::Value>>,
    pub ringing: Option<bool>,
    pub answered: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Ready {
    pub user: GatewayUser,
    #[serde(rename = "sessionToken")]
    pub session_token: String,
    pub guild_ids: Vec<String>,
    pub unread_rooms: Option<Vec<String>>,
    pub last_read_rooms: Option<BTreeMap<String, String>>,
    pub last_msg_rooms: Option<BTreeMap<String, String>>,
    pub unread_convs: Option<Vec<String>>,
    pub last_read_convs: Option<BTreeMap<String, String>>,
    pub last_msg_convs: Option<BTreeMap<String, String>>,
    pub active_calls: Option<Vec<ReadyActiveCall>>,
    pub ice_servers: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Presence {
    pub status_id: u8,
    pub client_status: Option<ClientStatus>,
}

/// OtherUser (lib/api/friends.ts): the other user of a friendship or a request.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct FriendRequest {
    pub id: String,
    pub sender_id: String,
    pub recipient_id: String,
    pub created_at: String,
    pub updated_at: String,
    pub user_username: String,
    pub user_alias: Option<String>,
    pub user_avatar: Option<String>,
    pub user_banner: Option<String>,
    pub user: Option<GatewayUser>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Friend {
    pub id: String,
    pub request_id: String,
    pub sender_id: String,
    pub recipient_id: String,
    pub user_username: String,
    pub user_alias: Option<String>,
    pub user_avatar: Option<String>,
    pub user_banner: Option<String>,
    pub user: Option<GatewayUser>,
    pub status_id: u8,
    pub client_status: Option<ClientStatus>,
}

/// friendUser (lib/friends.ts): the other user, from `user` or, from an older API, the flat fields.
pub fn other_user(id_a: &str, id_b: &str, user: &Option<GatewayUser>, username: &str, alias: &Option<String>, avatar: &Option<String>, banner: &Option<String>, me: Option<&str>) -> GatewayUser {
    if let Some(u) = user {
        return u.clone();
    }
    let id = if Some(id_a) == me { id_b } else { id_a };
    GatewayUser {
        id: id.to_string(),
        username: username.to_string(),
        alias: alias.clone(),
        avatar: avatar.clone(),
        banner: banner.clone(),
        ..Default::default()
    }
}

impl Friend {
    pub fn other(&self, me: Option<&str>) -> GatewayUser {
        other_user(&self.sender_id, &self.recipient_id, &self.user, &self.user_username, &self.user_alias, &self.user_avatar, &self.user_banner, me)
    }
}

impl FriendRequest {
    pub fn other(&self, me: Option<&str>) -> GatewayUser {
        other_user(&self.sender_id, &self.recipient_id, &self.user, &self.user_username, &self.user_alias, &self.user_avatar, &self.user_banner, me)
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct MemberUser {
    pub id: String,
    pub username: String,
    pub alias: Option<String>,
    pub avatar: Option<String>,
    pub banner: Option<String>,
    pub bio: Option<String>,
    /// The custom status, each None when there's none.
    pub status_text: Option<String>,
    pub status_emoji: Option<String>,
    pub badges: Option<i64>,
    pub is_bot: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ConversationMember {
    pub id: String,
    pub conversation_id: String,
    pub user_id: String,
    pub created_at: String,
    pub updated_at: String,
    pub user: MemberUser,
    pub status_id: Option<u8>,
    pub client_status: Option<ClientStatus>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Conversation {
    pub id: String,
    /// 1 DM, 2 group.
    #[serde(rename = "type")]
    pub kind: u8,
    pub name: Option<String>,
    pub owner_id: String,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
    pub members: Vec<ConversationMember>,
    pub legacy: Option<bool>,
    pub mls: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct NotificationSetting {
    pub target_id: String,
    pub target_type: u8,
    pub level: u8,
}
