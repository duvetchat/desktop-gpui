//! lib/api/friends.ts: friend requests and friends.
use serde_json::{Value, json};

use super::{ANSWER_MS, request};

pub fn send_friend_request(user_id: &str) -> anyhow::Result<Value> {
    request("POST", "/api/users/@me/friends/requests", Some(&json!({ "user_id": user_id })), ANSWER_MS)
}

pub fn accept_friend_request(request_id: &str) -> anyhow::Result<Value> {
    request("POST", &format!("/api/users/@me/friends/requests/{request_id}/accept"), None, ANSWER_MS)
}

/// Declines a request sent to the user, or takes back one they sent.
pub fn delete_friend_request(request_id: &str) -> anyhow::Result<()> {
    request("DELETE", &format!("/api/users/@me/friends/requests/{request_id}"), None, ANSWER_MS).map(|_| ())
}

/// lib/api/developer.ts: an invite to a developer team, accepted or declined.
pub fn answer_team_invite(invite_id: &str, accept: bool) -> anyhow::Result<()> {
    let verb = if accept { "accept" } else { "decline" };
    request("POST", &format!("/api/users/@me/team-invites/{invite_id}/{verb}"), None, ANSWER_MS).map(|_| ())
}

pub fn remove_friend(user_id: &str) -> anyhow::Result<()> {
    request("DELETE", &format!("/api/users/@me/friends/{user_id}"), None, ANSWER_MS).map(|_| ())
}
