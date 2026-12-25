//! What the others say, played: each person's track decoded from Opus to 48 kHz mono into a buffer of their own, which
//! one rodio source mixes, each person as loud as the user wants them (lib/audio/person-audio.ts, desktop#696): their
//! voice and the sound of the screen they share, under the output volume, the user's volume for them and their mute for
//! them (`people`), and deafen. A buffer that runs dry plays silence; one that grows past 200 ms (a stall made up for in
//! a burst) drops its oldest, so the voice never lags. Each person's level, as they send it, is kept for the speaking
//! ring and the mouth, which go on whatever they play at, and while they're muted.
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use super::people::{PersonSound, person_sound};

const RATE: u32 = 48_000;
const MAX_BUFFERED: usize = RATE as usize / 5;

/// The limiter's threshold, in dB under full scale, its ratio, and how long it takes to give 10 dB back, in seconds: the
/// source's DynamicsCompressor's.
const LIMIT_DB: f32 = -1.;
const LIMIT_RATIO: f32 = 20.;
const LIMIT_RELEASE: f32 = 0.25;
/// How fast a change of someone's gain settles (its time constant, in seconds): a jump clicks.
const GAIN_SETTLES: f32 = 0.02;

/// mixOf: how many times as loud as they send it someone plays, their own volume over the output volume (0 to 1); None
/// while they're silent, the user deafened or having them muted.
fn gain_of(sound: PersonSound, output: f32, deafened: bool) -> Option<f32> {
    (!deafened && !sound.muted).then_some(output * sound.volume / 100.)
}

/// How one person plays: their gain, on its way to what's asked of it, and the peak their limiter holds under full
/// scale. The source's Web Audio limiter in this mixer's own means: it takes hold of a peak as it comes, with no
/// look-ahead, so nobody's voice is delayed, and it makes up nothing, so what's under its threshold plays exactly as
/// loud as asked.
struct Player {
    gain: f32,
    peak: f32,
}

impl Player {
    /// Plays `samples` at `gain`. Past full volume, what would pass full scale, a loud voice at 200%, is held under it:
    /// past it the output clips, which distorts.
    fn play(&mut self, gain: f32, samples: &mut [f32]) {
        let settles = 1. - (-1. / (GAIN_SETTLES * RATE as f32)).exp();
        let limit = 10f32.powf(LIMIT_DB / 20.);
        let release = 10f32.powf(-0.5 / (LIMIT_RELEASE * RATE as f32));
        for s in samples {
            self.gain += (gain - self.gain) * settles;
            if (gain - self.gain).abs() < 1e-4 {
                self.gain = gain;
            }
            *s *= self.gain;
            // Back at full volume or under it, it only lets go of what it held.
            self.peak *= release;
            if self.gain > 1. {
                self.peak = self.peak.max(s.abs());
            }
            if self.peak > limit {
                *s *= (limit / self.peak).powf(1. - 1. / LIMIT_RATIO);
            }
        }
    }
}

struct Voices {
    buffers: HashMap<String, VecDeque<f32>>,
    /// Each track's level over the last frame mixed, 0 to 1, as it's sent.
    levels: HashMap<String, f32>,
    /// How each person heard now plays, by their user ID.
    players: HashMap<String, Player>,
    /// The output volume, 0 to 1.
    volume: f32,
    /// Deafened: nothing plays.
    deafened: bool,
}

impl Default for Voices {
    fn default() -> Self {
        Voices { buffers: HashMap::new(), levels: HashMap::new(), players: HashMap::new(), volume: 1., deafened: false }
    }
}

impl Voices {
    /// The next `block` of the mix, each person as `sound_of` says.
    fn mix(&mut self, sound_of: impl Fn(&str) -> PersonSound, block: &mut [f32]) {
        block.fill(0.);
        self.levels.clear();
        // Everyone's tracks, a person's together: their volume and their limiter are over all they send.
        let mut people: HashMap<String, Vec<f32>> = HashMap::new();
        for (key, buf) in self.buffers.iter_mut() {
            let take = buf.len().min(block.len());
            let person = people.entry(user_of(key).to_string()).or_insert_with(|| vec![0.; block.len()]);
            let mut energy = 0.;
            for (i, s) in buf.drain(..take).enumerate() {
                energy += s * s;
                person[i] += s;
            }
            self.levels.insert(key.clone(), if take > 0 { (energy / take as f32).sqrt() } else { 0. });
        }
        self.players.retain(|user, _| people.contains_key(user));
        for (user, mut samples) in people {
            let Some(gain) = gain_of(sound_of(&user), self.volume, self.deafened) else {
                self.players.remove(&user);
                continue;
            };
            // Someone new, or back from a mute, starts at their volume.
            self.players.entry(user).or_insert(Player { gain, peak: 0. }).play(gain, &mut samples);
            for (out, s) in block.iter_mut().zip(samples) {
                *out += s;
            }
        }
        for s in block {
            *s = s.clamp(-1., 1.);
        }
    }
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

/// Whose a buffer is, by its key: `<user>#<track>`, or a user alone.
fn user_of(key: &str) -> &str {
    key.split_once('#').map_or(key, |(user, _)| user)
}

/// Whether a buffer's key is the user's, or this one track's of theirs.
fn of(key: &str, user: &str) -> bool {
    key == user || user_of(key) == user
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

/// The output volume, 0 to 1, which everyone's own goes over.
pub fn set_volume(volume: f32) {
    voices().lock().unwrap_or_else(|e| e.into_inner()).volume = volume;
}

pub fn set_deafened(on: bool) {
    voices().lock().unwrap_or_else(|e| e.into_inner()).deafened = on;
}

/// A person's level as they send it now.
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
            self.block = vec![0.; RATE as usize / 100];
            self.at = 0;
            voices().lock().unwrap_or_else(|e| e.into_inner()).mix(person_sound, &mut self.block);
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
    _sink: rodio::Sink,
}

/// Starts the mix on the system's output, at `volume` (0 to 1); none without an output.
pub fn start(volume: f32) -> Option<Arc<Output>> {
    let handle = crate::sounds::output()?;
    let sink = rodio::Sink::try_new(&handle).ok()?;
    set_volume(volume);
    sink.append(Mix { block: vec![], at: 0 });
    Some(Arc::new(Output { _sink: sink }))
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

    fn sound(volume: f32, muted: bool) -> PersonSound {
        PersonSound { volume, muted }
    }

    /// `seconds` of a tone at `peak`, as they send it.
    fn tone(peak: f32, seconds: f32) -> Vec<f32> {
        (0..(seconds * RATE as f32) as usize).map(|i| peak * (i as f32 * 220. * std::f32::consts::TAU / RATE as f32).sin()).collect()
    }

    /// `samples` of one person's, mixed 10 ms at a time as they come, their sound in each block as `sound_of` says of
    /// its number.
    fn played(v: &mut Voices, samples: &[f32], sound_of: impl Fn(usize) -> PersonSound) -> Vec<f32> {
        let mut out = vec![];
        for (n, sent) in samples.chunks(480).enumerate() {
            v.buffers.entry("ana#voice".into()).or_default().extend(sent);
            let mut block = vec![0.; 480];
            v.mix(|_| sound_of(n), &mut block);
            out.extend(block);
        }
        out
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0., |p, s| s.abs().max(p))
    }

    /// How much of `played` isn't what was `sent`, louder or quieter: 0 for the same sound.
    fn distortion(sent: &[f32], played: &[f32]) -> f32 {
        let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
        let scale = dot(sent, played) / dot(sent, sent);
        let rest: Vec<f32> = sent.iter().zip(played).map(|(s, p)| p - s * scale).collect();
        (dot(&rest, &rest) / dot(played, played)).sqrt()
    }

    // desktop#696, person-audio.test.ts: their volume goes over the output volume, and deafened, or muted by the user,
    // they're silent.
    #[test]
    fn a_persons_volume_goes_over_the_output_volume() {
        assert_eq!(gain_of(sound(100., false), 1., false), Some(1.));
        assert_eq!(gain_of(sound(100., false), 0.4, false), Some(0.4));
        assert_eq!(gain_of(sound(50., false), 0.5, false), Some(0.25));
        assert_eq!(gain_of(sound(0., false), 1., false), Some(0.));
        // Twice as loud over half the output volume is what they send.
        assert_eq!(gain_of(sound(200., false), 0.5, false), Some(1.));
        assert_eq!(gain_of(sound(200., false), 1., false), Some(2.));
        assert_eq!(gain_of(sound(200., false), 1., true), None);
        assert_eq!(gain_of(sound(200., true), 1., false), None);
    }

    #[test]
    fn at_200_quiet_sound_is_twice_as_loud_and_a_loud_voice_stays_under_full_scale() {
        let quiet = tone(0.2, 0.5);
        let twice: Vec<f32> = quiet.iter().map(|s| s * 2.).collect();
        assert_eq!(played(&mut Voices::default(), &quiet, |_| sound(200., false)), twice);
        // A full-scale tone would clip at twice the scale: it's held under it from its first peak on, and it's still
        // that tone, where a clipped one is 23 % something else.
        let sent = tone(1., 0.5);
        let loud = played(&mut Voices::default(), &sent, |_| sound(200., false));
        assert!(peak(&loud) < 0.96, "{}", peak(&loud));
        let (held, sent) = (&loud[loud.len() / 2..], &sent[loud.len() / 2..]);
        assert!(peak(held) > 0.9, "{}", peak(held));
        let clipped: Vec<f32> = sent.iter().map(|s| (s * 2.).clamp(-1., 1.)).collect();
        assert!(distortion(sent, held) < 0.01, "{}", distortion(sent, held));
        assert!(distortion(sent, &clipped) > 0.2, "{}", distortion(sent, &clipped));
        // Up to full volume nothing of it is touched, a sound at full scale included.
        let full = tone(1., 0.1);
        assert_eq!(played(&mut Voices::default(), &full, |_| sound(100., false)), full);
    }

    #[test]
    fn the_limiter_lets_go_within_moments_of_a_loud_sound() {
        let mut said = tone(1., 0.2);
        said.extend(tone(0.2, 1.));
        let out = played(&mut Voices::default(), &said, |_| sound(200., false));
        let after = &out[out.len() - RATE as usize / 2..];
        assert!((peak(after) - 0.4).abs() < 1e-3, "{}", peak(after));
    }

    // Their mute for the user takes the sound of their screen too, and leaves the others be; the ring and the mouth go
    // on by what they send.
    #[test]
    fn a_volume_and_a_mute_are_one_persons_and_over_all_they_send() {
        let mut v = Voices::default();
        for key in ["ana#voice", "ana#screen", "ben#voice"] {
            v.buffers.insert(key.into(), vec![0.1; 1440].into());
        }
        let mut block = vec![0.; 480];
        v.mix(|user| if user == "ana" { sound(50., false) } else { sound(100., false) }, &mut block);
        assert!((block[0] - 0.2).abs() < 1e-6, "{}", block[0]);
        v.mix(|user| sound(100., user == "ana"), &mut block);
        assert!((block[479] - 0.1).abs() < 1e-6, "{}", block[479]);
        assert!((v.levels["ana#voice"] - 0.1).abs() < 1e-6);
        v.deafened = true;
        v.mix(|_| sound(200., false), &mut block);
        assert_eq!(peak(&block), 0.);
        assert!((v.levels["ben#voice"] - 0.1).abs() < 1e-6);
    }

    #[test]
    fn a_change_of_the_volume_settles_without_a_click() {
        let steady = vec![0.2; RATE as usize / 2];
        let out = played(&mut Voices::default(), &steady, |block| sound(if block < 10 { 200. } else { 50. }, false));
        assert!((out[4799] - 0.4).abs() < 1e-6 && (out[out.len() - 1] - 0.1).abs() < 1e-6);
        assert!(out.windows(2).all(|w| (w[1] - w[0]).abs() < 0.001), "a jump");
        // From a loud voice held under full scale too, whose limiter lets go little by little.
        let loud = vec![0.9; RATE as usize];
        let out = played(&mut Voices::default(), &loud, |block| sound(if block < 10 { 200. } else { 50. }, false));
        assert!((0.9..0.96).contains(&out[4799]) && (out[out.len() - 1] - 0.45).abs() < 1e-3, "{}", out[4799]);
        assert!(out[1..].windows(2).all(|w| (w[1] - w[0]).abs() < 0.002), "a jump");
        // Back from a mute, they're at their volume at once.
        let out = played(&mut Voices::default(), &steady[..960], |block| sound(150., block == 0));
        assert!(peak(&out[..480]) == 0. && (out[480] - 0.3).abs() < 1e-6);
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
