//! stores/audio.svelte.ts: the app's sounds, each at its own volume under a master one (0 to 200, 100 by default,
//! saved as `duvet_audio_settings`), played over the system's default output.
//!
//! The sounds are the source's own Ogg Vorbis files, compiled in. One thread owns the output (rodio's stream can't
//! cross threads) and plays what it's handed; a system with no output plays nothing, logged once.
use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};

/// The source's settings key.
pub const AUDIO_SETTINGS_KEY: &str = "duvet_audio_settings";

/// SoundEvent: what plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Notification,
    JoinVc,
    LeaveVc,
    VoiceCalling,
    ScreenSharingOn,
    ScreenSharingOff,
}

impl Sound {
    /// Its key in the settings.
    pub fn key(self) -> &'static str {
        match self {
            Sound::Notification => "notification",
            Sound::JoinVc => "join_vc",
            Sound::LeaveVc => "leave_vc",
            Sound::VoiceCalling => "voice_calling",
            Sound::ScreenSharingOn => "screen_sharing_on",
            Sound::ScreenSharingOff => "screen_sharing_off",
        }
    }

    fn bytes(self) -> &'static [u8] {
        match self {
            Sound::Notification => include_bytes!("../assets/sounds/message_notification.ogg"),
            Sound::JoinVc => include_bytes!("../assets/sounds/join_vc.ogg"),
            Sound::LeaveVc => include_bytes!("../assets/sounds/leave_vc.ogg"),
            Sound::VoiceCalling => include_bytes!("../assets/sounds/voice_calling.ogg"),
            Sound::ScreenSharingOn => include_bytes!("../assets/sounds/screen_sharing_on.ogg"),
            Sound::ScreenSharingOff => include_bytes!("../assets/sounds/screen_sharing_off.ogg"),
        }
    }
}

/// A saved volume, 0 to 200: 100 when it's missing or not a number.
fn volume_of(settings: Option<&serde_json::Value>, key: &str) -> f64 {
    settings.and_then(|s| s.get(key)).and_then(serde_json::Value::as_f64).unwrap_or(100.).clamp(0., 200.)
}

/// effectiveVolume: the sound's share of the master's, 1 at most.
pub fn effective_volume_in(settings: Option<&serde_json::Value>, sound: Sound) -> f32 {
    ((volume_of(settings, "master") / 200.) * (volume_of(settings, sound.key()) / 200.)).min(1.) as f32
}

/// The volume a sound plays at with the saved settings.
pub fn effective_volume(sound: Sound) -> f32 {
    let saved = crate::storage::Storage::shared().get(AUDIO_SETTINGS_KEY).and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
    effective_volume_in(saved.as_ref(), sound)
}

fn player() -> Option<&'static Sender<(Sound, f32)>> {
    static PLAYER: OnceLock<Option<Sender<(Sound, f32)>>> = OnceLock::new();
    PLAYER
        .get_or_init(|| {
            let (tx, rx) = channel::<(Sound, f32)>();
            std::thread::Builder::new()
                .name("sounds".into())
                .spawn(move || {
                    let output = rodio::OutputStream::try_default();
                    let handle = match &output {
                        Ok((_, handle)) => Some(handle.clone()),
                        Err(e) => {
                            log::warn!("[sounds] no audio output: {e}");
                            None
                        }
                    };
                    while let Ok((sound, volume)) = rx.recv() {
                        let Some(handle) = handle.as_ref() else { continue };
                        let source = match rodio::Decoder::new(std::io::Cursor::new(sound.bytes())) {
                            Ok(s) => s,
                            Err(e) => {
                                log::warn!("[sounds] {} didn't decode: {e}", sound.key());
                                continue;
                            }
                        };
                        match rodio::Sink::try_new(handle) {
                            Ok(sink) => {
                                sink.set_volume(volume);
                                sink.append(source);
                                sink.detach();
                            }
                            Err(e) => log::warn!("[sounds] {} didn't play: {e}", sound.key()),
                        }
                    }
                })
                .ok()
                .map(|_| tx)
        })
        .as_ref()
}

/// play: the sound at its volume, from its start; at 0 nothing plays.
pub fn play(sound: Sound) {
    let volume = effective_volume(sound);
    if volume <= 0. {
        return;
    }
    if let Some(tx) = player() {
        let _ = tx.send((sound, volume));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_volume_is_its_share_of_the_masters() {
        assert_eq!(effective_volume_in(None, Sound::Notification), 0.25);
        let s = serde_json::json!({ "master": 200, "notification": 200 });
        assert_eq!(effective_volume_in(Some(&s), Sound::Notification), 1.);
        let s = serde_json::json!({ "master": 100, "notification": 0 });
        assert_eq!(effective_volume_in(Some(&s), Sound::Notification), 0.);
        // Past 200 counts as 200, a missing one as 100.
        let s = serde_json::json!({ "master": 400 });
        assert_eq!(effective_volume_in(Some(&s), Sound::JoinVc), 0.5);
    }

    #[test]
    fn every_sound_decodes() {
        for s in [Sound::Notification, Sound::JoinVc, Sound::LeaveVc, Sound::VoiceCalling, Sound::ScreenSharingOn, Sound::ScreenSharingOff] {
            assert!(rodio::Decoder::new(std::io::Cursor::new(s.bytes())).is_ok(), "{} doesn't decode", s.key());
        }
    }
}
