//! lib/types' GatewayMessage and the parts of it the chat draws. What the views don't read yet (embeds, components,
//! interaction metadata, a call notice) is kept as JSON, so nothing the API sends is lost on a round trip.
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::GatewayUser;

/// MessageType: a person's message, a voice note, a pin notice, a call notice, a history-share notice.
pub mod kind {
    pub const DEFAULT: u8 = 0;
    pub const VOICE: u8 = 1;
    pub const PIN_NOTICE: u8 = 2;
    pub const CALL: u8 = 3;
    pub const HISTORY_SHARE: u8 = 4;
}

/// MessageFlag: an ephemeral message is a bot's to one person (1 << 6); a v2 message's components are all of it.
pub mod flags {
    pub const EPHEMERAL: u64 = 1 << 6;
    pub const LOADING: u64 = 1 << 7;
    pub const IS_COMPONENTS_V2: u64 = 1 << 15;
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Attachment {
    pub id: String,
    pub message_id: Option<String>,
    pub filename: String,
    pub content_type: String,
    pub size_bytes: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub created_at: String,
    pub url: Option<String>,
    pub deleted_at: Option<String>,
    /// A file of a message still being sent, which the client draws until the API's answer.
    #[serde(skip)]
    pub pending: bool,
    /// A conversation's file as this device's core holds it (heldFiles): what its message says of it, and the API's
    /// signed URLs of its sealed bytes and its thumbnail's. Never the API's own list, which has them as sealed bytes.
    #[serde(skip)]
    pub sealed: Option<Box<SealedAttachment>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SealedAttachment {
    pub file: crate::e2e::files::ShownFile,
    pub url: Option<String>,
    pub thumbnail_url: Option<String>,
}

impl SealedAttachment {
    pub fn openable(&self) -> crate::e2e::decrypted::Openable {
        crate::e2e::decrypted::Openable { id: self.file.id.clone(), key: self.file.key.clone(), sha256: self.file.sha256.clone(), size: self.file.size, url: self.url.clone() }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageReaction {
    pub emoji_name: String,
    pub emoji_id: Option<String>,
    pub count: u64,
    pub users: Vec<String>,
}

impl MessageReaction {
    /// reactionKey: a custom emoji's ID, else the Unicode emoji.
    pub fn key(&self) -> String {
        self.emoji_id.clone().unwrap_or_else(|| self.emoji_name.clone())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReferencedMessage {
    #[serde(rename = "type")]
    pub kind: Option<u8>,
    pub message_id: Option<String>,
    pub room_id: Option<String>,
    pub space_id: Option<String>,
    pub mention_author: Option<bool>,
    pub content: Option<String>,
    pub author_id: Option<String>,
    pub author_name: Option<String>,
    pub author_avatar: Option<String>,
    /// Without it, the message it replied to was deleted.
    pub created_at: Option<String>,
}

/// ForwardOrigin: what a forward (#375) was copied from, a message of a room; the first one, for a forward of a forward.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ForwardOrigin {
    pub message_id: String,
    pub room_id: String,
    pub space_id: String,
    /// Who wrote it, a person, a bot or a webhook; left out once their account is gone.
    pub author_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GatewayMessage {
    pub id: String,
    pub seq: Option<u64>,
    pub room_id: Option<String>,
    /// A conversation's message: its conversation (its list is kept under it, as a room's under the room).
    pub conversation_id: Option<String>,
    /// Null for a webhook's messages, which carry webhook_id instead.
    pub author_id: Option<String>,
    pub webhook_id: Option<String>,
    pub content: Option<String>,
    #[serde(rename = "type")]
    pub kind: u8,
    pub created_at: String,
    pub updated_at: String,
    pub nonce: Option<String>,
    pub user: Option<GatewayUser>,
    pub referenced_message: Option<ReferencedMessage>,
    /// The room's message it was forwarded from (#375): a room's alone, as a conversation's forward is a message like any
    /// other of its sender's.
    pub forwarded_from: Option<ForwardOrigin>,
    pub embeds: Option<Vec<Value>>,
    pub attachments: Option<Vec<Attachment>>,
    pub reactions: Option<Vec<MessageReaction>>,
    pub sticker_attachment_id: Option<String>,
    /// The default sticker it is (`<pack>/<sticker>`), one the API ships, which anyone may send anywhere: a message has
    /// one sticker at most, this or sticker_attachment_id.
    pub default_sticker_id: Option<String>,
    pub pinned_at: Option<String>,
    pub flags: Option<u64>,
    pub components: Option<Vec<Value>>,
    pub interaction_metadata: Option<Value>,
    pub call: Option<Value>,
    /// A shared history's notice (kind::HISTORY_SHARE): whom its author shared it with, and how far back.
    pub history_share: Option<Value>,
    /// Who shared a conversation's message with this device, when a shared history brought it.
    #[serde(skip)]
    pub shared_by: Option<String>,
    /// The webhook's own name and avatar, as the message was sent.
    pub webhook_author: Option<Value>,
    /// A conversation's message as this device holds it (heldText): its text shown, loading, or waiting for its copy.
    #[serde(skip)]
    pub held: Held,
}

/// sentAt: a call notice's date is its call's end; any other message's, its creation.
pub fn sent_at(m: &GatewayMessage) -> String {
    m.call.as_ref().and_then(|c| c.get("ended_at")).and_then(|e| e.as_str()).map(str::to_string).unwrap_or_else(|| m.created_at.clone())
}

/// What a conversation's encrypted message draws (heldText): its text (the core's, or the person's own as typed);
/// loading while the engine hasn't applied or read it; waiting while this device doesn't hold it (`before_device`: it
/// was sent before this device came in, #643).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Held {
    #[default]
    Shown,
    Loading,
    Waiting { before_device: bool },
}

impl GatewayMessage {
    /// Whether it's a sticker, a Space's or a default one.
    pub fn is_sticker(&self) -> bool {
        self.sticker_attachment_id.is_some() || self.default_sticker_id.is_some()
    }

    /// Its sticker as a send carries one (store::messages::Outgoing::sticker): a default sticker's ID, or a Space's
    /// sticker's attachment ID.
    pub fn sticker(&self) -> Option<String> {
        self.default_sticker_id.clone().or_else(|| self.sticker_attachment_id.clone())
    }

    /// onlySticker: whether it's its sticker alone; one with text beside it draws its text, then its sticker.
    pub fn only_sticker(&self) -> bool {
        self.is_sticker() && self.content.as_deref().unwrap_or("").trim().is_empty()
    }

    /// Takes its sticker away: a conversation's that the server's word alone says (#721).
    pub fn drop_sticker(&mut self) {
        self.sticker_attachment_id = None;
        self.default_sticker_id = None;
    }

    /// messageText: its content, or a v2 message's text displays, one a line.
    pub fn text(&self) -> String {
        if self.flags.unwrap_or(0) & flags::IS_COMPONENTS_V2 == 0 {
            return self.content.clone().unwrap_or_default();
        }
        fn walk(list: &[serde_json::Value], out: &mut Vec<String>) {
            for c in list {
                if c["type"].as_u64() == Some(10) {
                    if let Some(t) = c["content"].as_str().filter(|t| !t.is_empty()) {
                        out.push(t.to_string());
                    }
                }
                if let Some(children) = c["components"].as_array() {
                    walk(children, out);
                }
            }
        }
        let mut out = vec![];
        walk(self.components.as_deref().unwrap_or(&[]), &mut out);
        out.join("\n")
    }

    /// previewReplacesText: a message whose whole text is one link shows its previews alone when they're all pictures,
    /// an image or a GIF; above any other preview (a page's card, a video, a post) the link shows (desktop#820).
    pub fn preview_replaces_text(&self) -> bool {
        let pictures = |e: &Vec<Value>| !e.is_empty() && e.iter().all(|e| matches!(e.get("type").and_then(Value::as_str), Some("image" | "gifv")));
        self.embeds.as_ref().is_some_and(pictures) && is_lone_link(self.content.as_deref().unwrap_or(""))
    }

    /// A message still being sent: its ID is its nonce until the API's answer replaces it.
    pub fn is_pending(&self) -> bool {
        self.nonce.as_deref() == Some(self.id.as_str())
    }

    pub fn is_ephemeral(&self) -> bool {
        self.flags.unwrap_or(0) & flags::EPHEMERAL != 0
    }

    /// isNotice: a pin, call or history-share notice, which nobody edits or replies to.
    pub fn is_notice(&self) -> bool {
        matches!(self.kind, kind::PIN_NOTICE | kind::CALL | kind::HISTORY_SHARE)
    }

    /// The author's ID, or the webhook's for a webhook's message (gatewayMessageToMessage).
    pub fn author(&self) -> String {
        self.author_id.clone().or_else(|| self.webhook_id.clone()).unwrap_or_default()
    }

    pub fn edited(&self) -> bool {
        !self.updated_at.is_empty() && self.updated_at != self.created_at
    }
}

/// `^\s*https?://\S+\s*$`: the text is one http(s) link and nothing else.
fn is_lone_link(text: &str) -> bool {
    let t = text.trim();
    let rest = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty() && !r.chars().any(char::is_whitespace))
}

#[cfg(test)]
mod lone_link_tests {
    use super::is_lone_link;

    #[test]
    fn a_text_of_one_link_is_told_apart() {
        assert!(is_lone_link("https://github.com/duvetchat/desktop-gpui/pull/75"));
        assert!(is_lone_link("  http://a.example/x \n"));
        assert!(!is_lone_link("see https://a.example"));
        assert!(!is_lone_link("https://a.example and more"));
        assert!(!is_lone_link("https://"));
        assert!(!is_lone_link("HTTPS://a.example"));
    }

    // desktop#820: a lone link's previews take its place only when they're all pictures, an image or a GIF.
    #[test]
    fn a_lone_link_shows_above_every_preview_but_a_picture() {
        use super::GatewayMessage;
        let lone = |types: &[&str]| GatewayMessage {
            content: Some(" https://github.com/duvetchat/desktop-electrobun/issues/820\n".into()),
            embeds: Some(types.iter().map(|t| serde_json::json!({ "type": t })).collect()),
            ..Default::default()
        };
        assert!(lone(&["image"]).preview_replaces_text());
        assert!(lone(&["gifv"]).preview_replaces_text());
        assert!(lone(&["image", "gifv"]).preview_replaces_text());
        for t in ["rich", "video", "audio", "sticker", "link"] {
            assert!(!lone(&[t]).preview_replaces_text(), "{t}");
        }
        assert!(!lone(&["image", "rich"]).preview_replaces_text());
        assert!(!lone(&[]).preview_replaces_text());
        assert!(!GatewayMessage { embeds: Some(vec![serde_json::json!({})]), ..lone(&[]) }.preview_replaces_text());
        assert!(!GatewayMessage { embeds: None, ..lone(&[]) }.preview_replaces_text());
        assert!(!GatewayMessage { content: Some("see https://a.example/x.png".into()), ..lone(&["image"]) }.preview_replaces_text());
    }
}
