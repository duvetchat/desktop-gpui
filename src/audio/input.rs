//! The microphones (mic-devices.ts's listMicrophones, and the `selectedMicId` store): the ones the system offers, the
//! one picked (`duvet_mic_id`; empty is the system's default), and an input stream opened on it, mixed to mono, for
//! voice, voice notes and Settings' test alike. A picked microphone that's gone opens the default, as a browser's
//! `deviceId` that no longer exists falls back on another. cpal's streams can't cross threads: whoever opens one keeps
//! it on the thread that made it.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

const KEY: &str = "duvet_mic_id";

/// A microphone the pickers offer: its ID (the system's name for it) and the name shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Microphone {
    pub id: String,
    pub label: String,
}

/// The microphone picked; empty is the system's default.
pub fn chosen() -> String {
    crate::storage::Storage::shared().get(KEY).unwrap_or_default()
}

pub fn set_chosen(id: &str) {
    crate::storage::Storage::shared().set(KEY, id);
}

/// isMicInUse: the one picked, or the system's default when none was.
pub fn in_use(mic: &Microphone, picked: &str) -> bool {
    if picked.is_empty() { mic.id == DEFAULT_ID } else { mic.id == picked }
}

/// The ID the system's own default goes by in the list (Chromium's "default" entry).
pub const DEFAULT_ID: &str = "default";

/// Its name, as the system gives it to Chromium (a device's label, not one of the app's words).
const DEFAULT_LABEL: &str = "Default";

/// The microphones there are now, the system's default first (as Chromium lists its "Default").
pub fn microphones() -> Vec<Microphone> {
    let mut out = vec![];
    let mut push = |id: String, label: String| {
        if !out.iter().any(|m: &Microphone| m.id == id) {
            out.push(Microphone { id, label });
        }
    };
    #[cfg(target_os = "linux")]
    {
        // ALSA's hints, read without opening anything: one entry per card's capture device (sysdefault), named by its
        // description's first line. The plugins in front of them (pulse, pipewire, dsnoop, plughw…) are the same
        // microphones again.
        let any = cpal::default_host().default_input_device().is_some();
        if any {
            push(DEFAULT_ID.into(), DEFAULT_LABEL.into());
        }
        if let Ok(hints) = alsa::device_name::HintIter::new_str(None, "pcm") {
            for h in hints {
                if h.direction == Some(alsa::Direction::Playback) {
                    continue;
                }
                let Some(name) = h.name else { continue };
                if !name.starts_with("sysdefault:") {
                    continue;
                }
                let label = h.desc.as_deref().and_then(|d| d.lines().next()).map(str::trim).filter(|d| !d.is_empty()).map(str::to_string).unwrap_or_default();
                push(name, label);
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let host = cpal::default_host();
        if let Some(d) = host.default_input_device() {
            push(DEFAULT_ID.into(), match d.name() {
                Ok(n) => format!("{DEFAULT_LABEL} - {n}"),
                Err(_) => DEFAULT_LABEL.into(),
            });
        }
        if let Ok(devices) = host.input_devices() {
            for d in devices {
                if let Ok(name) = d.name() {
                    push(name.clone(), name);
                }
            }
        }
    }
    out
}

/// The device a microphone's ID names, else the system's default.
fn device(id: &str) -> Option<cpal::Device> {
    let host = cpal::default_host();
    if !id.is_empty() && id != DEFAULT_ID {
        if let Ok(mut devices) = host.input_devices() {
            if let Some(d) = devices.find(|d| d.name().is_ok_and(|n| n == id)) {
                return Some(d);
            }
        }
        log::info!("[audio] the microphone picked isn't here: the default opens");
    }
    host.default_input_device()
}

/// The picked microphone opened at its own rate: each block mixed to mono goes to `on_block`. Its rate comes back with
/// it; the stream plays until it's dropped.
pub fn open(id: &str, mut on_block: impl FnMut(&[f32]) + Send + 'static) -> Result<(cpal::Stream, u32), String> {
    let device = device(id).ok_or("no microphone")?;
    let config = device.default_input_config().map_err(|e| e.to_string())?;
    let rate = config.sample_rate().0;
    let channels = config.channels().max(1) as usize;
    let err = |e: cpal::StreamError| log::warn!("[audio] the microphone: {e}");
    let cfg: cpal::StreamConfig = config.clone().into();
    let mut mono: Vec<f32> = Vec::new();
    let mut mix = move |data: &mut dyn Iterator<Item = f32>| {
        mono.clear();
        let mut sum = 0.;
        let mut n = 0;
        for s in data {
            sum += s;
            n += 1;
            if n == channels {
                mono.push(sum / channels as f32);
                sum = 0.;
                n = 0;
            }
        }
        on_block(&mono);
    };
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => device.build_input_stream(&cfg, move |d: &[f32], _: &_| mix(&mut d.iter().copied()), err, None),
        cpal::SampleFormat::I16 => device.build_input_stream(&cfg, move |d: &[i16], _: &_| mix(&mut d.iter().map(|v| *v as f32 / 32768.)), err, None),
        cpal::SampleFormat::U16 => device.build_input_stream(&cfg, move |d: &[u16], _: &_| mix(&mut d.iter().map(|v| (*v as f32 - 32768.) / 32768.)), err, None),
        cpal::SampleFormat::I32 => device.build_input_stream(&cfg, move |d: &[i32], _: &_| mix(&mut d.iter().map(|v| *v as f32 / 2_147_483_648.)), err, None),
        other => return Err(format!("the microphone's format ({other}) isn't one the app reads")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, rate))
}

/// Settings' microphone test: the input's level, which the meter draws; nothing is played back, so there's no echo.
/// Dropped, the microphone closes.
pub struct Meter {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    samples: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<f32>>>,
}

/// The window the level is read over: an analyser's 512 samples.
const WINDOW: usize = 512;

impl Meter {
    pub fn open(id: &str) -> Result<Meter, String> {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};
        let stop = Arc::new(AtomicBool::new(false));
        let samples = Arc::new(Mutex::new(std::collections::VecDeque::with_capacity(WINDOW)));
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let (id, s, held) = (id.to_string(), samples.clone(), stop.clone());
        std::thread::Builder::new()
            .name("mic-test".into())
            .spawn(move || {
                let opened = open(&id, move |block| {
                    let mut buf = s.lock().unwrap_or_else(|e| e.into_inner());
                    buf.extend(block.iter().copied());
                    let extra = buf.len().saturating_sub(WINDOW);
                    buf.drain(..extra);
                });
                let stream = match opened {
                    Ok((stream, _)) => stream,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok(()));
                while !held.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                drop(stream);
            })
            .map_err(|e| e.to_string())?;
        ready_rx.recv().map_err(|e| e.to_string())??;
        Ok(Meter { stop, samples })
    }

    /// What it hears now: the last window's root mean square, lifted to fill the meter (speech sits well under a
    /// full wave), 0 to 1.
    pub fn heard(&self) -> f32 {
        let buf = self.samples.lock().unwrap_or_else(|e| e.into_inner());
        heard(buf.iter().copied())
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// meter's level: √(power/n) × 4, at most 1.
pub fn heard(samples: impl Iterator<Item = f32>) -> f32 {
    let (mut power, mut n) = (0f32, 0usize);
    for s in samples {
        power += s * s;
        n += 1;
    }
    if n == 0 { 0. } else { ((power / n as f32).sqrt() * 4.).min(1.) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_level_is_the_rms_lifted_four_times_and_capped() {
        assert_eq!(heard(std::iter::empty()), 0.);
        assert!((heard([0.1f32; 512].into_iter()) - 0.4).abs() < 1e-5);
        assert_eq!(heard([0.9f32; 512].into_iter()), 1.);
    }

    #[test]
    fn the_default_is_in_use_while_nothing_is_picked() {
        let default = Microphone { id: DEFAULT_ID.into(), label: "Default".into() };
        let other = Microphone { id: "sysdefault:CARD=USB".into(), label: "USB".into() };
        assert!(in_use(&default, ""));
        assert!(!in_use(&other, ""));
        assert!(in_use(&other, "sysdefault:CARD=USB"));
        assert!(!in_use(&default, "sysdefault:CARD=USB"));
    }
}
