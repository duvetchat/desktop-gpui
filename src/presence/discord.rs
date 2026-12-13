//! src/bun/discord-ipc.ts: the activity games and apps send to Discord's Rich Presence pipe (#600). Discord's SDK
//! connects to the first of discord-ipc-0 to -9 that's there, so Duvet holds discord-ipc-0 while Settings → Activity
//! Privacy lets it (`duvet_share_game_activity`), and each connection's activity shows as an IPC app's does. With
//! Discord running, it's on the next free pipe: each connection is relayed to it byte for byte and its activity copied,
//! so both show it. Without Discord, Duvet answers as Discord would, and once Discord comes up it ends those
//! connections, so their games reconnect through the relay, their last activity carried a minute for them: Duvet shows
//! it, and sends it to Discord, as its game may not send it again (#609). An activity comes without a name: it's its
//! application's, which Discord's public API gives by client_id, with the IDs of its images.
//!
//! Each connection is one thread over non-blocking sockets, so letting go of the pipe ends them all at once.
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use interprocess::local_socket::Stream;
use interprocess::local_socket::prelude::*;
#[cfg(windows)]
use interprocess::os::windows::named_pipe::{self, pipe_mode::Bytes};
use serde_json::{Map, Value, json};

use super::{fit_activity, images, ipc};
use crate::e2e::engine::send::uuid_v4;

/// Discord's IPC opcodes. A frame is its opcode and its JSON's length, each a little-endian u32, then the JSON.
pub mod op {
    pub const HANDSHAKE: u32 = 0;
    pub const FRAME: u32 = 1;
    pub const CLOSE: u32 = 2;
    pub const PING: u32 = 3;
    pub const PONG: u32 = 4;
}
/// MAX_FRAME_BYTES: a connection that sends a longer frame is closed.
pub const MAX_FRAME: usize = 64 << 10;
/// MAX_WAITING_BYTES: what may wait to go out on a socket that doesn't read it.
const MAX_WAITING: usize = 1 << 20;
/// What a Windows pipe of Discord's holds each way, and so Duvet's: the most it takes in one write.
const PIPE_HOLDS: usize = 64 << 10;
const RETRY_PIPE: Duration = Duration::from_secs(30);
const DISCORD_CHECK: Duration = Duration::from_secs(5);
const HANDSHAKE: Duration = Duration::from_secs(10);
const CARRY: Duration = Duration::from_secs(60);
pub const RETRY_APP: Duration = Duration::from_secs(120);
const APP_RETRY: Duration = Duration::from_secs(121);
const APP_FETCH: Duration = Duration::from_secs(10);
const APP_MAX_BYTES: u64 = 256 << 10;
const KEPT_APPS: usize = 64;
const DISCORD_API: &str = "https://discord.com/api/v10";

pub fn encode_frame(op: u32, payload: &Value) -> Vec<u8> {
    let json = serde_json::to_vec(payload).unwrap_or_else(|_| b"null".to_vec());
    let mut out = Vec::with_capacity(8 + json.len());
    out.extend_from_slice(&op.to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&json);
    out
}

/// FrameReader: one connection's bytes as frames, however its writes were cut. Frames whose JSON doesn't parse are
/// left out; a frame past MAX_FRAME is an error (the connection is closed).
#[derive(Default)]
pub struct FrameReader {
    buf: Vec<u8>,
}

impl FrameReader {
    /// Whether part of a frame waits for the rest.
    pub fn pending(&self) -> bool {
        !self.buf.is_empty()
    }

    pub fn push(&mut self, chunk: &[u8]) -> Option<Vec<(u32, Value)>> {
        self.buf.extend_from_slice(chunk);
        let mut frames = vec![];
        let mut at = 0;
        while self.buf.len() - at >= 8 {
            let op = u32::from_le_bytes(self.buf[at..at + 4].try_into().ok()?);
            let len = u32::from_le_bytes(self.buf[at + 4..at + 8].try_into().ok()?) as usize;
            if len > MAX_FRAME {
                return None;
            }
            if self.buf.len() - at < 8 + len {
                break;
            }
            if let Ok(v) = serde_json::from_slice::<Value>(&self.buf[at + 8..at + 8 + len]) {
                frames.push((op, v));
            }
            at += 8 + len;
        }
        self.buf.drain(..at);
        Some(frames)
    }
}

/// What Discord's public API says of an application: its name, and its images' IDs by their keys (none when it didn't
/// list them).
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub name: String,
    pub assets: Option<HashMap<String, String>>,
}

/// isSnowflake: a Discord ID as its SDK sends one, the only thing that goes into the API's paths.
pub fn is_snowflake(v: &Value) -> bool {
    v.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit()))
}

/// DiscordApps.lookup: an application, asked of the API once and kept (64), one the API didn't name or whose images it
/// didn't list asked again 2 minutes later. Blocking.
pub fn lookup(client_id: &str) -> Option<App> {
    struct Entry {
        app: Option<App>,
        at: Instant,
    }
    static KEPT: OnceLock<Mutex<Vec<(String, Entry)>>> = OnceLock::new();
    let kept = KEPT.get_or_init(Default::default);
    {
        let mut k = kept.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = k.iter().position(|(id, _)| id == client_id) {
            let (id, entry) = k.remove(i);
            let complete = entry.app.as_ref().is_some_and(|a| a.assets.is_some());
            if complete || entry.at.elapsed() < RETRY_APP {
                let app = entry.app.clone();
                k.push((id, entry));
                return app;
            }
        }
    }
    let json = |url: String| images::fetch_bytes(&url, APP_FETCH, APP_MAX_BYTES).and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let rpc = json(format!("{DISCORD_API}/applications/{client_id}/rpc"));
    let assets = json(format!("{DISCORD_API}/oauth2/applications/{client_id}/assets"));
    let app = app_from(rpc.as_ref(), assets.as_ref());
    let mut k = kept.lock().unwrap_or_else(|e| e.into_inner());
    k.retain(|(id, _)| id != client_id);
    k.push((client_id.to_string(), Entry { app: app.clone(), at: Instant::now() }));
    if k.len() > KEPT_APPS {
        k.remove(0);
    }
    app
}

/// An application from the API's two answers: no name, none.
pub fn app_from(rpc: Option<&Value>, assets: Option<&Value>) -> Option<App> {
    let name = rpc?.get("name")?.as_str().filter(|n| !n.trim().is_empty())?.to_string();
    let assets = assets.and_then(Value::as_array).map(|list| {
        list.iter()
            .filter_map(|a| Some((a.get("name")?.as_str()?.to_string(), a.get("id").filter(|v| is_snowflake(v))?.as_str()?.to_string())))
            .collect()
    });
    Some(App { name, assets })
}

/// assetImage: an activity's image as a URL: one by URL as it is, one of Discord's media proxy (`mp:…`) at its
/// address, or one of the application's own by its key or its ID; anything else shows no image.
pub fn asset_image(key: Option<&Value>, client_id: &str, app: &App) -> Option<String> {
    let key = key?.as_str().filter(|k| !k.is_empty())?;
    let lower = key.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(key.to_string());
    }
    if let Some(rest) = key.strip_prefix("mp:") {
        return Some(format!("https://media.discordapp.net/{rest}"));
    }
    let id = app.assets.as_ref().and_then(|a| a.get(key).or_else(|| a.get(&lower)).cloned()).or_else(|| is_snowflake(&json!(key)).then(|| key.to_string()))?;
    Some(format!("https://cdn.discordapp.com/app-assets/{client_id}/{id}.png"))
}

/// Discord's SDK sends Unix seconds and some libraries milliseconds: below 10¹² it's seconds.
fn millis(v: Option<&Value>) -> Option<Value> {
    let v = v?;
    Some(match v.as_f64() {
        Some(t) if t < 1e12 => json!(t * 1000.),
        _ => v.clone(),
    })
}

/// duvetActivity: a SET_ACTIVITY's activity as Duvet shows it, with its application's name, its times in milliseconds
/// and its images by URL (made inline as an IPC app's are).
pub fn duvet_activity(activity: &Value, client_id: &str, app: Option<&App>) -> Option<Value> {
    let app = app?;
    let a = activity.as_object()?;
    let mut d = Map::new();
    for k in ["type", "details", "state"] {
        if let Some(v) = a.get(k) {
            d.insert(k.into(), v.clone());
        }
    }
    d.insert("name".into(), json!(app.name));
    if let Some(ts) = a.get("timestamps").and_then(Value::as_object) {
        let mut t = Map::new();
        for k in ["start", "end"] {
            if let Some(v) = millis(ts.get(k)) {
                t.insert(k.into(), v);
            }
        }
        d.insert("timestamps".into(), Value::Object(t));
    }
    if let Some(s) = a.get("assets").and_then(Value::as_object) {
        let mut out = Map::new();
        for (k, v) in [("large_image", asset_image(s.get("large_image"), client_id, app).map(Value::String)), ("large_text", s.get("large_text").cloned()), ("small_image", asset_image(s.get("small_image"), client_id, app).map(Value::String)), ("small_text", s.get("small_text").cloned())] {
            if let Some(v) = v {
                out.insert(k.into(), v);
            }
        }
        d.insert("assets".into(), Value::Object(out));
    }
    fit_activity(Some(&Value::Object(d)))
}

/// What Discord answers a handshake with: its user stands for no account.
fn ready() -> Value {
    json!({
        "cmd": "DISPATCH", "evt": "READY", "nonce": null,
        "data": {
            "v": 1,
            "config": { "cdn_host": "cdn.discordapp.com", "api_endpoint": "//discord.com/api", "environment": "production" },
            "user": { "id": "1000000000000000000", "username": "duvet", "discriminator": "0", "global_name": "Duvet", "avatar": null, "bot": false, "flags": 0, "premium_type": 0 }
        }
    })
}

/// The answer Duvet gives a frame of a connection it answers itself; none for a frame that takes none.
pub fn answer(cmd: Option<&str>, evt: &Value, nonce: &Value, args: &Value) -> Option<Value> {
    match cmd {
        Some("SET_ACTIVITY") => Some(json!({ "cmd": "SET_ACTIVITY", "data": args.get("activity").cloned().unwrap_or(Value::Null), "evt": null, "nonce": nonce })),
        // With the event, as Discord answers: answered with none, osu!'s library sends nothing more.
        Some(c @ ("SUBSCRIBE" | "UNSUBSCRIBE")) => Some(json!({ "cmd": c, "data": { "evt": evt }, "evt": null, "nonce": nonce })),
        Some(c) => Some(json!({ "cmd": c, "data": { "code": 4002, "message": "Invalid command" }, "evt": "ERROR", "nonce": nonce })),
        None => None,
    }
}

/// Discord's pipe by its index: a named pipe's name on Windows, else a socket file's path.
fn pipe(index: u32) -> String {
    if cfg!(windows) {
        format!("discord-ipc-{index}")
    } else {
        format!("{}/discord-ipc-{index}", ipc::runtime_dir(|k| std::env::var(k).ok()).trim_end_matches('/'))
    }
}

fn socket_name(pipe: String) -> std::io::Result<interprocess::local_socket::Name<'static>> {
    if cfg!(windows) {
        pipe.to_ns_name::<interprocess::local_socket::GenericNamespaced>()
    } else {
        pipe.to_fs_name::<interprocess::local_socket::GenericFilePath>()
    }
}

#[cfg(not(windows))]
type Listener = interprocess::local_socket::Listener;
#[cfg(windows)]
type Listener = named_pipe::PipeListener<Bytes, Bytes>;

/// A listener on `pipe`, non-blocking, and its connections too.
#[cfg(not(windows))]
fn listen(pipe: String) -> std::io::Result<Listener> {
    use interprocess::local_socket::{ListenerNonblockingMode, ListenerOptions};
    ListenerOptions::new().name(socket_name(pipe)?).try_overwrite(true).nonblocking(ListenerNonblockingMode::Both).create_sync()
}

/// On Windows with a pipe as large as Discord's, which the crate's local sockets don't ask for: a frame goes into it
/// whole or not at all, and Discord's library drops the connection over one that isn't all there.
#[cfg(windows)]
fn listen(pipe: String) -> std::io::Result<Listener> {
    let holds = PIPE_HOLDS as u32;
    named_pipe::PipeListenerOptions::new().path(format!(r"\\.\pipe\{pipe}")).nonblocking(true).input_buffer_size_hint(holds).output_buffer_size_hint(holds).create_duplex()
}

#[cfg(not(windows))]
fn accept(from: &Listener) -> std::io::Result<Stream> {
    from.accept()
}
#[cfg(windows)]
fn accept(from: &Listener) -> std::io::Result<Stream> {
    from.accept().map(|pipe| named_pipe::local_socket::Stream::from(pipe).into())
}

/// What a non-blocking end has to read: WouldBlock when nothing is there, 0 bytes once the other end is gone. On Windows
/// the crate gives 0 bytes for both, so the pipe is asked first.
fn read_now(from: &mut Stream, buf: &mut [u8]) -> std::io::Result<usize> {
    #[cfg(windows)]
    {
        use std::os::windows::io::{AsHandle, AsRawHandle};
        use windows::Win32::{Foundation::HANDLE, System::Pipes::PeekNamedPipe};
        let Stream::NamedPipe(pipe) = &*from;
        let mut there = 0;
        // SAFETY: the handle is the stream's own, open while it's borrowed.
        let open = unsafe { PeekNamedPipe(HANDLE(pipe.as_handle().as_raw_handle()), None, 0, None, Some(&mut there), None) }.is_ok();
        if open && there == 0 {
            return Err(ErrorKind::WouldBlock.into());
        }
    }
    from.read(buf)
}

/// The first of Discord's pipes (1 to 9) that answers, non-blocking.
fn find_discord() -> Option<Stream> {
    (1..=9).find_map(|n| socket_name(pipe(n)).and_then(Stream::connect).ok()).filter(|s| s.set_nonblocking(true).is_ok())
}

/// freeToListen on discord-ipc-0 (ipc.rs's, a second at most).
fn free_to_listen() -> bool {
    socket_name(pipe(0)).map(|n| ipc::free_to_listen(n, !cfg!(windows))).unwrap_or(false)
}

/// The pipe while it's wanted: its stop, and the connections answered here (which Discord coming up ends).
struct Pipe {
    stop: Arc<AtomicBool>,
}

static PIPE: Mutex<Option<Pipe>> = Mutex::new(None);

/// A game's activity, on its way to its next connection when Duvet ends this one.
#[derive(Clone)]
struct Carried {
    /// Its SET_ACTIVITY's arguments as the game sent them: its pid and its activity.
    args: Value,
    /// Whether Discord is sent it: not one it didn't take from Duvet before (it answered nothing yet, refused it, or
    /// ended the connection, perhaps over it), which a game's every connection would send it, and end over, otherwise.
    for_discord: bool,
}

/// The activities of connections Duvet ended, by application, for each game's next connection.
fn carried() -> std::sync::MutexGuard<'static, HashMap<String, (Carried, Instant)>> {
    static C: OnceLock<Mutex<HashMap<String, (Carried, Instant)>>> = OnceLock::new();
    C.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// setGameActivity: the pipe taken or let go of as the setting says.
pub fn follow_setting() {
    let on = crate::settings::app_media::share_games();
    let mut pipe = PIPE.lock().unwrap_or_else(|e| e.into_inner());
    match (on, pipe.is_some()) {
        (true, false) => {
            let stop = Arc::new(AtomicBool::new(false));
            *pipe = Some(Pipe { stop: stop.clone() });
            let _ = std::thread::Builder::new().name("discord-ipc".into()).spawn(move || serve(stop));
        }
        (false, true) => {
            if let Some(p) = pipe.take() {
                p.stop.store(true, Ordering::SeqCst);
            }
            carried().clear();
        }
        _ => {}
    }
}

/// Takes discord-ipc-0, or tries again every 30 s while something else holds it, until `stop`; each connection a
/// thread. While some connections are answered here, Discord is looked for every 5 s, and its coming up ends them.
fn serve(stop: Arc<AtomicBool>) {
    let mut said_taken = false;
    let listener = loop {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        if free_to_listen() {
            match listen(pipe(0)) {
                Ok(l) => break l,
                Err(e) => log::warn!("[Discord IPC] can't listen: {e}"),
            }
        } else if !said_taken {
            said_taken = true;
            log::info!("[Discord IPC] discord-ipc-0 is taken (Discord, or another Duvet): trying again every 30 s");
        }
        sleep_unless(&stop, RETRY_PIPE);
    };
    log::info!("[Discord IPC] listening on discord-ipc-0");
    let answered: Arc<Mutex<Vec<(u64, Arc<AtomicBool>)>>> = Arc::default();
    let mut last_check = Instant::now();
    static NEXT: AtomicU64 = AtomicU64::new(1 << 40);
    while !stop.load(Ordering::SeqCst) {
        match accept(&listener) {
            Ok(stream) => {
                let id = NEXT.fetch_add(1, Ordering::SeqCst);
                let (stop, answered) = (stop.clone(), answered.clone());
                let _ = std::thread::Builder::new().name(format!("discord-link-{id}")).spawn(move || Link::run(id, stream, stop, answered));
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => {
                log::warn!("[Discord IPC] a connection failed: {e}");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        if last_check.elapsed() >= DISCORD_CHECK {
            last_check = Instant::now();
            let waiting: Vec<(u64, Arc<AtomicBool>)> = answered.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if !waiting.is_empty() && find_discord().is_some() {
                log::info!("[Discord IPC] Discord is up: ending {} connection(s) answered here, to reconnect through it", waiting.len());
                for (_, end) in waiting {
                    end.store(true, Ordering::SeqCst);
                }
            }
        }
    }
    log::info!("[Discord IPC] let go of discord-ipc-0");
}

fn sleep_unless(stop: &AtomicBool, d: Duration) {
    let until = Instant::now() + d;
    while Instant::now() < until && !stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Outbox: what goes out on a non-blocking socket, in order; past MAX_WAITING, the connection is closed.
#[derive(Default)]
struct Outbox {
    waiting: Vec<u8>,
}

impl Outbox {
    fn send(&mut self, data: &[u8]) -> bool {
        self.waiting.extend_from_slice(data);
        self.waiting.len() <= MAX_WAITING
    }

    fn flush(&mut self, to: &mut Stream) -> std::io::Result<()> {
        while !self.waiting.is_empty() {
            match to.write(&self.waiting[..self.waiting.len().min(PIPE_HOLDS)]) {
                // A Windows pipe without the room for it: it goes once its reader made some.
                Ok(0) => return Ok(()),
                Ok(n) => {
                    self.waiting.drain(..n);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

/// AnswerFilter: Discord's bytes on their way to a game while Discord's answer to a frame of Duvet's own, by its nonce,
/// is awaited: whole frames only, and not that one, which the game never asked for. Once it came, or a frame is over
/// MAX_FRAME, too long to follow, the bytes go as they come. It starts between two of Discord's frames.
struct AnswerFilter {
    nonce: String,
    /// Part of a frame, at most 8 + MAX_FRAME bytes of it.
    held: Vec<u8>,
    /// Whether the bytes go as they come from now on: nothing is held then.
    done: bool,
    /// Discord's answer, once it came.
    answer: Option<Value>,
}

impl AnswerFilter {
    fn new(nonce: String) -> Self {
        Self { nonce, held: vec![], done: false, answer: None }
    }

    /// The bytes for the game that `chunk` completes: those held before it go first.
    fn push(&mut self, chunk: &[u8]) -> Vec<u8> {
        if self.done {
            return chunk.to_vec();
        }
        self.held.extend_from_slice(chunk);
        let mut at = 0;
        while let Some(head) = self.held.get(at..at + 8) {
            let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
            let end = at + 8 + len;
            if len > MAX_FRAME {
                self.done = true;
                return std::mem::take(&mut self.held);
            }
            let Some(frame) = self.held.get(at..end) else { break };
            if frame[..4] == op::FRAME.to_le_bytes() {
                let message = serde_json::from_slice::<Value>(&frame[8..]).ok();
                self.answer = message.filter(|m| m["nonce"].as_str() == Some(&self.nonce));
                if self.answer.is_some() {
                    self.done = true;
                    self.held.drain(at..end);
                    return std::mem::take(&mut self.held);
                }
            }
            at = end;
        }
        let rest = self.held.split_off(at);
        std::mem::replace(&mut self.held, rest)
    }
}

/// What a peer said, for the log: a number, or a string's start with nothing but printable ASCII.
fn printable(said: &Value) -> String {
    match said {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.chars().take(200).map(|c| if (' '..='~').contains(&c) { c } else { '?' }).collect(),
        _ => "?".into(),
    }
}

/// One game's connection: relayed to Discord's pipe, or answered here when Discord doesn't run.
struct Link {
    id: u64,
    game: Stream,
    to_game: Outbox,
    discord: Option<(Stream, Outbox, FrameReader)>,
    answered: bool,
    frames: FrameReader,
    client_id: Option<String>,
    changes: Arc<AtomicU64>,
    /// The game's last activity, to carry to its next connection; none when it has none.
    last_activity: Option<Carried>,
    /// Whether `last_activity` came from the game's last connection and Discord is still to be sent it (`send_again`).
    again: bool,
    /// Discord's bytes while its answer to the frame Duvet sent it is awaited: that answer isn't the game's.
    own_answer: Option<AnswerFilter>,
    discord_spoke: bool,
    discord_ready: bool,
    discord_unclear: bool,
    /// An application by its ID: `lookup`, but in the tests.
    app: fn(&str) -> Option<App>,
}

impl Link {
    fn new(id: u64, game: Stream, discord: Option<Stream>, app: fn(&str) -> Option<App>) -> Self {
        Self {
            id,
            game,
            to_game: Outbox::default(),
            answered: discord.is_none(),
            discord: discord.map(|s| (s, Outbox::default(), FrameReader::default())),
            frames: FrameReader::default(),
            client_id: None,
            changes: Arc::default(),
            last_activity: None,
            again: false,
            own_answer: None,
            discord_spoke: false,
            discord_ready: false,
            discord_unclear: false,
            app,
        }
    }

    fn run(id: u64, game: Stream, stop: Arc<AtomicBool>, answered_list: Arc<Mutex<Vec<(u64, Arc<AtomicBool>)>>>) {
        if game.set_nonblocking(true).is_err() {
            return;
        }
        let end = Arc::new(AtomicBool::new(false));
        let mut link = Link::new(id, game, find_discord(), lookup);
        if link.answered {
            answered_list.lock().unwrap_or_else(|e| e.into_inner()).push((id, end.clone()));
        }
        let started = Instant::now();
        let why = loop {
            if stop.load(Ordering::SeqCst) {
                break None;
            }
            // Discord came up while this one was answered here: it ends, its activity carried to the game's next one.
            if end.load(Ordering::SeqCst) {
                link.carry();
                break Some("Discord is up");
            }
            if link.client_id.is_none() && started.elapsed() >= HANDSHAKE {
                break Some("no handshake");
            }
            match link.turn(&answered_list, &end) {
                Ok(true) => std::thread::sleep(Duration::from_millis(10)),
                Ok(false) => {}
                Err(why) => break Some(why),
            }
        };
        answered_list.lock().unwrap_or_else(|e| e.into_inner()).retain(|(i, _)| *i != id);
        link.changes.fetch_add(1, Ordering::SeqCst);
        ipc::set(id, None);
        if let Some(why) = why {
            log::info!("[Discord IPC] #{} ({}) closed: {why}", link.id, link.client_id.as_deref().unwrap_or("before its handshake"));
        }
    }

    /// What came from each side, read and passed on: whether the game sent nothing, or why the connection ends.
    fn turn(&mut self, answered_list: &Arc<Mutex<Vec<(u64, Arc<AtomicBool>)>>>, end: &Arc<AtomicBool>) -> Result<bool, &'static str> {
        let mut idle = true;
        let mut buf = [0u8; 8192];
        match read_now(&mut self.game, &mut buf) {
            Ok(0) => return Err("it closed"),
            Ok(n) => {
                idle = false;
                self.from_game(&buf[..n])?;
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            Err(_) => return Err("it failed"),
        }
        if let Some(why) = self.pump_discord(&mut buf, answered_list, end) {
            return Err(why);
        }
        self.send_again()?;
        self.to_game.flush(&mut self.game).map_err(|_| "it doesn't read")?;
        if let Some((d, out, _)) = self.discord.as_mut() {
            out.flush(d).map_err(|_| "Discord doesn't read")?;
        }
        Ok(idle)
    }

    /// What Discord sent, on to the game; Discord's end hands the game to Duvet when it can (discordClosed).
    fn pump_discord(&mut self, buf: &mut [u8], answered_list: &Arc<Mutex<Vec<(u64, Arc<AtomicBool>)>>>, end: &Arc<AtomicBool>) -> Option<&'static str> {
        let (discord, _, frames) = self.discord.as_mut()?;
        match read_now(discord, buf) {
            Ok(0) => self.discord_closed(answered_list, end),
            Ok(n) => {
                if !self.discord_unclear {
                    match frames.push(&buf[..n]) {
                        // One too long to follow, or Discord's own close: the game isn't Duvet's to answer then.
                        None => self.discord_unclear = true,
                        Some(fs) => {
                            for (op, message) in fs {
                                self.discord_spoke = true;
                                if op == op::CLOSE {
                                    self.discord_unclear = true;
                                } else if op == op::FRAME && message["evt"] == "READY" {
                                    self.discord_ready = true;
                                }
                            }
                        }
                    }
                }
                let for_game = self.without_own_answer(&buf[..n]);
                if !self.to_game.send(&for_game) {
                    return Some("it doesn't read what it's sent");
                }
                None
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => None,
            Err(_) => self.discord_closed(answered_list, end),
        }
    }

    /// Sends Discord the activity carried to this connection, which the game may not send again (#609): as the game sent
    /// it, with its pid, under a nonce of Duvet's own, whose answer is kept from the game. Once Discord said READY, and
    /// between two frames each way, so that neither side's bytes are cut; never once the game sent an activity itself,
    /// which is newer.
    fn send_again(&mut self) -> Result<(), &'static str> {
        if !self.again || !self.discord_ready || self.discord_unclear || self.frames.pending() {
            return Ok(());
        }
        let (Some((_, out, from_discord)), Some(last)) = (self.discord.as_mut(), self.last_activity.as_mut()) else { return Ok(()) };
        if from_discord.pending() {
            return Ok(());
        }
        self.again = false;
        let who = format!("#{} ({})", self.id, self.client_id.as_deref().unwrap_or(""));
        let nonce = format!("duvet-{}", uuid_v4());
        let frame = encode_frame(op::FRAME, &json!({ "cmd": "SET_ACTIVITY", "args": last.args, "nonce": nonce }));
        // Written out again, with Duvet's nonce, it may be longer than the game's frame was: no frame goes over the most
        // a game's own may have.
        if frame.len() > 8 + MAX_FRAME {
            log::info!("[Discord IPC] {who}: its last activity is too long to send Discord again");
            return Ok(());
        }
        if !out.send(&frame) {
            return Err("Discord doesn't read what it's sent");
        }
        last.for_discord = false; // until Discord takes it
        self.own_answer = Some(AnswerFilter::new(nonce));
        log::info!("[Discord IPC] {who}: sent Discord the activity its last connection had");
        Ok(())
    }

    /// `chunk` of Discord's without its answer to Duvet's frame. Once that came, Discord's bytes go as they come again.
    fn without_own_answer(&mut self, chunk: &[u8]) -> Vec<u8> {
        let Some(filter) = self.own_answer.as_mut() else { return chunk.to_vec() };
        let for_game = filter.push(chunk);
        if !filter.done {
            return for_game;
        }
        // No answer when the filter gave up on a frame too long to follow.
        if let Some(answer) = self.own_answer.take().and_then(|f| f.answer) {
            if answer["evt"] == "ERROR" {
                let (code, message) = (printable(&answer["data"]["code"]), printable(&answer["data"]["message"]));
                log::info!("[Discord IPC] #{} ({}): Discord refused the activity sent again: {code} {message}", self.id, self.client_id.as_deref().unwrap_or(""));
            } else if let Some(last) = self.last_activity.as_mut() {
                last.for_discord = true;
            }
        }
        for_game
    }

    /// Discord ended its side: Duvet answers the game from then on once it has had Discord's READY and Discord's bytes
    /// stopped between two frames; otherwise the connection ends, its activity carried.
    fn discord_closed(&mut self, answered_list: &Arc<Mutex<Vec<(u64, Arc<AtomicBool>)>>>, end: &Arc<AtomicBool>) -> Option<&'static str> {
        let pending = self.discord.as_ref().is_some_and(|(_, _, f)| f.pending());
        if self.client_id.is_none() || !self.discord_spoke || self.discord_unclear || pending {
            self.carry();
            return Some("Discord ended it");
        }
        self.discord = None;
        self.again = false;
        self.own_answer = None;
        self.answered = true;
        answered_list.lock().unwrap_or_else(|e| e.into_inner()).push((self.id, end.clone()));
        log::info!("[Discord IPC] #{} ({}): Discord ended its side, so it's answered here from now on", self.id, self.client_id.as_deref().unwrap_or(""));
        None
    }

    fn carry(&self) {
        if let (Some(id), Some(a)) = (&self.client_id, &self.last_activity) {
            let mut c = carried();
            c.retain(|_, (_, until)| *until > Instant::now());
            c.insert(id.clone(), (a.clone(), Instant::now() + CARRY));
        }
    }

    fn send(&mut self, op: u32, payload: &Value) -> Result<(), &'static str> {
        if self.to_game.send(&encode_frame(op, payload)) { Ok(()) } else { Err("it doesn't read what it's sent") }
    }

    /// The game's bytes: on to Discord when relayed; its handshake names its application, its activities are copied,
    /// and answered here it gets Discord's answers.
    fn from_game(&mut self, chunk: &[u8]) -> Result<(), &'static str> {
        if let Some((_, out, _)) = self.discord.as_mut() {
            if !out.send(chunk) {
                return Err("Discord doesn't read what it's sent");
            }
        }
        let frames = self.frames.push(chunk).ok_or("a frame over 64 KiB")?;
        for (op, message) in frames {
            let body = if message.is_object() { message.clone() } else { json!({}) };
            if op == op::HANDSHAKE {
                if self.client_id.is_some() {
                    continue;
                }
                if !body.get("client_id").is_some_and(is_snowflake) {
                    if !self.answered {
                        continue;
                    }
                    self.send(op::CLOSE, &json!({ "code": 4000, "message": "Invalid Client ID" }))?;
                    let _ = self.to_game.flush(&mut self.game);
                    return Err("a handshake without a client ID");
                }
                let id = body["client_id"].as_str().unwrap_or_default().to_string();
                self.client_id = Some(id.clone());
                // Its name and images, ahead of its first activity.
                let (ask, app) = (id.clone(), self.app);
                std::thread::spawn(move || app(&ask));
                if self.answered {
                    self.send(op::FRAME, &ready())?;
                }
                // The activity its last connection had, when Duvet ended that one: the game may not send it again, so
                // Duvet shows it, and sends it to Discord when this connection goes through it.
                let kept = carried().remove(&id).filter(|(_, until)| *until > Instant::now()).map(|(a, _)| a);
                if let Some(a) = kept {
                    self.copy_activity(&id, &a.args);
                    self.again = a.for_discord && !self.answered;
                    self.last_activity = Some(a);
                }
                continue;
            }
            if op == op::FRAME && body.get("cmd").and_then(Value::as_str) == Some("SET_ACTIVITY") {
                if let Some(id) = self.client_id.clone() {
                    // The game's own, which Discord has from it: the one carried is older.
                    self.again = false;
                    self.copy_activity(&id, body.get("args").unwrap_or(&Value::Null));
                }
            }
            if self.answered {
                match op {
                    op::PING => self.send(op::PONG, &message)?,
                    op::CLOSE => return Err("it said goodbye"),
                    op::FRAME => {
                        if self.client_id.is_none() {
                            return Err("a command before its handshake");
                        }
                        let nonce = body.get("nonce").cloned().unwrap_or(Value::Null);
                        let evt = body.get("evt").cloned().unwrap_or(Value::Null);
                        let args = body.get("args").filter(|a| a.is_object()).cloned().unwrap_or(json!({}));
                        if let Some(reply) = answer(body.get("cmd").and_then(Value::as_str), &evt, &nonce, &args) {
                            self.send(op::FRAME, &reply)?;
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// copyActivity: the game's activity with its application's name and images, once the application is looked up;
    /// looked up again later when it wasn't named or its images weren't listed, as the game may never send it again.
    fn copy_activity(&mut self, client_id: &str, args: &Value) {
        let change = self.changes.fetch_add(1, Ordering::SeqCst) + 1;
        let activity = args.get("activity").filter(|a| a.is_object()).cloned();
        self.last_activity = activity.is_some().then(|| Carried { args: args.clone(), for_discord: true });
        let Some(activity) = activity else {
            ipc::set(self.id, None);
            return;
        };
        let (id, client, changes, app_of) = (self.id, client_id.to_string(), self.changes.clone(), self.app);
        std::thread::spawn(move || {
            loop {
                let app = app_of(&client);
                if changes.load(Ordering::SeqCst) != change {
                    return;
                }
                ipc::set(id, duvet_activity(&activity, &client, app.as_ref()));
                if app.is_some_and(|a| a.assets.is_some()) {
                    return;
                }
                std::thread::sleep(APP_RETRY);
                if changes.load(Ordering::SeqCst) != change {
                    return;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_read_however_they_are_cut() {
        let a = encode_frame(op::HANDSHAKE, &json!({ "v": 1, "client_id": "123" }));
        let b = encode_frame(op::FRAME, &json!({ "cmd": "SET_ACTIVITY" }));
        let all = [a.clone(), b.clone()].concat();
        let mut r = FrameReader::default();
        assert_eq!(r.push(&all[..5]).unwrap(), vec![]);
        assert!(r.pending());
        let got = r.push(&all[5..]).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], (op::HANDSHAKE, json!({ "v": 1, "client_id": "123" })));
        assert!(!r.pending());
        let mut big = 1u32.to_le_bytes().to_vec();
        big.extend_from_slice(&((MAX_FRAME + 1) as u32).to_le_bytes());
        assert!(FrameReader::default().push(&big).is_none());
    }

    #[test]
    fn a_games_activity_takes_its_applications_name_and_images() {
        let app = app_from(Some(&json!({ "name": "osu!" })), Some(&json!([{ "name": "logo", "id": "555" }, { "name": "x", "id": "no" }]))).unwrap();
        assert_eq!(app.assets.as_ref().unwrap().len(), 1);
        assert_eq!(asset_image(Some(&json!("logo")), "42", &app).as_deref(), Some("https://cdn.discordapp.com/app-assets/42/555.png"));
        assert_eq!(asset_image(Some(&json!("LOGO")), "42", &app).as_deref(), Some("https://cdn.discordapp.com/app-assets/42/555.png"));
        assert_eq!(asset_image(Some(&json!("mp:external/abc.png")), "42", &app).as_deref(), Some("https://media.discordapp.net/external/abc.png"));
        assert_eq!(asset_image(Some(&json!("https://x.example/a.png")), "42", &app).as_deref(), Some("https://x.example/a.png"));
        assert_eq!(asset_image(Some(&json!("777")), "42", &app).as_deref(), Some("https://cdn.discordapp.com/app-assets/42/777.png"));
        assert_eq!(asset_image(Some(&json!("unknown key")), "42", &app), None);
        let a = duvet_activity(&json!({ "details": "Playing a map", "timestamps": { "start": 1700000000 }, "assets": { "large_image": "logo", "large_text": "osu!" } }), "42", Some(&app)).unwrap();
        assert_eq!(a["name"], "osu!");
        assert_eq!(a["timestamps"]["start"], json!(1_700_000_000_000i64));
        assert_eq!(a["assets"]["large_image"], "https://cdn.discordapp.com/app-assets/42/555.png");
        assert!(duvet_activity(&json!({}), "42", None).is_none());
        assert!(app_from(Some(&json!({ "name": " " })), None).is_none());
    }

    #[test]
    fn answered_here_it_answers_as_discord_does() {
        let r = answer(Some("SET_ACTIVITY"), &Value::Null, &json!("n1"), &json!({ "activity": { "details": "x" } })).unwrap();
        assert_eq!(r, json!({ "cmd": "SET_ACTIVITY", "data": { "details": "x" }, "evt": null, "nonce": "n1" }));
        let r = answer(Some("SUBSCRIBE"), &json!("ACTIVITY_JOIN"), &json!("n2"), &json!({})).unwrap();
        assert_eq!(r["data"], json!({ "evt": "ACTIVITY_JOIN" }));
        let r = answer(Some("AUTHORIZE"), &Value::Null, &Value::Null, &json!({})).unwrap();
        assert_eq!(r["evt"], "ERROR");
        assert_eq!(r["data"]["code"], 4002);
        assert!(answer(None, &Value::Null, &Value::Null, &json!({})).is_none());
        assert!(is_snowflake(&json!("1234")) && !is_snowflake(&json!("12a")) && !is_snowflake(&json!(12)));
    }

    #[test]
    fn discords_answer_to_duvet_is_kept_from_the_game_however_its_bytes_are_cut() {
        let event = encode_frame(op::FRAME, &json!({ "cmd": "DISPATCH", "evt": "ACTIVITY_JOIN", "data": { "nonce": "duvet's" }, "nonce": null }));
        let reply = json!({ "cmd": "SET_ACTIVITY", "data": { "state": "Idle" }, "evt": null, "nonce": "duvet's" });
        let later = encode_frame(op::FRAME, &json!({ "cmd": "SET_ACTIVITY", "data": null, "evt": null, "nonce": "2" }));
        let all = [event.clone(), encode_frame(op::FRAME, &reply), later.clone()].concat();
        for cut in 0..=all.len() {
            let mut f = AnswerFilter::new("duvet's".into());
            let out = [f.push(&all[..cut]), f.push(&all[cut..])].concat();
            assert_eq!(out, [event.clone(), later.clone()].concat(), "cut at {cut}");
            assert_eq!(f.answer.as_ref(), Some(&reply));
        }
        // Whole frames only until the answer comes, and the bytes as they come from then on.
        let mut f = AnswerFilter::new("duvet's".into());
        assert_eq!(f.push(&event[..12]), b"");
        assert_eq!(f.push(&event[12..]), event);
        assert_eq!(f.push(&[encode_frame(op::FRAME, &reply), later[..12].to_vec()].concat()), later[..12]);
        assert_eq!(f.push(&later[12..14]), later[12..14]);
        // Not a frame that isn't JSON, nor Discord's close, whatever it says.
        let others = [[op::FRAME.to_le_bytes(), 3u32.to_le_bytes()].concat(), b"{x}".to_vec(), encode_frame(op::CLOSE, &reply)].concat();
        assert_eq!(AnswerFilter::new("duvet's".into()).push(&others), others);
        // A frame too long to follow goes as it comes, and so does what follows.
        let head = [op::FRAME.to_le_bytes(), (MAX_FRAME as u32 + 1).to_le_bytes()].concat();
        let mut f = AnswerFilter::new("duvet's".into());
        assert_eq!(f.push(&[event.clone(), head.clone()].concat()), [event, head].concat());
        assert!(f.done && f.answer.is_none());
    }

    /// Both ends of a connection, as a game and Duvet, or Duvet and Discord, have them.
    fn pair() -> (Stream, Stream) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let pipe = format!("duvet-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst));
        let pipe = if cfg!(windows) { pipe } else { std::env::temp_dir().join(pipe).display().to_string() };
        let listener = listen(pipe.clone()).unwrap();
        let ends = (Stream::connect(socket_name(pipe).unwrap()).unwrap(), accept(&listener).unwrap());
        ends.0.set_nonblocking(true).unwrap();
        ends
    }

    /// A game's connection to Duvet with both its other ends, gone through a turn at a time.
    struct Played {
        link: Link,
        game: Stream,
        discord: Option<Stream>,
    }

    impl Played {
        /// Relayed to a Discord, or answered by Duvet, with the game's handshake sent.
        fn new(client_id: &str, relayed: bool) -> Self {
            let (game, near) = pair();
            let (discord, far) = if relayed { Some(pair()).unzip() } else { (None, None) };
            let mut played = Self { link: Link::new(0, near, far, |_| None), game, discord };
            played.game_sends(op::HANDSHAKE, json!({ "v": 1, "client_id": client_id }));
            played
        }

        fn turn(&mut self) {
            self.link.turn(&Arc::default(), &Arc::default()).unwrap();
        }

        /// A piece at a time, each read before the next: a socket's buffer may hold only a few KiB.
        fn game_sends(&mut self, op: u32, payload: Value) {
            for piece in encode_frame(op, &payload).chunks(4096) {
                self.game.write_all(piece).unwrap();
                self.turn();
            }
        }

        fn discord_sends(&mut self, payload: Value) {
            self.discord.as_mut().unwrap().write_all(&encode_frame(op::FRAME, &payload)).unwrap();
            self.turn();
        }

        /// The messages the game got, since it last looked.
        fn game_got(&mut self) -> Vec<Value> {
            got(&mut self.game)
        }

        fn discord_got(&mut self) -> Vec<Value> {
            got(self.discord.as_mut().unwrap())
        }
    }

    fn got(end: &mut Stream) -> Vec<Value> {
        let (mut all, mut buf) = (vec![], [0u8; 8192]);
        while let Ok(n @ 1..) = end.read(&mut buf) {
            all.extend_from_slice(&buf[..n]);
        }
        let mut frames = FrameReader::default();
        let got = frames.push(&all).unwrap().into_iter().map(|(_, message)| message).collect();
        assert!(!frames.pending(), "part of a frame");
        got
    }

    fn set_activity(state: &str, nonce: &str) -> Value {
        json!({ "cmd": "SET_ACTIVITY", "args": { "pid": 4242, "activity": { "state": state } }, "nonce": nonce })
    }

    /// The game's connection ends as Discord comes up, with `state` as its activity.
    fn hand_over(client_id: &str, state: &str) {
        let mut answered = Played::new(client_id, false);
        answered.game_sends(op::FRAME, set_activity(state, "1"));
        answered.link.carry();
    }

    /// The nonce of the activity Duvet sent Discord by itself, the last thing Discord got.
    fn sent_again(discord_got: &[Value]) -> Option<String> {
        let last = discord_got.last()?;
        let nonce = last["nonce"].as_str().filter(|n| n.starts_with("duvet-"))?;
        assert_eq!(*last, set_activity("Idle", nonce));
        Some(nonce.into())
    }

    #[test]
    fn a_connection_lasts_while_its_game_says_nothing() {
        let Played { mut link, game, discord } = Played::new("6090", true);
        let mut turn = || link.turn(&Arc::default(), &Arc::default());
        assert_eq!(turn(), Ok(true));
        drop(game);
        // A Windows pipe closes a moment after.
        let until = Instant::now() + Duration::from_secs(5);
        while turn() == Ok(true) && Instant::now() < until {}
        assert_eq!(turn(), Err("it closed"));
        drop(discord);
    }

    #[test]
    fn what_a_reader_has_no_room_for_waits_for_it() {
        let (mut game, mut near) = pair();
        let mut out = Outbox::default();
        let all: Vec<u8> = (0..MAX_WAITING).map(|i| (i / 251) as u8).collect();
        assert!(out.send(&all));
        out.flush(&mut near).unwrap();
        assert!(!out.waiting.is_empty());
        let (mut got, mut buf) = (vec![], [0u8; 8192]);
        while got.len() < all.len() {
            let n = read_now(&mut game, &mut buf).unwrap();
            got.extend_from_slice(&buf[..n]);
            out.flush(&mut near).unwrap();
        }
        assert!(got == all);
    }

    /// Discord's library reads a frame's length, then its JSON, and drops the connection unless it's all there.
    #[cfg(windows)]
    #[test]
    fn a_frame_is_there_whole_for_a_windows_game() {
        let (mut game, mut near) = pair();
        let frame = encode_frame(op::FRAME, &json!("x".repeat(60 << 10)));
        let mut out = Outbox::default();
        assert!(out.send(&frame));
        out.flush(&mut near).unwrap();
        assert_eq!(game.read(&mut vec![0; 2 * MAX_FRAME]).unwrap(), frame.len());
    }

    #[test]
    fn a_game_handed_over_to_discord_has_its_activity_sent_there_once() {
        hand_over("6091", "Idle");
        let mut next = Played::new("6091", true);
        // Not before Discord's READY.
        assert_eq!(next.discord_got(), [json!({ "v": 1, "client_id": "6091" })]);
        next.discord_sends(ready());
        let nonce = sent_again(&next.discord_got()).unwrap();
        assert_eq!(next.game_got(), [ready()]);
        // Discord's answer isn't the game's; the one to the game's own next command is.
        next.discord_sends(json!({ "cmd": "SET_ACTIVITY", "data": {}, "evt": null, "nonce": nonce }));
        next.game_sends(op::FRAME, set_activity("Playing", "2"));
        let reply = json!({ "cmd": "SET_ACTIVITY", "data": {}, "evt": null, "nonce": "2" });
        next.discord_sends(reply.clone());
        assert_eq!(next.game_got(), [reply]);
        assert_eq!(next.discord_got(), [set_activity("Playing", "2")]);
    }

    #[test]
    fn the_games_own_activity_goes_before_the_one_it_had() {
        hand_over("6092", "Idle");
        let mut next = Played::new("6092", true);
        next.game_sends(op::FRAME, set_activity("Playing", "2"));
        next.discord_sends(ready());
        assert_eq!(sent_again(&next.discord_got()), None);
        // The newer one is the one its next connection has.
        next.link.carry();
        let (kept, _) = carried().remove("6092").unwrap();
        assert!(kept.for_discord && kept.args["activity"]["state"] == "Playing");
    }

    #[test]
    fn duvets_frame_goes_between_two_of_the_games() {
        hand_over("6093", "Idle");
        let mut next = Played::new("6093", true);
        let ping = encode_frame(op::PING, &json!("still there?"));
        next.game.write_all(&ping[..10]).unwrap();
        next.discord_sends(ready());
        // Half of the game's ping went to Discord: nothing goes into it.
        let mut buf = [0u8; 8192];
        let shake = encode_frame(op::HANDSHAKE, &json!({ "v": 1, "client_id": "6093" }));
        let n = next.discord.as_mut().unwrap().read(&mut buf).unwrap();
        assert_eq!(buf[..n], [shake, ping[..10].to_vec()].concat());
        next.game.write_all(&ping[10..]).unwrap();
        next.turn();
        let n = next.discord.as_mut().unwrap().read(&mut buf).unwrap();
        assert_eq!(buf[..ping.len() - 10], ping[10..]);
        assert!(sent_again(&[FrameReader::default().push(&buf[ping.len() - 10..n]).unwrap().remove(0).1]).is_some());
    }

    #[test]
    fn duvets_frame_waits_for_the_end_of_discords_and_for_a_connection_it_keeps() {
        hand_over("6098", "Idle");
        let mut next = Played::new("6098", true);
        next.discord_got();
        // Discord's READY with half of an event after it.
        let event = json!({ "cmd": "DISPATCH", "evt": "ACTIVITY_JOIN", "data": { "secret": "s" }, "nonce": null });
        let bytes = encode_frame(op::FRAME, &event);
        next.discord.as_mut().unwrap().write_all(&[encode_frame(op::FRAME, &ready()), bytes[..10].to_vec()].concat()).unwrap();
        next.turn();
        assert_eq!(next.discord_got(), Vec::<Value>::new());
        next.discord.as_mut().unwrap().write_all(&bytes[10..]).unwrap();
        next.turn();
        assert!(sent_again(&next.discord_got()).is_some());
        assert_eq!(next.game_got(), [ready(), event]);
        // With Discord's close of the connection after it, nothing goes.
        hand_over("6099", "Idle");
        let mut closed = Played::new("6099", true);
        closed.discord_got();
        closed.discord.as_mut().unwrap().write_all(&[encode_frame(op::FRAME, &ready()), encode_frame(op::CLOSE, &json!({ "code": 4000 }))].concat()).unwrap();
        closed.turn();
        assert_eq!(closed.discord_got(), Vec::<Value>::new());
    }

    #[test]
    fn an_activity_discord_didnt_take_isnt_sent_again() {
        // Refused, never answered, and taken: whether its next connection sends it.
        for (client_id, evt, again) in [("6094", Some(json!("ERROR")), false), ("6095", None, false), ("6096", Some(Value::Null), true)] {
            hand_over(client_id, "Idle");
            let mut next = Played::new(client_id, true);
            next.discord_sends(ready());
            let nonce = sent_again(&next.discord_got()).unwrap();
            if let Some(evt) = evt {
                next.discord_sends(json!({ "cmd": "SET_ACTIVITY", "data": { "code": 4000, "message": "no" }, "evt": evt, "nonce": nonce }));
            }
            next.link.carry();
            let mut third = Played::new(client_id, true);
            third.discord_sends(ready());
            assert_eq!(sent_again(&third.discord_got()).is_some(), again, "{client_id}");
            // Duvet shows it all the same.
            assert_eq!(third.link.last_activity.unwrap().args["activity"]["state"], "Idle");
        }
    }

    #[test]
    fn nothing_longer_than_a_games_own_frame_is_sent_again() {
        let room = MAX_FRAME - set_activity("", "1").to_string().len();
        hand_over("6097", &"x".repeat(room));
        let mut next = Played::new("6097", true);
        next.discord_sends(ready());
        assert_eq!(next.discord_got().len(), 1);
    }

    #[test]
    fn what_discord_says_of_a_refusal_is_one_readable_line() {
        assert_eq!(printable(&json!(4000)), "4000");
        assert_eq!(printable(&json!("a\n\u{1b}[31mb")), "a??[31mb");
        assert_eq!(printable(&json!("y".repeat(300))).len(), 200);
        assert_eq!(printable(&json!({})), "?");
    }
}
