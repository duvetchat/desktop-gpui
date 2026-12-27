//! lib/forward-send.ts (#375): what a forward sends to each chat (forward.rs). To a room, the API makes the copy. A
//! conversation is end-to-end encrypted, so the API can copy nothing into it: this device sends a message of its own
//! there, with the text, the sticker and the files, encrypted as any other of the user's, which goes only as the dialog
//! asks for it. A room's files are downloaded for it, and a conversation's are the ones this device decrypted; each
//! conversation's copy is sealed anew. All of it blocks its caller, off the main thread.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::api::{self, Part};
use crate::chat::default_stickers::sticker_field;
use crate::chat::forward::{Delivery, ForwardRequest, ForwardSender, NotForwarded, Place, Stop, copies_to_conversations, forwarded_files};
use crate::chat::model::{Attachment, GatewayMessage, kind};
use crate::e2e::engine::send::Outgoing;
use crate::e2e::files::{OutgoingFile, sealed_size};
use crate::i18n::{t, tv};
use crate::store::messages::{DraftFile, sealable};

/// The message as the API gave it now (`sent`), and in a conversation what this device holds of it (`row`), as its chat
/// draws it: one deleted, or that this device doesn't hold, doesn't go, nor one left without anything a conversation shows.
fn as_it_is(sent: anyhow::Result<GatewayMessage>, encrypted: bool, row: impl FnOnce() -> anyhow::Result<Option<Value>>) -> anyhow::Result<GatewayMessage> {
    let gone = |cause: String| NotForwarded { words: t("error_message_not_found"), cause: Some(cause) };
    let mut now = match sent {
        Err(e) if e.downcast_ref::<api::ApiError>().is_some_and(|e| e.status == 404) => return Err(gone(e.to_string()).into()),
        sent => sent?,
    };
    if encrypted {
        let author = now.author();
        let Some(row) = row()?.filter(|row| crate::e2e::content::readable(row, &author)) else { return Err(gone("this device doesn't hold the message".into()).into()) };
        crate::chat::conversation::draw_row(&mut now, &row);
    }
    if copies_to_conversations(&now) { Ok(now) } else { Err(NotForwarded::new(t("chat_forward_not_to_chats")).into()) }
}

/// One of the message's files, whole: a room's, downloaded through the API, or a conversation's, decrypted here.
fn file_of(a: &Attachment) -> Result<DraftFile, NotForwarded> {
    let missing = |cause: String| NotForwarded { words: tv("chat_forward_file_failed", &[("name", a.filename.clone().into())]), cause: Some(cause) };
    let bytes = match &a.sealed {
        Some(sealed) => crate::e2e::decrypted::bytes_blocking(&sealed.openable()).map_err(|e| missing(format!("a file's bytes here: {e:?}")))?.as_ref().clone(),
        None => {
            let url = a.url.clone().unwrap_or_else(|| format!("/attachments/{}", a.id));
            let bytes = crate::e2e::files::download(&url, a.size_bytes).map_err(|e| missing(format!("a file's download: {e:?}")))?;
            if bytes.len() as u64 != a.size_bytes {
                return Err(missing("a file's bytes are of another length than its message says".into()));
            }
            bytes
        }
    };
    Ok(DraftFile { name: a.filename.clone(), content_type: a.content_type.clone(), bytes })
}

/// What a message's form holds besides its text and files, at its largest; a conversation's ciphertext at its largest, in
/// base64 (32 KiB of it), and the ID each of its files goes up with.
const MESSAGE_FIELDS_BYTES: usize = 2048;
const CIPHERTEXT_BYTES: usize = (32usize << 10).div_ceil(3) * 4;
const FILE_ID_BYTES: usize = 64;

/// messageTooLarge, of a conversation's message: why the API would refuse files of these names, types and sizes for what
/// they take together, or None. It goes up as its ciphertext and its files sealed.
fn too_large(files: &[(&str, &str, u64)]) -> Option<String> {
    if files.is_empty() {
        return None;
    }
    let parts: Vec<Part> = files.iter().map(|(name, kind, _)| Part::File { name: "files".into(), filename: name.to_string(), content_type: kind.to_string(), bytes: vec![] }).collect();
    let sealed: usize = files.iter().map(|(_, _, size)| sealed_size(*size) as usize + FILE_ID_BYTES).sum();
    let size = api::form_body(&parts).1.len() + sealed + MESSAGE_FIELDS_BYTES + CIPHERTEXT_BYTES;
    (size > api::FORM_LIMIT).then(|| api::too_large("message", size))
}

/// The message's files, whole, as they're sealed. A voice note stays one: its one file goes with its waveform.
fn files_of(m: &GatewayMessage) -> Result<Vec<OutgoingFile>, NotForwarded> {
    let mut files = vec![];
    for a in forwarded_files(m) {
        files.push(file_of(&a)?);
    }
    let sizes: Vec<_> = files.iter().map(|f| (f.name.as_str(), f.content_type.as_str(), f.bytes.len() as u64)).collect();
    if let Some(why) = too_large(&sizes) {
        return Err(NotForwarded::new(why));
    }
    Ok(files.iter().map(|f| sealable(f, m.kind == kind::VOICE)).collect())
}

/// What of the message goes in the clear beside its text and `files`: its sticker, sent alone, as an encrypted message's
/// is. Beside a text or files nobody is shown it, so it stays out.
fn clear_of(m: &GatewayMessage, text: Option<&str>, files: &[OutgoingFile]) -> Map<String, Value> {
    let sticker = m.sticker().filter(|_| text.is_none() && files.is_empty());
    sticker.map(|sticker| Map::from_iter([(sticker_field(&sticker).to_string(), json!(sticker))])).unwrap_or_default()
}

/// The question about a verified contact's changed key before what goes to a conversation (askBeforeSending), which the
/// app's one dialog asks on the main thread: the conversation, and where the person's yes or no goes. One dropped without
/// an answer is a no.
pub type Ask = (String, smol::channel::Sender<bool>);

/// How often what waits looks at the user's Cancel.
const LOOK: Duration = Duration::from_millis(20);

/// A message's files being read, or read, and which they are.
type Reading = Arc<OnceLock<Result<Vec<OutgoingFile>, NotForwarded>>>;

/// What forwards a message, with the user's note after it, to rooms and to conversations (forwardSender).
pub struct Sender {
    /// The message's ID, its room or conversation, and whether that's a conversation.
    message: String,
    channel: String,
    encrypted: bool,
    note: String,
    /// The files, by their IDs, read once for every conversation, and again by the retry of a read that failed.
    files: Mutex<Option<(String, Reading)>>,
    /// One conversation asks at a time: the app has one dialog for it.
    asking: Mutex<smol::channel::Sender<Ask>>,
    /// What this device was asked to send to a conversation, until it went: each message's text, by its nonce.
    asked: Mutex<HashMap<String, String>>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

impl Sender {
    pub fn new(r: &ForwardRequest, note: &str, ask: smol::channel::Sender<Ask>) -> Self {
        Self { message: r.message.id.clone(), channel: r.channel.clone(), encrypted: r.space.is_empty(), note: note.trim().to_string(), files: Mutex::default(), asking: Mutex::new(ask), asked: Mutex::default() }
    }

    /// The message as it is now, not as the dialog opened on it.
    fn now(&self) -> anyhow::Result<GatewayMessage> {
        let (id, channel) = (&self.message, &self.channel);
        let place = if self.encrypted { format!("/api/users/@me/conversations/{channel}") } else { format!("/api/rooms/{channel}") };
        as_it_is(api::get(&format!("{place}/messages/{id}")), self.encrypted, || crate::e2e::app::device_row(channel, id))
    }

    /// The message's files, once read, or the user's Cancel once it comes.
    fn files_once(&self, now: &GatewayMessage, stop: &Stop, read: fn(&GatewayMessage) -> Result<Vec<OutgoingFile>, NotForwarded>) -> anyhow::Result<Vec<OutgoingFile>> {
        let of = forwarded_files(now).iter().map(|a| a.id.as_str()).collect::<Vec<_>>().join(",");
        let reading = {
            let mut files = lock(&self.files);
            match &*files {
                Some((its, reading)) if *its == of => reading.clone(),
                _ => {
                    let reading = Reading::default();
                    let (made, message) = (reading.clone(), now.clone());
                    std::thread::spawn(move || made.set(read(&message)));
                    *files = Some((of, reading.clone()));
                    reading
                }
            }
        };
        loop {
            stop.check()?;
            match reading.get() {
                Some(Ok(files)) => return Ok(files.clone()),
                Some(Err(NotForwarded { words, cause })) => {
                    lock(&self.files).take_if(|(_, now)| Arc::ptr_eq(now, &reading));
                    return Err(NotForwarded { words: words.clone(), cause: cause.clone() }.into());
                }
                None => std::thread::sleep(LOOK),
            }
        }
    }

    /// Whether the person lets the conversation have it (askBeforeSending). A Cancel is a no.
    fn allowed(&self, conversation: &str, stop: &Stop) -> bool {
        let ask = lock(&self.asking);
        if stop.stopped() {
            return false;
        }
        let (tx, rx) = smol::channel::bounded(1);
        if ask.send_blocking((conversation.to_string(), tx)).is_err() {
            return false;
        }
        loop {
            match rx.try_recv() {
                Ok(yes) => return yes,
                Err(smol::channel::TryRecvError::Closed) => return false,
                Err(smol::channel::TryRecvError::Empty) if stop.stopped() => return false,
                Err(smol::channel::TryRecvError::Empty) => std::thread::sleep(LOOK),
            }
        }
    }

    /// Sends a message of this device's to a conversation. The engine settles one that fails: nothing of it goes later by
    /// itself, and a Cancel ends an upload under way.
    fn send(&self, out: Outgoing, stop: &Stop) -> anyhow::Result<()> {
        if !self.allowed(&out.conversation, stop) {
            return Err(NotForwarded::new(t("chat_forward_not_sent")).into());
        }
        let nonce = out.nonce.clone();
        lock(&self.asked).insert(nonce.clone(), out.text.clone().unwrap_or_default());
        crate::e2e::app::send_asked(Outgoing { stop: Some(stop.flag()), ..out })?;
        lock(&self.asked).remove(&nonce);
        Ok(())
    }

    /// What the engine may still have of the conversation's copy from a try before, whose answer was lost: its retry sends
    /// the same bytes, so one edited since is let go of first, and made anew. Whether it had gone as it was.
    fn went_before(&self, d: &Delivery, text: &str) -> anyhow::Result<bool> {
        let edited = lock(&self.asked).get(&d.nonce).is_some_and(|before| before != text);
        let went = edited && crate::e2e::app::let_go(&d.target.id, &d.nonce)?;
        if went {
            lock(&self.asked).remove(&d.nonce);
        }
        Ok(went)
    }

    /// forwardMessage: the API copies the text, embeds, sticker and files it has. Nothing else goes with it: what the user
    /// adds is a message of its own.
    fn api_copy(&self, d: &Delivery) -> Value {
        json!({ "forward": { "room_id": self.channel, "message_id": self.message }, "nonce": d.nonce })
    }
}

/// Posts a message in a room.
fn post(room: &str, body: Value) -> anyhow::Result<()> {
    api::post(&format!("/api/rooms/{room}/messages"), Some(&body)).map(|_| ())
}

impl ForwardSender for Sender {
    fn forward(&self, d: &Delivery, stop: &Stop) -> anyhow::Result<()> {
        if let Place::Room { .. } = d.target.place {
            return post(&d.target.id, self.api_copy(d));
        }
        let now = self.now()?;
        let files = self.files_once(&now, stop, files_of)?;
        let text = now.content.clone().filter(|c| !c.trim().is_empty());
        if self.went_before(d, text.as_deref().unwrap_or_default())? {
            return Ok(());
        }
        let clear = clear_of(&now, text.as_deref(), &files);
        self.send(Outgoing { conversation: d.target.id.clone(), nonce: d.nonce.clone(), text, clear, files, mentions_nobody: true, ..Default::default() }, stop)
    }

    fn has_note(&self) -> bool {
        !self.note.is_empty()
    }

    fn note(&self, d: &Delivery, stop: &Stop) -> anyhow::Result<()> {
        if let Place::Room { .. } = d.target.place {
            return post(&d.target.id, json!({ "content": self.note, "nonce": d.note_nonce }));
        }
        self.send(Outgoing { conversation: d.target.id.clone(), nonce: d.note_nonce.clone(), text: Some(self.note.clone()), ..Default::default() }, stop)
    }

    fn words(&self, e: &anyhow::Error, d: &Delivery, stop: &Stop) -> String {
        let why = if stop.stopped() {
            t("chat_forward_not_sent")
        } else if let Some(stopped) = e.downcast_ref::<NotForwarded>() {
            stopped.words.clone()
        } else if matches!(d.target.place, Place::Conversation(_)) && crate::e2e::engine::send::paused(e).is_some() {
            // A conversation's own waits and goes once the pause ends; this one goes as it's asked for alone.
            t("chat_forward_paused")
        } else if let Place::Conversation(c) = &d.target.place {
            // A verified contact whose key changed is named as the conversation shows them.
            crate::e2e::app::unsent_words_naming(e, |id| c.members.iter().find(|m| m.user_id == id).map(|m| m.user.alias.clone().unwrap_or_else(|| m.user.username.clone())).unwrap_or_else(|| id.to_string()))
        } else {
            api::api_error(e, &t("chat_send_failed"))
        };
        if d.forwarded { tv("chat_forward_note_failed", &[("why", why.into())]) } else { why }
    }

    fn let_go(&self, d: &Delivery) -> bool {
        let mut went = false;
        for nonce in [&d.nonce, &d.note_nonce] {
            if lock(&self.asked).remove(nonce).is_none() {
                continue;
            }
            match crate::e2e::app::let_go(&d.target.id, nonce) {
                Ok(gone) => went |= gone,
                Err(e) => log::warn!("[e2e] A forward that didn't go stays on this device until its conversation can be read: {e}"),
            }
        }
        went
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::chat::forward::{Target, delivery_to};
    use crate::model::Conversation;

    fn message(content: &str) -> GatewayMessage {
        GatewayMessage { id: "original".into(), content: Some(content.into()), ..Default::default() }
    }

    fn sender(note: &str) -> (Sender, smol::channel::Receiver<Ask>) {
        let (ask, asks) = smol::channel::unbounded();
        (Sender::new(&ForwardRequest { message: message("hello"), space: "alpha".into(), channel: "general".into() }, note, ask), asks)
    }

    fn to(id: &str, place: Place) -> Delivery {
        delivery_to(Target { id: id.into(), name: id.into(), place })
    }

    fn to_room(id: &str) -> Delivery {
        to(id, Place::Room { space_name: "Alpha".into() })
    }

    fn to_chat(id: &str) -> Delivery {
        to(id, Place::Conversation(Conversation { id: id.into(), kind: 1, ..Default::default() }))
    }

    #[test]
    fn a_room_gets_the_apis_copy_by_the_messages_room_and_id_and_a_note_of_spaces_alone_is_none() {
        let (sender, _asks) = sender("  see this  ");
        let d = to_room("news");
        assert_eq!(sender.api_copy(&d), json!({ "forward": { "room_id": "general", "message_id": "original" }, "nonce": d.nonce }));
        assert!(sender.has_note());
        assert_eq!(sender.note, "see this");
        assert!(!self::sender(" \n ").0.has_note());
    }

    #[test]
    fn a_sticker_goes_as_its_sticker_which_beside_a_text_or_files_stays_out() {
        let sticker = GatewayMessage { content: None, sticker_attachment_id: Some("s".into()), ..message("") };
        assert_eq!(Value::Object(clear_of(&sticker, None, &[])), json!({ "sticker_attachment_id": "s" }));
        assert!(clear_of(&sticker, Some("hi"), &[]).is_empty());
        assert!(clear_of(&sticker, None, &[sealable(&DraftFile { name: "a.txt".into(), content_type: "text/plain".into(), bytes: b"a".to_vec() }, false)]).is_empty());
        assert!(clear_of(&message("hi"), None, &[]).is_empty());
    }

    // An edit made while the dialog was open goes as edited, and a message deleted meanwhile doesn't go.
    #[test]
    fn a_conversation_gets_the_message_as_it_is_when_its_sent() {
        let no_row = || unreachable!("a room's message has none");
        assert_eq!(as_it_is(Ok(message("edited")), false, no_row).unwrap().content.as_deref(), Some("edited"));
        let failed = |status: u16| anyhow::Error::from(api::ApiError { status, said: Some("message not found".into()), detail: String::new(), body: None, retry_after_ms: None });
        let words = |e: anyhow::Error| e.downcast_ref::<NotForwarded>().map(|e| e.words.clone());
        assert_eq!(words(as_it_is(Err(failed(404)), false, no_row).unwrap_err()).as_deref(), Some("Message not found"));
        // An answer that isn't about the message is that error's own, which a retry asks again.
        assert_eq!(words(as_it_is(Err(failed(500)), false, no_row).unwrap_err()), None);
        // Left with nothing a conversation shows.
        assert_eq!(words(as_it_is(Ok(message(" ")), false, no_row).unwrap_err()), Some(t("chat_forward_not_to_chats")));

        // A conversation's is the one this device holds, by the author the API names.
        let sent = || Ok(GatewayMessage { author_id: Some("ana".into()), seq: Some(3), content: None, ..message("") });
        let row = |user: &str, status: &str| Ok(Some(json!({ "user_id": user, "status": status, "text": "as this device has it" })));
        let got = as_it_is(sent(), true, || row("ana", "ok")).unwrap();
        assert_eq!((got.content.as_deref(), got.held), (Some("as this device has it"), crate::chat::model::Held::Shown));
        for not_held in [Ok(None), row("ben", "ok"), row("ana", "pending")] {
            assert_eq!(words(as_it_is(sent(), true, || not_held).unwrap_err()).as_deref(), Some("Message not found"));
        }
    }

    #[test]
    fn files_over_what_the_api_takes_in_one_message_are_refused_before_anything_goes() {
        assert_eq!(too_large(&[]), None);
        assert_eq!(too_large(&[("notes.txt", "text/plain", 11)]), None);
        let half = 17 << 20;
        assert_eq!(too_large(&[("a.zip", "application/zip", half)]), None);
        assert!(too_large(&[("a.zip", "application/zip", half), ("b.zip", "application/zip", half)]).unwrap().contains("34"));
    }

    fn with_files(ids: &[&str]) -> GatewayMessage {
        GatewayMessage { attachments: Some(ids.iter().map(|id| Attachment { id: (*id).into(), ..Default::default() }).collect()), ..message("") }
    }

    // The files are downloaded once for all the conversations; a retry after a read that failed reads them again.
    #[test]
    fn a_messages_files_are_read_once_and_again_after_a_failure() {
        static READS: AtomicUsize = AtomicUsize::new(0);
        fn fails_first(m: &GatewayMessage) -> Result<Vec<OutgoingFile>, NotForwarded> {
            if READS.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(NotForwarded { words: "“plans.pdf” couldn't be downloaded".into(), cause: Some("Download".into()) });
            }
            Ok(forwarded_files(m).iter().map(|a| sealable(&DraftFile { name: a.id.clone(), content_type: String::new(), bytes: vec![] }, false)).collect())
        }
        let (sender, _asks) = sender("");
        let stop = Stop::default();
        let why = sender.files_once(&with_files(&["a", "b"]), &stop, fails_first).unwrap_err();
        assert_eq!(sender.words(&why, &to_chat("dm"), &stop), "“plans.pdf” couldn't be downloaded");
        assert_eq!(why.to_string(), "Download");
        for _ in 0..2 {
            assert_eq!(sender.files_once(&with_files(&["a", "b"]), &stop, fails_first).unwrap().len(), 2);
        }
        assert_eq!(READS.load(Ordering::SeqCst), 2);
        // One deleted since from its sender's storage doesn't go.
        assert_eq!(sender.files_once(&with_files(&["a"]), &stop, fails_first).unwrap().len(), 1);
        assert_eq!(READS.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn a_cancel_leaves_files_still_being_read() {
        fn slow(_: &GatewayMessage) -> Result<Vec<OutgoingFile>, NotForwarded> {
            std::thread::sleep(Duration::from_secs(20));
            Ok(vec![])
        }
        let (sender, _asks) = sender("");
        let stop = Stop::default();
        let from = std::time::Instant::now();
        let left = std::thread::scope(|s| {
            let read = s.spawn(|| sender.files_once(&with_files(&["a"]), &stop, slow).map(|_| ()).unwrap_err());
            stop.stop();
            read.join().unwrap()
        });
        assert!(from.elapsed().as_secs() < 10);
        assert_eq!(sender.words(&left, &to_chat("dm"), &stop), t("chat_forward_not_sent"));
    }

    // A verified contact's changed key is asked about first: a no, one put away without an answer or a Cancel sends
    // nothing.
    #[test]
    fn a_conversation_waits_for_the_answer_to_what_is_asked_first() {
        let (sender, asks) = sender("");
        let stop = Stop::default();
        for answer in [Some(true), Some(false), None] {
            let asked = std::thread::scope(|s| {
                let asked = s.spawn(|| sender.allowed("dm", &stop));
                let (conversation, tx) = asks.recv_blocking().unwrap();
                assert_eq!(conversation, "dm");
                if let Some(yes) = answer {
                    tx.send_blocking(yes).unwrap();
                }
                drop(tx);
                asked.join().unwrap()
            });
            assert_eq!(asked, answer == Some(true));
        }
        stop.stop();
        assert!(!sender.allowed("dm", &stop) && asks.is_empty());
    }

    // e2e_paused says the message goes once they're back, and a forward doesn't by itself.
    #[test]
    fn a_pause_of_encrypted_conversations_says_to_try_again() {
        let (sender, _asks) = sender("");
        let paused = || anyhow::Error::from(api::ApiError { status: 503, said: None, detail: String::new(), body: None, retry_after_ms: None });
        assert_eq!(sender.words(&paused(), &to_chat("dm"), &Stop::default()), t("chat_forward_paused"));
        assert_ne!(sender.words(&paused(), &to_room("news"), &Stop::default()), t("chat_forward_paused"));
    }

    #[test]
    fn a_forward_whose_note_alone_failed_says_so() {
        let (sender, _asks) = sender("see this");
        let why = || anyhow::Error::from(NotForwarded::new("why".into()));
        assert_eq!(sender.words(&why(), &to_chat("dm"), &Stop::default()), "why");
        let noted = Delivery { forwarded: true, ..to_room("news") };
        let words = sender.words(&why(), &noted, &Stop::default());
        assert!(words.starts_with("Forwarded, but") && words.contains("why"), "{words}");
    }

    // Nothing was asked of the engine for a room's forward, nor is any left of one that went.
    #[test]
    fn only_what_a_conversation_was_still_to_get_is_let_go_of() {
        let (sender, _asks) = sender("");
        assert!(!sender.let_go(&to_room("news")) && !sender.let_go(&to_chat("dm")));
        let d = to_chat("dm");
        lock(&sender.asked).insert(d.note_nonce.clone(), "see this".into());
        // No engine runs here: nothing had gone, and it isn't asked for twice.
        assert!(!sender.let_go(&d) && lock(&sender.asked).is_empty());
    }

    // One the engine still holds from a try whose answer was lost goes again as it was only while the message is the same.
    #[test]
    fn one_edited_between_two_tries_is_made_anew() {
        let (sender, _asks) = sender("");
        let d = to_chat("dm");
        assert!(!sender.went_before(&d, "hello").unwrap());
        lock(&sender.asked).insert(d.nonce.clone(), "hello".into());
        assert!(!sender.went_before(&d, "hello").unwrap() && !sender.went_before(&d, "edited").unwrap());
        let code = include_str!("forward_send.rs").replace("\r\n", "\n");
        let forward = &code[code.find("    fn forward(&self, d: &Delivery").unwrap()..];
        assert!(forward.find("self.went_before(d, ").unwrap() < forward.find("self.send(Outgoing {").unwrap());
        let before = &code[code.find("    fn went_before(").unwrap()..code.find("    /// forwardMessage: the API copies").unwrap()];
        assert!(before.contains("let went = edited && crate::e2e::app::let_go(&d.target.id, &d.nonce)?;"));
    }
}
