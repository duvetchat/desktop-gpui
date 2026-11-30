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

/// What the player thread is asked to do.
enum Cmd {
    Play(Sound, f32),
    /// Settings → Audio's preview: one at a time, which a stop ends.
    Preview(Sound, f32),
    StopPreview,
    /// The output, for a player of its own (a voice note's).
    Output(Sender<Option<rodio::OutputStreamHandle>>),
    /// playLoop: a sound over and over (a call ringing) until StopLoop; one at a time.
    Loop(Sound, f32),
    StopLoop,
}

/// The sound previewing now, which the player clears once it ends.
static PREVIEWING: std::sync::Mutex<Option<Sound>> = std::sync::Mutex::new(None);

fn player() -> Option<&'static Sender<Cmd>> {
    static PLAYER: OnceLock<Option<Sender<Cmd>>> = OnceLock::new();
    PLAYER
        .get_or_init(|| {
            let (tx, rx) = channel::<Cmd>();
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
                    let sink_of = |sound: Sound, volume: f32| -> Option<rodio::Sink> {
                        let handle = handle.as_ref()?;
                        let source = rodio::Decoder::new(std::io::Cursor::new(sound.bytes())).map_err(|e| log::warn!("[sounds] {} didn't decode: {e}", sound.key())).ok()?;
                        let sink = rodio::Sink::try_new(handle).map_err(|e| log::warn!("[sounds] {} didn't play: {e}", sound.key())).ok()?;
                        sink.set_volume(volume);
                        sink.append(source);
                        Some(sink)
                    };
                    let mut preview: Option<rodio::Sink> = None;
                    let mut looping: Option<rodio::Sink> = None;
                    loop {
                        match rx.recv_timeout(std::time::Duration::from_millis(50)) {
                            Ok(Cmd::Play(sound, volume)) => {
                                if let Some(sink) = sink_of(sound, volume) {
                                    sink.detach();
                                }
                            }
                            Ok(Cmd::Preview(sound, volume)) => {
                                if let Some(p) = preview.take() {
                                    p.stop();
                                }
                                preview = sink_of(sound, volume);
                                if let Ok(mut now) = PREVIEWING.lock() {
                                    *now = preview.as_ref().map(|_| sound);
                                }
                            }
                            Ok(Cmd::StopPreview) => {
                                if let Some(p) = preview.take() {
                                    p.stop();
                                }
                                if let Ok(mut now) = PREVIEWING.lock() {
                                    *now = None;
                                }
                            }
                            Ok(Cmd::Output(back)) => {
                                let _ = back.send(handle.clone());
                            }
                            Ok(Cmd::Loop(sound, volume)) => {
                                if let Some(l) = looping.take() {
                                    l.stop();
                                }
                                looping = handle.as_ref().and_then(|handle| {
                                    use rodio::Source;
                                    let source = rodio::Decoder::new(std::io::Cursor::new(sound.bytes())).map_err(|e| log::warn!("[sounds] {} didn't decode: {e}", sound.key())).ok()?;
                                    let sink = rodio::Sink::try_new(handle).ok()?;
                                    sink.set_volume(volume);
                                    sink.append(source.repeat_infinite());
                                    Some(sink)
                                });
                            }
                            Ok(Cmd::StopLoop) => {
                                if let Some(l) = looping.take() {
                                    l.stop();
                                }
                            }
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                        if preview.as_ref().is_some_and(rodio::Sink::empty) {
                            preview = None;
                            if let Ok(mut now) = PREVIEWING.lock() {
                                *now = None;
                            }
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
        let _ = tx.send(Cmd::Play(sound, volume));
    }
}

/// playLoop and its pause: the sound over and over at its volume (at 0, nothing), or no longer. Asking again for the
/// loop playing keeps it going.
pub fn set_looping(sound: Option<Sound>) {
    static NOW: std::sync::Mutex<Option<Sound>> = std::sync::Mutex::new(None);
    let Some(tx) = player() else { return };
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    if *now == sound {
        return;
    }
    *now = sound;
    match sound {
        Some(sound) => {
            let volume = effective_volume(sound);
            let _ = tx.send(if volume > 0. { Cmd::Loop(sound, volume) } else { Cmd::StopLoop });
        }
        None => {
            let _ = tx.send(Cmd::StopLoop);
        }
    }
}

/// togglePreview: a sound's preview, or its stop when it's the one playing; one at a time. At 0 nothing plays.
pub fn toggle_preview(sound: Sound) {
    let Some(tx) = player() else { return };
    if previewing() == Some(sound) {
        let _ = tx.send(Cmd::StopPreview);
        if let Ok(mut now) = PREVIEWING.lock() {
            *now = None;
        }
        return;
    }
    let volume = effective_volume(sound);
    if volume <= 0. {
        let _ = tx.send(Cmd::StopPreview);
        return;
    }
    if let Ok(mut now) = PREVIEWING.lock() {
        *now = Some(sound);
    }
    let _ = tx.send(Cmd::Preview(sound, volume));
}

/// The system's output, which the sounds' thread keeps open: none without one.
pub fn output() -> Option<rodio::OutputStreamHandle> {
    let tx = player()?;
    let (back, rx) = channel();
    tx.send(Cmd::Output(back)).ok()?;
    rx.recv_timeout(std::time::Duration::from_secs(2)).ok().flatten()
}

/// The sound previewing now.
pub fn previewing() -> Option<Sound> {
    PREVIEWING.lock().ok().and_then(|p| *p)
}

/// The saved volumes (0 to 200, 100 for one that's missing): the master's, then each sound's.
pub fn volume(key: &str) -> f64 {
    let saved = crate::storage::Storage::shared().get(AUDIO_SETTINGS_KEY).and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
    volume_of(saved.as_ref(), key)
}

/// set and setMaster: a volume saved, kept between 0 and 200, the others as they were.
pub fn set_volume(key: &str, value: f64) {
    let storage = crate::storage::Storage::shared();
    let mut saved = storage.get(AUDIO_SETTINGS_KEY).and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()).filter(serde_json::Value::is_object).unwrap_or_else(|| serde_json::json!({}));
    saved[key] = serde_json::json!(value.clamp(0., 200.));
    storage.set(AUDIO_SETTINGS_KEY, &saved.to_string());
}

/// The sounds Settings → Audio lists, each with its label.
pub const SOUNDS: [(Sound, &str); 6] = [
    (Sound::Notification, "settings_sound_notification"),
    (Sound::JoinVc, "settings_sound_join_voice"),
    (Sound::LeaveVc, "settings_sound_leave_voice"),
    (Sound::VoiceCalling, "settings_sound_incoming_call"),
    (Sound::ScreenSharingOn, "settings_sound_screen_share_on"),
    (Sound::ScreenSharingOff, "settings_sound_screen_share_off"),
];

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
