//! lib/permissions.ts: the permission flags (append-only, in the same order as the API's, the gateway's and the mobile
//! app's) and the overwrite cascade: the @everyone overwrite, then the member's other roles' combined, then the member's
//! own. A member left without ViewChannels has no other permission in the room; the owner and Administrators keep all.
use crate::model::{GatewayRoom, Space};

pub mod flag {
    pub const ADMINISTRATOR: u32 = 1 << 0;
    pub const VIEW_CHANNELS: u32 = 1 << 1;
    pub const SEND_MESSAGES: u32 = 1 << 2;
    pub const MANAGE_MESSAGES: u32 = 1 << 3;
    pub const MANAGE_CHANNELS: u32 = 1 << 4;
    pub const CHANGE_NICKNAME: u32 = 1 << 5;
    pub const JOIN_VOICE: u32 = 1 << 6;
    pub const SPEAK_IN_VOICE: u32 = 1 << 7;
    pub const MANAGE_ROLES: u32 = 1 << 8;
    pub const MANAGE_INVITES: u32 = 1 << 9;
    pub const CREATE_INVITES: u32 = 1 << 10;
    pub const MANAGE_SPACE_EMOJIS: u32 = 1 << 11;
    pub const MANAGE_SPACE_BUCKETS: u32 = 1 << 12;
    pub const MANAGE_SPACE_STICKERS: u32 = 1 << 13;
    pub const MANAGE_BOTS: u32 = 1 << 14;
    pub const MANAGE_SPACE_ATTACHMENTS: u32 = 1 << 15;
    pub const MANAGE_SPACE_WEBHOOKS: u32 = 1 << 16;
    pub const PIN_MESSAGES: u32 = 1 << 17;
    pub const VIDEO: u32 = 1 << 18;
    pub const KICK_MEMBERS: u32 = 1 << 19;
    pub const BAN_MEMBERS: u32 = 1 << 20;
    /// Muting and deafening in voice a member ranked below one's highest role (canModerate, desktop#672).
    pub const MUTE_MEMBERS: u32 = 1 << 21;
    /// Moving to another voice room, or disconnecting, a member ranked below (canModerate).
    pub const MOVE_MEMBERS: u32 = 1 << 22;
}

/// ALL_PERMISSIONS: each flag with its name's and description's message keys, in the role editor's order.
pub const ALL: [(u32, &str, &str); 23] = [
    (flag::ADMINISTRATOR, "perm_administrator", "perm_administrator_description"),
    (flag::VIEW_CHANNELS, "perm_view_rooms", "perm_view_rooms_description"),
    (flag::SEND_MESSAGES, "perm_send_messages", "perm_send_messages_description"),
    (flag::MANAGE_MESSAGES, "perm_manage_messages", "perm_manage_messages_description"),
    (flag::MANAGE_CHANNELS, "perm_manage_rooms", "perm_manage_rooms_description"),
    (flag::CHANGE_NICKNAME, "perm_change_nickname", "perm_change_nickname_description"),
    (flag::JOIN_VOICE, "perm_join_voice", "perm_join_voice_description"),
    (flag::SPEAK_IN_VOICE, "perm_speak_in_voice", "perm_speak_in_voice_description"),
    (flag::MANAGE_ROLES, "perm_manage_roles", "perm_manage_roles_description"),
    (flag::MANAGE_INVITES, "perm_manage_invites", "perm_manage_invites_description"),
    (flag::CREATE_INVITES, "perm_create_invites", "perm_create_invites_description"),
    (flag::MANAGE_SPACE_EMOJIS, "perm_manage_emojis", "perm_manage_emojis_description"),
    (flag::MANAGE_SPACE_BUCKETS, "perm_manage_buckets", "perm_manage_buckets_description"),
    (flag::MANAGE_SPACE_STICKERS, "perm_manage_stickers", "perm_manage_stickers_description"),
    (flag::MANAGE_BOTS, "perm_manage_bots", "perm_manage_bots_description"),
    (flag::MANAGE_SPACE_ATTACHMENTS, "perm_manage_attachments", "perm_manage_attachments_description"),
    (flag::MANAGE_SPACE_WEBHOOKS, "perm_manage_webhooks", "perm_manage_webhooks_description"),
    (flag::PIN_MESSAGES, "perm_pin_messages", "perm_pin_messages_description"),
    (flag::VIDEO, "perm_video", "perm_video_description"),
    (flag::KICK_MEMBERS, "perm_kick_members", "perm_kick_members_description"),
    (flag::BAN_MEMBERS, "perm_ban_members", "perm_ban_members_description"),
    (flag::MUTE_MEMBERS, "perm_mute_members", "perm_mute_members_description"),
    (flag::MOVE_MEMBERS, "perm_move_members", "perm_move_members_description"),
];

const OVERWRITE_ROLE: i64 = 0;
const OVERWRITE_MEMBER: i64 = 1;
const ALL_BITS: u32 = u32::MAX;

fn my_roles(space: &Space) -> &[String] {
    space.member.as_ref().and_then(|m| space.member_roles.get(&m.user_id)).map(Vec::as_slice).unwrap_or(&[])
}

pub fn space_permissions(space: &Space) -> u32 {
    let Some(member) = &space.member else {
        return space.roles.iter().find(|r| r.id == space.id).map(|r| r.permissions as u32).unwrap_or(0);
    };
    if member.user_id == space.owner_id {
        return ALL_BITS;
    }
    let mine = my_roles(space);
    let perms = space.roles.iter().filter(|r| mine.contains(&r.id)).fold(0u32, |p, r| p | r.permissions as u32);
    if perms & flag::ADMINISTRATOR != 0 { ALL_BITS } else { perms }
}

pub fn has_space_permission(space: &Space, p: u32) -> bool {
    space_permissions(space) & p == p
}

pub fn highest_role_position(space: &Space) -> i64 {
    let mine = my_roles(space);
    space.roles.iter().filter(|r| mine.contains(&r.id)).map(|r| r.position).max().unwrap_or(-1)
}

pub fn can_manage_role_at(space: &Space, position: i64) -> bool {
    if space.member.as_ref().is_some_and(|m| m.user_id == space.owner_id) {
        return true;
    }
    position < highest_role_position(space)
}

/// moderationRank: @everyone doesn't count; no other role is -1.
pub fn moderation_rank(space: &Space, user: &str) -> i64 {
    let held = space.member_roles.get(user).map(Vec::as_slice).unwrap_or(&[]);
    space.roles.iter().filter(|r| r.id != space.id && held.contains(&r.id)).map(|r| r.position).max().unwrap_or(-1)
}

pub fn can_moderate(space: &Space, target: &str, p: u32) -> bool {
    let Some(actor) = space.member.as_ref().map(|m| m.user_id.clone()) else { return false };
    if target == actor || target == space.owner_id || !has_space_permission(space, p) {
        return false;
    }
    actor == space.owner_id || moderation_rank(space, &actor) > moderation_rank(space, target)
}

pub fn can_set_permission(granted: u32, saved: u32, f: u32) -> bool {
    (granted | saved) & f == f
}

pub fn room_permissions(space: &Space, room: &GatewayRoom) -> u32 {
    let Some(member) = &space.member else {
        let everyone = space.roles.iter().find(|r| r.id == space.id).map(|r| r.permissions as u32).unwrap_or(0);
        return if everyone & flag::VIEW_CHANNELS != 0 { everyone } else { 0 };
    };
    if member.user_id == space.owner_id {
        return ALL_BITS;
    }
    let mine = my_roles(space);
    let mut perms = space.roles.iter().filter(|r| mine.contains(&r.id)).fold(0u32, |p, r| p | r.permissions as u32);
    if perms & flag::ADMINISTRATOR != 0 {
        return ALL_BITS;
    }
    let ows: Vec<_> = space.room_overwrites.iter().filter(|o| o.room_id == room.id).collect();
    let mut apply = |deny: u32, allow: u32| {
        perms &= !deny;
        perms |= allow;
    };
    let (mut ea, mut ed) = (0u32, 0u32);
    if mine.contains(&space.id) {
        for o in ows.iter().filter(|o| o.target_type == OVERWRITE_ROLE && o.target_id == space.id) {
            ea |= o.allow_flags as u32;
            ed |= o.deny_flags as u32;
        }
    }
    apply(ed, ea);
    let (mut ra, mut rd) = (0u32, 0u32);
    for o in ows.iter().filter(|o| o.target_type == OVERWRITE_ROLE && o.target_id != space.id && mine.contains(&o.target_id)) {
        ra |= o.allow_flags as u32;
        rd |= o.deny_flags as u32;
    }
    apply(rd, ra);
    if let Some(o) = ows.iter().find(|o| o.target_type == OVERWRITE_MEMBER && o.target_id == member.user_id) {
        apply(o.deny_flags as u32, o.allow_flags as u32);
    }
    if perms & flag::VIEW_CHANNELS != 0 { perms } else { 0 }
}

/// canJoinVoiceAs: whether the member `user` may join a voice room, after the overwrites (JoinVoice, which takes
/// ViewChannels), as the API checks a move, which takes a room both the moderator and the member can join.
pub fn can_join_voice_as(space: &Space, room: &GatewayRoom, user: &str) -> bool {
    let mut as_them = space.clone();
    let mut member = space.member.clone().unwrap_or_default();
    member.user_id = user.to_string();
    member.space_id = space.id.clone();
    as_them.member = Some(member);
    room_permissions(&as_them, room) & flag::JOIN_VOICE != 0
}

pub fn can_view_room(space: &Space, room: &GatewayRoom) -> bool {
    room_permissions(space, room) & flag::VIEW_CHANNELS != 0
}

pub fn has_permission(space: &Space, room: &GatewayRoom, p: u32) -> bool {
    room_permissions(space, room) & p == p
}

/// shownRooms: the rooms the member can view, and the categories that hold one (or, empty, that they can view).
pub fn shown_rooms(space: &Space) -> Vec<&GatewayRoom> {
    let visible: Vec<&str> = space.rooms.iter().filter(|r| r.kind != 3 && can_view_room(space, r)).map(|r| r.id.as_str()).collect();
    space
        .rooms
        .iter()
        .filter(|room| {
            if room.kind != 3 {
                return visible.contains(&room.id.as_str());
            }
            let inside: Vec<_> = space.rooms.iter().filter(|r| r.parent_id.as_deref() == Some(room.id.as_str())).collect();
            if inside.is_empty() { can_view_room(space, room) } else { inside.iter().any(|r| visible.contains(&r.id.as_str())) }
        })
        .collect()
}

pub fn mentionable_rooms(space: &Space) -> Vec<&GatewayRoom> {
    space.rooms.iter().filter(|r| r.kind != 3 && can_view_room(space, r)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    fn space() -> Space {
        Space {
            id: "s".into(),
            owner_id: "owner".into(),
            member: Some(GatewayMember { user_id: "me".into(), ..Default::default() }),
            member_roles: [("me".to_string(), vec!["s".to_string(), "mod".to_string()])].into_iter().collect(),
            roles: vec![
                GatewayRole { id: "s".into(), permissions: (flag::VIEW_CHANNELS | flag::SEND_MESSAGES) as i64, ..Default::default() },
                GatewayRole { id: "mod".into(), permissions: flag::MANAGE_MESSAGES as i64, position: 1, ..Default::default() },
            ],
            rooms: vec![GatewayRoom { id: "r".into(), kind: 1, ..Default::default() }],
            ..Default::default()
        }
    }

    #[test]
    fn cascade() {
        let mut sp = space();
        let room = sp.rooms[0].clone();
        assert!(has_permission(&sp, &room, flag::SEND_MESSAGES | flag::MANAGE_MESSAGES));
        // @everyone denied ViewChannels, the member's own overwrite gives it back.
        sp.room_overwrites.push(GatewayRoomOverwrite { room_id: "r".into(), target_id: "s".into(), target_type: 0, deny_flags: flag::VIEW_CHANNELS as i64, ..Default::default() });
        assert_eq!(room_permissions(&sp, &room), 0);
        sp.room_overwrites.push(GatewayRoomOverwrite { room_id: "r".into(), target_id: "me".into(), target_type: 1, allow_flags: flag::VIEW_CHANNELS as i64, ..Default::default() });
        assert!(can_view_room(&sp, &room));
        // Without Kick Members, no kick, whatever the ranks.
        assert!(!can_moderate(&sp, "other", flag::KICK_MEMBERS));
        assert!(can_moderate(&sp, "other", flag::MANAGE_MESSAGES));
    }
}
