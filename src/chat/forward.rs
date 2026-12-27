//! lib/forward.ts (#375): forwarding a message. What can be forwarded and where, who an original's author is, and the
//! forwards of one message to several chats, each with its own way on. What each forward sends is forward_send.rs's, and
//! the dialog that asks where to is forward_dialog.rs's.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::chat::model::{Attachment, ForwardOrigin, GatewayMessage, Held, flags};
use crate::model::{Conversation, ROOM_TEXT, Space};
use crate::permissions::{flag, has_permission};
use crate::store::state::State;

/// A message to forward, as its list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct ForwardRequest {
    pub message: GatewayMessage,
    /// Its Space, "" in a conversation, and its room or conversation.
    pub space: String,
    pub channel: String,
}

/// A message's files there are to forward: not those deleted from its sender's storage.
pub fn forwarded_files(m: &GatewayMessage) -> Vec<Attachment> {
    m.attachments.iter().flatten().filter(|a| a.deleted_at.is_none() && !a.pending).cloned().collect()
}

/// Whether a copy of the message can go to a conversation: its text, its sticker and its files can. An embed alone
/// can't, as an encrypted message has none.
pub fn copies_to_conversations(m: &GatewayMessage) -> bool {
    !m.content.as_deref().unwrap_or("").trim().is_empty() || m.is_sticker() || !forwarded_files(m).is_empty()
}

/// Whether a message can be forwarded, as the API has it (forwards.go): not a notice, nor one of components v2, nor one
/// with nothing to copy. Nor what isn't the chat's yet, or isn't whole here: a bot's to this user alone or still being
/// answered, one being sent, and a conversation's this device doesn't hold.
pub fn can_forward(m: &GatewayMessage) -> bool {
    if m.is_notice() || m.is_ephemeral() || m.flags.unwrap_or(0) & (flags::LOADING | flags::IS_COMPONENTS_V2) != 0 {
        return false;
    }
    if m.is_pending() || m.held != Held::Shown {
        return false;
    }
    copies_to_conversations(m) || m.embeds.as_ref().is_some_and(|e| !e.is_empty())
}

/// Where a message can't be forwarded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Rooms,
    Conversations,
}

/// A conversation's message goes to no room, where what its members alone can read would be in the clear, and one of
/// embeds alone to no conversation. None when both take it.
pub fn refused_places(r: &ForwardRequest) -> Option<Refused> {
    if r.space.is_empty() {
        return Some(Refused::Rooms);
    }
    (!copies_to_conversations(&r.message)).then_some(Refused::Conversations)
}

/// A chat a message can be forwarded to: a room, with its Space's name, or a conversation.
#[derive(Clone, Debug)]
pub enum Place {
    Room { space_name: String },
    Conversation(Conversation),
}

#[derive(Clone, Debug)]
pub struct Target {
    pub id: String,
    pub name: String,
    pub place: Place,
}

/// The chats a message can be forwarded to, the one with the newest message first (`newest`: newestKnownIn): the text
/// rooms the user can send in, and their direct messages and groups.
pub fn forward_targets(r: &ForwardRequest, spaces: &[Space], conversations: &[Conversation], me: Option<&str>, newest: impl Fn(&str) -> Option<String>) -> Vec<Target> {
    let refused = refused_places(r);
    let mut targets = vec![];
    if refused != Some(Refused::Conversations) {
        for c in conversations {
            targets.push(Target { id: c.id.clone(), name: crate::shell::pane::conversation_title(c, me), place: Place::Conversation(c.clone()) });
        }
    }
    if refused != Some(Refused::Rooms) {
        for space in spaces {
            for room in space.rooms.iter().filter(|room| room.kind == ROOM_TEXT && has_permission(space, room, flag::VIEW_CHANNELS | flag::SEND_MESSAGES)) {
                targets.push(Target { id: room.id.clone(), name: room.name.clone(), place: Place::Room { space_name: space.name.clone() } });
            }
        }
    }
    // Message IDs sort by time. A chat with none known keeps its place, after the others.
    targets.sort_by_cached_key(|t| std::cmp::Reverse(newest(&t.id).unwrap_or_default()));
    targets
}

/// The most chats the picker lists at once: past them, a search finds the rest.
pub const TARGETS_SHOWN: usize = 50;

/// The chats the picker lists: the latest ones, or those whose name matches what was typed, the best first.
pub fn search_targets(targets: &[Target], query: &str) -> Vec<Target> {
    let mut found = if query.trim().is_empty() { targets.to_vec() } else { crate::shell::switcher::rank_by_query(targets, query, |t| t.name.clone()) };
    found.truncate(TARGETS_SHOWN);
    found
}

/// The name of who wrote the message a forward was copied from, or None when the app doesn't know them: the API gives
/// their ID alone. As the original shows it where it's loaded, a webhook's too; else the person's in its Space, or
/// wherever else the app knows them from.
pub fn original_author(from: &ForwardOrigin, st: &State) -> Option<String> {
    let its = st.spaces.iter().find(|s| s.id == from.space_id);
    let original = st.room_messages.get(&from.room_id).and_then(|l| l.messages.iter().find(|m| m.id == from.message_id));
    if let Some(m) = original.filter(|m| !crate::chat::groups::author_name_of(m).is_empty()) {
        return Some(crate::chat::view::author_of(m, its).0);
    }
    let id = from.author_id.as_deref()?;
    if let Some(alias) = its.and_then(|s| s.members.iter().find(|m| m.user_id == id)).and_then(|m| m.alias.clone()).filter(|a| !a.is_empty()) {
        return Some(alias);
    }
    if let Some(user) = its.into_iter().chain(&st.spaces).flat_map(|s| &s.users).find(|u| u.id == id) {
        return Some(user.name().to_string());
    }
    if let Some(m) = st.conversations.iter().flat_map(|c| &c.members).find(|m| m.user_id == id) {
        return Some(m.user.alias.clone().unwrap_or_else(|| m.user.username.clone()));
    }
    let friend = st.friends.iter().map(|f| f.other(st.me())).find(|u| u.id == id);
    friend.or_else(|| st.current_user.clone().filter(|u| u.id == id)).map(|u| u.name().to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Waiting,
    Sending,
    Sent,
    Failed,
}

/// A message's forward to one chat, and the user's note after it.
#[derive(Clone, Debug)]
pub struct Delivery {
    pub target: Target,
    /// The nonces its two messages are sent with, kept for a retry, which then posts neither twice.
    pub nonce: String,
    pub note_nonce: String,
    /// Whether the message went: a retry then sends the note alone.
    pub forwarded: bool,
    pub status: Status,
    /// Why it failed, in the app's words.
    pub error: String,
}

pub fn delivery_to(target: Target) -> Delivery {
    use crate::store::messages::new_nonce;
    Delivery { target, nonce: new_nonce(), note_nonce: new_nonce(), forwarded: false, status: Status::Waiting, error: String::new() }
}

/// The user's Cancel, which what's on its way looks at.
#[derive(Clone, Debug, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn stop(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn stopped(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// What an upload under way looks at (e2e/engine/send.rs).
    pub fn flag(&self) -> Arc<AtomicBool> {
        self.0.clone()
    }

    /// signal.throwIfAborted.
    pub fn check(&self) -> anyhow::Result<()> {
        if self.stopped() { Err(anyhow::anyhow!("the user cancelled")) } else { Ok(()) }
    }
}

/// What stopped a forward: the app's words on it, which can name a file this device decrypted, so they're the dialog's
/// alone, and what's logged of it is its cause.
#[derive(Debug)]
pub struct NotForwarded {
    pub words: String,
    pub cause: Option<String>,
}

impl NotForwarded {
    pub fn new(words: String) -> Self {
        Self { words, cause: None }
    }
}

impl std::fmt::Display for NotForwarded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.cause.as_deref().unwrap_or("it stopped before anything was sent"))
    }
}

impl std::error::Error for NotForwarded {}

/// What sends a forward to a chat (forward_send.rs), each call blocking its caller.
pub trait ForwardSender: Sync {
    fn forward(&self, delivery: &Delivery, stop: &Stop) -> anyhow::Result<()>;
    /// Whether the user wrote a note, a message of its own.
    fn has_note(&self) -> bool;
    fn note(&self, delivery: &Delivery, stop: &Stop) -> anyhow::Result<()>;
    /// Why one failed, in the app's words.
    fn words(&self, error: &anyhow::Error, delivery: &Delivery, stop: &Stop) -> String;
    /// Lets go of what one that didn't end left on this device, which only a retry would send. Whether it had gone after
    /// all, its answer lost.
    fn let_go(&self, delivery: &Delivery) -> bool;
}

/// How many chats a message goes to at once.
const AT_ONCE: usize = 3;

/// Forwards a message to each chat it hasn't gone to yet, three at a time, blocking its caller until all have ended: the
/// message, then the note once it went. One that fails says why and holds up none of the others, and what a Cancel finds
/// not gone fails too. Called again with the same deliveries, it retries only those that failed, from where each one
/// stopped. `changed` runs, on whichever thread, at each step of any of them.
pub fn deliver_all(deliveries: &Mutex<Vec<Delivery>>, sender: &dyn ForwardSender, stop: &Stop, changed: &(dyn Fn() + Sync)) {
    let all = || deliveries.lock().unwrap_or_else(|e| e.into_inner());
    let left: Vec<usize> = {
        let mut all = all();
        let left = (0..all.len()).filter(|i| all[*i].status != Status::Sent).collect();
        for d in all.iter_mut().filter(|d| d.status != Status::Sent) {
            d.status = Status::Waiting;
            d.error.clear();
        }
        left
    };
    changed();
    let left = Mutex::new(left.into_iter());
    let set = |i: usize, change: &dyn Fn(&mut Delivery)| {
        change(&mut all()[i]);
        changed();
    };
    let deliver = |i: usize| {
        set(i, &|d| d.status = Status::Sending);
        let went = (|| {
            let delivery = all()[i].clone();
            if !delivery.forwarded {
                stop.check()?;
                sender.forward(&delivery, stop)?;
                set(i, &|d| d.forwarded = true);
            }
            if sender.has_note() {
                stop.check()?;
                sender.note(&delivery, stop)?;
            }
            anyhow::Ok(())
        })();
        match went {
            Ok(()) => set(i, &|d| d.status = Status::Sent),
            Err(e) => {
                if let Some(cause) = logged(&e).filter(|_| !stop.stopped()) {
                    log::error!("[forward] A message wasn't forwarded: {cause}");
                }
                let delivery = all()[i].clone();
                let words = sender.words(&e, &delivery, stop);
                set(i, &|d| {
                    d.error = words.clone();
                    d.status = Status::Failed;
                });
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 0..AT_ONCE {
            s.spawn(|| {
                loop {
                    let next = left.lock().unwrap_or_else(|e| e.into_inner()).next();
                    let Some(i) = next else { return };
                    deliver(i);
                }
            });
        }
    });
}

/// What a log says of a forward that failed: its error, or the cause of one said in the app's words, never the words.
fn logged(e: &anyhow::Error) -> Option<String> {
    match e.downcast_ref::<NotForwarded>() {
        Some(stopped) => stopped.cause.clone(),
        None => Some(e.to_string()),
    }
}

/// The dialog has gone and what was on its way has ended (`cancelled`: something was): what this device was still asked
/// to send to a conversation is let go of, blocking its caller. The chats it went to that the user has to be told of:
/// after a Cancel, every one it got to; else those whose row says it failed, their answers lost.
pub fn left(deliveries: &[Delivery], sender: &dyn ForwardSender, cancelled: bool) -> Vec<Target> {
    let told = |d: &&Delivery| sender.let_go(d) || (cancelled && d.forwarded);
    deliveries.iter().filter(told).map(|d| d.target.clone()).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet, HashSet};

    use super::*;
    use crate::chat::model::kind;
    use crate::model::{ConversationMember, Friend, GatewayMember, GatewayRole, GatewayRoom, GatewayRoomOverwrite, GatewayUser, MemberUser};

    const ME: &str = "me";
    const ANA: &str = "ana";
    const TALK: u32 = flag::VIEW_CHANNELS | flag::SEND_MESSAGES;

    fn message() -> GatewayMessage {
        GatewayMessage { id: "original".into(), author_id: Some(ANA.into()), content: Some("hello".into()), ..Default::default() }
    }

    fn file(id: &str) -> Attachment {
        Attachment { id: id.into(), filename: "photo.png".into(), content_type: "image/png".into(), size_bytes: 10, ..Default::default() }
    }

    fn user(id: &str, alias: Option<&str>) -> GatewayUser {
        GatewayUser { id: id.into(), username: id.into(), alias: alias.map(str::to_string), ..Default::default() }
    }

    fn room(id: &str, kind: u8) -> GatewayRoom {
        GatewayRoom { id: id.into(), name: id.into(), kind, ..Default::default() }
    }

    /// A Space of Ana's, whose @everyone has `permissions`, as the user, its member, gets it.
    fn space(rooms: Vec<GatewayRoom>, permissions: u32) -> Space {
        Space {
            id: "alpha".into(),
            name: "Alpha".into(),
            owner_id: ANA.into(),
            member: Some(GatewayMember { user_id: ME.into(), ..Default::default() }),
            member_roles: BTreeMap::from([(ME.to_string(), vec!["alpha".to_string()])]),
            roles: vec![GatewayRole { id: "alpha".into(), permissions: permissions as i64, ..Default::default() }],
            rooms,
            ..Default::default()
        }
    }

    fn conversation(id: &str, others: &[GatewayUser], name: Option<&str>) -> Conversation {
        let member = |u: &GatewayUser| ConversationMember {
            user_id: u.id.clone(),
            user: MemberUser { id: u.id.clone(), username: u.username.clone(), alias: u.alias.clone(), ..Default::default() },
            ..Default::default()
        };
        let members = std::iter::once(&user(ME, None)).chain(others).map(member).collect();
        Conversation { id: id.into(), kind: if name.is_some() { 2 } else { 1 }, name: name.map(str::to_string), members, ..Default::default() }
    }

    fn knowing(change: impl FnOnce(&mut State)) -> State {
        let mut st = State::default();
        change(&mut st);
        st
    }

    fn from_room(message: GatewayMessage) -> ForwardRequest {
        ForwardRequest { message, space: "alpha".into(), channel: "general".into() }
    }

    fn names(targets: &[Target]) -> Vec<&str> {
        targets.iter().map(|t| t.name.as_str()).collect()
    }

    #[test]
    fn a_message_with_a_text_a_file_a_sticker_or_an_embed_can_be_forwarded_a_voice_note_too() {
        let with = |change: &dyn Fn(&mut GatewayMessage)| {
            let mut m = GatewayMessage { content: None, ..message() };
            change(&mut m);
            can_forward(&m)
        };
        assert!(can_forward(&message()));
        assert!(with(&|m| m.attachments = Some(vec![file("a")])));
        assert!(with(&|m| m.sticker_attachment_id = Some("s".into())));
        assert!(with(&|m| m.embeds = Some(vec![Default::default()])));
        assert!(with(&|m| (m.kind, m.attachments) = (kind::VOICE, Some(vec![file("a")]))));
        // Nothing the API refuses: notices, components v2, and a message with nothing to copy.
        assert!(!with(&|m| (m.kind, m.content) = (kind::PIN_NOTICE, Some("hello".into()))));
        assert!(!with(&|m| (m.kind, m.content) = (kind::CALL, Some("hello".into()))));
        assert!(!with(&|m| (m.flags, m.content) = (Some(flags::IS_COMPONENTS_V2), Some("hello".into()))));
        assert!(!with(&|m| m.content = Some("  ".into())));
        // Its only file is gone from its sender's storage.
        assert!(!with(&|m| m.attachments = Some(vec![Attachment { deleted_at: Some("2026".into()), ..file("a") }])));
        // Nor what isn't the chat's yet, or isn't whole here.
        assert!(!with(&|m| (m.flags, m.content) = (Some(flags::EPHEMERAL), Some("hello".into()))));
        assert!(!with(&|m| (m.flags, m.content) = (Some(flags::LOADING), Some("hello".into()))));
        assert!(!with(&|m| (m.nonce, m.content) = (Some(m.id.clone()), Some("hello".into()))));
        assert!(!with(&|m| (m.held, m.content) = (Held::Loading, Some("hello".into()))));
    }

    #[test]
    fn the_latest_chats_come_first_and_only_those_the_user_can_write_in() {
        let (dm, group) = (conversation("dm", &[user("bea", Some("Bea"))], None), conversation("trip", &[user("bea", None), user(ANA, None)], Some("Trip")));
        let spaces = [space(vec![room("general", ROOM_TEXT), room("voice", 2), room("category", 3), room("news", ROOM_TEXT)], TALK)];
        let chats = [dm, group];
        // None with a known message: the conversations, then the rooms, as the lists have them.
        assert_eq!(names(&forward_targets(&from_room(message()), &spaces, &chats, Some(ME), |_| None)), ["Bea", "Trip", "general", "news"]);
        let newest = BTreeMap::from([("news", "0190b"), ("trip", "0190c")]);
        let targets = forward_targets(&from_room(message()), &spaces, &chats, Some(ME), |id| newest.get(id).map(|m| m.to_string()));
        assert_eq!(names(&targets), ["Trip", "news", "Bea", "general"]);
        assert!(matches!(&targets[1].place, Place::Room { space_name } if space_name == "Alpha"));
        assert!(matches!(&targets[2].place, Place::Conversation(c) if c.id == "dm"));
        // Not a room one can read but not write in, nor one one can't view.
        for alone in [flag::VIEW_CHANNELS, flag::SEND_MESSAGES] {
            assert!(forward_targets(&from_room(message()), &[space(vec![room("general", ROOM_TEXT)], alone)], &[], Some(ME), |_| None).is_empty());
        }
        let mut muted = spaces[0].clone();
        muted.room_overwrites.push(GatewayRoomOverwrite { room_id: "general".into(), target_id: "alpha".into(), deny_flags: flag::SEND_MESSAGES as i64, ..Default::default() });
        assert_eq!(names(&forward_targets(&from_room(message()), &[muted], &[], Some(ME), |_| None)), ["news"]);
    }

    #[test]
    fn a_conversations_message_goes_to_no_room_and_one_of_embeds_alone_to_no_conversation() {
        let (spaces, chats) = ([space(vec![room("general", ROOM_TEXT)], TALK)], [conversation("dm", &[user("bea", None)], None)]);
        let of = |r: &ForwardRequest| (refused_places(r), names(&forward_targets(r, &spaces, &chats, Some(ME), |_| None)).join(" "));
        assert_eq!(of(&ForwardRequest { message: message(), space: String::new(), channel: "dm".into() }), (Some(Refused::Rooms), "bea".into()));
        let embeds = GatewayMessage { embeds: Some(vec![Default::default()]), ..message() };
        assert_eq!(of(&from_room(GatewayMessage { content: None, ..embeds.clone() })), (Some(Refused::Conversations), "general".into()));
        // With a text beside them, the text goes.
        assert_eq!(of(&from_room(embeds)), (None, "bea general".into()));
    }

    #[test]
    fn a_search_lists_the_names_that_match_the_best_first_and_without_one_the_latest_50_at_most() {
        let many: Vec<Target> = (0..TARGETS_SHOWN + 10).map(|i| Target { id: format!("r{i}"), name: format!("room {i}"), place: Place::Room { space_name: "Alpha".into() } }).collect();
        assert_eq!(names(&search_targets(&many, " ")), names(&many[..TARGETS_SHOWN]));
        // One past those listed is found by its name.
        assert_eq!(search_targets(&many, "room 59")[0].id, "r59");
        assert!(search_targets(&many, "zzz").is_empty());
    }

    #[test]
    fn a_forward_names_its_originals_author_as_the_app_knows_them() {
        use crate::store::state::RoomList;
        let from = ForwardOrigin { message_id: "original".into(), room_id: "general".into(), space_id: "alpha".into(), author_id: Some(ANA.into()) };
        let nameless = ForwardOrigin { author_id: None, ..from.clone() };
        // As the original shows it where it's loaded, a webhook's too, whose ID the API doesn't give.
        let github = GatewayMessage { author_id: None, webhook_id: Some("w".into()), webhook_author: Some(serde_json::json!({ "username": "GitHub" })), ..message() };
        let mut st = State::default();
        st.room_messages.insert("general".into(), RoomList { messages: vec![github], ..Default::default() });
        assert_eq!(original_author(&nameless, &st).as_deref(), Some("GitHub"));
        // Else by the person's name in its Space, or wherever the app knows them from.
        let alpha = Space { users: vec![user(ANA, Some("Ana"))], ..space(vec![], TALK) };
        let named = Space { members: vec![GatewayMember { user_id: ANA.into(), alias: Some("Ana of Alpha".into()), ..Default::default() }], ..alpha.clone() };
        assert_eq!(original_author(&from, &knowing(|st| st.spaces = vec![named])).as_deref(), Some("Ana of Alpha"));
        assert_eq!(original_author(&from, &knowing(|st| st.spaces = vec![alpha.clone()])).as_deref(), Some("Ana"));
        // The reader isn't in the original's Space.
        assert_eq!(original_author(&from, &knowing(|st| st.spaces = vec![Space { id: "other".into(), ..alpha }])).as_deref(), Some("Ana"));
        assert_eq!(original_author(&from, &knowing(|st| st.conversations = vec![conversation("dm", &[user(ANA, None)], None)])).as_deref(), Some("ana"));
        let friend = Friend { sender_id: ANA.into(), recipient_id: ME.into(), user: Some(user(ANA, Some("Ani"))), ..Default::default() };
        assert_eq!(original_author(&from, &knowing(|st| st.friends = vec![friend])).as_deref(), Some("Ani"));
        let mine = knowing(|st| st.current_user = Some(user(ME, Some("Myself"))));
        assert_eq!(original_author(&ForwardOrigin { author_id: Some(ME.into()), ..from.clone() }, &mine).as_deref(), Some("Myself"));
        // Nobody's when the app knows no one by that ID, or the API gives none.
        assert_eq!(original_author(&from, &State::default()), None);
        assert_eq!(original_author(&nameless, &mine), None);
    }

    // An edit while the dialog is open goes too, and a message deleted meanwhile doesn't.
    fn deliveries(ids: &[&str]) -> Mutex<Vec<Delivery>> {
        Mutex::new(ids.iter().map(|id| delivery_to(Target { id: id.to_string(), name: id.to_string(), place: Place::Room { space_name: "Alpha".into() } })).collect())
    }

    fn stand(all: &Mutex<Vec<Delivery>>) -> Vec<(String, Status, String)> {
        all.lock().unwrap().iter().map(|d| (d.target.id.clone(), d.status, d.error.clone())).collect()
    }

    /// What went, as "forward a" and "note a", with the nonces used, and a failure where `fails` says.
    #[derive(Default)]
    struct Told {
        fails: Mutex<HashSet<&'static str>>,
        went: Mutex<Vec<String>>,
        nonces: Mutex<BTreeMap<String, BTreeSet<String>>>,
        note: bool,
    }

    impl Told {
        fn say(&self, what: String, nonce: &str) -> anyhow::Result<()> {
            self.nonces.lock().unwrap().entry(what.clone()).or_default().insert(nonce.into());
            anyhow::ensure!(!self.fails.lock().unwrap().contains(what.as_str()), "{what}");
            self.went.lock().unwrap().push(what);
            Ok(())
        }
    }

    impl ForwardSender for Told {
        fn forward(&self, d: &Delivery, _: &Stop) -> anyhow::Result<()> {
            self.say(format!("forward {}", d.target.id), &d.nonce)
        }
        fn has_note(&self) -> bool {
            self.note
        }
        fn note(&self, d: &Delivery, _: &Stop) -> anyhow::Result<()> {
            self.say(format!("note {}", d.target.id), &d.note_nonce)
        }
        fn words(&self, e: &anyhow::Error, _: &Delivery, _: &Stop) -> String {
            e.to_string()
        }
        fn let_go(&self, d: &Delivery) -> bool {
            d.target.id == "went"
        }
    }

    #[test]
    fn each_chat_gets_the_message_then_the_note_and_without_a_note_the_message_alone() {
        let told = Told { note: true, ..Default::default() };
        let all = deliveries(&["a", "b"]);
        deliver_all(&all, &told, &Stop::default(), &|| {});
        let went = told.went.lock().unwrap().clone();
        for id in ["a", "b"] {
            assert_eq!(went.iter().filter(|w| w.ends_with(id)).collect::<Vec<_>>(), [&format!("forward {id}"), &format!("note {id}")]);
        }
        assert!(stand(&all).iter().all(|(_, status, error)| *status == Status::Sent && error.is_empty()));
        let alone = Told::default();
        deliver_all(&deliveries(&["a"]), &alone, &Stop::default(), &|| {});
        assert_eq!(*alone.went.lock().unwrap(), ["forward a"]);
    }

    #[test]
    fn one_that_fails_says_why_and_a_retry_sends_only_whats_missing_with_the_nonces_it_had() {
        let told = Told { note: true, fails: Mutex::new(HashSet::from(["forward b", "note c"])), ..Default::default() };
        let all = deliveries(&["a", "b", "c"]);
        deliver_all(&all, &told, &Stop::default(), &|| {});
        assert_eq!(stand(&all), [("a".into(), Status::Sent, String::new()), ("b".into(), Status::Failed, "forward b".into()), ("c".into(), Status::Failed, "note c".into())]);
        // No note goes to a chat the message didn't reach.
        assert!(!told.went.lock().unwrap().contains(&"note b".to_string()));
        told.fails.lock().unwrap().clear();
        told.went.lock().unwrap().clear();
        deliver_all(&all, &told, &Stop::default(), &|| {});
        let mut went = told.went.lock().unwrap().clone();
        went.sort();
        assert_eq!(went, ["forward b", "note b", "note c"]);
        assert!(stand(&all).iter().all(|(_, status, error)| *status == Status::Sent && error.is_empty()));
        let nonces = told.nonces.lock().unwrap();
        assert!(nonces.values().all(|used| used.len() == 1));
        assert_eq!(nonces.values().flatten().collect::<BTreeSet<_>>().len(), 6);
    }

    /// Each forward waits until the test lets it go.
    struct Held3(Mutex<std::sync::mpsc::Receiver<()>>);

    impl ForwardSender for Held3 {
        fn forward(&self, _: &Delivery, _: &Stop) -> anyhow::Result<()> {
            Ok(self.0.lock().unwrap().recv()?)
        }
        fn has_note(&self) -> bool {
            false
        }
        fn note(&self, _: &Delivery, _: &Stop) -> anyhow::Result<()> {
            unreachable!()
        }
        fn words(&self, _: &anyhow::Error, _: &Delivery, _: &Stop) -> String {
            "stopped".into()
        }
        fn let_go(&self, _: &Delivery) -> bool {
            false
        }
    }

    #[test]
    fn three_go_at_a_time_and_a_cancel_stops_those_that_havent_gone() {
        let (go, held) = std::sync::mpsc::channel();
        let (sender, all, stop) = (Held3(Mutex::new(held)), deliveries(&["a", "b", "c", "d", "e"]), Stop::default());
        let count = |status: Status| stand(&all).iter().filter(|(_, s, _)| *s == status).count();
        let until = |sending: usize, sent: usize| {
            let from = std::time::Instant::now();
            while (count(Status::Sending), count(Status::Sent)) != (sending, sent) {
                assert!(from.elapsed().as_secs() < 20, "{:?}", stand(&all));
                std::thread::yield_now();
            }
        };
        std::thread::scope(|s| {
            s.spawn(|| deliver_all(&all, &sender, &stop, &|| {}));
            until(3, 0);
            assert_eq!(count(Status::Waiting), 2);
            go.send(()).unwrap();
            until(3, 1);
            stop.stop();
            for _ in 0..3 {
                go.send(()).unwrap();
            }
        });
        // Those on their way went; the one still waiting didn't.
        assert_eq!(count(Status::Sent), 4);
        assert_eq!(stand(&all)[4], ("e".into(), Status::Failed, "stopped".into()));
        // The user, who saw none of it end, is told of every chat it got to.
        assert_eq!(names(&left(&all.into_inner().unwrap(), &sender, true)).len(), 4);
    }

    // Closed where some failed, the rows said how each one went: only one whose answer was lost has news.
    #[test]
    fn what_failed_is_let_go_of_as_the_dialog_closes_and_one_that_had_gone_is_told_of() {
        let told = Told { fails: Mutex::new(HashSet::from(["forward went", "forward c"])), ..Default::default() };
        let all = deliveries(&["a", "went", "c"]);
        deliver_all(&all, &told, &Stop::default(), &|| {});
        assert_eq!(names(&left(&all.lock().unwrap(), &told, false)), ["went"]);
        // And with nothing on its way to stop and all of them there, nothing.
        assert!(left(&deliveries(&["a"]).into_inner().unwrap(), &told, true).is_empty());
    }

    // The words can name a file of an encrypted message.
    #[test]
    fn a_log_has_a_failures_cause_and_never_its_words() {
        let named = |cause: Option<&str>| anyhow::Error::from(NotForwarded { words: "“secret.txt” couldn't be downloaded".into(), cause: cause.map(str::to_string) });
        assert_eq!(logged(&named(Some("404"))).as_deref(), Some("404"));
        assert_eq!(logged(&named(None)), None);
        assert_eq!(logged(&anyhow::anyhow!("500")).as_deref(), Some("500"));
        let e = named(None);
        assert!(!format!("{e} {e:#}").contains("secret"));
    }
}
