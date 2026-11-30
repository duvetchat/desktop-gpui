//! VoiceChat.svelte's engine, audio first: a voice room's WebRTC connection to the gateway's SFU (webrtc-rs, on smol).
//!
//! Joining: a peer connection with the ICE servers READY gave, a sendrecv audio track (the microphone, as Opus) and a
//! recvonly video transceiver (the first screen shared, with no renegotiation), then VOICE_JOIN with its offer and a
//! VOICE_SYNC. VOICE_JOINED's answer makes the connection's negotiation ready: ICE candidates that came before it are
//! added then; the gateway's WEBRTC_RENEGOTIATE gets a WEBRTC_ANSWER, a renegotiation this side needs goes out as
//! WEBRTC_RENEGOTIATE_OFFER. A join unanswered in 15 s, or a connection that fails, leaves with a notice.
//!
//! Each person's audio track, by its stream (their user ID), is decoded into the mixer; their level, and the mic's,
//! say who speaks. Muted, the mic sends nothing (replaceTrack(null)); deafened, nothing plays and the mic is muted.
pub mod camera;
mod keyframes;
pub mod screen;
pub mod mic;
pub mod mixer;
pub mod video;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::App;
use serde_json::{Value, json};
use webrtc::media_stream::track_local::TrackLocal;
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::media_stream::MediaStreamTrack;
use webrtc::peer_connection::{
    MediaEngine, PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder, RTCIceCandidateInit, RTCIceServer, RTCPeerConnectionIceEvent,
    RTCPeerConnectionState, RTCSessionDescription, register_default_interceptors,
};
use webrtc::runtime::Runtime;

/// JOIN_TIMEOUT_MS.
const JOIN_TIMEOUT: Duration = Duration::from_secs(15);
/// How long an answered join may take to connect: a browser's ICE gives its checks about 30 s before the connection
/// fails, which leaves voice with a notice. The WebRTC library here fails a connection only once ICE checked a pair,
/// so one stuck before that (no pair to check) or in DTLS would stay "Connecting" for good without this.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// A level past this is speech, kept lit a moment after it falls.
const SPEAKING_LEVEL: f32 = 0.02;
const SPEAKING_HOLD: Duration = Duration::from_millis(300);

/// The connection's state, as voiceConnectionState has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Conn {
    #[default]
    New,
    Connecting,
    Connected,
    Failed,
}

/// What the views read of voice.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub room: Option<String>,
    pub conn: Conn,
    pub muted: bool,
    pub deafened: bool,
    /// isCameraOn: the camera opened and sent.
    pub camera: bool,
    /// isScreenSharing.
    pub screen: bool,
    /// serverVoice: what a moderator holds of the user's own voice in the room they're in (MuteMembers, desktop#672):
    /// their mute and their deafen, which they can't take off themselves. A call has none.
    pub server_muted: bool,
    pub server_deafened: bool,
}

#[derive(Default)]
struct Engine {
    snap: Snapshot,
    generation: u64,
    pc: Option<Arc<dyn PeerConnection>>,
    ready: bool,
    pending: Vec<RTCIceCandidateInit>,
    ice_servers: Vec<RTCIceServer>,
    me: Option<String>,
    mic: Option<mic::Mic>,
    /// Where the microphone's packets go while voice is on, so another microphone picked meanwhile feeds the same
    /// track.
    mic_tx: Option<smol::channel::Sender<mic::Packet>>,
    output: Option<Arc<mixer::Output>>,
    /// When each person (the user too) last spoke.
    spoke: HashMap<String, Instant>,
    /// The microphone's level as it last sent, for the user's own mouth.
    my_level: f32,
    /// Whether this voice is a conversation's call (its notices say "call"), not a room's.
    call: bool,
    /// The connection's camera sender, and the camera while it's on.
    camera_sending: Option<camera::Sending>,
    camera: Option<crate::capture::Capture>,
    /// The camera's mid, for every offer's `tracks`.
    camera_mid: Option<String>,
    /// The screen being shared.
    screen: Option<screen::Sharing>,
    /// A renegotiation asked for before VOICE_JOINED's answer: it goes once the answer is in.
    renegotiate_after_join: bool,
    /// takeCameraAfterMove: the join a moderator's VOICE_MOVE made while the camera was on, which turns it on again as
    /// it joins; a leave or another join first leaves none (desktop#672's fix).
    camera_after_move: Option<u64>,
}

fn engine() -> std::sync::MutexGuard<'static, Engine> {
    static E: OnceLock<Mutex<Engine>> = OnceLock::new();
    E.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn runtime() -> Arc<dyn Runtime> {
    static R: OnceLock<Arc<dyn Runtime>> = OnceLock::new();
    R.get_or_init(|| webrtc::runtime::default_runtime().expect("the smol runtime is compiled in")).clone()
}

/// What the engine hands the app: a gateway message, a notice, a sound, a redraw.
enum Out {
    Send(&'static str, Value),
    Notice(String),
    Sound(crate::sounds::Sound),
    Redraw,
}

static OUT: OnceLock<smol::channel::Sender<Out>> = OnceLock::new();

/// Voice's notices waiting for the app's view to show them (its toasts are its own).
static NOTICES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The notices voice has for the view, taken.
pub fn take_notices() -> Vec<String> {
    std::mem::take(&mut *NOTICES.lock().unwrap_or_else(|e| e.into_inner()))
}

fn out(o: Out) {
    if let Some(tx) = OUT.get() {
        let _ = tx.try_send(o);
    }
}

/// The app's side: the engine's messages sent on the gateway, its notices and sounds; the voice events handed to it;
/// the windows drawn again 20 times a second while voice is on, for the speaking rings.
pub fn init(cx: &mut App) {
    let (tx, rx) = smol::channel::unbounded::<Out>();
    let _ = OUT.set(tx);
    cx.spawn(async move |cx| {
        while let Ok(o) = rx.recv().await {
            let gone = cx
                .update(|cx| match o {
                    Out::Send(kind, data) => crate::store::store(cx).read(cx).send(kind, data),
                    Out::Notice(text) => {
                        NOTICES.lock().unwrap_or_else(|e| e.into_inner()).push(text);
                        cx.refresh_windows();
                    }
                    Out::Sound(s) => crate::sounds::play(s),
                    Out::Redraw => cx.refresh_windows(),
                })
                .is_err();
            if gone {
                return;
            }
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_millis(50)).await;
            if snapshot().room.is_some() && cx.update(|cx| cx.refresh_windows()).is_err() {
                return;
            }
        }
    })
    .detach();
    let store = crate::store::store(cx);
    cx.subscribe(&store, |store, ev: &crate::store::StoreEvent, cx| {
        if let crate::store::StoreEvent::Voice(kind, data) = ev {
            if kind == "READY" {
                ready(data, store.read(cx).state.me().map(str::to_string));
            } else if kind == "VOICE_MOVE" {
                let s = |k: &str| data.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
                moved(&s("from_room_id"), &s("room_id"));
            } else {
                handle(kind, data.clone());
            }
        }
    })
    .detach();
}

/// READY's ICE servers (STUN, and TURN with the user's credentials), and who the user is.
fn ready(data: &Value, me: Option<String>) {
    let servers = data.get("ice_servers").and_then(Value::as_array).map(|list| list.iter().filter_map(ice_server).collect()).unwrap_or_default();
    let mut e = engine();
    e.ice_servers = servers;
    e.me = me;
}

/// The gateway's candidate, as VoiceChat reads it: the gateway sends it as the JSON of the candidate in a string,
/// which is parsed; an object is taken as it is.
pub fn gateway_candidate(data: &Value) -> Option<RTCIceCandidateInit> {
    let c = data.get("candidate")?;
    match c {
        Value::String(text) => serde_json::from_str(text).ok(),
        other => serde_json::from_value(other.clone()).ok(),
    }
}

/// A candidate of the gateway's, added to the connection: one it refuses is logged.
async fn add_candidate(pc: &Arc<dyn PeerConnection>, c: RTCIceCandidateInit) {
    log::debug!("[voice] the gateway's candidate: {}", c.candidate);
    if let Err(err) = pc.add_ice_candidate(c).await {
        log::warn!("[voice] the gateway's candidate didn't take: {err}");
    }
}

/// An ICE server as a browser takes one: `urls` a string or a list, with its username and credential.
pub fn ice_server(v: &Value) -> Option<RTCIceServer> {
    let urls = match v.get("urls")? {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        _ => return None,
    };
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    Some(RTCIceServer { urls, username: s("username"), credential: s("credential") })
}

/// noiseSuppression: the setting, kept as `duvet_noise_suppression`.
pub fn noise_suppression() -> bool {
    crate::storage::Storage::shared().get("duvet_noise_suppression").is_none_or(|v| v != "false")
}

/// toggleNoiseSuppression.
pub fn toggle_noise_suppression() {
    let on = !noise_suppression();
    crate::storage::Storage::shared().set("duvet_noise_suppression", if on { "true" } else { "false" });
    mic::NOISE_SUPPRESSION.store(on, Ordering::SeqCst);
    out(Out::Redraw);
}

/// selectedMicId's change (switchMicrophone): the microphone picked, kept, and while voice is on, the one it sends
/// from, its track unchanged.
pub fn select_mic(id: &str) {
    crate::audio::input::set_chosen(id);
    let tx = engine().mic_tx.clone();
    let Some(tx) = tx else {
        out(Out::Redraw);
        return;
    };
    // The old one closes first: some systems open one input at a time.
    engine().mic = None;
    match mic::open(tx) {
        Ok(m) => engine().mic = Some(m),
        Err(e) => log::warn!("[voice] couldn't switch the microphone: {e}"),
    }
    out(Out::Redraw);
}

pub fn snapshot() -> Snapshot {
    engine().snap.clone()
}

/// Whether a person speaks now: their level (the user's own from the mic, while it sends) past speech, a moment held.
pub fn speaking(user: &str) -> bool {
    let mut e = engine();
    if mixer::level(user) > SPEAKING_LEVEL {
        e.spoke.insert(user.to_string(), Instant::now());
    }
    e.spoke.get(user).is_some_and(|at| at.elapsed() < SPEAKING_HOLD)
}

/// How open a person's mouth is (userAmplitudes): nothing below speech, then their level up to five times speech's,
/// 0 to 1, as the source takes a level's average over 10 to 50.
pub fn amplitude(user: &str) -> f32 {
    let level = {
        let e = engine();
        if e.me.as_deref() == Some(user) { e.my_level } else { mixer::level(user) }
    };
    mouth_of(level)
}

fn mouth_of(level: f32) -> f32 {
    if level > SPEAKING_LEVEL { (level / (SPEAKING_LEVEL * 5.)).min(1.) } else { 0. }
}

/// sendVoiceSync: the whole voice state; a field left out would turn it off.
fn sync(room: &str, snap: &Snapshot) {
    out(Out::Send("VOICE_SYNC", json!({ "room_id": room, "muted": snap.muted, "deafened": snap.deafened, "screen_sharing": snap.screen, "camera": snap.camera, "video_off": !incoming_video(), "watching": watching_now() })));
}

/// watchedStreams: the screen shares the user watches in the voice they're in, in the order they were opened.
static WATCHING: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn watching() -> Vec<String> {
    WATCHING.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// watchingNow: what VOICE_SYNC says: the list, or nothing while incoming video is off (the list kept for after).
fn watching_now() -> Vec<String> {
    if incoming_video() { watching() } else { vec![] }
}

/// startWatching: a screen share added to the list, and the gateway told, which then sends its video.
pub fn start_watching(user: &str) {
    {
        let mut w = WATCHING.lock().unwrap_or_else(|e| e.into_inner());
        if w.iter().any(|u| u == user) {
            return;
        }
        w.push(user.to_string());
    }
    resync();
}

/// stopWatching: out of the list at once, its frames let go of.
pub fn stop_watching(user: &str) {
    WATCHING.lock().unwrap_or_else(|e| e.into_inner()).retain(|u| u != user);
    video::forget(user);
    resync();
}

/// The whole voice state again, while in voice.
fn resync() {
    let e = engine();
    if let Some(room) = e.snap.room.clone() {
        let snap = e.snap.clone();
        drop(e);
        sync(&room, &snap);
    }
    out(Out::Redraw);
}

/// incomingVideo: whether this client receives anyone's camera or screen (on until turned off, for the session).
static INCOMING_VIDEO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn incoming_video() -> bool {
    INCOMING_VIDEO.load(Ordering::SeqCst)
}

/// The camera menu's Incoming video: the gateway hears of it with the next VOICE_SYNC, sent now while in voice.
pub fn toggle_incoming_video() {
    INCOMING_VIDEO.store(!incoming_video(), Ordering::SeqCst);
    let e = engine();
    if let Some(room) = e.snap.room.clone() {
        let snap = e.snap.clone();
        drop(e);
        sync(&room, &snap);
    }
    out(Out::Redraw);
}

/// toggleCamera.
pub fn toggle_camera() {
    camera::toggle();
}

/// voiceOutputVolume (`duvet_voice_output_volume`): how loud the others play, 0 to 1.
pub fn output_volume() -> f32 {
    crate::storage::Storage::shared().get("duvet_voice_output_volume").and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite()).map(|v| v.clamp(0., 1.)).unwrap_or(1.)
}

pub fn set_output_volume(v: f32) {
    let v = v.clamp(0., 1.);
    crate::storage::Storage::shared().set("duvet_voice_output_volume", &v.to_string());
    if let Some(o) = engine().output.clone() {
        o.set_volume(v);
    }
}

/// Losing Speak in the voice room mutes at once, and the gateway is told: when SpeakInVoice comes back it keeps
/// showing this client muted, which it stays until the user unmutes.
pub fn mute_without_speak() {
    let mut e = engine();
    if e.snap.muted {
        return;
    }
    e.snap.muted = true;
    if let Some(room) = e.snap.room.clone() {
        sync(&room, &e.snap);
    }
    out(Out::Redraw);
}

/// toggleMute: unmuting also undeafens. Muted by a moderator, their mute isn't the user's to take off, and the buttons
/// say so.
pub fn toggle_mute() {
    let mut e = engine();
    if e.snap.server_muted {
        return;
    }
    e.snap.muted = !e.snap.muted;
    if !e.snap.muted {
        e.snap.deafened = false;
    }
    mixer::set_deafened(e.snap.deafened);
    if let Some(room) = e.snap.room.clone() {
        sync(&room, &e.snap);
    }
    out(Out::Redraw);
}

/// toggleDeafen: deafening mutes the mic too; undeafening leaves it as it is.
pub fn toggle_deafen() {
    let mut e = engine();
    if e.snap.server_deafened {
        return;
    }
    e.snap.deafened = !e.snap.deafened;
    if e.snap.deafened {
        e.snap.muted = true;
    }
    mixer::set_deafened(e.snap.deafened);
    if let Some(room) = e.snap.room.clone() {
        sync(&room, &e.snap);
    }
    out(Out::Redraw);
}

/// The user's own voice state in `room`, as the gateway sent it: what a moderator holds of it (server_muted,
/// server_deafened), while it's the room they're in.
pub fn server_hold(room: &str, muted: bool, deafened: bool) {
    let mut e = engine();
    if e.snap.room.as_deref() != Some(room) || (e.snap.server_muted == muted && e.snap.server_deafened == deafened) {
        return;
    }
    e.snap.server_muted = muted;
    e.snap.server_deafened = deafened;
    out(Out::Redraw);
}

/// VOICE_MOVE: a moderator moved the user's voice to another room of the Space, and the gateway took them out of the one
/// they were in: the voice joins the new one, mute and deafen as they are, and the camera on again there if it was on.
pub fn moved(from: &str, to: &str) {
    let (here, camera) = {
        let e = engine();
        (e.snap.room.as_deref() == Some(from), e.snap.camera)
    };
    if !here {
        return;
    }
    {
        // The gateway took them out already: nothing to leave.
        let mut e = engine();
        e.snap.room = None;
    }
    join(to);
    if camera {
        let mut e = engine();
        e.camera_after_move = Some(e.generation);
    }
}

/// Joins a voice room (leaving the one the user is in first).
pub fn join(room: &str) {
    join_as(room, false);
}

/// Joins a conversation's call's voice.
pub fn join_call(conversation: &str) {
    join_as(conversation, true);
}

fn join_as(room: &str, call: bool) {
    let generation = {
        let mut e = engine();
        if e.snap.room.as_deref() == Some(room) {
            return;
        }
        e.call = call;
        e.snap.server_muted = false;
        e.snap.server_deafened = false;
        e.camera_after_move = None;
        if let Some(old) = e.snap.room.take() {
            out(Out::Send("VOICE_LEAVE", json!({ "room_id": old })));
        }
        close(&mut e);
        e.generation += 1;
        e.snap.room = Some(room.to_string());
        e.snap.conn = Conn::New;
        e.generation
    };
    out(Out::Redraw);
    measure_ping(generation);
    let room = room.to_string();
    runtime().spawn(Box::pin(async move {
        if let Err(err) = connect(room.clone(), generation).await {
            log::warn!("[voice] couldn't connect: {err}");
            if engine().generation == generation {
                out(Out::Notice(crate::i18n::t("call_connect_failed")));
                leave();
            }
        }
    }));
    // Unanswered for long, the join leaves rather than wait with the mic open.
    runtime().spawn(Box::pin(async move {
        smol::Timer::after(JOIN_TIMEOUT).await;
        let stale = {
            let e = engine();
            e.generation == generation && !e.ready && e.snap.room.is_some()
        };
        if stale {
            out(Out::Notice(crate::i18n::t("call_connect_failed")));
            leave();
        }
    }));
}

/// leaveVoice: VOICE_LEAVE, the connection closed, the mic and the voices let go of.
pub fn leave() {
    let mut e = engine();
    let Some(room) = e.snap.room.take() else { return };
    out(Out::Send("VOICE_LEAVE", json!({ "room_id": room })));
    e.snap.server_muted = false;
    e.snap.server_deafened = false;
    e.camera_after_move = None;
    close(&mut e);
    e.generation += 1;
    e.snap.conn = Conn::New;
    out(Out::Sound(crate::sounds::Sound::LeaveVc));
    out(Out::Redraw);
}

fn close(e: &mut Engine) {
    e.ready = false;
    e.pending.clear();
    e.mic = None;
    e.mic_tx = None;
    e.my_level = 0.;
    e.camera = None;
    e.camera_sending = None;
    e.camera_mid = None;
    e.snap.camera = false;
    e.screen = None;
    e.snap.screen = false;
    e.renegotiate_after_join = false;
    video::forget_all();
    WATCHING.lock().unwrap_or_else(|e| e.into_inner()).clear();
    e.output = None;
    mixer::forget_all();
    if let Some(pc) = e.pc.take() {
        runtime().spawn(Box::pin(async move {
            let _ = pc.close().await;
        }));
    }
}

/// The handler of one connection's events, by its generation: a newer join's connection replaces it.
struct Handler {
    room: String,
    generation: u64,
}

/// voicePing: the round trip to the API's health check while in voice, every 3 s; none until the first answer, or
/// when one fails. Each stretch in voice has its number: a measure that answers after it ended says nothing.
static PING: Mutex<Option<(u64, u32)>> = Mutex::new(None);
const PING_EVERY: Duration = Duration::from_secs(3);

pub fn ping() -> Option<u32> {
    let generation = engine().generation;
    PING.lock().unwrap_or_else(|e| e.into_inner()).filter(|(g, _)| *g == generation).map(|(_, ms)| ms)
}

fn measure_ping(generation: u64) {
    *PING.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let url = format!("{}/health", crate::common::host_url());
    std::thread::Builder::new()
        .name("voice-ping".into())
        .spawn(move || {
            let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(10)).build();
            while current(generation) && engine().snap.room.is_some() {
                let started = Instant::now();
                let answered = agent.get(&url).call().is_ok();
                let ms = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
                if !current(generation) {
                    break;
                }
                *PING.lock().unwrap_or_else(|e| e.into_inner()) = answered.then_some((generation, ms));
                out(Out::Redraw);
                std::thread::sleep(PING_EVERY);
            }
        })
        .ok();
}

/// How the ping reads: fine under 100 ms, slow under 250 ms, poor beyond; unmeasured counts as fine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PingLevel {
    Fine,
    Slow,
    Poor,
}

pub fn ping_level(ms: Option<u32>) -> PingLevel {
    match ms {
        None => PingLevel::Fine,
        Some(ms) if ms < 100 => PingLevel::Fine,
        Some(ms) if ms < 250 => PingLevel::Slow,
        Some(_) => PingLevel::Poor,
    }
}

/// pingLabel for a voice room: "Ping: N ms", or measuring.
pub fn ping_label() -> String {
    match ping() {
        Some(ms) => crate::i18n::tv("call_ping", &[("ping", (ms as i64).into())]),
        None => crate::i18n::t("call_ping_measuring"),
    }
}

fn current(generation: u64) -> bool {
    engine().generation == generation
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Handler {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        if !current(self.generation) {
            return;
        }
        if let Ok(init) = event.candidate.to_json() {
            log::debug!("[voice] this side's candidate: {}", init.candidate);
            out(Out::Send("WEBRTC_ICE_CANDIDATE", json!({ "room_id": self.room, "candidate": init })));
        }
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        if !current(self.generation) {
            return;
        }
        let conn = match state {
            RTCPeerConnectionState::Connected => Conn::Connected,
            RTCPeerConnectionState::Failed => Conn::Failed,
            RTCPeerConnectionState::Connecting => Conn::Connecting,
            _ => return,
        };
        engine().snap.conn = conn;
        out(Out::Redraw);
        if conn == Conn::Failed {
            out(Out::Notice(crate::i18n::t("call_connection_lost")));
            leave();
        }
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        if !current(self.generation) {
            return;
        }
        let stream = track.stream_id().await.to_string();
        let kind = track.kind().await;
        // A person's screen is the stream of their ID, their camera `<id>.camera`: decoded and drawn by the tiles.
        if kind == rtc::rtp_transceiver::rtp_sender::RtpCodecKind::Video {
            let generation = self.generation;
            runtime().spawn(Box::pin(async move {
                let last = Mutex::new(Instant::now() - Duration::from_secs(1));
                video::play(track, stream, move || current(generation), move || {
                    // One redraw a frame at most.
                    let mut at = last.lock().unwrap_or_else(|e| e.into_inner());
                    if at.elapsed() >= Duration::from_millis(30) {
                        *at = Instant::now();
                        out(Out::Redraw);
                    }
                })
                .await;
            }));
            return;
        }
        // A person's voice is the stream of their ID.
        if kind != rtc::rtp_transceiver::rtp_sender::RtpCodecKind::Audio || stream.contains('.') {
            return;
        }
        let generation = self.generation;
        // Each of a person's audio tracks plays apart (their voice, and their screen's sound): its own buffer.
        let stream = format!("{stream}#{}", track.track_id().await);
        runtime().spawn(Box::pin(async move {
            let Ok(mut decoder) = opus_pure::OpusDecoder::new(48_000, 1) else { return };
            let mut pcm = vec![0.0f32; opus_pure::MAX_PACKET_SAMPLES];
            while let Some(evt) = track.poll().await {
                if !current(generation) {
                    break;
                }
                if let TrackRemoteEvent::OnRtpPacket(packet) = evt {
                    if packet.payload.is_empty() {
                        continue;
                    }
                    match decoder.decode(&packet.payload, opus_pure::MAX_PACKET_SAMPLES, &mut pcm) {
                        Ok(n) => mixer::push(&stream, &pcm[..n]),
                        Err(err) => log::debug!("[voice] a packet of {stream} didn't decode: {err}"),
                    }
                }
            }
            mixer::forget(&stream);
        }));
    }
}

pub(super) fn opus_codec() -> rtc::rtp_transceiver::rtp_sender::RTCRtpCodec {
    rtc::rtp_transceiver::rtp_sender::RTCRtpCodec {
        mime_type: rtc::peer_connection::configuration::media_engine::MIME_TYPE_OPUS.to_string(),
        clock_rate: 48_000,
        channels: 2,
        sdp_fmtp_line: "minptime=10;useinbandfec=1".to_string(),
        rtcp_feedback: vec![],
    }
}

fn random_ssrc() -> u32 {
    static N: AtomicU64 = AtomicU64::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    let x = t ^ N.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::SeqCst);
    ((x >> 32) as u32) ^ (x as u32)
}

/// trackLabels: which of this client's transceivers carries what, by mid (the camera's).
fn track_labels(camera_mid: Option<&str>) -> Value {
    match camera_mid {
        Some(mid) => json!({ mid: "camera" }),
        None => json!({}),
    }
}

/// onnegotiationneeded: a track added or removed (the screen), offered again in the voice events' order, so it never
/// crosses an answer or the gateway's own offer; before VOICE_JOINED's answer it waits for it.
fn renegotiate() {
    handle("LOCAL_RENEGOTIATE", Value::Null);
}

/// connectWebRTC: the connection, its tracks and its offer, then VOICE_JOIN and VOICE_SYNC.
async fn connect(room: String, generation: u64) -> Result<(), String> {
    let mut media = MediaEngine::default();
    media.register_default_codecs().map_err(|e| e.to_string())?;
    let registry = register_default_interceptors(rtc::interceptor::Registry::new(), &mut media).map_err(|e| e.to_string())?;
    // The gateway's keyframe requests reach the camera's sender.
    let registry = registry.with(rtc::interceptor::Slot::from(keyframes::SLOT), keyframes::KeyframeRequests::default());
    let servers = engine().ice_servers.clone();
    let config = RTCConfigurationBuilder::new().with_ice_servers(servers).build();
    let pc = PeerConnectionBuilder::new()
        .with_configuration(config)
        .with_media_engine(media)
        .with_interceptor_registry(registry)
        .with_handler(Arc::new(Handler { room: room.clone(), generation }))
        .with_runtime(runtime())
        .with_udp_addrs(vec!["0.0.0.0:0"])
        .build()
        .await
        .map_err(|e| e.to_string())?;
    let pc: Arc<dyn PeerConnection> = Arc::new(pc);
    // The microphone's track; sendrecv even when nothing is sent, so unmuting needs no renegotiation.
    let ssrc = random_ssrc();
    let track = Arc::new(
        TrackLocalStaticSample::new(
            Instant::now(),
            MediaStreamTrack::new(
                "duvet-voice".to_string(),
                "duvet-voice-audio".to_string(),
                "voice".to_string(),
                rtc::rtp_transceiver::rtp_sender::RtpCodecKind::Audio,
                vec![rtc::rtp_transceiver::rtp_sender::RTCRtpEncodingParameters {
                    rtp_coding_parameters: rtc::rtp_transceiver::rtp_sender::RTCRtpCodingParameters { ssrc: Some(ssrc), ..Default::default() },
                    codec: opus_codec(),
                    ..Default::default()
                }],
            ),
        )
        .map_err(|e| e.to_string())?,
    );
    let sender = pc.add_track(track.clone() as Arc<dyn TrackLocal>).await.map_err(|e| e.to_string())?;
    // Receives the first screen shared in the room without a renegotiation.
    pc.add_transceiver_from_kind(
        rtc::rtp_transceiver::rtp_sender::RtpCodecKind::Video,
        Some(rtc::rtp_transceiver::RTCRtpTransceiverInit { direction: rtc::rtp_transceiver::RTCRtpTransceiverDirection::Recvonly, streams: vec![], send_encodings: vec![] }),
    )
    .await
    .map_err(|e| e.to_string())?;
    // After the recvonly one, so a screen goes there, never here.
    let (camera_transceiver, camera_sending) = camera::add(&pc, generation).await?;
    let offer = pc.create_offer(None).await.map_err(|e| e.to_string())?;
    pc.set_local_description(offer.clone()).await.map_err(|e| e.to_string())?;
    let camera_mid = camera_transceiver.mid().await.ok().flatten();
    let tracks = track_labels(camera_mid.as_deref());
    // A newer join (or a leave) came meanwhile: this connection goes.
    let snap = {
        let mut e = engine();
        if e.generation == generation {
            e.pc = Some(pc.clone());
            e.camera_sending = Some(camera_sending);
            e.camera_mid = camera_mid;
            e.snap.conn = Conn::Connecting;
            Some(e.snap.clone())
        } else {
            None
        }
    };
    let Some(snap) = snap else {
        let _ = pc.close().await;
        return Ok(());
    };
    out(Out::Send("VOICE_JOIN", json!({ "room_id": room, "offer": offer, "tracks": tracks, "video_off": !incoming_video() })));
    sync(&room, &snap);
    // The microphone, sent while unmuted once the answer came; its packets go on the track at the codec's payload type.
    mic::NOISE_SUPPRESSION.store(noise_suppression(), Ordering::SeqCst);
    let (tx, rx) = smol::channel::bounded::<mic::Packet>(50);
    engine().mic_tx = Some(tx.clone());
    match mic::open(tx) {
        Ok(m) => engine().mic = Some(m),
        // listening only: voice joins all the same, muted.
        Err(e) => {
            log::warn!("[voice] no microphone: {e}");
            out(Out::Notice(crate::i18n::t("call_mic_listening_only")));
            let mut e = engine();
            e.snap.muted = true;
        }
    }
    let me = engine().me.clone();
    runtime().spawn(Box::pin(async move {
        let mut payload_type = None;
        while let Ok(packet) = rx.recv().await {
            if !current(generation) {
                break;
            }
            let (ready, muted) = {
                let e = engine();
                // A moderator's mute keeps them still too: the gateway sends the user's voice to no one.
                (e.ready, e.snap.muted || e.snap.deafened || e.snap.server_muted)
            };
            if let Some(me) = &me {
                let mut e = engine();
                e.my_level = if muted { 0. } else { packet.level };
                if !muted && packet.level > SPEAKING_LEVEL {
                    e.spoke.insert(me.clone(), Instant::now());
                }
            }
            if !ready || muted {
                continue;
            }
            if payload_type.is_none() {
                payload_type = sender.get_parameters().await.ok().and_then(|p| p.rtp_parameters.codecs.first().map(|c| c.payload_type));
            }
            let Some(pt) = payload_type else { continue };
            let sample = rtc::media::Sample { data: bytes::Bytes::from(packet.data), duration: Duration::from_millis(20), ..rtc::media::Sample::new(Instant::now()) };
            if let Err(err) = track.sample_writer(ssrc, pt).write_sample(&sample).await {
                log::debug!("[voice] a packet didn't go: {err}");
            }
        }
    }));
    Ok(())
}

/// The gateway's voice events, handled one at a time in the order they came (VoiceChat's negotiation chain): an answer
/// and a renegotiation never cross.
fn handle(kind: &str, data: Value) {
    static EVENTS: OnceLock<smol::channel::Sender<(String, Value)>> = OnceLock::new();
    let tx = EVENTS.get_or_init(|| {
        let (tx, rx) = smol::channel::unbounded::<(String, Value)>();
        runtime().spawn(Box::pin(async move {
            while let Ok((kind, data)) = rx.recv().await {
                process(kind, data).await;
            }
        }));
        tx
    });
    let _ = tx.try_send((kind.to_string(), data));
}

/// A renegotiation that came before VOICE_JOINED's answer, which it waits for.
static DEFERRED: Mutex<Vec<(u64, Value)>> = Mutex::new(Vec::new());

async fn process(kind: String, data: Value) {
    {
        let (pc, generation, room) = {
            let e = engine();
            (e.pc.clone(), e.generation, e.snap.room.clone())
        };
        match kind.as_str() {
            "VOICE_JOINED" => {
                let Some(pc) = pc else { return };
                let Ok(answer) = serde_json::from_value::<RTCSessionDescription>(data.get("answer").cloned().unwrap_or(Value::Null)) else { return };
                for line in answer.sdp.lines().filter(|l| l.starts_with("a=candidate")) {
                    log::debug!("[voice] the answer's candidate: {line}");
                }
                if let Err(err) = pc.set_remote_description(answer).await {
                    log::warn!("[voice] the answer didn't take: {err}");
                    return;
                }
                let pending = {
                    let mut e = engine();
                    if e.generation != generation {
                        return;
                    }
                    e.ready = true;
                    e.output = mixer::start(output_volume());
                    mixer::set_deafened(e.snap.deafened);
                    std::mem::take(&mut e.pending)
                };
                for c in pending {
                    add_candidate(&pc, c).await;
                }
                let waiting: Vec<Value> = {
                    let mut d = DEFERRED.lock().unwrap_or_else(|e| e.into_inner());
                    let mine = d.iter().filter(|(g, _)| *g == generation).map(|(_, v)| v.clone()).collect();
                    d.clear();
                    mine
                };
                for offer in waiting {
                    Box::pin(process("WEBRTC_RENEGOTIATE".into(), offer)).await;
                }
                if std::mem::take(&mut engine().renegotiate_after_join) {
                    Box::pin(process("LOCAL_RENEGOTIATE".into(), Value::Null)).await;
                }
                // A voice a moderator moved here with the camera on turns it on again, as the camera button would.
                let camera_back = {
                    let mut e = engine();
                    e.camera_after_move.take_if(|g| *g == generation).is_some()
                };
                if camera_back {
                    camera::start();
                }
                // Answered, it connects within its time or fails as a browser's would.
                runtime().spawn(Box::pin(async move {
                    smol::Timer::after(CONNECT_TIMEOUT).await;
                    let stuck = {
                        let e = engine();
                        e.generation == generation && e.snap.room.is_some() && e.snap.conn != Conn::Connected
                    };
                    if stuck {
                        log::warn!("[voice] the connection didn't connect within {} s: it fails", CONNECT_TIMEOUT.as_secs());
                        engine().snap.conn = Conn::Failed;
                        out(Out::Notice(crate::i18n::t("call_connection_lost")));
                        leave();
                    }
                }));
                out(Out::Sound(crate::sounds::Sound::JoinVc));
                out(Out::Redraw);
            }
            "WEBRTC_ICE_CANDIDATE" => {
                let Some(pc) = pc else { return };
                let Some(c) = gateway_candidate(&data) else {
                    log::warn!("[voice] a candidate of the gateway's that doesn't read: {data}");
                    return;
                };
                let ready = {
                    let mut e = engine();
                    if !e.ready {
                        e.pending.push(c.clone());
                    }
                    e.ready
                };
                if ready {
                    add_candidate(&pc, c).await;
                }
            }
            "WEBRTC_RENEGOTIATE" => {
                let (Some(pc), Some(room)) = (pc, room) else { return };
                // Before VOICE_JOINED's answer, the connection still has its own offer out: it waits.
                if !engine().ready {
                    DEFERRED.lock().unwrap_or_else(|e| e.into_inner()).push((generation, data));
                    return;
                }
                let Ok(offer) = serde_json::from_value::<RTCSessionDescription>(data.get("offer").cloned().unwrap_or(Value::Null)) else { return };
                if let Err(err) = pc.set_remote_description(offer).await {
                    log::warn!("[voice] the gateway's offer didn't take: {err}");
                    return;
                }
                let answer = match pc.create_answer(None).await {
                    Ok(a) => a,
                    Err(err) => {
                        log::warn!("[voice] no answer to the gateway's offer: {err}");
                        return;
                    }
                };
                if pc.set_local_description(answer.clone()).await.is_ok() && current(generation) {
                    out(Out::Send("WEBRTC_ANSWER", json!({ "room_id": room, "answer": answer })));
                }
            }
            "WEBRTC_RENEGOTIATE_ANSWER" => {
                let Some(pc) = pc else { return };
                if let Ok(answer) = serde_json::from_value::<RTCSessionDescription>(data.get("answer").cloned().unwrap_or(Value::Null)) {
                    let _ = pc.set_remote_description(answer).await;
                }
            }
            "VOICE_VIDEO_REFUSED" => {
                if data.get("kind").and_then(Value::as_str) == Some("screen") {
                    screen::refused(&data);
                } else {
                    camera::refused(&data);
                }
            }
            "LOCAL_RENEGOTIATE" => {
                let (Some(pc), Some(room)) = (pc, room) else { return };
                let (ready, labels) = {
                    let mut e = engine();
                    if !e.ready {
                        e.renegotiate_after_join = true;
                    }
                    (e.ready, track_labels(e.camera_mid.as_deref()))
                };
                if !ready {
                    return;
                }
                let offer = match pc.create_offer(None).await {
                    Ok(o) => o,
                    Err(err) => {
                        log::warn!("[voice] no offer for the renegotiation: {err}");
                        return;
                    }
                };
                if let Err(err) = pc.set_local_description(offer.clone()).await {
                    log::warn!("[voice] the renegotiation's offer didn't take: {err}");
                    return;
                }
                if current(generation) {
                    out(Out::Send("WEBRTC_RENEGOTIATE_OFFER", json!({ "room_id": room, "offer": offer, "tracks": labels })));
                }
            }
            "VOICE_SESSION_REPLACED" => {
                // Only the room it's about: a newer join from another session, or the permission gone.
                if data.get("room_id").and_then(Value::as_str) != room.as_deref() {
                    return;
                }
                // "permissions": they can't be in it any more; "disconnected": a moderator disconnected them (desktop#672);
                // none: a newer join of theirs took it.
                let text = match data.get("reason").and_then(Value::as_str) {
                    Some("permissions") => crate::i18n::t("call_voice_room_lost"),
                    Some("disconnected") => crate::i18n::t("call_voice_disconnected"),
                    _ => crate::i18n::t("call_voice_moved"),
                };
                {
                    let mut e = engine();
                    e.snap.room = None;
                    close(&mut e);
                    e.generation += 1;
                    e.snap.conn = Conn::New;
                }
                out(Out::Notice(text));
                out(Out::Redraw);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_ping_reads_fine_slow_or_poor() {
        assert_eq!(ping_level(None), PingLevel::Fine);
        assert_eq!(ping_level(Some(99)), PingLevel::Fine);
        assert_eq!(ping_level(Some(100)), PingLevel::Slow);
        assert_eq!(ping_level(Some(249)), PingLevel::Slow);
        assert_eq!(ping_level(Some(250)), PingLevel::Poor);
    }

    #[test]
    fn the_mouth_opens_from_speech_to_five_times_it() {
        assert_eq!(mouth_of(0.01), 0.);
        assert!((mouth_of(0.05) - 0.5).abs() < 1e-6);
        assert_eq!(mouth_of(0.5), 1.);
    }

    use super::*;

    #[test]
    fn the_gateways_candidates_read_as_text_or_object() {
        let line = "candidate:1 1 udp 2130706431 45.77.6.83 50000 typ host";
        let text = json!({ "room_id": "r", "candidate": json!({ "candidate": line, "sdpMid": "0", "sdpMLineIndex": 0 }).to_string() });
        assert_eq!(gateway_candidate(&text).unwrap().candidate, line);
        let object = json!({ "candidate": { "candidate": line, "sdpMid": "0", "sdpMLineIndex": 0 } });
        assert_eq!(gateway_candidate(&object).unwrap().candidate, line);
        assert!(gateway_candidate(&json!({ "candidate": "not json" })).is_none());
    }

    #[test]
    fn ice_servers_read_as_a_browser_takes_them() {
        let s = ice_server(&json!({ "urls": "stun:stun.example:3478" })).unwrap();
        assert_eq!(s.urls, ["stun:stun.example:3478"]);
        let t = ice_server(&json!({ "urls": ["turn:a:3478", "turns:a:5349"], "username": "1:u", "credential": "x" })).unwrap();
        assert_eq!((t.urls.len(), t.username.as_str(), t.credential.as_str()), (2, "1:u", "x"));
        assert!(ice_server(&json!({ "urls": 3 })).is_none());
    }

    #[test]
    fn muting_and_deafening_go_together_as_the_sources() {
        let _voices = mixer::TEST_VOICES.lock().unwrap_or_else(|e| e.into_inner());
        toggle_deafen();
        let s = snapshot();
        assert!(s.deafened && s.muted);
        toggle_mute();
        let s = snapshot();
        assert!(!s.muted && !s.deafened);
    }
}
