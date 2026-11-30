//! The lists a new session asks for as it identifies (askForLists in lib/api/ws/connection.ts), and the routes the
//! gateway's events send the app back to.
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::get;
use crate::model::*;

fn list<T: DeserializeOwned>(path: &str) -> anyhow::Result<Vec<T>> {
    let v: Value = get(path)?;
    Ok(serde_json::from_value(if v.is_null() { Value::Array(vec![]) } else { v })?)
}

pub fn pending_requests() -> anyhow::Result<Vec<FriendRequest>> {
    list("/api/users/@me/friends/requests")
}
pub fn sent_requests() -> anyhow::Result<Vec<FriendRequest>> {
    list("/api/users/@me/friends/requests/sent")
}
pub fn friends() -> anyhow::Result<Vec<Friend>> {
    list("/api/users/@me/friends")
}
pub fn conversations() -> anyhow::Result<Vec<Conversation>> {
    list("/api/users/@me/conversations")
}
pub fn notification_settings() -> anyhow::Result<Vec<NotificationSetting>> {
    list("/api/users/@me/notification-settings")
}
pub fn team_invites() -> anyhow::Result<Vec<Value>> {
    list("/api/users/@me/team-invites")
}
pub fn buckets() -> anyhow::Result<Vec<Value>> {
    list("/api/users/@me/buckets")
}
pub fn my_emojis() -> anyhow::Result<Vec<Value>> {
    list("/api/users/@me/emojis")
}
pub fn my_stickers() -> anyhow::Result<Vec<Value>> {
    list("/api/users/@me/stickers")
}
/// The default stickers, which anyone may send anywhere: each pack's, as GET /api/stickers/default lists them, each with
/// its pack's name as "pack".
pub fn default_stickers() -> anyhow::Result<Vec<Value>> {
    let manifest: Value = get("/api/stickers/default")?;
    let mut all = vec![];
    for pack in manifest["packs"].as_array().into_iter().flatten() {
        for sticker in pack["stickers"].as_array().into_iter().flatten() {
            let mut s = sticker.clone();
            s["pack"] = pack["name"].clone();
            all.push(s);
        }
    }
    Ok(all)
}
pub fn space_emojis(space: &str) -> anyhow::Result<Vec<Value>> {
    list(&format!("/api/spaces/{space}/emojis"))
}
pub fn space_stickers(space: &str) -> anyhow::Result<Vec<Value>> {
    list(&format!("/api/spaces/{space}/stickers"))
}
pub fn mention_counts() -> anyhow::Result<std::collections::BTreeMap<String, u64>> {
    let v: Value = get("/api/users/@me/mentions/counts").unwrap_or(Value::Null);
    Ok(serde_json::from_value(v).unwrap_or_default())
}
/// A Space's first page of members (100, the API's most), with their users.
pub fn space_members(space: &str) -> anyhow::Result<Vec<Value>> {
    list(&format!("/api/spaces/{space}/members?count=100"))
}
