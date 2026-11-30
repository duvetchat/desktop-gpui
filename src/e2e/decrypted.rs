//! A conversation's files as this device opened them (decrypted-files.svelte.ts): by file ID, downloaded from the API's
//! signed URL and opened by this device's core, checked against what their message says (files.rs' open_sealed), kept in
//! memory only, 256 MiB at most (the oldest go first), four coming down at once. A failure says why; only a download's is
//! asked for again.
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use super::files::FileFailure;

/// The most decrypted bytes kept.
const KEPT_MOST: usize = 256 << 20;
/// How many files come down at once.
const AT_ONCE: usize = 4;

/// What a view needs to open a file: its key, hash, size and signed URL.
#[derive(Clone, Debug, PartialEq)]
pub struct Openable {
    pub id: String,
    pub key: String,
    pub sha256: String,
    pub size: u64,
    pub url: Option<String>,
}

#[derive(Clone)]
pub enum State {
    Loading,
    Ready { bytes: Arc<Vec<u8>>, kind: String, image: Option<Arc<gpui::Image>> },
    Failed(FileFailure),
}

#[derive(Default)]
struct Files {
    states: HashMap<String, State>,
    /// The ready files, oldest first, and their bytes in all.
    order: VecDeque<String>,
    kept: usize,
    /// What waits for a place among the four.
    queue: VecDeque<Openable>,
}

fn files() -> MutexGuard<'static, Files> {
    static F: OnceLock<Mutex<Files>> = OnceLock::new();
    F.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

static RUNNING: AtomicUsize = AtomicUsize::new(0);

pub fn state(id: &str) -> Option<State> {
    files().states.get(id).cloned()
}

/// Opens the file unless it's here, on its way, or failed for good (only a download's failure is tried again).
pub fn open(file: &Openable) {
    {
        let mut f = files();
        match f.states.get(&file.id) {
            Some(State::Ready { .. }) | Some(State::Loading) => return,
            Some(State::Failed(reason)) if *reason != FileFailure::Download => return,
            _ => {}
        }
        f.states.insert(file.id.clone(), State::Loading);
        f.queue.push_back(file.clone());
    }
    pump();
}

/// The next files waiting, while fewer than four come down.
fn pump() {
    loop {
        if RUNNING.load(Ordering::SeqCst) >= AT_ONCE {
            return;
        }
        let Some(next) = files().queue.pop_front() else { return };
        RUNNING.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            let res = super::files::open_sealed(&next.id, &next.key, &next.sha256, next.size, next.url.as_deref(), |key, id, sealed| super::app::open_file(key, id, sealed));
            settle(&next.id, res);
            RUNNING.fetch_sub(1, Ordering::SeqCst);
            super::app::poke();
            pump();
        });
    }
}

fn settle(id: &str, res: Result<(Vec<u8>, String), FileFailure>) {
    let mut f = files();
    match res {
        Ok((bytes, kind)) => {
            let format = match kind.as_str() {
                "image/png" => Some(gpui::ImageFormat::Png),
                "image/jpeg" => Some(gpui::ImageFormat::Jpeg),
                "image/gif" => Some(gpui::ImageFormat::Gif),
                "image/webp" => Some(gpui::ImageFormat::Webp),
                _ => None,
            };
            let image = format.map(|fmt| Arc::new(gpui::Image::from_bytes(fmt, bytes.clone())));
            f.kept += bytes.len();
            f.order.push_back(id.to_string());
            f.states.insert(id.to_string(), State::Ready { bytes: Arc::new(bytes), kind, image });
            // The oldest go while past what's kept.
            while f.kept > KEPT_MOST && f.order.len() > 1 {
                let Some(old) = f.order.pop_front() else { break };
                if let Some(State::Ready { bytes, .. }) = f.states.remove(&old) {
                    f.kept = f.kept.saturating_sub(bytes.len());
                }
            }
        }
        Err(reason) => {
            log::warn!("[e2e] A file wasn't opened: {reason:?}");
            f.states.insert(id.to_string(), State::Failed(reason));
        }
    }
}

/// The file's bytes once opened, waiting for them (a player's load, off the main thread), a minute at most.
pub fn bytes_blocking(file: &Openable) -> Result<Arc<Vec<u8>>, FileFailure> {
    open(file);
    for _ in 0..600 {
        match state(&file.id) {
            Some(State::Ready { bytes, .. }) => return Ok(bytes),
            Some(State::Failed(reason)) => return Err(reason),
            _ => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
    }
    Err(FileFailure::Download)
}

/// Everything opened goes: the engine stopped, or the person signed out.
pub fn forget() {
    *files() = Files::default();
}

/// The files the views laid out, by ID, so a player that only has an ID can open one.
fn known() -> MutexGuard<'static, HashMap<String, Openable>> {
    static K: OnceLock<Mutex<HashMap<String, Openable>>> = OnceLock::new();
    K.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

pub fn know(file: Openable) {
    known().insert(file.id.clone(), file);
}

pub fn known_file(id: &str) -> Option<Openable> {
    known().get(id).cloned()
}

/// A source a view names a conversation's file by: `sealed:<file ID>`.
pub fn src_of(id: &str) -> String {
    format!("sealed:{id}")
}

/// The bytes of a `sealed:` source, opened if need be (a player's load, off the main thread); None for any other.
pub fn bytes_of_src(src: &str) -> Option<Result<Vec<u8>, String>> {
    let id = src.strip_prefix("sealed:")?;
    let Some(file) = known_file(id) else { return Some(Err("this file isn't laid out here".into())) };
    Some(bytes_blocking(&file).map(|b| b.as_ref().clone()).map_err(|r| format!("{r:?}")))
}

/// The picture of a `sealed:` source once opened.
pub fn image_of_src(src: &str) -> Option<Arc<gpui::Image>> {
    let id = src.strip_prefix("sealed:")?;
    match state(id)? {
        State::Ready { image, .. } => image,
        _ => None,
    }
}
