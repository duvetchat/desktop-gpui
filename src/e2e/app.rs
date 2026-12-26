//! The app's engine (lib/e2e/engine.svelte.ts): one for the session's user, started on READY and stopped as the user
//! signs out (its database stays, decision 13). Its work runs on a thread of its own; the views read what it shows,
//! and the person's taps go to it as jobs, whose outcome comes back to the view that asked.
use std::sync::{Arc, Mutex, OnceLock};

use gpui::App;
use serde_json::Value;

use super::engine::{Engine, EngineState, Job, Out, Parts, Shown};

struct Running {
    user: String,
    jobs: std::sync::mpsc::Sender<Job>,
    shown: Arc<Mutex<Shown>>,
}

fn running() -> std::sync::MutexGuard<'static, Option<Running>> {
    static R: OnceLock<Mutex<Option<Running>>> = OnceLock::new();
    R.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// What the engine says to the person, as error toasts the shell shows (an edit or a deletion refused for good).
static NOTICES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static DEVICE_NOTICES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// What the engine told of the user's devices (tellOfDevice), each a 10 s info toast, in the notices' words.
pub fn take_device_notices() -> Vec<String> {
    std::mem::take(&mut *DEVICE_NOTICES.lock().unwrap_or_else(|e| e.into_inner()))
}

pub fn take_notices() -> Vec<String> {
    std::mem::take(&mut *NOTICES.lock().unwrap_or_else(|e| e.into_inner()))
}

/// What the engine hands the app, by the user it runs for.
static OUT: OnceLock<smol::channel::Sender<(String, Out)>> = OnceLock::new();

/// The app's side: the windows drawn again as the engine's state changes, and a registered device named in the
/// gateway's identify (deviceRegistered).
pub fn init(cx: &mut App) {
    let (tx, rx) = smol::channel::unbounded::<(String, Out)>();
    let _ = OUT.set(tx);
    cx.spawn(async move |cx| {
        while let Ok((user, out)) = rx.recv().await {
            let gone = cx
                .update(|cx| match out {
                    Out::Changed => cx.refresh_windows(),
                    Out::Registered(device) => {
                        super::store::keep_device(&user, &device);
                        crate::store::store(cx).update(cx, |s, _| s.name_device());
                    }
                    Out::Messages { conversation, ids, through, deleted } => {
                        super::content::changed(&conversation, ids.as_deref(), through, &deleted);
                        cx.refresh_windows();
                    }
                    Out::Sent { conversation, nonce, message } => {
                        super::content::sent(&conversation, &nonce, &message);
                        crate::store::store(cx).update(cx, |s, cx| s.dm_sent(&conversation, &nonce, &message, cx));
                    }
                    Out::ChangeRefused { conversation, message, kind } => {
                        log::warn!("[e2e] The API refused the {kind} of {message} in {conversation}");
                        // Shown on this device alone, as an error toast.
                        let words = match kind {
                            "edit" => "e2e_edit_refused",
                            "share" => "e2e_share_history_failed",
                            _ => "e2e_delete_refused",
                        };
                        NOTICES.lock().unwrap_or_else(|e| e.into_inner()).push(crate::i18n::t(words));
                        cx.refresh_windows();
                    }
                    Out::Listed(list) => crate::store::store(cx).update(cx, |s, cx| s.conversations_listed(list, cx)),
                    Out::Rows(Some((conversation, ids, rows, through, joined))) => {
                        super::content::take_rows(&conversation, &ids, rows, through, joined);
                        cx.refresh_windows();
                    }
                    Out::Rows(None) => super::content::read_failed(),
                    Out::Device { added, name } => {
                        let words = if added { crate::i18n::tv("e2e_device_added", &[("name", name.into())]) } else { crate::i18n::tv("e2e_inactive_warning", &[("device", name.into())]) };
                        DEVICE_NOTICES.lock().unwrap_or_else(|e| e.into_inner()).push(words);
                        cx.refresh_windows();
                    }
                })
                .is_err();
            if gone {
                return;
            }
        }
    })
    .detach();
}

/// The conversations as the views draw them (Parts.shown), which the store keeps current.
fn drawings() -> std::sync::MutexGuard<'static, std::collections::HashMap<String, super::engine::members::Drawn>> {
    static D: OnceLock<Mutex<std::collections::HashMap<String, super::engine::members::Drawn>>> = OnceLock::new();
    D.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The store's conversations, as the views draw them now.
pub fn draw(conversations: &[Value]) {
    *drawings() = conversations.iter().filter_map(|c| Some((c.get("id")?.as_str()?.to_string(), super::engine::members::Drawn::of(c)))).collect();
}

pub fn drawn(id: &str) -> Option<super::engine::members::Drawn> {
    drawings().get(id).cloned()
}

/// What the views read: the engine's state, or starting before one runs.
pub fn shown() -> Shown {
    running().as_ref().map(|r| r.shown.lock().unwrap_or_else(|e| e.into_inner()).clone()).unwrap_or_default()
}

pub fn state() -> EngineState {
    shown().state
}

/// startEngine: the engine for this user, once until it stops; another user's stops first.
fn start(user: &str) {
    let mut r = running();
    if r.as_ref().is_some_and(|r| r.user == user) {
        return;
    }
    if let Some(old) = r.take() {
        let _ = old.jobs.send(Box::new(|e: &mut Engine| e.stop()));
    }
    super::store::keep_user(user);
    crate::chat::conversation::forget_opened();
    let (jobs, rx) = std::sync::mpsc::channel::<Job>();
    let shown = Arc::new(Mutex::new(Shown::default()));
    *r = Some(Running { user: user.to_string(), jobs: jobs.clone(), shown: shown.clone() });
    drop(r);
    let user = user.to_string();
    let spawned = std::thread::Builder::new().name("duvet-e2e".into()).spawn(move || {
        let parts = Parts::new(super::core::Core::new(), Box::new(super::store::PageStore::new(&user)), &user, &super::store::device_name());
        let out_user = user.clone();
        let out: Box<dyn Fn(Out) + Send> = Box::new(move |o| {
            if let Some(tx) = OUT.get() {
                let _ = tx.try_send((out_user.clone(), o));
            }
        });
        let mut engine = Engine::new(parts, shown, jobs, out);
        engine.start();
        while let Ok(job) = rx.recv() {
            job(&mut engine);
            engine.contacts_take();
            engine.after_job();
            if engine.stopped() {
                return;
            }
        }
    });
    if let Err(e) = spawned {
        log::error!("[e2e] The engine's thread didn't start: {e}");
    }
}

/// The rows the views asked for, read in the engine's turn: each conversation's batch comes back as Out::Rows.
pub fn read_rows(next: std::collections::HashMap<String, std::collections::HashSet<String>>) {
    let Some(r) = running().as_ref().map(|r| (r.jobs.clone(), r.user.clone())) else {
        super::content::read_failed();
        return;
    };
    let (jobs, user) = r;
    let _ = jobs.send(Box::new(move |e: &mut Engine| {
        for (conversation, ids) in next {
            let ids: Vec<String> = ids.into_iter().collect();
            let rows = super::engine::content::shown_messages(&e.parts, &conversation, &ids);
            let answer = rows.ok().map(|rows| (conversation.clone(), ids, rows, e.conversation_through(&conversation), e.conversation_joined(&conversation)));
            if let Some(tx) = OUT.get() {
                let _ = tx.try_send((user.clone(), Out::Rows(answer)));
            }
        }
    }));
}

/// What this device's database holds of a message of the conversation, read now, blocking its caller, and kept nowhere: a
/// forward's, as it's sent (deviceRows).
pub fn device_row(conversation: &str, id: &str) -> anyhow::Result<Option<Value>> {
    let (conversation, ids) = (conversation.to_string(), [id.to_string()]);
    ask(Ok(None), move |e| Ok(super::engine::content::shown_messages(&e.parts, &conversation, &ids)?.pop()))
}

/// stopEngine: the user signed out; the core closes, and its database stays.
pub fn stop() {
    super::content::forget();
    super::decrypted::forget();
    if let Some(old) = running().take() {
        let _ = old.jobs.send(Box::new(|e: &mut Engine| e.stop()));
    }
}

/// The gateway's events the engine hears (events.ts' ENGINE_EVENTS), READY starting it for its user.
pub fn heard(kind: &str, data: &Value) {
    if kind == "READY" {
        if let Some(user) = data.pointer("/user/id").and_then(Value::as_str) {
            start(user);
        }
    }
    const ENGINE_EVENTS: [&str; 14] = ["MLS_COMMIT", "MLS_WELCOME", "MLS_PROPOSAL", "DEVICE_MESSAGE", "KEY_PACKAGES_LOW", "DEVICE_ADD", "DEVICE_REMOVE", "IDENTITY_UPDATE", "HISTORY_SHARE_CREATE", "DM_MESSAGE_CREATE", "DM_MESSAGE_UPDATE", "DM_MESSAGE_DELETE", "CONVERSATION_UPDATE", "READY"];
    if !ENGINE_EVENTS.contains(&kind) {
        return;
    }
    let (kind, data) = (kind.to_string(), data.clone());
    if let Some(r) = running().as_ref() {
        let _ = r.jobs.send(Box::new(move |e: &mut Engine| e.heard(&kind, &data)));
    }
}

/// A person's act in the engine's turn: its outcome, for the view that asked (an error's text when it failed).
/// An act's failure: the core's code, with what it names after a colon (a `bad_command`'s field,
/// `bad_command:recovery_key`; a `rule_violation`'s rule; a `not_found`'s what), else `failed`.
pub fn act(work: impl FnOnce(&mut Engine) -> anyhow::Result<()> + Send + 'static) -> smol::channel::Receiver<Result<(), String>> {
    let (tx, rx) = smol::channel::bounded(1);
    let job: Job = Box::new(move |e: &mut Engine| {
        let _ = tx.try_send(work(e).map_err(|err| {
            log::error!("[e2e] What the person asked for failed: {err}");
            match err.downcast_ref::<super::core::CoreError>() {
                Some(c) => {
                    let named = match c.code.as_str() {
                        "bad_command" => "field",
                        "rule_violation" => "rule",
                        "not_found" => "what",
                        _ => "",
                    };
                    match c.extra.get(named).and_then(Value::as_str) {
                        Some(f) => format!("{}:{f}", c.code),
                        None => c.code.clone(),
                    }
                }
                None => "failed".into(),
            }
        }));
    });
    if let Some(r) = running().as_ref() {
        let _ = r.jobs.send(job);
    } else {
        log::warn!("[e2e] No engine runs for what the person asked");
    }
    rx
}

pub fn make_identity() -> smol::channel::Receiver<Result<(), String>> {
    act(|e| e.make_identity())
}

pub fn key_saved() -> smol::channel::Receiver<Result<(), String>> {
    act(|e| e.key_saved())
}

pub fn upload_later() -> smol::channel::Receiver<Result<(), String>> {
    act(|e| {
        e.upload_later();
        Ok(())
    })
}

pub fn try_again() -> smol::channel::Receiver<Result<(), String>> {
    act(|e| {
        e.try_again();
        Ok(())
    })
}

pub fn start_over() -> smol::channel::Receiver<Result<(), String>> {
    act(|e| e.start_over_now())
}

pub fn recover(key: String) -> smol::channel::Receiver<Result<(), String>> {
    act(move |e| e.recover(&key))
}

pub fn reset_identity() -> smol::channel::Receiver<Result<(), String>> {
    act(|e| e.reset_identity())
}

pub fn finish_setup() -> smol::channel::Receiver<Result<(), String>> {
    act(|e| e.finish_setup())
}

/// The person's message to a conversation, sent through the engine: the API's message, or none when it went already.
pub fn send_message(out: super::engine::send::Outgoing) -> smol::channel::Receiver<Result<Option<Value>, String>> {
    let (tx, rx) = smol::channel::bounded(1);
    let job: Job = Box::new(move |e: &mut Engine| {
        let _ = tx.try_send(e.send_message(out).map_err(|err| {
            log::error!("[e2e] A message wasn't sent: {err}");
            match err.downcast_ref::<super::core::CoreError>() {
                Some(c) => c.code.clone(),
                None => crate::api::api_error(&err, "failed"),
            }
        }));
    });
    match running().as_ref() {
        Some(r) => {
            let _ = r.jobs.send(job);
        }
        None => {
            let (tx, rx) = smol::channel::bounded(1);
            let _ = tx.try_send(Err("not_ready".to_string()));
            return rx;
        }
    }
    rx
}

/// A message that goes only when the person asks (send_asked: a forward's), for a caller off the main thread, which it
/// blocks, with what stopped it as it is.
pub fn send_asked(out: super::engine::send::Outgoing) -> anyhow::Result<Option<Value>> {
    let none = Err(super::core::CoreError::new("not_ready", "no engine runs").into());
    ask(none, move |e| e.send_asked(out))
}

/// The person is done with one of those, blocking its caller: whether it went after all.
pub fn let_go(conversation: &str, nonce: &str) -> anyhow::Result<bool> {
    let (conversation, nonce) = (conversation.to_string(), nonce.to_string());
    ask(Ok(false), move |e| e.let_go(&conversation, &nonce))
}

/// An edit (with its text) or a deletion (none) of the person's message in a conversation, through the engine: its
/// refusal in the app's words (unsentNote's), blocking its caller.
pub fn change_message(conversation: &str, message: &str, text: Option<String>) -> Result<(), String> {
    let (tx, rx) = smol::channel::bounded(1);
    let (conversation, message) = (conversation.to_string(), message.to_string());
    let job: Job = Box::new(move |e: &mut Engine| {
        let _ = tx.try_send(e.change_message(&conversation, &message, text).map(|_| ()).map_err(|err| {
            log::error!("[e2e] A change of a message wasn't made: {err}");
            unsent_words(&err)
        }));
    });
    match running().as_ref() {
        Some(r) => {
            let _ = r.jobs.send(job);
        }
        None => return Err(crate::i18n::t("e2e_not_ready")),
    }
    smol::block_on(rx.recv()).unwrap_or_else(|_| Err(crate::i18n::t("dialog_error_fallback")))
}

/// What the person reads of a message or change that didn't go (unsentNote): the engine's and the core's refusals in
/// the app's words, else the API's.
pub fn unsent_words(err: &anyhow::Error) -> String {
    unsent_words_naming(err, str::to_string)
}

/// `unsent_words`, naming a verified contact whose key changed by what `name_of` gives for their user ID.
pub fn unsent_words_naming(err: &anyhow::Error, name_of: impl Fn(&str) -> String) -> String {
    if super::engine::send::paused(err).is_some() {
        return crate::i18n::t("e2e_paused");
    }
    if let Some(core) = err.downcast_ref::<super::core::CoreError>() {
        let key = match core.code.as_str() {
            "not_ready" => Some("e2e_not_ready"),
            "too_many_waiting" => Some("e2e_too_many_waiting"),
            "too_large" => Some("e2e_too_long"),
            "other_members" => Some("e2e_members_changed"),
            "other_tab" => Some("e2e_other_tab"),
            "files_gone" => Some("e2e_files_gone"),
            "key_changed" => {
                let users: Vec<String> = core.extra.get("users").and_then(Value::as_array).map(|a| a.iter().filter_map(|u| u.as_str().map(&name_of)).collect()).unwrap_or_default();
                return crate::i18n::tv("e2e_key_changed_verified", &[("name", crate::i18n::format_conjunction(&users).into())]);
            }
            _ => None,
        };
        if let Some(key) = key {
            return crate::i18n::t(key);
        }
    }
    crate::api::api_error(err, &crate::i18n::t("people_dm_send_failed"))
}

/// A blocking question to the engine, in its turn, for its caller off the main thread; `none` without an engine.
fn ask<T: Send + 'static>(none: T, work: impl FnOnce(&mut Engine) -> T + Send + 'static) -> T {
    let (tx, rx) = smol::channel::bounded(1);
    let job: Job = Box::new(move |e: &mut Engine| {
        let _ = tx.try_send(work(e));
    });
    match running().as_ref() {
        Some(r) => {
            let _ = r.jobs.send(job);
        }
        None => return none,
    }
    smol::block_on(rx.recv()).unwrap_or(none)
}

/// The security number with a contact (Task 28): its digits and QR text, or the reason in words.
pub fn safety_number(user: &str, name: &str) -> Result<super::engine::contacts::SafetyNumber, String> {
    let (user, name) = (user.to_string(), name.to_string());
    let fallback: Result<super::engine::contacts::SafetyNumber, String> = Err(crate::i18n::t("e2e_not_ready"));
    ask(fallback, move |e| e.safety_number(&user).map_err(|err| safety_words(&err, &name)))
}

/// Marks the contact verified, these digits compared: whether they're verified now (false: the number changed).
pub fn verify_contact(user: &str, digits: &str, name: &str) -> Result<bool, String> {
    let (user, digits, name) = (user.to_string(), digits.to_string(), name.to_string());
    ask(Err(crate::i18n::t("e2e_not_ready")), move |e| e.verify_contact(&user, &digits).map_err(|err| safety_words(&err, &name)))
}

fn safety_words(err: &anyhow::Error, name: &str) -> String {
    match err.downcast_ref::<super::core::CoreError>().map(|c| c.code.as_str()) {
        Some("needs_identities") => crate::i18n::tv("e2e_safety_none", &[("name", name.into())]),
        Some("not_ready") => crate::i18n::t("e2e_not_ready"),
        _ => crate::i18n::t("e2e_safety_failed"),
    }
}

/// The changed keys of the conversation's people, as the engine says them.
pub fn key_changes_in(conversation: &str) -> std::collections::HashMap<String, super::engine::contacts::KeyChange> {
    let id = conversation.to_string();
    ask(Default::default(), move |e| e.key_changes_in(&id))
}

/// Whether the person verified the user, observed as the API serves them now.
pub fn contact(user: &str) -> bool {
    let user = user.to_string();
    ask(false, move |e| e.contact(&user))
}

/// The person closes the notice of the contact's change they were shown.
pub fn close_key_change(user: &str, change: &str) {
    let (user, change) = (user.to_string(), change.to_string());
    let _ = act(move |e| {
        e.close_key_change(&user, &change);
        Ok(())
    });
}

/// The person's yes to sending, the changes they were shown known.
pub fn confirm_key_changes(shown: Vec<(String, String)>) {
    ask((), move |e| e.confirm_key_changes(&shown));
}

/// A file's sealed bytes opened by this device's core, in the engine's turn (a caller off the main thread).
pub fn open_file(key: &str, id: &str, sealed: &[u8]) -> anyhow::Result<Vec<u8>> {
    let (key, id, sealed) = (key.to_string(), id.to_string(), sealed.to_vec());
    ask(Err(anyhow::anyhow!("no engine runs")), move |e| super::files::open_bytes(&e.parts.core(), &key, &id, &sealed))
}

/// The views read again: something they show changed outside the engine's own turns (a file opened).
pub fn poke() {
    let user = running().as_ref().map(|r| r.user.clone());
    if let (Some(tx), Some(user)) = (OUT.get(), user) {
        let _ = tx.try_send((user, Out::Changed));
    }
}

/// The core's search of this device's database (search.ts' searchDevice): a page of what it found, with its total.
pub fn search_device(cmd: Value) -> Result<Value, String> {
    let mut cmd = cmd;
    cmd["cmd"] = serde_json::json!("search");
    ask(Err(crate::i18n::t("e2e_not_ready")), move |e| {
        if e.state().name() != "ready" {
            return Err(crate::i18n::t("e2e_not_ready"));
        }
        e.parts.core().handle(&cmd).map_err(|err| {
            log::error!("[e2e] The device's search failed: {err}");
            crate::i18n::t("chat_search_failed")
        })
    })
}

/// The person's Dismiss of a message that waits in a conversation, by the nonce they sent it with: the queue read
/// first, a message it settles went.
pub fn discard_message(conversation: &str, nonce: &str) {
    let (conversation, nonce) = (conversation.to_string(), nonce.to_string());
    let _ = act(move |e| e.discard_message(&conversation, &nonce, true).map(|_| ()));
}

/// The app's words for the engine's and the core's refusals of a change of a conversation's members, by code
/// (member-changes.ts' WORDS): the API's own words for its refusals, and `fallback` for any other.
pub fn refusal_words(err: &anyhow::Error, fallback: &str) -> String {
    let Some(core) = err.downcast_ref::<super::core::CoreError>() else { return crate::api::api_error(err, fallback) };
    let key = match core.code.as_str() {
        "too_many_members" => "e2e_group_full",
        "unanswered" => "e2e_change_unanswered",
        "not_ready" => "e2e_not_ready",
        "blocked" => "e2e_members_blocked",
        "exists" => "e2e_already_member",
        "pending_commit" => "e2e_change_waits",
        "not_in_group" => "e2e_leave_elsewhere",
        _ => return fallback.to_string(),
    };
    crate::i18n::t(key)
}

/// Restart encryption in a blocked conversation (#46's client rule), off the main thread: whom it leaves out, while
/// `leaving` doesn't name them, and nothing restarted; none once restarted. A refusal in the app's words.
pub fn restart_group(conversation: &str, leaving: Vec<String>) -> Result<Vec<String>, String> {
    let (tx, rx) = smol::channel::bounded(1);
    let conversation = conversation.to_string();
    let job: Job = Box::new(move |e: &mut Engine| {
        let out = if !matches!(e.state(), EngineState::Ready { .. }) { Ok(vec![]) } else { e.conversation_restart(&conversation, &leaving) };
        let _ = tx.try_send(out.map_err(|err| {
            log::error!("[e2e] A restart failed: {err}");
            let fallback = crate::i18n::t("e2e_restart_refused");
            match err.downcast_ref::<super::core::CoreError>() {
                Some(c) if c.code == "rule_violation" => fallback,
                _ => refusal_words(&err, &fallback),
            }
        }));
    });
    match running().as_ref() {
        Some(r) => {
            let _ = r.jobs.send(job);
        }
        None => return Ok(vec![]),
    }
    smol::block_on(rx.recv()).unwrap_or_else(|_| Err(crate::i18n::t("e2e_restart_refused")))
}

/// heldBeforeEncrypted: whether this device holds a row of the conversation older than this number, so its list pages on
/// past the notice of what's from before the user joined (I4). False without an engine, or when the core can't say.
pub fn held_before(conversation: &str, seq: i64) -> smol::channel::Receiver<bool> {
    let (tx, rx) = smol::channel::bounded(1);
    let conversation = conversation.to_string();
    let none = tx.clone();
    let job: Job = Box::new(move |e: &mut Engine| {
        let held = super::engine::content::held_before(&e.parts, &conversation, seq).unwrap_or_else(|err| {
            log::warn!("[e2e] Whether older rows are held: {err}");
            false
        });
        let _ = tx.try_send(held);
    });
    match running().as_ref() {
        Some(r) => {
            let _ = r.jobs.send(job);
        }
        None => {
            let _ = none.try_send(false);
        }
    }
    rx
}

/// The owner's addition (handleAddMember): one commit of exactly that user through the engine, whose devices come in
/// by its welcome. The member the API answers, or the refusal in the app's words.
pub fn add_member(conversation: &str, user: &str) -> smol::channel::Receiver<Result<Value, String>> {
    let (tx, rx) = smol::channel::bounded(1);
    let (conversation, user) = (conversation.to_string(), user.to_string());
    let none = tx.clone();
    let job: Job = Box::new(move |e: &mut Engine| {
        let _ = tx.try_send(e.conversation_add(&conversation, &user).map_err(|err| {
            log::error!("[e2e] An addition failed: {err}");
            refusal_words(&err, &crate::i18n::t("people_group_add_member_failed"))
        }));
    });
    match running().as_ref() {
        Some(r) => {
            let _ = r.jobs.send(job);
        }
        None => {
            let _ = none.try_send(Err(crate::i18n::t("e2e_not_ready")));
        }
    }
    rx
}

/// A change of a group's members run in the engine's turn, blocking its caller (a confirm dialog's run, off the main
/// thread): the refusal in the app's words, `fallback` for any other.
fn member_change(fallback: &'static str, work: impl FnOnce(&mut Engine) -> anyhow::Result<()> + Send + 'static) -> Result<(), String> {
    let (tx, rx) = smol::channel::bounded(1);
    let job: Job = Box::new(move |e: &mut Engine| {
        let _ = tx.try_send(work(e).map_err(|err| {
            log::error!("[e2e] A change of a group's members failed: {err}");
            refusal_words(&err, &crate::i18n::t(fallback))
        }));
    });
    match running().as_ref() {
        Some(r) => {
            let _ = r.jobs.send(job);
        }
        None => return Err(crate::i18n::t("e2e_not_ready")),
    }
    smol::block_on(rx.recv()).unwrap_or_else(|_| Err(crate::i18n::t(fallback)))
}

/// The owner's removal (handleRemoveMember): one commit taking exactly that user out, through the engine.
pub fn remove_member(conversation: &str, user: &str) -> Result<(), String> {
    let (conversation, user) = (conversation.to_string(), user.to_string());
    member_change("e2e_remove_failed", move |e| e.conversation_remove(&conversation, &user))
}

/// Leaving a group (leaveConversation): this user's leave statement, signed by this device, through the engine.
pub fn leave_group(conversation: &str) -> Result<(), String> {
    let conversation = conversation.to_string();
    member_change("e2e_leave_failed", move |e| e.conversation_leave(&conversation))
}

/// What a removal or a change of keys that failed says (removalProblem): while a device this one approved sets up, why
/// it waits; a list that would leave out a device the person wasn't shown; a device this one approved that never
/// finished, as the API or the core refuses it; anything else, the API's words.
pub fn removal_problem(err: &anyhow::Error) -> String {
    if let Some(core) = err.downcast_ref::<super::core::CoreError>() {
        match core.code.as_str() {
            "approval_waits" => return crate::i18n::t("e2e_approval_waits"),
            "devices_changed" => return crate::i18n::t("e2e_device_remove_changed"),
            "bad_command" if core.extra.get("field").and_then(Value::as_str) == Some("certificates") => return crate::i18n::t("e2e_device_unfinished"),
            _ => {}
        }
    }
    if err.downcast_ref::<crate::api::ApiError>().and_then(|e| e.said.as_deref()).is_some_and(|said| said.contains("has no certificate of this identity")) {
        return crate::i18n::t("e2e_device_unfinished");
    }
    crate::api::api_error(err, &crate::i18n::t("e2e_device_action_failed"))
}

/// A device act in the engine's turn, blocking its caller (a dialog's run, off the main thread), with its refusal in
/// words (removal_problem); a code a caller acts on rides first, before a colon (`devices_changed:`).
fn device_act(work: impl FnOnce(&mut Engine) -> anyhow::Result<()> + Send + 'static) -> Result<(), String> {
    let (tx, rx) = smol::channel::bounded(1);
    let job: Job = Box::new(move |e: &mut Engine| {
        let _ = tx.try_send(work(e).map_err(|err| {
            log::error!("[e2e] A device's act failed: {err}");
            let changed = err.downcast_ref::<super::core::CoreError>().is_some_and(|c| c.code == "devices_changed");
            format!("{}{}", if changed { "devices_changed:" } else { "" }, removal_problem(&err))
        }));
    });
    match running().as_ref() {
        Some(r) => {
            let _ = r.jobs.send(job);
        }
        None => return Err(crate::i18n::t("e2e_not_ready")),
    }
    smol::block_on(rx.recv()).unwrap_or_else(|_| Err(crate::i18n::t("e2e_device_action_failed")))
}

/// Takes another device off the account (Settings → Devices), with new keys for one that was lost (`change_keys`).
pub fn remove_device(device: &str, change_keys: bool, named: Vec<String>) -> Result<(), String> {
    let device = device.to_string();
    device_act(move |e| e.remove_device_act(&device, change_keys, &named))
}

/// Change security keys, or Finish of a change made before the app closed.
pub fn change_keys(named: Vec<String>) -> Result<(), String> {
    device_act(move |e| e.change_keys(&named))
}

/// A change of keys that can't finish, gone on with without the devices another device took off.
pub fn finish_keys_without() -> Result<(), String> {
    device_act(|e| e.finish_keys_without())
}

/// What the next list or change of keys leaves out beside what's asked; none when it can't be told.
pub fn also_removed() -> super::engine::devices::Drops {
    let (tx, rx) = smol::channel::bounded(1);
    let job: Job = Box::new(move |e: &mut Engine| {
        let drops = e.also_removed().unwrap_or_else(|err| {
            log::error!("[e2e] What the next list leaves out wasn't read: {err}");
            Default::default()
        });
        let _ = tx.try_send(drops);
    });
    match running().as_ref() {
        Some(r) => {
            let _ = r.jobs.send(job);
        }
        None => return Default::default(),
    }
    smol::block_on(rx.recv()).unwrap_or_default()
}

/// This device's data deleted (decision 13); the app signs out after.
pub fn remove_this_device() -> Result<(), String> {
    device_act(|e| e.remove_this_device(false))
}

/// leaveStatements: the person's leave statement of each of these groups, signed by this device without leaving them,
/// what the account's deletion carries (api#315). Its failure is the engine's error, `not_in_group` for a group this
/// device can't leave.
pub fn leave_statements(ids: Vec<String>) -> anyhow::Result<Vec<(String, String)>> {
    let (tx, rx) = smol::channel::bounded(1);
    let job: Job = Box::new(move |e: &mut Engine| {
        let ready = e.state().name() == "ready";
        let _ = tx.try_send(if ready { e.leave_statements(&ids) } else { Err(super::core::CoreError::new("not_ready", "encryption isn't ready on this device").into()) });
    });
    match running().as_ref() {
        Some(r) => {
            let _ = r.jobs.send(job);
        }
        None => return Err(super::core::CoreError::new("not_ready", "no engine runs").into()),
    }
    smol::block_on(rx.recv()).unwrap_or_else(|_| Err(anyhow::anyhow!("the engine stopped")))
}

/// accountDeleted: the account was deleted (api#315), so this device's data is of no use any more. Its device is
/// forgotten at once, and the data goes as Remove this device deletes it, without asking the API; the app signs out
/// after, whether it went or not.
pub fn account_deleted(user: &str) {
    super::store::forget_device(user);
    if running().is_none() {
        return;
    }
    if let Err(e) = device_act(|e| e.remove_this_device(true)) {
        log::error!("[e2e] This device's data stays after the account's deletion: {e}");
    }
}

/// The person's yes to the people its question named, in a conversation whose members changed.
pub fn accept_members(conversation: &str, people: Value) -> smol::channel::Receiver<Result<(), String>> {
    let conversation = conversation.to_string();
    act(move |e| match super::engine::legacy::Record::of(&people) {
        Some(record) => e.conversation_accept(&conversation, &record),
        None => Ok(()),
    })
}

/// What the conversation says over its message box of its group (ConversationState), none while it goes on.
pub fn conversation_state(conversation: &str) -> Option<Value> {
    shown().conversations.get(conversation).cloned()
}

/// The person opened a conversation: its group made, joined or applied, and who in it has no device.
pub fn open_conversation(id: &str) {
    let id = id.to_string();
    let _ = act(move |e| {
        if e.state().name() != "ready" {
            return Ok(());
        }
        e.conversation_open(&id)?;
        e.check_devices(&id)
    });
}

pub fn begin_approval() -> smol::channel::Receiver<Result<(), String>> {
    act(|e| e.begin_approval())
}

pub fn use_code() -> smol::channel::Receiver<Result<(), String>> {
    act(|e| e.use_code())
}

pub fn accept_code(code: String) -> smol::channel::Receiver<Result<(), String>> {
    act(move |e| e.accept_code(&code))
}

pub fn end_approval() -> smol::channel::Receiver<Result<(), String>> {
    act(|e| {
        e.end_approval();
        Ok(())
    })
}

pub fn approve_device(device: String, question: String) -> smol::channel::Receiver<Result<(), String>> {
    act(move |e| e.approve_device(&device, &question))
}

pub fn decline_device(device: String) -> smol::channel::Receiver<Result<(), String>> {
    act(move |e| e.decline_device(&device))
}

pub fn confirm_approval(device: String) -> smol::channel::Receiver<Result<(), String>> {
    act(move |e| e.confirm_approval(&device))
}

/// The person's share of the conversation's history with another member (Task 30), as far back as `range`, for a
/// caller off the main thread: once the API took it, whether it was cut to the newest; or why it didn't go. An error is
/// the reason in words (the dialog's own, or that this device isn't ready).
pub fn share_history(conversation: &str, user: &str, range: &str) -> Result<super::engine::history::ShareOutcome, String> {
    let (conversation, user, range) = (conversation.to_string(), user.to_string(), range.to_string());
    let failed = || crate::i18n::t("e2e_share_history_failed");
    ask(Err(failed()), move |e| {
        e.share_history(&conversation, &user, &range).map_err(|err| {
            log::error!("[e2e] A conversation's history wasn't shared: {err}");
            let not_ready = err.downcast_ref::<super::core::CoreError>().is_some_and(|c| c.code == "not_ready");
            crate::i18n::t(if not_ready { "e2e_not_ready" } else { "e2e_share_history_failed" })
        })
    })
}

/// The person's yes to a share another member made: it comes in on this device (how many messages it brought).
pub fn import_shared(share: &str) -> Result<u64, String> {
    let share = share.to_string();
    ask(Err(String::new()), move |e| e.import_shared(&share).map_err(|err| err.to_string()))
}

/// The person's Dismiss of what the conversation offers: it shows no more, and the API is told it's done with here.
pub fn dismiss_shared(share: &str) {
    let share = share.to_string();
    let _ = act(move |e| e.dismiss_shared(&share));
}
