//! stores/voiceNotePlayer.svelte.ts and lib/audio/waveform.ts: one voice note plays at a time, over the system's output,
//! at its own speed (each note's kept for the session: 0.5 to 2, its pitch kept) and the app's voice-note volume
//! (`duvet_audio_volume`, 0 to 1). A note is fetched whole and decoded to samples (lib/audio/ogg.ts's repair needs no
//! counterpart: `audio::decode` reads every packet), its bars and length kept for its next player (50 notes), its
//! samples for the few notes played or analysed last. A URL that expires within 30 minutes is signed again first, 15 s
//! at most; a note asked for meanwhile, or a stop, wins.
//!
//! The state is the process's, read by every view as it draws; the windows draw again 30 times a second while a note
//! plays, and once whenever something changes.
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use gpui::App;

use crate::audio::decode::{self, Audio};

/// The bars a player draws.
pub const BAR_COUNT: usize = 50;
/// PLAYBACK_RATES.
pub const PLAYBACK_RATES: [f32; 7] = [0.5, 0.75, 1., 1.25, 1.5, 1.75, 2.];
const VOLUME_KEY: &str = "duvet_audio_volume";
const MAX_ANALYSES: usize = 50;
const MAX_SAMPLES: usize = 4;
const MAX_DECODES: usize = 2;
const RESIGN_THRESHOLD_SECS: i64 = 30 * 60;
const RESIGN_WAIT: Duration = Duration::from_secs(15);
/// A note is a file the API took: 32 MiB at most.
const MAX_BYTES: u64 = 32 * 1024 * 1024;

/// VoiceNoteState: what plays, as the bar and the players show it.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteState {
    pub attachment_id: String,
    /// The author's name, "" for one the app doesn't know.
    pub author_name: String,
    /// The room's name, "" where there's none (a conversation), `None` for a room the app doesn't know.
    pub channel_name: Option<String>,
    /// An audio file's name (AudioFilePlayer's), shown in the bar in the author's place.
    pub filename: Option<String>,
    /// The message it's in, which the bar's menu jumps to (#445); none where the player doesn't know it.
    pub link: Option<crate::chat::context_menus::MessageLink>,
    pub playing: bool,
    pub current: f64,
    pub duration: f64,
}

/// A note's bars and length, from its analysis.
#[derive(Clone, Debug)]
pub struct Analysis {
    pub bars: Vec<f32>,
    pub duration: f64,
}

struct Playing {
    state: NoteState,
    samples: Arc<Audio>,
    sink: Option<rodio::Sink>,
    /// Where in the note the sink started, and at what speed it plays.
    from: f64,
    rate: f32,
    /// How long it has played since `from`: what it played before its last pause, and since when it plays now. The
    /// clock, not the device, says where it is, so a system with no output shows it play through all the same.
    banked: f64,
    started: Option<std::time::Instant>,
}

impl Playing {
    fn position(&self) -> f64 {
        let ran = self.banked + self.started.map(|s| s.elapsed().as_secs_f64()).unwrap_or(0.);
        (self.from + ran * self.rate as f64).min(self.state.duration)
    }
}

#[derive(Default)]
struct Store {
    now: Option<Playing>,
    /// The note asked for last while it's fetched, decoded or signed again, with where a seek meanwhile starts it.
    waiting: Option<(String, Option<f64>)>,
    rates: HashMap<String, f32>,
    analyses: VecDeque<(String, Analysis)>,
    samples: VecDeque<(String, Arc<Audio>)>,
    analysing: HashSet<String>,
    decodes: usize,
}

fn store() -> std::sync::MutexGuard<'static, Store> {
    static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
    STORE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// How many times a note was asked to play: one that waits can tell whether another was asked for meanwhile.
static REQUESTS: AtomicU64 = AtomicU64::new(0);

/// Wakes the redraw loop.
static WAKE: OnceLock<smol::channel::Sender<()>> = OnceLock::new();

fn redraw() {
    if let Some(tx) = WAKE.get() {
        let _ = tx.try_send(());
    }
}

/// The loop that draws the windows again: on every change, and 30 times a second while a note plays; a note that
/// played to its end stops there.
pub fn init(cx: &mut App) {
    let (tx, rx) = smol::channel::bounded::<()>(16);
    let _ = WAKE.set(tx);
    cx.spawn(async move |cx| {
        loop {
            if playing() {
                cx.background_executor().timer(Duration::from_millis(33)).await;
                while rx.try_recv().is_ok() {}
            } else if rx.recv().await.is_err() {
                return;
            }
            stop_if_ended();
            if cx.update(|cx| cx.refresh_windows()).is_err() {
                return;
            }
        }
    })
    .detach();
}

fn playing() -> bool {
    store().now.as_ref().is_some_and(|p| p.state.playing)
}

fn stop_if_ended() {
    let mut s = store();
    let ended = s.now.as_ref().is_some_and(|p| p.state.playing && p.started.is_some() && p.position() >= p.state.duration);
    if ended {
        s.now = None;
    }
}

/// The note playing (or paused) now, where it is.
pub fn note() -> Option<NoteState> {
    let s = store();
    let p = s.now.as_ref()?;
    let mut state = p.state.clone();
    state.current = p.position();
    Some(state)
}

/// getAttachmentRate.
pub fn rate_of(attachment_id: &str) -> f32 {
    store().rates.get(attachment_id).copied().unwrap_or(1.)
}

/// cyclePlaybackRate: the note's next speed; the note playing goes on at it from where it is.
pub fn cycle_rate(attachment_id: &str) {
    let next = {
        let mut s = store();
        let current = s.rates.get(attachment_id).copied().unwrap_or(1.);
        let i = PLAYBACK_RATES.iter().position(|r| *r == current).unwrap_or(2);
        let next = PLAYBACK_RATES[(i + 1) % PLAYBACK_RATES.len()];
        s.rates.insert(attachment_id.to_string(), next);
        next
    };
    if note().is_some_and(|n| n.attachment_id == attachment_id) {
        restart(None, Some(next));
    }
    redraw();
}

/// The voice-note volume, 0 to 1.
pub fn volume() -> f32 {
    crate::storage::Storage::shared().get(VOLUME_KEY).and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite()).unwrap_or(1.).clamp(0., 1.)
}

/// audioVolume's setter: saved, and applied to the note playing.
pub fn set_volume(v: f32) {
    let v = v.clamp(0., 1.);
    crate::storage::Storage::shared().set(VOLUME_KEY, &v.to_string());
    if let Some(sink) = store().now.as_ref().and_then(|p| p.sink.as_ref()) {
        sink.set_volume(v);
    }
    redraw();
}

/// A note's bars and length, once its analysis is in; it starts one (two at a time) the first time it's asked.
pub fn analysis(attachment_id: &str, src: &str, bar_count: usize) -> Option<Analysis> {
    let mut s = store();
    if let Some((_, a)) = s.analyses.iter().find(|(id, _)| id == attachment_id) {
        return Some(a.clone());
    }
    if attachment_id.is_empty() || !s.analysing.insert(attachment_id.to_string()) {
        return None;
    }
    drop(s);
    let (id, src) = (attachment_id.to_string(), src.to_string());
    std::thread::spawn(move || {
        take_turn();
        let got = load(&src);
        leave_turn();
        let mut s = store();
        s.analysing.remove(&id);
        match got {
            Ok(samples) => {
                let duration = samples.duration();
                let bars = decode::bars(&samples.mono(), bar_count).unwrap_or_else(|| decode::fallback_bars(&src, bar_count));
                keep(&mut s.analyses, MAX_ANALYSES, id.clone(), Analysis { bars, duration });
                keep(&mut s.samples, MAX_SAMPLES, id, samples);
            }
            Err(e) => log::warn!("[voice notes] {id} didn't load: {e}"),
        }
        drop(s);
        redraw();
    });
    None
}

fn keep<T>(list: &mut VecDeque<(String, T)>, max: usize, id: String, value: T) {
    list.retain(|(k, _)| *k != id);
    if list.len() >= max {
        list.pop_front();
    }
    list.push_back((id, value));
}

fn take_turn() {
    loop {
        {
            let mut s = store();
            if s.decodes < MAX_DECODES {
                s.decodes += 1;
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn leave_turn() {
    let mut s = store();
    s.decodes = s.decodes.saturating_sub(1);
}

/// The note's samples: fetched whole (`?stream=1`, through the API, as the source reads it) and decoded.
fn load(src: &str) -> Result<Arc<Audio>, String> {
    // A conversation's voice note or audio file: its bytes as this device's core opened them.
    if let Some(bytes) = crate::e2e::decrypted::bytes_of_src(src) {
        return Ok(Arc::new(decode::decode_any(bytes?)?));
    }
    let url = if src.contains('?') { format!("{src}&stream=1") } else { format!("{src}?stream=1") };
    let res = ureq::get(&url).timeout(Duration::from_secs(60)).call().map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(res.into_reader(), MAX_BYTES), &mut bytes).map_err(|e| e.to_string())?;
    Ok(Arc::new(decode::decode_any(bytes)?))
}

/// The URL's `exp`, in seconds since the epoch.
fn expiry(url: &str) -> Option<i64> {
    let at = url.find("?exp=").or_else(|| url.find("&exp="))? + 5;
    let digits: String = url[at..].chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn expiring_soon(url: &str, now: i64) -> bool {
    expiry(url).is_some_and(|exp| exp - now < RESIGN_THRESHOLD_SECS)
}

/// The note's URL signed again; the one it has when the API refuses or fails.
fn resigned(attachment_id: &str, src: &str) -> String {
    match crate::api::request("POST", &format!("/attachments/{attachment_id}/resign"), None, RESIGN_WAIT.as_millis() as u64) {
        Ok(v) => v.get("url").and_then(|u| u.as_str()).map(|u| format!("{}{u}", crate::common::host_url())).unwrap_or_else(|| src.to_string()),
        Err(_) => src.to_string(),
    }
}

/// playVoiceNote: the note from its start (or `at`), or, when it's the note playing, its pause or its play. It plays
/// once it has its samples, unless another note was asked for or a stop came meanwhile.
pub fn play(attachment_id: &str, src: &str, author_name: &str, channel_name: Option<&str>, filename: Option<&str>, link: Option<crate::chat::context_menus::MessageLink>, at: Option<f64>) {
    {
        let s = store();
        if s.waiting.as_ref().is_some_and(|(id, _)| id == attachment_id) {
            return;
        }
    }
    if note().is_some_and(|n| n.attachment_id == attachment_id) {
        match at {
            Some(t) => seek(t),
            None => toggle(),
        }
        return;
    }
    let request = REQUESTS.fetch_add(1, Ordering::SeqCst) + 1;
    {
        let mut s = store();
        s.now = None;
        s.waiting = Some((attachment_id.to_string(), at));
    }
    redraw();
    let (id, src, author, channel, file) = (attachment_id.to_string(), src.to_string(), author_name.to_string(), channel_name.map(str::to_string), filename.map(str::to_string));
    std::thread::spawn(move || {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        let cached = store().samples.iter().find(|(k, _)| *k == id).map(|(_, v)| v.clone());
        let samples = match cached {
            Some(s) => Ok(s),
            None => {
                let src = if expiring_soon(&src, now) { resigned(&id, &src) } else { src.clone() };
                load(&src)
            }
        };
        let latest = REQUESTS.load(Ordering::SeqCst) == request;
        let mut s = store();
        let start_at = match &s.waiting {
            Some((w, seek)) if *w == id && latest => seek.unwrap_or(0.),
            _ => return,
        };
        s.waiting = None;
        let samples = match samples {
            Ok(v) => v,
            Err(e) => {
                log::warn!("[voice notes] {id} didn't play: {e}");
                drop(s);
                redraw();
                return;
            }
        };
        keep(&mut s.samples, MAX_SAMPLES, id.clone(), samples.clone());
        let duration = samples.duration();
        let rate = s.rates.get(&id).copied().unwrap_or(1.);
        let state = NoteState { attachment_id: id, author_name: author, channel_name: channel, filename: file, link, playing: true, current: start_at, duration };
        drop(s);
        let sink = sink_at(&samples, start_at, rate, true);
        let mut s = store();
        if REQUESTS.load(Ordering::SeqCst) != request {
            return;
        }
        s.now = Some(Playing { state, samples, sink, from: start_at, rate, banked: 0., started: Some(std::time::Instant::now()) });
        drop(s);
        redraw();
    });
}

/// A sink playing the note from `at` seconds at `rate`, paused unless `playing`; each channel stretched apart.
fn sink_at(audio: &Audio, at: f64, rate: f32, playing: bool) -> Option<rodio::Sink> {
    let handle = crate::sounds::output()?;
    let channels = audio.channels.max(1) as usize;
    let start = ((at.max(0.) * audio.rate as f64) as usize).min(audio.frames()) * channels;
    let rest = &audio.data[start..];
    let data = if channels == 1 {
        crate::audio::stretch::stretch(rest, rate)
    } else {
        let parts: Vec<Vec<f32>> = (0..channels).map(|c| crate::audio::stretch::stretch(&rest.iter().skip(c).step_by(channels).copied().collect::<Vec<_>>(), rate)).collect();
        let frames = parts.iter().map(Vec::len).min().unwrap_or(0);
        (0..frames).flat_map(|f| parts.iter().map(move |p| p[f])).collect()
    };
    let sink = rodio::Sink::try_new(&handle).map_err(|e| log::warn!("[voice notes] no player: {e}")).ok()?;
    sink.set_volume(volume());
    if !playing {
        sink.pause();
    }
    sink.append(rodio::buffer::SamplesBuffer::new(audio.channels.max(1), audio.rate, data));
    Some(sink)
}

/// The note playing again from `at` (else where it is), at `rate` (else its own), playing or paused as it was.
fn restart(at: Option<f64>, rate: Option<f32>) {
    let Some(current) = note() else { return };
    let (samples, playing, rate) = {
        let s = store();
        let Some(p) = s.now.as_ref() else { return };
        (p.samples.clone(), p.state.playing, rate.unwrap_or(p.rate))
    };
    let from = at.unwrap_or(current.current).clamp(0., current.duration);
    let request = REQUESTS.load(Ordering::SeqCst);
    let id = current.attachment_id.clone();
    {
        let mut s = store();
        if let Some(p) = s.now.as_mut() {
            p.sink = None;
            p.from = from;
            p.rate = rate;
            p.state.current = from;
            p.banked = 0.;
            p.started = None;
        }
    }
    std::thread::spawn(move || {
        let sink = sink_at(&samples, from, rate, playing);
        let mut s = store();
        match s.now.as_mut() {
            Some(p) if p.state.attachment_id == id && REQUESTS.load(Ordering::SeqCst) == request && p.from == from && p.rate == rate => {
                p.sink = sink;
                if p.state.playing {
                    p.started = Some(std::time::Instant::now());
                } else if let Some(sink) = &p.sink {
                    sink.pause();
                }
            }
            _ => {}
        }
        drop(s);
        redraw();
    });
}

/// toggleVoiceNote: the note playing paused, or the paused one playing on.
pub fn toggle() {
    let mut s = store();
    let Some(p) = s.now.as_mut() else { return };
    p.state.current = p.position();
    p.state.playing = !p.state.playing;
    if p.state.playing {
        p.started = Some(std::time::Instant::now());
    } else {
        p.banked += p.started.take().map(|s| s.elapsed().as_secs_f64()).unwrap_or(0.);
    }
    if let Some(sink) = &p.sink {
        if p.state.playing {
            sink.play();
        } else {
            sink.pause();
        }
    }
    drop(s);
    redraw();
}

/// seekVoiceNote: the note from `t`; a note still on its way starts there.
pub fn seek(t: f64) {
    {
        let mut s = store();
        if let Some((_, at)) = s.waiting.as_mut() {
            *at = Some(t);
            return;
        }
    }
    restart(Some(t), None);
    redraw();
}

/// stopVoiceNote.
pub fn stop() {
    REQUESTS.fetch_add(1, Ordering::SeqCst);
    let mut s = store();
    s.now = None;
    s.waiting = None;
    drop(s);
    redraw();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::decode::RATE;

    #[test]
    fn a_url_is_signed_again_within_half_an_hour_of_its_end() {
        assert_eq!(expiry("https://a/attachments/1?exp=1700000000&sig=x"), Some(1_700_000_000));
        assert_eq!(expiry("https://a/attachments/1?sig=x&exp=12"), Some(12));
        assert!(expiring_soon("/a?exp=1000", 1000 - 29 * 60));
        assert!(!expiring_soon("/a?exp=1000", 1000 - 31 * 60));
        assert!(!expiring_soon("/a", 0));
    }

    #[test]
    fn the_speeds_go_round() {
        cycle_rate("note-a");
        assert_eq!(rate_of("note-a"), 1.25);
        for _ in 0..4 {
            cycle_rate("note-a");
        }
        assert_eq!(rate_of("note-a"), 0.5);
        assert_eq!(rate_of("note-b"), 1.);
    }

    #[test]
    fn a_note_goes_on_at_its_new_speed() {
        let samples = Arc::new(Audio { channels: 1, rate: RATE, data: vec![0.1f32; RATE as usize * 6] });
        let state = NoteState { attachment_id: "note-c".into(), author_name: String::new(), channel_name: None, filename: None, link: None, playing: true, current: 0., duration: 6. };
        store().now = Some(Playing { state, samples, sink: None, from: 0., rate: 1., banked: 0., started: Some(std::time::Instant::now()) });
        std::thread::sleep(Duration::from_millis(300));
        cycle_rate("note-c");
        std::thread::sleep(Duration::from_millis(1500));
        stop_if_ended();
        let n = note().expect("still playing");
        assert!(n.playing);
        assert!(n.current > 0.3, "{}", n.current);
        assert_eq!(store().now.as_ref().map(|p| p.rate), Some(1.25));
    }
}
