//! The `<video>` elements of messages, embeds and components, as the process's: each by its key (a message's file, an
//! embed's video), fetched whole when it's first asked for (an attachment's `preload` shows its first picture; an
//! embed's `preload="none"` waits for its play), demuxed (`movie`), and played on a thread of its own that decodes each
//! picture and shows it when the clock reaches its time. The sound plays over the system's output from where the
//! picture is, at the element's volume; a seek starts both again from there. Several play at once, as `<video>`s do.
//!
//! The windows draw again on every new picture and change; a video that plays to its end stops there, its last
//! picture kept, and its next play starts it over.
//!
//! A video only shown has no player: its first picture is a picture of ui::picture's (`poster_of`), decoded at its
//! box's size and let go of as any picture there, and what its controls show before a play (its length, its sound, a
//! file no decoder here takes) is kept apart, small (`Facts`). A player comes with a play or a seek, holding the whole
//! file, its sound decoded and its picture at full size; one that's paused or ended and no longer on screen goes
//! (`let_go`), those seen longest ago first, past `PLAYERS_KEPT`. Each player kept for good held a room's videos
//! twice over, decoded and in the window's atlas, until the GPU ran out of memory.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::{App, RenderImage};

use super::movie::{self, Movie};

/// A file the API took: 32 MiB; the video proxy's whole answer the same.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub enum Load {
    Idle,
    Loading,
    Ready,
    /// The file couldn't be read, or holds what no decoder here takes.
    Failed,
}

/// What a view draws of a video.
#[derive(Clone)]
pub struct View {
    pub load: Load,
    pub frame: Option<Arc<RenderImage>>,
    pub playing: bool,
    /// Pressed play at least once: the poster gives way to the pictures.
    pub started: bool,
    pub ended: bool,
    pub position: f64,
    pub duration: f64,
    pub size: Option<(u32, u32)>,
    pub muted: bool,
    pub volume: f32,
    pub has_audio: bool,
    pub rate: f32,
}

struct Player {
    url: String,
    load: Load,
    movie: Option<Arc<Movie>>,
    frame: Option<Arc<RenderImage>>,
    playing: bool,
    started: bool,
    ended: bool,
    /// Where it is while paused, or where the clock started from.
    position: f64,
    clock: Option<Instant>,
    muted: bool,
    volume: f32,
    /// Playback speed: the clock runs at it, the sound stretched to it at its own pitch.
    rate: f32,
    sink: Option<rodio::Sink>,
    /// Which play the decode thread belongs to: a pause, a seek or a new play make it stop.
    turn: u64,
    /// Wanted to play before the file was in.
    play_when_ready: bool,
    /// Sought before the file was in: where, as a share of its length.
    seek_when_ready: Option<f32>,
    /// What the file takes once in: its samples and its sound, decoded.
    bytes: usize,
}

impl Player {
    fn now(&self) -> f64 {
        match self.clock {
            Some(at) => self.position + at.elapsed().as_secs_f64() * self.rate as f64,
            None => self.position,
        }
    }
}

fn store() -> std::sync::MutexGuard<'static, HashMap<String, Player>> {
    static S: OnceLock<Mutex<HashMap<String, Player>>> = OnceLock::new();
    S.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

static TURNS: AtomicU64 = AtomicU64::new(0);

/// The pictures replaced since the view last drew: their textures go (`Window::drop_image`).
static REPLACED: Mutex<Vec<Arc<RenderImage>>> = Mutex::new(Vec::new());

/// The pictures to let go of, taken.
pub fn take_replaced() -> Vec<Arc<RenderImage>> {
    std::mem::take(&mut *REPLACED.lock().unwrap_or_else(|e| e.into_inner()))
}

fn show(p: &mut Player, image: Arc<RenderImage>) {
    if let Some(old) = p.frame.replace(image) {
        REPLACED.lock().unwrap_or_else(|e| e.into_inner()).push(old);
    }
}
static WAKE: OnceLock<smol::channel::Sender<()>> = OnceLock::new();

fn redraw() {
    if let Some(tx) = WAKE.get() {
        let _ = tx.try_send(());
    }
}

/// The loop that draws the windows again when a picture or a state changes.
pub fn init(cx: &mut App) {
    let (tx, rx) = smol::channel::bounded::<()>(64);
    let _ = WAKE.set(tx);
    cx.spawn(async move |cx| {
        while rx.recv().await.is_ok() {
            // Several pictures at once are one redraw.
            cx.background_executor().timer(Duration::from_millis(8)).await;
            while rx.try_recv().is_ok() {}
            if cx.update(|cx| cx.refresh_windows()).is_err() {
                return;
            }
        }
    })
    .detach();
}

/// The keys of the videos playing now: their rows stay in their list's window (#865).
pub fn playing() -> Vec<String> {
    store().iter().filter(|(_, p)| p.playing).map(|(k, _)| k.clone()).collect()
}

/// What a view draws; a video never asked for is idle.
pub fn view(key: &str) -> View {
    let s = store();
    match s.get(key) {
        Some(p) => View {
            load: p.load.clone(),
            frame: p.frame.clone(),
            playing: p.playing,
            started: p.started,
            ended: p.ended,
            position: p.now().min(p.movie.as_ref().map(|m| m.duration).unwrap_or(f64::MAX)),
            duration: p.movie.as_ref().map(|m| m.duration).unwrap_or(0.),
            size: p.movie.as_ref().map(|m| (m.width, m.height)),
            muted: p.muted,
            volume: p.volume,
            has_audio: p.movie.as_ref().is_some_and(|m| m.audio.is_some()),
            rate: p.rate,
        },
        None => View { load: Load::Idle, frame: None, playing: false, started: false, ended: false, position: 0., duration: 0., size: None, muted: false, volume: 1., has_audio: false, rate: 1. },
    }
}

/// `preload`: the file fetched and its first picture decoded, once (`muted` for a gifv's element).
pub fn preload(key: &str, url: &str, muted: bool) {
    let mut s = store();
    if s.contains_key(key) {
        return;
    }
    s.insert(key.to_string(), Player { url: url.to_string(), load: Load::Loading, movie: None, frame: None, playing: false, started: false, ended: false, position: 0., clock: None, muted, volume: 1., rate: 1., sink: None, turn: 0, play_when_ready: false, seek_when_ready: None, bytes: 0 });
    drop(s);
    let (key, url) = (key.to_string(), url.to_string());
    std::thread::spawn(move || {
        let loaded = fetch(&url).and_then(|bytes| movie::demux(&bytes));
        let (movie, poster) = match loaded {
            Ok(m) => {
                let poster = first_picture(&m);
                (Some(Arc::new(m)), poster)
            }
            Err(err) => {
                log::warn!("[video] {url} didn't load: {err}");
                (None, None)
            }
        };
        let (play, seek) = {
            let mut s = store();
            let Some(p) = s.get_mut(&key) else { return };
            p.load = if movie.is_some() { Load::Ready } else { Load::Failed };
            p.bytes = movie.as_deref().map(movie_bytes).unwrap_or(0);
            let length = movie.as_ref().map(|m| m.duration).unwrap_or(0.);
            p.movie = movie;
            if p.frame.is_none() {
                p.frame = poster;
            }
            let ready = p.load == Load::Ready;
            let seek = p.seek_when_ready.take().filter(|_| ready).map(|f| (f as f64 * length).clamp(0., length));
            if let Some(t) = seek {
                p.position = t;
            }
            (std::mem::take(&mut p.play_when_ready) && ready, seek)
        };
        if play {
            start(&key);
        } else if let Some(t) = seek {
            seek_at(&key, t);
        }
        redraw();
    });
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    // A conversation's file: its bytes as this device's core opened them.
    if let Some(bytes) = crate::e2e::decrypted::bytes_of_src(url) {
        return bytes;
    }
    // A file of the API's that never changes, which its poster (ui::picture::poster) fetched already.
    if let Some(bytes) = crate::ui::picture::read_kept(url) {
        return Ok(bytes);
    }
    let res = ureq::get(url).timeout(Duration::from_secs(120)).call().map_err(|e| e.to_string())?;
    // One byte past the most it reads tells a longer file, cut there and not kept.
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(res.into_reader(), MAX_BYTES + 1), &mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        bytes.truncate(MAX_BYTES as usize);
    } else {
        crate::ui::picture::keep_on_disk(url, &bytes);
    }
    Ok(bytes)
}

/// What a file takes once demuxed: its samples, and its sound decoded.
fn movie_bytes(m: &Movie) -> usize {
    m.samples.iter().map(|s| s.data.len()).sum::<usize>() + m.audio.as_ref().map(|a| a.data.len() * std::mem::size_of::<f32>()).unwrap_or(0)
}

fn first_picture(m: &Movie) -> Option<Arc<RenderImage>> {
    first_decoded(m).map(image_of)
}

/// The first picture of the first 60 samples that gives one.
fn first_decoded(m: &Movie) -> Option<movie::Picture> {
    let mut decoder = movie::Decoder::new(m).ok()?;
    for s in m.samples.iter().take(60) {
        if let Some(p) = decoder.decode(s) {
            return Some(p);
        }
    }
    None
}

/// What a video's controls show before a play: its length, whether it has sound, its size, or that no decoder here
/// takes it (its play then hands it to the system's player).
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    pub duration: f64,
    pub has_audio: bool,
    pub size: (u32, u32),
    pub failed: bool,
}

/// The facts of the videos shown lately, by a hash of their address as ui::picture keeps it (an address is a few
/// hundred bytes, which every video shown kept twice): `FACTS_KEPT` at most, the oldest going first.
#[derive(Default)]
struct FactsKept {
    by_address: HashMap<u64, Facts>,
    order: std::collections::VecDeque<u64>,
}

const FACTS_KEPT: usize = 4096;

/// An address's key among the facts kept: 64 bits, which two of 4096 addresses share once in about 10^12 times.
fn facts_key(address: &str) -> u64 {
    use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
    BuildHasherDefault::<DefaultHasher>::default().hash_one(address)
}

impl FactsKept {
    fn note(&mut self, address: &str, facts: Facts) {
        let key = facts_key(address);
        if self.by_address.insert(key, facts).is_none() {
            self.order.push_back(key);
        }
        while self.order.len() > FACTS_KEPT {
            let Some(old) = self.order.pop_front() else { break };
            self.by_address.remove(&old);
        }
    }

    fn get(&self, address: &str) -> Option<&Facts> {
        self.by_address.get(&facts_key(address))
    }
}

fn facts_kept() -> std::sync::MutexGuard<'static, FactsKept> {
    static F: OnceLock<Mutex<FactsKept>> = OnceLock::new();
    F.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Notes a video's facts, as its poster is decoded (or fails to be).
pub fn note_facts(url: &str, facts: Facts) {
    facts_kept().note(&crate::ui::picture::kept_by(url), facts);
}

fn facts_of(url: &str) -> Option<Facts> {
    facts_kept().get(&crate::ui::picture::kept_by(url)).cloned()
}

/// A video's facts and its first picture, when one of its first 60 decodes, from its file's bytes (ui::picture's
/// poster loader, on a thread of its own), its sound not decoded. An error is a file no decoder here takes.
pub fn poster_of(bytes: &[u8]) -> Result<(Option<movie::Picture>, Facts), String> {
    let (m, has_audio) = movie::demux_pictures(bytes)?;
    let facts = Facts { duration: m.duration, has_audio, size: (m.width, m.height), failed: false };
    Ok((first_decoded(&m), facts))
}

/// What the element of a video draws: its player's, or, before any (`preload`), what its poster told of it.
pub fn view_of(key: &str, url: &str, preload: bool) -> View {
    let mut v = view(key);
    if v.load == Load::Idle && preload {
        if let Some(f) = facts_of(url) {
            v.load = if f.failed { Load::Failed } else { Load::Ready };
            v.duration = f.duration;
            v.has_audio = f.has_audio;
            v.size = Some(f.size);
        }
    }
    v
}

fn image_of(p: movie::Picture) -> Arc<RenderImage> {
    let buffer = image::RgbaImage::from_raw(p.width, p.height, p.bgra).unwrap_or_else(|| image::RgbaImage::new(p.width.max(1), p.height.max(1)));
    Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(buffer)]))
}

/// The play button: plays (from the start once it ended), or pauses.
pub fn toggle(key: &str, url: &str, muted: bool) {
    let playing = store().get(key).map(|p| p.playing);
    match playing {
        Some(true) => pause(key),
        Some(false) => start(key),
        None => {
            preload(key, url, muted);
            if let Some(p) = store().get_mut(key) {
                p.play_when_ready = true;
                p.started = true;
            }
            redraw();
        }
    }
}

fn start(key: &str) {
    let turn = TURNS.fetch_add(1, Ordering::SeqCst) + 1;
    let movie = {
        let mut s = store();
        let Some(p) = s.get_mut(key) else { return };
        let Some(movie) = p.movie.clone() else {
            p.play_when_ready = true;
            p.started = true;
            return;
        };
        if p.ended || p.position >= movie.duration {
            p.position = 0.;
        }
        p.ended = false;
        p.playing = true;
        p.started = true;
        p.turn = turn;
        p.clock = Some(Instant::now());
        p.sink = movie.audio.as_ref().and_then(|a| sink_at(a, p.position, if p.muted { 0. } else { p.volume }, p.rate));
        movie
    };
    redraw();
    let key = key.to_string();
    std::thread::spawn(move || run(key, movie, turn));
}

/// The decode thread of one play: from the keyframe before where it is, each picture shown when the clock reaches
/// it; those before where it is only decoded, the last of them shown at once.
fn run(key: String, movie: Arc<Movie>, turn: u64) {
    let Ok(mut decoder) = movie::Decoder::new(&movie) else { return };
    let from = store().get(&key).map(|p| p.position).unwrap_or(0.);
    let first = movie.keyframe_before(from);
    let mut caught_up = false;
    let tail = std::cell::RefCell::new(None::<Vec<movie::Picture>>);
    let mut samples = movie.samples[first..].iter();
    let next = || -> Option<movie::Picture> {
        loop {
            if let Some(rest) = tail.borrow_mut().as_mut() {
                return if rest.is_empty() { None } else { Some(rest.remove(0)) };
            }
            match samples.next() {
                Some(sample) => {
                    if let Some(p) = decoder.decode(sample) {
                        return Some(p);
                    }
                }
                // Every sample went in: the pictures still held back come out.
                None => *tail.borrow_mut() = Some(decoder.flush()),
            }
        }
    };
    let mut next = next;
    while let Some(picture) = next() {
        let at = picture.time;
        // Pictures before where it is: the latest one stands in until the clock reaches the next.
        if !caught_up && at + 0.001 < from {
            continue;
        }
        caught_up = true;
        loop {
            let now = {
                let s = store();
                let Some(p) = s.get(&key).filter(|p| p.turn == turn && p.playing) else { return };
                p.now()
            };
            if now + 0.002 >= at {
                break;
            }
            let rate = store().get(&key).map(|p| p.rate as f64).unwrap_or(1.);
            std::thread::sleep(Duration::from_secs_f64(((at - now) / rate).min(0.05)));
        }
        let image = image_of(picture);
        {
            let mut s = store();
            let Some(p) = s.get_mut(&key).filter(|p| p.turn == turn) else { return };
            show(p, image);
        }
        redraw();
    }
    // The pictures are out: it ends where its sound or its last picture does.
    loop {
        let mut s = store();
        let Some(p) = s.get_mut(&key).filter(|p| p.turn == turn && p.playing) else { return };
        if p.now() >= movie.duration {
            p.position = movie.duration;
            p.clock = None;
            p.playing = false;
            p.ended = true;
            p.sink = None;
            drop(s);
            redraw();
            return;
        }
        drop(s);
        std::thread::sleep(Duration::from_millis(30));
    }
}

pub fn pause(key: &str) {
    let mut s = store();
    let Some(p) = s.get_mut(key) else { return };
    p.position = p.now();
    p.clock = None;
    p.playing = false;
    p.play_when_ready = false;
    p.sink = None;
    drop(s);
    redraw();
}

/// A seek on the timeline, `fraction` of the way: a video with no player yet (only shown) gets one, and the seek is
/// made once its file is in.
pub fn seek_to(key: &str, url: &str, muted: bool, fraction: f32) {
    let duration = store().get(key).and_then(|p| p.movie.as_ref().map(|m| m.duration));
    if let Some(d) = duration {
        seek_at(key, fraction as f64 * d);
        return;
    }
    preload(key, url, muted);
    // The seek waits for the file, or, when it's in already (read from the disk), is made now. A file that failed to
    // load has nothing to seek in.
    let fraction = fraction.clamp(0., 1.);
    let ready = {
        let mut s = store();
        match s.get_mut(key) {
            Some(p) if p.load == Load::Loading => {
                p.seek_when_ready = Some(fraction);
                p.started = true;
                None
            }
            Some(p) => p.movie.as_ref().map(|m| m.duration),
            None => None,
        }
    };
    if let Some(d) = ready {
        seek_at(key, fraction as f64 * d);
    }
    redraw();
}

/// A seek: the picture and the sound from `t`, playing or paused as it was. Paused, the picture at `t` is decoded
/// once and shown.
fn seek_at(key: &str, t: f64) {
    let (playing, movie) = {
        let mut s = store();
        let Some(p) = s.get_mut(key) else { return };
        let Some(movie) = p.movie.clone() else { return };
        p.position = t.clamp(0., movie.duration);
        p.ended = false;
        (p.playing, movie)
    };
    if playing {
        start(key);
        return;
    }
    let turn = TURNS.fetch_add(1, Ordering::SeqCst) + 1;
    if let Some(p) = store().get_mut(key) {
        p.turn = turn;
        p.started = true;
    }
    let key = key.to_string();
    std::thread::spawn(move || {
        let Ok(mut decoder) = movie::Decoder::new(&movie) else { return };
        let t = store().get(&key).map(|p| p.position).unwrap_or(0.);
        // The picture at t: the last one at or before it (the first one after, when none is).
        let mut shown: Option<movie::Picture> = None;
        let mut take = |picture: movie::Picture| -> bool {
            let past = picture.time > t + 0.001;
            if !(past && shown.is_some()) {
                shown = Some(picture);
            }
            past
        };
        let mut done = false;
        for sample in &movie.samples[movie.keyframe_before(t)..] {
            if let Some(picture) = decoder.decode(sample) {
                if take(picture) {
                    done = true;
                    break;
                }
            }
        }
        if !done {
            for picture in decoder.flush() {
                if take(picture) {
                    break;
                }
            }
        }
        let mut s = store();
        if let (Some(p), Some(picture)) = (s.get_mut(&key).filter(|p| p.turn == turn), shown) {
            show(p, image_of(picture));
        }
        drop(s);
        redraw();
    });
}

pub fn set_muted(key: &str, muted: bool) {
    let mut s = store();
    let Some(p) = s.get_mut(key) else { return };
    p.muted = muted;
    let v = if muted { 0. } else { p.volume };
    if let Some(sink) = &p.sink {
        sink.set_volume(v);
    }
    drop(s);
    redraw();
}

pub fn set_volume(key: &str, volume: f32) {
    let mut s = store();
    let Some(p) = s.get_mut(key) else { return };
    p.volume = volume.clamp(0., 1.);
    p.muted = p.volume == 0.;
    if let Some(sink) = &p.sink {
        sink.set_volume(p.volume);
    }
    drop(s);
    redraw();
}

/// The file's URL, for Download and Open in the browser.
pub fn url_of(key: &str) -> Option<String> {
    store().get(key).map(|p| p.url.clone())
}

/// What the players paused or ended and no longer on screen may keep: past it, those seen longest ago go.
const PLAYERS_KEPT: usize = 32 * 1024 * 1024;

/// The players of `unseen` (keys no longer on screen, each with when it was seen last, as ui::picture tells them)
/// that go: paused or ended, not waiting to play or seek, those seen longest ago first until the rest fit in
/// `PLAYERS_KEPT`. A player that goes takes its file and its sound with it, and its picture's texture goes
/// (`take_replaced`); its element shows its poster again. Returns the keys no longer to follow: those gone, and those
/// with no player.
pub fn let_go(unseen: Vec<(String, Instant)>) -> Vec<String> {
    if unseen.is_empty() {
        return vec![];
    }
    let mut s = store();
    let mut done = vec![];
    let mut idle = vec![];
    for (key, at) in unseen {
        match s.get(&key) {
            None => done.push(key),
            Some(p) if !p.playing && !p.play_when_ready && p.seek_when_ready.is_none() && p.load != Load::Loading => {
                let frame = p.frame.as_ref().map(|f| f.size(0)).map(|z| z.width.0.max(0) as usize * z.height.0.max(0) as usize * 4).unwrap_or(0);
                idle.push((key, at, p.bytes + frame));
            }
            Some(_) => {}
        }
    }
    let mut gone = false;
    for key in crate::ui::picture::over_budget(idle, PLAYERS_KEPT) {
        if let Some(p) = s.remove(&key) {
            if let Some(frame) = p.frame {
                REPLACED.lock().unwrap_or_else(|e| e.into_inner()).push(frame);
                gone = true;
            }
        }
        done.push(key);
    }
    drop(s);
    // The next frame lets go of the pictures' textures.
    if gone {
        redraw();
    }
    done
}

/// A sink playing the sound from `at` seconds, at `volume` and `rate` (each channel stretched apart, its pitch kept).
fn sink_at(audio: &crate::audio::decode::Audio, at: f64, volume: f32, rate: f32) -> Option<rodio::Sink> {
    let handle = crate::sounds::output()?;
    let channels = audio.channels.max(1) as usize;
    let start = ((at.max(0.) * audio.rate as f64) as usize).min(audio.frames()) * channels;
    let rest = &audio.data[start..];
    let data = if (rate - 1.).abs() < f32::EPSILON {
        rest.to_vec()
    } else if channels == 1 {
        crate::audio::stretch::stretch(rest, rate)
    } else {
        let parts: Vec<Vec<f32>> = (0..channels).map(|c| crate::audio::stretch::stretch(&rest.iter().skip(c).step_by(channels).copied().collect::<Vec<_>>(), rate)).collect();
        let frames = parts.iter().map(Vec::len).min().unwrap_or(0);
        (0..frames).flat_map(|f| parts.iter().map(move |p| p[f])).collect()
    };
    let sink = rodio::Sink::try_new(&handle).map_err(|e| log::warn!("[video] no player: {e}")).ok()?;
    sink.set_volume(volume);
    sink.append(rodio::buffer::SamplesBuffer::new(audio.channels.max(1), audio.rate, data));
    Some(sink)
}

/// Playback speed: playing, it goes on from where it is at the new speed.
pub fn set_rate(key: &str, rate: f32) {
    let playing = {
        let mut s = store();
        let Some(p) = s.get_mut(key) else { return };
        p.position = p.now();
        if p.clock.is_some() {
            p.clock = Some(Instant::now());
        }
        p.rate = rate;
        p.playing
    };
    if playing {
        start(key);
    }
    redraw();
}

/// "0:07", "1:02:03": a video's times as the browser's controls write them.
pub fn clock_text(secs: f64) -> String {
    let s = secs.max(0.).floor() as u64;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A player in the store, as a play leaves one: paused, its file in, `bytes` of it and a picture of `side`².
    fn kept_player(key: &str, bytes: usize, side: u32, playing: bool, load: Load) {
        let frame = (side > 0).then(|| Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(image::RgbaImage::new(side, side))])));
        store().insert(key.into(), Player { url: format!("https://x.test/{key}"), load, movie: None, frame, playing, started: true, ended: false, position: 0., clock: None, muted: false, volume: 1., rate: 1., sink: None, turn: 0, play_when_ready: false, seek_when_ready: None, bytes });
    }

    #[test]
    fn players_off_screen_go_past_their_budget_those_seen_longest_ago_first() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        kept_player("go-old", PLAYERS_KEPT / 2, 64, false, Load::Ready);
        kept_player("go-new", PLAYERS_KEPT / 2, 64, false, Load::Ready);
        kept_player("go-playing", PLAYERS_KEPT, 0, true, Load::Ready);
        kept_player("go-loading", PLAYERS_KEPT, 0, false, Load::Loading);
        let unseen = vec![("go-old".to_string(), at(1)), ("go-new".to_string(), at(2)), ("go-playing".to_string(), at(0)), ("go-loading".to_string(), at(0)), ("go-none".to_string(), at(0))];
        let mut done = let_go(unseen);
        done.sort();
        // The two idle ones take a little more than the budget (their pictures): the older goes; the one playing and
        // the one loading stay whatever they take; a key with no player is done with.
        assert_eq!(done, vec!["go-none".to_string(), "go-old".to_string()]);
        let s = store();
        assert!(!s.contains_key("go-old") && s.contains_key("go-new") && s.contains_key("go-playing") && s.contains_key("go-loading"));
        drop(s);
        // Its picture's texture goes with the next frame.
        assert!(take_replaced().iter().any(|f| f.size(0).width.0 == 64));
        for k in ["go-new", "go-playing", "go-loading"] {
            store().remove(k);
        }
    }

    #[test]
    fn before_a_play_the_controls_show_what_the_poster_told() {
        let url = "https://x.test/facts.mp4";
        note_facts(url, Facts { duration: 12.5, has_audio: true, size: (640, 360), failed: false });
        let v = view_of("facts-key", url, true);
        assert_eq!((v.load, v.duration, v.has_audio, v.size), (Load::Ready, 12.5, true, Some((640, 360))));
        // An element that doesn't preload (an embed's) waits for its play, as before.
        assert_eq!(view_of("facts-key", url, false).load, Load::Idle);
        // A file no decoder here takes: its play hands it to the system's player.
        note_facts("https://x.test/vp9.webm", Facts { duration: 0., has_audio: false, size: (0, 0), failed: true });
        assert_eq!(view_of("vp9-key", "https://x.test/vp9.webm", true).load, Load::Failed);
    }

    #[test]
    fn facts_kept_stay_few() {
        // A store of its own, so the test noting facts beside it keeps them.
        let mut f = FactsKept::default();
        for i in 0..FACTS_KEPT + 10 {
            f.note(&format!("https://x.test/many/{i}.mp4"), Facts { duration: i as f64, has_audio: false, size: (1, 1), failed: false });
        }
        assert!(f.by_address.len() <= FACTS_KEPT && f.order.len() <= FACTS_KEPT);
        assert!(f.get("https://x.test/many/0.mp4").is_none());
        let last = FACTS_KEPT + 9;
        assert_eq!(f.get(&format!("https://x.test/many/{last}.mp4")).map(|f| f.duration), Some(last as f64));
        // The same address noted again keeps one place.
        f.note(&format!("https://x.test/many/{last}.mp4"), Facts { duration: 0., has_audio: true, size: (1, 1), failed: false });
        assert!(f.by_address.len() <= FACTS_KEPT && f.order.len() <= FACTS_KEPT);
        assert_eq!(f.get(&format!("https://x.test/many/{last}.mp4")).map(|f| f.has_audio), Some(true));
    }

    /// Files on disk (`DUVET_TEST_VIDEOS`, as movie's test): each one's poster and facts.
    #[test]
    #[ignore]
    fn posters_of_the_files_given() {
        let dir = std::env::var("DUVET_TEST_VIDEOS").expect("DUVET_TEST_VIDEOS");
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let bytes = std::fs::read(entry.path()).unwrap();
            let (picture, facts) = poster_of(&bytes).unwrap_or_else(|e| panic!("{:?}: {e}", entry.path()));
            let picture = picture.unwrap_or_else(|| panic!("{:?}: no picture decodes", entry.path()));
            eprintln!("{:?}: {}x{} poster, {facts:?}", entry.path().file_name().unwrap(), picture.width, picture.height);
            assert_eq!(picture.bgra.len(), (picture.width * picture.height * 4) as usize);
            assert_eq!(facts.size, (picture.width, picture.height));
            assert!(facts.duration > 0. && !facts.failed);
        }
    }

    #[test]
    fn times_read_as_the_controls_write_them() {
        assert_eq!(clock_text(0.), "0:00");
        assert_eq!(clock_text(7.9), "0:07");
        assert_eq!(clock_text(62.), "1:02");
        assert_eq!(clock_text(3723.), "1:02:03");
    }
}
