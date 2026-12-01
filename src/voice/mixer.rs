//! What the others say, played: each person's track decoded from Opus to 48 kHz mono into a buffer of their own, which
//! one rodio source mixes, at the voice output's volume. A buffer that runs dry plays silence; one that grows past
//! 200 ms (a stall made up for in a burst) drops its oldest, so the voice never lags. Each person's level, as it plays,
//! is kept for the speaking ring.
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const RATE: u32 = 48_000;
const MAX_BUFFERED: usize = RATE as usize / 5;

#[derive(Default)]
struct Voices {
    buffers: HashMap<String, VecDeque<f32>>,
    /// Each person's level over the last frame mixed, 0 to 1.
    levels: HashMap<String, f32>,
    /// Deafened: nothing plays.
    deafened: bool,
}

fn voices() -> &'static Mutex<Voices> {
    static V: OnceLock<Mutex<Voices>> = OnceLock::new();
    V.get_or_init(Default::default)
}

/// Held by every test that touches the voices, here or through deafening: the harness runs tests at once, and a mix
/// takes every buffer, sets every level, and plays nothing while deafened.
#[cfg(test)]
pub(crate) static TEST_VOICES: Mutex<()> = Mutex::new(());

/// A person's decoded samples, to play.
pub fn push(user: &str, samples: &[f32]) {
    let mut v = voices().lock().unwrap_or_else(|e| e.into_inner());
    let buf = v.buffers.entry(user.to_string()).or_default();
    buf.extend(samples.iter().copied());
    let extra = buf.len().saturating_sub(MAX_BUFFERED);
    buf.drain(..extra);
}

/// Whether a buffer's key (`<user>#<track>`, or a user alone) is the user's.
fn of(key: &str, user: &str) -> bool {
    key == user || key.strip_prefix(user).is_some_and(|rest| rest.starts_with('#'))
}

/// A person's track gone (`<user>#<track>`), or all of a person's (their ID: voice left).
pub fn forget(user: &str) {
    let mut v = voices().lock().unwrap_or_else(|e| e.into_inner());
    v.buffers.retain(|k, _| !of(k, user));
    v.levels.retain(|k, _| !of(k, user));
}

pub fn forget_all() {
    let mut v = voices().lock().unwrap_or_else(|e| e.into_inner());
    v.buffers.clear();
    v.levels.clear();
}

pub fn set_deafened(on: bool) {
    voices().lock().unwrap_or_else(|e| e.into_inner()).deafened = on;
}

/// A person's level as it plays now.
pub fn level(user: &str) -> f32 {
    voices().lock().unwrap_or_else(|e| e.into_inner()).levels.iter().filter(|(k, _)| of(k, user)).map(|(_, l)| *l).fold(0., f32::max)
}

/// The source the output plays: the mix, a 10 ms block at a time.
struct Mix {
    block: Vec<f32>,
    at: usize,
}

impl Iterator for Mix {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.at >= self.block.len() {
            let n = RATE as usize / 100;
            self.block = vec![0.; n];
            self.at = 0;
            let mut v = voices().lock().unwrap_or_else(|e| e.into_inner());
            let deafened = v.deafened;
            let mut levels = HashMap::new();
            for (user, buf) in v.buffers.iter_mut() {
                let take = buf.len().min(n);
                let mut energy = 0.;
                for (i, s) in buf.drain(..take).enumerate() {
                    energy += s * s;
                    if !deafened {
                        self.block[i] += s;
                    }
                }
                levels.insert(user.clone(), if take > 0 { (energy / take as f32).sqrt() } else { 0. });
            }
            v.levels = levels;
            for s in self.block.iter_mut() {
                *s = s.clamp(-1., 1.);
            }
        }
        let s = self.block[self.at];
        self.at += 1;
        Some(s)
    }
}

impl rodio::Source for Mix {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        1
    }
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// The output playing the mix while voice is on; dropped, it stops.
pub struct Output {
    sink: rodio::Sink,
}

impl Output {
    pub fn set_volume(&self, volume: f32) {
        self.sink.set_volume(volume);
    }
}

/// Starts the mix on the system's output, at `volume` (0 to 1); none without an output.
pub fn start(volume: f32) -> Option<Arc<Output>> {
    let handle = crate::sounds::output()?;
    let sink = rodio::Sink::try_new(&handle).ok()?;
    sink.set_volume(volume);
    sink.append(Mix { block: vec![], at: 0 });
    Some(Arc::new(Output { sink }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voices_mix_and_never_lag() {
        let _voices = TEST_VOICES.lock().unwrap_or_else(|e| e.into_inner());
        push("mixer-test-a", &vec![0.25; 480]);
        push("mixer-test-b", &vec![0.5; 480]);
        let mut mix = Mix { block: vec![], at: 0 };
        let first = mix.next().unwrap();
        assert!((first - 0.75).abs() < 1e-6, "{first}");
        assert!((level("mixer-test-b") - 0.5).abs() < 1e-6);
        push("mixer-test-a", &vec![0.1; RATE as usize]);
        assert!(voices().lock().unwrap().buffers["mixer-test-a"].len() <= MAX_BUFFERED);
        forget("mixer-test-a");
        forget("mixer-test-b");
    }
}

#[cfg(test)]
mod track_keys {
    use super::*;

    #[test]
    fn a_persons_tracks_play_apart_and_count_as_theirs() {
        let _voices = TEST_VOICES.lock().unwrap_or_else(|e| e.into_inner());
        push("u1#voice", &[0.5; 10]);
        push("u1#screen", &[0.5; 10]);
        push("u10#voice", &[0.5; 10]);
        {
            let mut v = voices().lock().unwrap();
            v.levels.insert("u1#screen".into(), 0.4);
            v.levels.insert("u10#voice".into(), 0.9);
        }
        assert_eq!(level("u1"), 0.4);
        forget("u1#screen");
        assert_eq!(level("u1"), 0.);
        forget("u1");
        assert!(!voices().lock().unwrap().buffers.keys().any(|k| k.starts_with("u1#")));
        assert!(voices().lock().unwrap().buffers.contains_key("u10#voice"));
        forget("u10");
    }
}
