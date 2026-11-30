//! The `<video>` elements of messages, embeds and components, as the process's: each by its key (a message's file, an
//! embed's video), fetched whole when it's first asked for (an attachment's `preload` shows its first picture; an
//! embed's `preload="none"` waits for its play), demuxed (`movie`), and played on a thread of its own that decodes each
//! picture and shows it when the clock reaches its time. The sound plays over the system's output from where the
//! picture is, at the element's volume; a seek starts both again from there. Several play at once, as `<video>`s do.
//!
//! The windows draw again on every new picture and change; a video that plays to its end stops there, its last
//! picture kept, and its next play starts it over.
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
    s.insert(key.to_string(), Player { url: url.to_string(), load: Load::Loading, movie: None, frame: None, playing: false, started: false, ended: false, position: 0., clock: None, muted, volume: 1., rate: 1., sink: None, turn: 0, play_when_ready: false });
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
        let play = {
            let mut s = store();
            let Some(p) = s.get_mut(&key) else { return };
            p.load = if movie.is_some() { Load::Ready } else { Load::Failed };
            p.movie = movie;
            if p.frame.is_none() {
                p.frame = poster;
            }
            std::mem::take(&mut p.play_when_ready) && p.load == Load::Ready
        };
        if play {
            start(&key);
        }
        redraw();
    });
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    // A conversation's file: its bytes as this device's core opened them.
    if let Some(bytes) = crate::e2e::decrypted::bytes_of_src(url) {
        return bytes;
    }
    let res = ureq::get(url).timeout(Duration::from_secs(120)).call().map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(res.into_reader(), MAX_BYTES), &mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn first_picture(m: &Movie) -> Option<Arc<RenderImage>> {
    let mut decoder = movie::Decoder::new(m).ok()?;
    for s in m.samples.iter().take(60) {
        if let Some(p) = decoder.decode(s) {
            return Some(image_of(p));
        }
    }
    None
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

/// A seek: the picture and the sound from `t`, playing or paused as it was. Paused, the picture at `t` is decoded
/// once and shown.
pub fn seek(key: &str, t: f64) {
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

    #[test]
    fn times_read_as_the_controls_write_them() {
        assert_eq!(clock_text(0.), "0:00");
        assert_eq!(clock_text(7.9), "0:07");
        assert_eq!(clock_text(62.), "1:02");
        assert_eq!(clock_text(3723.), "1:02:03");
    }
}
