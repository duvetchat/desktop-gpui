//! lib/forward-send.ts (#375): what a forward sends to each chat (forward.rs). To a room, the API makes the copy. A
//! conversation is end-to-end encrypted, so the API can copy nothing into it: this device sends a message of its own
//! there, with the text, the sticker and the files, encrypted as any other of the user's. A room's files are downloaded
//! for it, and a conversation's are the ones this device decrypted; each conversation's copy is sealed anew. All of it
//! blocks its caller, off the main thread.
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::api::{self, ANSWER_MS, Part};
use crate::chat::default_stickers::sticker_field;
use crate::chat::forward::{Delivery, ForwardRequest, ForwardSender, Place, Status, Stop, forwarded_files};
use crate::chat::model::{Attachment, GatewayMessage, kind};
use crate::e2e::engine::send::Outgoing;
use crate::e2e::files::{OutgoingFile, sealed_size};
use crate::i18n::{t, tv};
use crate::store::messages::{DraftFile, sealable};

/// What stopped a forward before anything was sent, in the app's words. They can name a file of an encrypted message, so
/// they're the person's alone to read: a log says only that it stopped.
struct NotForwarded(String);

impl std::fmt::Display for NotForwarded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("it stopped before anything was sent")
    }
}

impl std::fmt::Debug for NotForwarded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for NotForwarded {}

/// What goes to a conversation: a message's text, its sticker (in the clear beside it) and its files.
#[derive(Clone, Debug, Default)]
struct Copy {
    text: Option<String>,
    clear: Map<String, Value>,
    files: Vec<OutgoingFile>,
}

/// One of the message's files, whole: a room's, downloaded through the API, or a conversation's, decrypted here.
fn file_of(a: &Attachment) -> Result<DraftFile, String> {
    let missing = || tv("chat_forward_file_failed", &[("name", a.filename.clone().into())]);
    let bytes = match &a.sealed {
        Some(sealed) => crate::e2e::decrypted::bytes_blocking(&sealed.openable()).map_err(|_| missing())?.as_ref().clone(),
        None => {
            let url = a.url.clone().unwrap_or_else(|| format!("/attachments/{}", a.id));
            let bytes = crate::e2e::files::download(&url, a.size_bytes).map_err(|_| missing())?;
            if bytes.len() as u64 != a.size_bytes {
                return Err(missing());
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

/// What of a message goes to conversations, its files read once for all of them. An encrypted message's sticker is one
/// sent alone: beside a text or files it goes in the clear and nobody is shown it, so it stays out. A voice note stays
/// one: its file goes with its waveform.
fn copy_of(m: &GatewayMessage) -> Result<Copy, String> {
    let mut files = vec![];
    for a in forwarded_files(m) {
        files.push(file_of(&a)?);
    }
    let sizes: Vec<_> = files.iter().map(|f| (f.name.as_str(), f.content_type.as_str(), f.bytes.len() as u64)).collect();
    if let Some(why) = too_large(&sizes) {
        return Err(why);
    }
    let text = m.content.clone().filter(|c| !c.trim().is_empty());
    let mut clear = Map::new();
    if let Some(sticker) = m.sticker().filter(|_| text.is_none() && files.is_empty()) {
        clear.insert(sticker_field(&sticker).into(), json!(sticker));
    }
    Ok(Copy { text, clear, files: files.iter().map(|f| sealable(f, m.kind == kind::VOICE)).collect() })
}

/// The question about a verified contact's changed key before what goes to a conversation (askBeforeSending), which the
/// app's one dialog asks on the main thread: the conversation, and where the person's yes or no goes. One dropped without
/// an answer is a no.
pub type Ask = (String, smol::channel::Sender<bool>);

/// How often what waits looks at the user's Cancel.
const LOOK: Duration = Duration::from_millis(20);

/// What `work` gives, or the user's Cancel as soon as it comes, whichever is first (orCancel): nothing here can take back
/// a request that's out, nor one the engine has in hand, and the user doesn't wait for it. One that ends well after its
/// Cancel is `late`'s.
fn or_cancel(stop: &Stop, work: impl FnOnce() -> anyhow::Result<()> + Send + 'static, late: impl FnOnce() + Send + 'static) -> anyhow::Result<()> {
    stop.check()?;
    // No room in it: what isn't taken is handed back, and nothing is lost in between.
    let (tx, rx) = std::sync::mpsc::sync_channel(0);
    std::thread::spawn(move || {
        if let Err(std::sync::mpsc::SendError(Ok(()))) = tx.send(work()) {
            late();
        }
    });
    loop {
        match rx.recv_timeout(LOOK) {
            Ok(ended) => return ended,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => stop.check()?,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => anyhow::bail!("what sent it ended without a word"),
        }
    }
}

/// The copy being read, or read.
type Reading = Arc<OnceLock<Result<Copy, String>>>;

/// What forwards a message, with the user's note after it, to rooms and to conversations (forwardSender).
pub struct Sender {
    /// The message's ID, and its room or conversation.
    message: String,
    channel: String,
    note: String,
    /// The message as it is as it's sent, for conversations: none once it's deleted.
    now: Mutex<Option<GatewayMessage>>,
    /// Its copy for them, read once for all, and again by the retry of a read that failed or of a message edited since.
    copy: Mutex<Option<Reading>>,
    /// One conversation asks at a time: the app has one dialog for it.
    asking: Mutex<smol::channel::Sender<Ask>>,
    /// Where the nonce of a message that went after its Cancel goes.
    went: smol::channel::Sender<String>,
}

impl Sender {
    pub fn new(r: &ForwardRequest, note: &str, ask: smol::channel::Sender<Ask>, went: smol::channel::Sender<String>) -> Self {
        Self { message: r.message.id.clone(), channel: r.channel.clone(), note: note.trim().to_string(), now: Mutex::new(Some(r.message.clone())), copy: Mutex::default(), asking: Mutex::new(ask), went }
    }

    /// The message as it is now (as_it_is), said before each try.
    pub fn sees(&self, now: Option<GatewayMessage>) {
        let mut last = self.now.lock().unwrap_or_else(|e| e.into_inner());
        if *last != now {
            *last = now;
            self.copy.lock().unwrap_or_else(|e| e.into_inner()).take();
        }
    }

    /// The copy, once read, or the user's Cancel once it comes.
    fn copied(&self, stop: &Stop, read: fn(&GatewayMessage) -> Result<Copy, String>) -> anyhow::Result<Copy> {
        let Some(message) = self.now.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return Err(NotForwarded(t("error_message_not_found")).into()) };
        let kept = || self.copy.lock().unwrap_or_else(|e| e.into_inner());
        let reading = kept()
            .get_or_insert_with(|| {
                let reading = Reading::default();
                let made = reading.clone();
                std::thread::spawn(move || made.set(read(&message)));
                reading
            })
            .clone();
        loop {
            stop.check()?;
            match reading.get() {
                Some(Ok(copy)) => return Ok(copy.clone()),
                Some(Err(why)) => {
                    kept().take_if(|now| Arc::ptr_eq(now, &reading));
                    return Err(NotForwarded(why.clone()).into());
                }
                None => std::thread::sleep(LOOK),
            }
        }
    }

    /// Whether the person lets the conversation have it (askBeforeSending). A Cancel is a no.
    fn asked(&self, conversation: &str, stop: &Stop) -> bool {
        let ask = self.asking.lock().unwrap_or_else(|e| e.into_inner());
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

    /// Says a message went after its Cancel.
    fn late(&self, nonce: &str) -> impl FnOnce() + Send + 'static {
        let (went, nonce) = (self.went.clone(), nonce.to_string());
        move || {
            let _ = went.try_send(nonce);
        }
    }

    /// Sends a message of the user's to a conversation, encrypted. The engine settles one that fails: nothing of it goes
    /// later by itself.
    fn encrypted(&self, out: Outgoing, stop: &Stop) -> anyhow::Result<()> {
        if !self.asked(&out.conversation, stop) {
            return Err(NotForwarded(t("chat_forward_not_sent")).into());
        }
        let (late, flag) = (self.late(&out.nonce), stop.flag());
        or_cancel(stop, move || crate::e2e::app::send_asked(Outgoing { stop: Some(flag), ..out }).map(|_| ()), late)
    }

    /// forwardMessage: the API copies the text, embeds, sticker and files it has. Nothing else goes with it: what the user
    /// adds is a message of its own.
    fn api_copy(&self, d: &Delivery) -> Value {
        json!({ "forward": { "room_id": self.channel, "message_id": self.message }, "nonce": d.nonce })
    }

    /// Posts a message in a room.
    fn posted(&self, room: &str, nonce: &str, body: Value, stop: &Stop) -> anyhow::Result<()> {
        let path = format!("/api/rooms/{room}/messages");
        or_cancel(stop, move || api::request("POST", &path, Some(&body), ANSWER_MS).map(|_| ()), self.late(nonce))
    }
}

impl ForwardSender for Sender {
    fn forward(&self, d: &Delivery, stop: &Stop) -> anyhow::Result<()> {
        if let Place::Room { .. } = d.target.place {
            return self.posted(&d.target.id, &d.nonce, self.api_copy(d), stop);
        }
        let Copy { text, clear, files } = self.copied(stop, copy_of)?;
        self.encrypted(Outgoing { conversation: d.target.id.clone(), nonce: d.nonce.clone(), text, clear, files, mentions_nobody: true, ..Default::default() }, stop)
    }

    fn has_note(&self) -> bool {
        !self.note.is_empty()
    }

    fn note(&self, d: &Delivery, stop: &Stop) -> anyhow::Result<()> {
        if let Place::Room { .. } = d.target.place {
            return self.posted(&d.target.id, &d.note_nonce, json!({ "content": self.note, "nonce": d.note_nonce }), stop);
        }
        self.encrypted(Outgoing { conversation: d.target.id.clone(), nonce: d.note_nonce.clone(), text: Some(self.note.clone()), ..Default::default() }, stop)
    }

    fn words(&self, e: &anyhow::Error, d: &Delivery, stop: &Stop) -> String {
        let why = if stop.stopped() {
            t("chat_forward_not_sent")
        } else if let Some(NotForwarded(why)) = e.downcast_ref() {
            why.clone()
        } else if matches!(d.target.place, Place::Conversation(_)) && crate::e2e::engine::send::paused(e).is_some() {
            // A forward waits for nobody's return: the person tries again.
            t("chat_forward_paused")
        } else if let Place::Conversation(c) = &d.target.place {
            // A verified contact whose key changed is named as the conversation shows them.
            crate::e2e::app::unsent_words_naming(e, |id| c.members.iter().find(|m| m.user_id == id).map(|m| m.user.alias.clone().unwrap_or_else(|| m.user.username.clone())).unwrap_or_else(|| id.to_string()))
        } else {
            api::api_error(e, &t("chat_send_failed"))
        };
        if d.forwarded { tv("chat_forward_note_failed", &[("why", why.into())]) } else { why }
    }
}

/// Lets go of what didn't reach a conversation, blocking its caller: how many went after all, their answers lost
/// (letGoOfForwards).
pub fn let_go_of_forwards(deliveries: &[Delivery]) -> usize {
    let mut went = 0;
    for d in deliveries.iter().filter(|d| d.status != Status::Sent && matches!(d.target.place, Place::Conversation(_))) {
        match crate::e2e::app::let_go(&d.target.id, if d.forwarded { &d.note_nonce } else { &d.nonce }) {
            Ok(true) => went += 1,
            Ok(false) => {}
            Err(e) => log::warn!("[e2e] Whether a forward went isn't known until its conversation can be read: {e}"),
        }
    }
    went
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
        let (went, _) = smol::channel::unbounded();
        (Sender::new(&ForwardRequest { message: message("hello"), space: "alpha".into(), channel: "general".into() }, note, ask, went), asks)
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
    fn a_sticker_goes_as_its_sticker_which_beside_a_text_stays_out() {
        let sticker = GatewayMessage { content: None, sticker_attachment_id: Some("s".into()), ..message("") };
        let copy = copy_of(&sticker).unwrap();
        assert_eq!((copy.text, copy.files.len()), (None, 0));
        assert_eq!(Value::Object(copy.clear), json!({ "sticker_attachment_id": "s" }));
        let beside = copy_of(&GatewayMessage { content: Some("hi".into()), ..sticker }).unwrap();
        assert_eq!((beside.text.as_deref(), beside.clear.len()), (Some("hi"), 0));
    }

    #[test]
    fn files_over_what_the_api_takes_in_one_message_are_refused_before_anything_goes() {
        assert_eq!(too_large(&[]), None);
        assert_eq!(too_large(&[("notes.txt", "text/plain", 11)]), None);
        let half = 17 << 20;
        assert_eq!(too_large(&[("a.zip", "application/zip", half)]), None);
        assert!(too_large(&[("a.zip", "application/zip", half), ("b.zip", "application/zip", half)]).unwrap().contains("34"));
    }

    // The files are downloaded once for all the conversations; a retry after a read that failed reads them again.
    #[test]
    fn a_messages_copy_is_read_once_and_again_after_a_failure() {
        static READS: AtomicUsize = AtomicUsize::new(0);
        fn fails_first(m: &GatewayMessage) -> Result<Copy, String> {
            if READS.fetch_add(1, Ordering::SeqCst) == 0 { Err("gone".into()) } else { Ok(Copy { text: m.content.clone(), ..Default::default() }) }
        }
        let (sender, _asks) = sender("");
        let stop = Stop::default();
        let why = sender.copied(&stop, fails_first).unwrap_err();
        assert_eq!(sender.words(&why, &to_chat("dm"), &stop), "gone");
        for _ in 0..2 {
            assert_eq!(sender.copied(&stop, fails_first).unwrap().text.as_deref(), Some("hello"));
        }
        assert_eq!(READS.load(Ordering::SeqCst), 2);
        // An edit since is read, the message as it was isn't again, and a deleted one has nothing to send.
        sender.sees(Some(message("hello")));
        sender.sees(Some(message("edited")));
        assert_eq!(sender.copied(&stop, fails_first).unwrap().text.as_deref(), Some("edited"));
        assert_eq!(READS.load(Ordering::SeqCst), 3);
        sender.sees(None);
        let why = sender.copied(&stop, fails_first).unwrap_err();
        assert_eq!(sender.words(&why, &to_chat("dm"), &stop), "Message not found");
    }

    // The words can name a file of an encrypted message.
    #[test]
    fn no_log_says_what_stopped_a_forward() {
        let why = anyhow::Error::from(NotForwarded("“plans.pdf” couldn't be downloaded".into()));
        assert!(!format!("{why} {why:#} {why:?}").contains("plans"));
    }

    #[test]
    fn a_cancel_answers_at_once_and_what_went_after_it_is_said() {
        let stop = Stop::default();
        assert!(or_cancel(&stop, || Ok(()), || unreachable!()).is_ok());
        assert_eq!(or_cancel(&stop, || anyhow::bail!("refused"), || unreachable!()).unwrap_err().to_string(), "refused");
        let (tell, told) = std::sync::mpsc::channel();
        let (go, held) = std::sync::mpsc::channel::<()>();
        let (start, started) = std::sync::mpsc::channel();
        let from = std::time::Instant::now();
        std::thread::scope(|s| {
            let (stop, tell) = (&stop, tell.clone());
            let sends = move || {
                start.send(())?;
                Ok(held.recv()?)
            };
            let waits = s.spawn(move || or_cancel(stop, sends, move || tell.send(()).unwrap()));
            started.recv().unwrap();
            stop.stop();
            assert!(waits.join().unwrap().is_err());
        });
        assert!(from.elapsed().as_secs() < 10);
        // Its request ends well now that nobody waits for it.
        assert!(told.try_recv().is_err());
        go.send(()).unwrap();
        told.recv_timeout(Duration::from_secs(10)).unwrap();
        // Nothing goes out once cancelled, and one that fails after its Cancel has nothing to say.
        assert!(or_cancel(&stop, || panic!("sent"), || unreachable!()).is_err());
    }

    #[test]
    fn a_cancel_leaves_a_copy_still_being_read() {
        fn slow(_: &GatewayMessage) -> Result<Copy, String> {
            std::thread::sleep(Duration::from_secs(20));
            Ok(Copy::default())
        }
        let (sender, _asks) = sender("");
        let stop = Stop::default();
        let from = std::time::Instant::now();
        let left = std::thread::scope(|s| {
            let copied = s.spawn(|| sender.copied(&stop, slow).unwrap_err());
            stop.stop();
            copied.join().unwrap()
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
                let asked = s.spawn(|| sender.asked("dm", &stop));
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
        assert!(!sender.asked("dm", &stop) && asks.is_empty());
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
        let why = || anyhow::Error::from(NotForwarded("why".into()));
        assert_eq!(sender.words(&why(), &to_chat("dm"), &Stop::default()), "why");
        let noted = Delivery { forwarded: true, ..to_room("news") };
        let words = sender.words(&why(), &noted, &Stop::default());
        assert!(words.starts_with("Forwarded, but") && words.contains("why"), "{words}");
    }

    // What the API keeps none of has nothing to let go of: a room's forward, or one that went.
    #[test]
    fn only_what_didnt_reach_a_conversation_is_let_go_of() {
        let sent = Delivery { status: Status::Sent, forwarded: true, ..to_chat("dm") };
        assert_eq!(let_go_of_forwards(&[sent, Delivery { status: Status::Failed, ..to_room("news") }]), 0);
    }
}
