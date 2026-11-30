//! src/bun/discord-ipc.ts: the activity games and apps send to Discord's Rich Presence pipe (#600). Discord's SDK
//! connects to the first of discord-ipc-0 to -9 that's there, so Duvet holds discord-ipc-0 while Settings → Activity
//! Privacy lets it (`duvet_share_game_activity`), and each connection's activity shows as an IPC app's does. With
//! Discord running, it's on the next free pipe: each connection is relayed to it byte for byte and its activity copied,
//! so both show it. Without Discord, Duvet answers as Discord would, and once Discord comes up it ends those
//! connections, so their games reconnect through the relay, their last activity carried a minute for them. An
//! activity comes without a name: it's its application's, which Discord's public API gives by client_id, with the IDs
//! of its images.
//!
//! Each connection is one thread over non-blocking sockets, so letting go of the pipe ends them all at once.
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{ListenerNonblockingMode, ListenerOptions, Stream};
use serde_json::{Map, Value, json};

use super::{fit_activity, images, ipc};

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

fn pipe_name(index: u32) -> std::io::Result<interprocess::local_socket::Name<'static>> {
    if cfg!(windows) {
        format!("discord-ipc-{index}").to_ns_name::<interprocess::local_socket::GenericNamespaced>()
    } else {
        format!("{}/discord-ipc-{index}", ipc::runtime_dir(|k| std::env::var(k).ok()).trim_end_matches('/')).to_fs_name::<interprocess::local_socket::GenericFilePath>()
    }
}

/// The first of Discord's pipes (1 to 9) that answers, non-blocking.
fn find_discord() -> Option<Stream> {
    (1..=9).find_map(|n| pipe_name(n).and_then(Stream::connect).ok()).filter(|s| s.set_nonblocking(true).is_ok())
}

/// freeToListen: nothing answers on discord-ipc-0. A socket file nothing listens on (a process that ended left it)
/// counts as free; a Windows pipe that refuses still has connections open, and doesn't.
fn free_to_listen() -> bool {
    match pipe_name(0).and_then(Stream::connect) {
        Ok(_) => false,
        Err(e) => e.kind() == ErrorKind::NotFound || (!cfg!(windows) && e.kind() == ErrorKind::ConnectionRefused),
    }
}

/// The pipe while it's wanted: its stop, and the connections answered here (which Discord coming up ends).
struct Pipe {
    stop: Arc<AtomicBool>,
}

static PIPE: Mutex<Option<Pipe>> = Mutex::new(None);

/// The activities of connections Duvet ended, by application, for each game's next connection.
fn carried() -> std::sync::MutexGuard<'static, HashMap<String, (Value, Instant)>> {
    static C: OnceLock<Mutex<HashMap<String, (Value, Instant)>>> = OnceLock::new();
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
            match pipe_name(0).and_then(|n| ListenerOptions::new().name(n).try_overwrite(true).nonblocking(ListenerNonblockingMode::Both).create_sync()) {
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
        match listener.accept() {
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
            match to.write(&self.waiting) {
                Ok(0) => return Err(ErrorKind::WriteZero.into()),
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
    last_activity: Option<Value>,
    discord_spoke: bool,
    discord_unclear: bool,
}

impl Link {
    fn run(id: u64, game: Stream, stop: Arc<AtomicBool>, answered_list: Arc<Mutex<Vec<(u64, Arc<AtomicBool>)>>>) {
        if game.set_nonblocking(true).is_err() {
            return;
        }
        let discord = find_discord().map(|s| (s, Outbox::default(), FrameReader::default()));
        let end = Arc::new(AtomicBool::new(false));
        let mut link = Link { id, game, to_game: Outbox::default(), answered: discord.is_none(), discord, frames: FrameReader::default(), client_id: None, changes: Arc::default(), last_activity: None, discord_spoke: false, discord_unclear: false };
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
            let mut idle = true;
            let mut buf = [0u8; 8192];
            match link.game.read(&mut buf) {
                Ok(0) => break Some("it closed"),
                Ok(n) => {
                    idle = false;
                    if let Err(why) = link.from_game(&buf[..n]) {
                        break Some(why);
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(_) => break Some("it failed"),
            }
            if let Some(why) = link.pump_discord(&mut buf, &answered_list, &end) {
                break Some(why);
            }
            if link.to_game.flush(&mut link.game).is_err() {
                break Some("it doesn't read");
            }
            if let Some((d, out, _)) = link.discord.as_mut() {
                if out.flush(d).is_err() {
                    break Some("Discord doesn't read");
                }
            }
            if idle {
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        answered_list.lock().unwrap_or_else(|e| e.into_inner()).retain(|(i, _)| *i != id);
        link.changes.fetch_add(1, Ordering::SeqCst);
        ipc::set(id, None);
        if let Some(why) = why {
            log::info!("[Discord IPC] #{} ({}) closed: {why}", link.id, link.client_id.as_deref().unwrap_or("before its handshake"));
        }
    }

    /// What Discord sent, on to the game; Discord's end hands the game to Duvet when it can (discordClosed).
    fn pump_discord(&mut self, buf: &mut [u8], answered_list: &Arc<Mutex<Vec<(u64, Arc<AtomicBool>)>>>, end: &Arc<AtomicBool>) -> Option<&'static str> {
        let (discord, _, frames) = self.discord.as_mut()?;
        match discord.read(buf) {
            Ok(0) => self.discord_closed(answered_list, end),
            Ok(n) => {
                if !self.to_game.send(&buf[..n]) {
                    return Some("it doesn't read what it's sent");
                }
                if !self.discord_unclear {
                    match frames.push(&buf[..n]) {
                        // One too long to follow, or Discord's own close: the game isn't Duvet's to answer then.
                        None => self.discord_unclear = true,
                        Some(fs) => {
                            for (op, _) in fs {
                                self.discord_spoke = true;
                                if op == op::CLOSE {
                                    self.discord_unclear = true;
                                }
                            }
                        }
                    }
                }
                None
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => None,
            Err(_) => self.discord_closed(answered_list, end),
        }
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
                let ask = id.clone();
                std::thread::spawn(move || {
                    lookup(&ask);
                });
                if self.answered {
                    self.send(op::FRAME, &ready())?;
                }
                // The activity its last connection had, when Duvet ended that one: the game may not send it again.
                let kept = carried().remove(&id).filter(|(_, until)| *until > Instant::now()).map(|(a, _)| a);
                if let Some(a) = kept {
                    self.copy_activity(&id, &json!({ "activity": a }));
                }
                continue;
            }
            if op == op::FRAME && body.get("cmd").and_then(Value::as_str) == Some("SET_ACTIVITY") {
                if let Some(id) = self.client_id.clone() {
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
        self.last_activity = activity.clone();
        let Some(activity) = activity else {
            ipc::set(self.id, None);
            return;
        };
        let (id, client, changes) = (self.id, client_id.to_string(), self.changes.clone());
        std::thread::spawn(move || {
            loop {
                let app = lookup(&client);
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
}
