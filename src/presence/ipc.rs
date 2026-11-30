//! src/bun/ipc.ts and its server in index.ts: where external apps (VS Code and the like) tell Duvet what the user is
//! doing. A named pipe on Windows (`\\.\pipe\duvet-ipc`), else `duvet-ipc.sock` in the user's runtime directory (the
//! first of XDG_RUNTIME_DIR, TMPDIR, TMP and TEMP that isn't empty, else /tmp). Each client sends lines of JSON:
//! `{"type": "SET_ACTIVITY", "data": {...}}` sets its activity, fitted to the gateway's limits, and `CLEAR_ACTIVITY`
//! or its leaving clears it; a line past 64 KiB closes the client. A Duvet that finds the socket answering already
//! leaves it, and its apps, to the other.
//!
//! IpcActivities: an activity shows at once with the images made so far, and again once the rest are made. A client
//! has its images made one activity at a time: a new one stops what its last one was making, unless it names the
//! same images, and a cleared one or a client that left stops it too.
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{ListenerOptions, Stream};
use serde_json::Value;

use super::{clear, fit_activity, images, show};

/// MAX_LINE_LENGTH: a line of 64 KiB of UTF-8.
pub const MAX_LINE: usize = 64 << 10;

/// CONNECT_MS: how long a pipe's answer is waited for before it's taken for held.
const CONNECT_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

/// freeToListen: whether Duvet may listen on `name`, as it asks of every pipe it listens on (its IPC pipe, the
/// notifications' click pipe, discord-ipc-0): a connection to it fails because it isn't there, or, for a socket file,
/// because nothing listens on it (a process that ended left it). A Windows pipe that refuses still has connections
/// open, with no one listening (its owner letting go of it). Anything else, no answer within a second included (a
/// Windows pipe keeps a connection waiting for one of its instances, 30 s at most: desktop#604), is taken for held.
pub fn free_to_listen(name: interprocess::local_socket::Name<'static>, socket_file: bool) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("pipe-check".into()).spawn(move || {
        let _ = tx.send(Stream::connect(name).map(drop).map_err(|e| e.kind()));
    });
    if spawned.is_err() {
        return false;
    }
    match rx.recv_timeout(CONNECT_WAIT) {
        Ok(Err(kind)) => free_after(kind, socket_file),
        _ => false,
    }
}

/// What a failed connection says of the pipe: free when it isn't there, or when it's a socket file nothing listens on.
fn free_after(kind: std::io::ErrorKind, socket_file: bool) -> bool {
    kind == std::io::ErrorKind::NotFound || (socket_file && kind == std::io::ErrorKind::ConnectionRefused)
}

/// The runtime directory a socket goes in, as the source picks it: an empty variable counts as unset.
pub fn runtime_dir(get: impl Fn(&str) -> Option<String>) -> String {
    ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"].iter().filter_map(|k| get(k)).find(|v| !v.is_empty()).unwrap_or_else(|| "/tmp".into())
}

/// ipcPath.
pub fn ipc_path() -> String {
    if cfg!(windows) {
        r"\\.\pipe\duvet-ipc".into()
    } else {
        format!("{}/duvet-ipc.sock", runtime_dir(|k| std::env::var(k).ok()).trim_end_matches('/'))
    }
}

fn name() -> std::io::Result<interprocess::local_socket::Name<'static>> {
    if cfg!(windows) {
        "duvet-ipc".to_ns_name::<interprocess::local_socket::GenericNamespaced>()
    } else {
        ipc_path().to_fs_name::<interprocess::local_socket::GenericFilePath>()
    }
}

/// The server, on a thread of its own; nothing when another Duvet answers there already.
pub fn start() {
    std::thread::Builder::new()
        .name("ipc".into())
        .spawn(|| {
            let path = ipc_path();
            // Another Duvet keeps its apps, and this one doesn't listen (desktop#188), nor where it can't tell (#604).
            let free = name().map(|n| free_to_listen(n.into_owned(), !cfg!(windows))).unwrap_or(false);
            if !free {
                log::info!("[IPC] Another Duvet listens on {path}, or it didn't say in time; this one doesn't");
                return;
            }
            // A socket file nothing answers on is stale: it goes, and this one takes its place.
            let listener = match name().and_then(|n| ListenerOptions::new().name(n).try_overwrite(true).create_sync()) {
                Ok(l) => l,
                Err(e) => {
                    log::warn!("[IPC] Failed to start server on {path}: {e}");
                    return;
                }
            };
            log::info!("[IPC] Listening on {path}");
            static NEXT: AtomicU64 = AtomicU64::new(1);
            for conn in listener.incoming() {
                match conn {
                    Ok(stream) => {
                        let client = NEXT.fetch_add(1, Ordering::SeqCst);
                        let _ = std::thread::Builder::new().name(format!("ipc-{client}")).spawn(move || serve(client, stream));
                    }
                    Err(e) => log::warn!("[IPC] A client didn't connect: {e}"),
                }
            }
        })
        .ok();
}

/// One client's lines, until it leaves or sends one too long.
fn serve(client: u64, stream: Stream) {
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    loop {
        line.clear();
        // One byte past the limit says the line is too long.
        match (&mut reader).take(MAX_LINE as u64 + 1).read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(_) if line.len() > MAX_LINE && line.last() != Some(&b'\n') => {
                log::warn!("[IPC] Line too long, closing client");
                break;
            }
            Ok(_) => handle(client, &line),
            Err(_) => break,
        }
    }
    forget(client);
}

/// An app can send anything: a message without a type is dropped, and an activity is fitted to the gateway's limits,
/// or dropped.
fn handle(client: u64, line: &[u8]) {
    let Ok(text) = std::str::from_utf8(line) else { return };
    if text.trim().is_empty() {
        return;
    }
    let Ok(msg) = serde_json::from_str::<Value>(text) else {
        log::warn!("[IPC] Invalid message");
        return;
    };
    match msg.get("type").and_then(Value::as_str) {
        Some("SET_ACTIVITY") => set(client, fit_activity(msg.get("data"))),
        Some("CLEAR_ACTIVITY") => forget(client),
        _ => {}
    }
}

/// What a client's images are being made for: the URLs, its latest activity, and the stop a newer one gives.
struct Making {
    urls: String,
    activity: Value,
    stop: Arc<AtomicBool>,
}

fn making() -> std::sync::MutexGuard<'static, HashMap<u64, Making>> {
    static M: OnceLock<Mutex<HashMap<u64, Making>>> = OnceLock::new();
    M.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// IpcActivities.set: a client's new activity, or none.
pub(crate) fn set(client: u64, activity: Option<Value>) {
    let Some(activity) = activity else { return forget(client) };
    let urls = images::image_urls(&activity);
    let joined = urls.join(" ");
    {
        let mut m = making();
        match m.get_mut(&client) {
            // The same images, still being made: they show with this activity.
            Some(job) if job.urls == joined => job.activity = activity.clone(),
            _ => {
                if let Some(old) = m.remove(&client) {
                    old.stop.store(true, Ordering::SeqCst);
                }
                let to_make: Vec<String> = urls.into_iter().filter(|u| images::known(u).is_none()).collect();
                if !to_make.is_empty() {
                    let stop = Arc::new(AtomicBool::new(false));
                    m.insert(client, Making { urls: joined, activity: activity.clone(), stop: stop.clone() });
                    std::thread::spawn(move || {
                        for url in &to_make {
                            images::inline(url, &stop);
                        }
                        let mut m = making();
                        if m.get(&client).is_some_and(|j| Arc::ptr_eq(&j.stop, &stop)) {
                            if let Some(job) = m.remove(&client) {
                                show(client, images::with_known_images(&job.activity));
                            }
                        }
                    });
                }
            }
        }
    }
    show(client, images::with_known_images(&activity));
}

/// IpcActivities.clear: the client cleared its activity, or left.
fn forget(client: u64) {
    if let Some(job) = making().remove(&client) {
        job.stop.store(true, Ordering::SeqCst);
    }
    clear(client);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_socket_goes_in_the_first_runtime_directory_set() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        assert_eq!(runtime_dir(env(&[("XDG_RUNTIME_DIR", "/run/user/1000"), ("TMPDIR", "/t")])), "/run/user/1000");
        assert_eq!(runtime_dir(env(&[("XDG_RUNTIME_DIR", ""), ("TMPDIR", "/var/folders/x/")])), "/var/folders/x/");
        assert_eq!(runtime_dir(env(&[])), "/tmp");
    }

    #[test]
    fn a_refusal_is_free_only_for_a_socket_file() {
        use std::io::ErrorKind;
        assert!(free_after(ErrorKind::NotFound, true));
        assert!(free_after(ErrorKind::NotFound, false));
        assert!(free_after(ErrorKind::ConnectionRefused, true));
        assert!(!free_after(ErrorKind::ConnectionRefused, false));
        assert!(!free_after(ErrorKind::PermissionDenied, true));
        assert!(!free_after(ErrorKind::TimedOut, true));
    }

    #[cfg(unix)]
    #[test]
    fn free_to_listen_tells_a_missing_a_stale_and_a_held_socket_apart() {
        use interprocess::local_socket::GenericFilePath;
        let dir = std::env::temp_dir().join(format!("duvet-pipes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("duvet-ipc.sock");
        let _ = std::fs::remove_file(&path);
        let name = || path.to_str().unwrap().to_string().to_fs_name::<GenericFilePath>().unwrap();
        assert!(free_to_listen(name(), true), "missing");
        // A socket file left behind, as a Duvet that was killed leaves it: std's listener doesn't unlink its file.
        drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
        assert!(path.exists());
        assert!(free_to_listen(name(), true), "stale socket file");
        assert!(!free_to_listen(name(), false), "a refusal of a pipe");
        std::fs::remove_file(&path).unwrap();
        let _held = std::os::unix::net::UnixListener::bind(&path).unwrap();
        assert!(!free_to_listen(name(), true), "held");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_client_sets_and_clears_its_activity() {
        let _turn = super::super::TEST_LIST.lock().unwrap_or_else(|e| e.into_inner());
        handle(77, br#"{"type":"SET_ACTIVITY","data":{"name":"Visual Studio Code","details":"Editing main.rs"}}"#);
        let list = super::super::all();
        assert!(list.as_array().unwrap().iter().any(|a| a["details"] == "Editing main.rs"));
        handle(77, br#"{"type":"CLEAR_ACTIVITY"}"#);
        assert!(!super::super::all().as_array().into_iter().flatten().any(|a| a["details"] == "Editing main.rs"));
        // Neither garbage nor a message without a type does anything.
        handle(77, b"not json");
        handle(77, br#"{"data":{"name":"x"}}"#);
    }
}
