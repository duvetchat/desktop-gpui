//! lib/voice-volume.ts: how loud each person plays for the user in voice, a volume and a mute of the user's own
//! (desktop#696), kept on this device by the person's user ID, across calls and voice rooms. Nobody else hears of
//! either: nothing goes to the gateway. The mixer plays each person by theirs, and their menu changes them.
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

use serde_json::{Value, json};

use crate::storage::Storage;

const PERSON_SOUNDS_KEY: &str = "duvet.voice.people.v1";

/// How loud a person plays, in percent: as they send it, and at most twice that.
const PERSON_VOLUME_DEFAULT: f32 = 100.;
pub const PERSON_VOLUME_MAX: f32 = 200.;
/// What the slider moves by, so 100% is easy to come back to.
pub const PERSON_VOLUME_STEP: f32 = 5.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PersonSound {
    /// In percent, on top of the output volume.
    pub volume: f32,
    /// Muted for the user alone, whatever the volume, which stays for when the mute comes off.
    pub muted: bool,
}

impl Default for PersonSound {
    fn default() -> Self {
        PersonSound { volume: PERSON_VOLUME_DEFAULT, muted: false }
    }
}

/// Everyone whose sound the user changed, by user ID.
type Sounds = BTreeMap<String, PersonSound>;

fn clamp_volume(volume: f64) -> f32 {
    volume.clamp(0., PERSON_VOLUME_MAX as f64).round() as f32
}

/// parsePersonSounds: the people a saved value holds: nothing from one that isn't what this module writes, and nobody
/// whose sound there is the default.
fn parse(raw: Option<&str>) -> Sounds {
    let Some(Value::Object(saved)) = raw.and_then(|r| serde_json::from_str(r).ok()) else { return Sounds::new() };
    saved
        .into_iter()
        .filter(|(user, value)| crate::common::is_uuid(user) && value.is_object())
        .map(|(user, value)| {
            let volume = value.get("volume").and_then(Value::as_f64).map_or(PERSON_VOLUME_DEFAULT, clamp_volume);
            (user, PersonSound { volume, muted: value.get("muted") == Some(&Value::Bool(true)) })
        })
        .filter(|(_, sound)| *sound != PersonSound::default())
        .collect()
}

/// The sounds as they're saved, a volume as the whole number it is.
fn saved(sounds: &Sounds) -> String {
    let people = sounds.iter().map(|(user, s)| (user.clone(), json!({ "volume": s.volume as u32, "muted": s.muted }))).collect();
    Value::Object(people).to_string()
}

/// `user`'s sound among them: what the user chose, or as they send it.
fn sound_among(sounds: &Sounds, user: &str) -> PersonSound {
    sounds.get(user).copied().unwrap_or_default()
}

/// `user`'s sound changed; someone back at 100% and not muted leaves no entry.
fn change(sounds: &mut Sounds, user: &str, sound: PersonSound) {
    if sound == PersonSound::default() {
        sounds.remove(user);
    } else {
        sounds.insert(user.to_string(), sound);
    }
}

fn with_volume(sounds: &mut Sounds, user: &str, volume: f32) {
    let sound = sound_among(sounds, user);
    change(sounds, user, PersonSound { volume: clamp_volume(volume as f64), ..sound });
}

fn with_muted(sounds: &mut Sounds, user: &str, muted: bool) {
    let sound = sound_among(sounds, user);
    change(sounds, user, PersonSound { muted, ..sound });
}

/// The sounds this device keeps, read from its storage once.
fn sounds() -> MutexGuard<'static, Sounds> {
    static S: OnceLock<Mutex<Sounds>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(parse(Storage::shared().get(PERSON_SOUNDS_KEY).as_deref()))).lock().unwrap_or_else(|e| e.into_inner())
}

/// A change of the sounds, then kept: written once the lock is let go of, as the mixer waits on it.
fn update(by: impl FnOnce(&mut Sounds)) {
    let text = {
        let mut s = sounds();
        by(&mut s);
        saved(&s)
    };
    Storage::shared().set(PERSON_SOUNDS_KEY, &text);
}

/// personSound: how loud a person plays for the user.
pub fn person_sound(user: &str) -> PersonSound {
    sound_among(&sounds(), user)
}

/// setPersonVolume: how loud a person plays for the user, in percent.
pub fn set_person_volume(user: &str, volume: f32) {
    update(|s| with_volume(s, user, volume));
}

/// setPersonMuted: mutes a person for the user alone, or takes that mute off.
pub fn set_person_muted(user: &str, muted: bool) {
    update(|s| with_muted(s, user, muted));
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANA: &str = "01920000-0000-7000-8000-00000000a0a0";
    const BEN: &str = "01920000-0000-7000-8000-00000000be00";

    fn sound(volume: f32, muted: bool) -> PersonSound {
        PersonSound { volume, muted }
    }

    // As voice-volume.test.ts has it: as they send it until the user changes it, each person's apart, and what's saved
    // is what an earlier run left.
    #[test]
    fn a_persons_sound_is_the_users_own_and_stays_on_the_device() {
        let mut s = Sounds::new();
        assert_eq!(sound_among(&s, ANA), sound(100., false));
        with_volume(&mut s, ANA, 150.);
        with_muted(&mut s, BEN, true);
        assert_eq!((sound_among(&s, ANA), sound_among(&s, BEN)), (sound(150., false), sound(100., true)));
        assert_eq!(serde_json::from_str::<Value>(&saved(&s)).unwrap(), json!({ ANA: { "volume": 150, "muted": false }, BEN: { "volume": 100, "muted": true } }));
        assert!(saved(&s).contains("\"volume\":150"), "a whole number, as the source writes it");
        assert_eq!(parse(Some(&saved(&s))), s);
        assert_eq!(PERSON_SOUNDS_KEY, "duvet.voice.people.v1");
    }

    #[test]
    fn the_volume_goes_from_0_to_200_in_whole_percents() {
        let mut s = Sounds::new();
        for (asked, set) in [(0., 0.), (-20., 0.), (72.6, 73.), (200., 200.), (350., 200.)] {
            with_volume(&mut s, ANA, asked);
            assert_eq!(sound_among(&s, ANA).volume, set);
        }
    }

    #[test]
    fn the_mute_and_the_volume_leave_each_other_alone() {
        let mut s = Sounds::new();
        with_volume(&mut s, ANA, 40.);
        with_muted(&mut s, ANA, true);
        with_volume(&mut s, ANA, 60.);
        assert_eq!(sound_among(&s, ANA), sound(60., true));
        with_muted(&mut s, ANA, false);
        assert_eq!(sound_among(&s, ANA), sound(60., false));
    }

    #[test]
    fn someone_back_at_100_and_not_muted_leaves_no_entry() {
        let mut s = Sounds::new();
        with_volume(&mut s, ANA, 150.);
        with_muted(&mut s, BEN, true);
        with_volume(&mut s, ANA, 100.);
        assert_eq!(s.keys().collect::<Vec<_>>(), [BEN]);
        with_muted(&mut s, BEN, false);
        assert_eq!(saved(&s), "{}");
    }

    #[test]
    fn a_saved_value_that_isnt_the_apps_counts_as_none() {
        for raw in [None, Some(""), Some("{"), Some("null"), Some("7"), Some("\"x\""), Some("[]"), Some("[{\"volume\":10}]")] {
            assert_eq!(parse(raw), Sounds::new());
        }
        let not_theirs = format!("{{\"__proto__\":{{\"volume\":10}},\"nobody\":{{\"volume\":10}},\"{ANA}\":7,\"{BEN}\":null}}");
        assert_eq!(parse(Some(&not_theirs)), Sounds::new());
        // A field that's missing or wrong is the default, one out of range the nearest, and a default sound no entry.
        let read = |value: Value| parse(Some(&json!({ ANA: value }).to_string())).get(ANA).copied();
        assert_eq!(read(json!({ "muted": true })), Some(sound(100., true)));
        assert_eq!(read(json!({ "volume": "50", "muted": true })), Some(sound(100., true)));
        assert_eq!(read(json!({ "volume": 50, "muted": "yes" })), Some(sound(50., false)));
        assert_eq!(read(json!({ "volume": 9000 })), Some(sound(200., false)));
        assert_eq!(read(json!({ "volume": -5 })), Some(sound(0., false)));
        assert_eq!(read(json!({ "volume": 100, "muted": false })), None);
        assert_eq!(read(json!({})), None);
    }
}
