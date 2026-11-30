//! The microphone while voice is on: the one picked (the system's default unless another was), mixed to mono, resampled to 48 kHz and encoded as
//! Opus every 20 ms (as a browser's track would send it), each packet handed on with its level, for the speaking ring.
//! One thread owns the input stream (cpal's can't cross threads), another encodes.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use opus_pure::{Application, MAX_PACKET_BYTES, OpusEncoder};

/// A frame: 20 ms at 48 kHz.
pub const FRAME: usize = 960;

/// Noise suppression (`duvet_noise_suppression`, on unless turned off): RNNoise over the microphone before it's
/// encoded, as the source's worklet runs it.
pub static NOISE_SUPPRESSION: AtomicBool = AtomicBool::new(true);

/// An encoded frame, and its level (its RMS, 0 to 1).
pub struct Packet {
    pub data: Vec<u8>,
    pub level: f32,
}

pub struct Mic {
    stop: Arc<AtomicBool>,
}

impl Drop for Mic {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

struct Shared {
    samples: Mutex<Vec<f32>>,
    rate: AtomicU32,
}

/// Opens the microphone; each packet goes to `out` until the Mic is dropped. An error when there's none.
pub fn open(out: smol::channel::Sender<Packet>) -> Result<Mic, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let shared = Arc::new(Shared { samples: Mutex::new(Vec::new()), rate: AtomicU32::new(48_000) });
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
    {
        let (stop, shared) = (stop.clone(), shared.clone());
        std::thread::Builder::new()
            .name("voice-mic".into())
            .spawn(move || {
                let stream = match stream(&shared) {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok(()));
                while !stop.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                drop(stream);
            })
            .map_err(|e| e.to_string())?;
    }
    ready_rx.recv().map_err(|e| e.to_string())??;
    let stop2 = stop.clone();
    std::thread::Builder::new()
        .name("voice-encoder".into())
        .spawn(move || encode(shared, stop2, out, true))
        .map_err(|e| e.to_string())?;
    Ok(Mic { stop })
}

/// Opens the system's sound while a screen is shared with its audio (audio/loopback.rs): encoded as the microphone is,
/// without noise suppression, each packet to `out` until it's dropped. An error where it can't be captured.
pub fn open_system_audio(out: smol::channel::Sender<Packet>) -> Result<Mic, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let shared = Arc::new(Shared { samples: Mutex::new(Vec::new()), rate: AtomicU32::new(crate::audio::loopback::RATE) });
    {
        let s = shared.clone();
        crate::audio::loopback::open(
            move |block| {
                let mut out = s.samples.lock().unwrap_or_else(|e| e.into_inner());
                out.extend_from_slice(block);
                let len = out.len();
                if len > 192_000 {
                    out.drain(..len - 96_000);
                }
            },
            stop.clone(),
        )?;
    }
    let stop2 = stop.clone();
    std::thread::Builder::new()
        .name("screen-audio-encoder".into())
        .spawn(move || encode(shared, stop2, out, false))
        .map_err(|e| e.to_string())?;
    Ok(Mic { stop })
}

fn stream(shared: &Arc<Shared>) -> Result<cpal::Stream, String> {
    let s = shared.clone();
    let (stream, rate) = crate::audio::input::open(&crate::audio::input::chosen(), move |block| {
        let mut out = s.samples.lock().unwrap_or_else(|e| e.into_inner());
        out.extend_from_slice(block);
        // A stall never builds up a delay: past a second waiting, the oldest goes.
        let len = out.len();
        if len > 192_000 {
            out.drain(..len - 96_000);
        }
    })?;
    shared.rate.store(rate, Ordering::SeqCst);
    Ok(stream)
}

/// A linear resampler that keeps its place between blocks: `at` is the next output's position in the input, counted
/// from the block's first sample, with -1 the last sample of the block before.
struct Resampler {
    step: f64,
    at: f64,
    last: f32,
}

impl Resampler {
    fn new(from: f64, to: f64) -> Self {
        Resampler { step: from / to, at: 0., last: 0. }
    }

    fn feed(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if (self.step - 1.).abs() < 1e-9 {
            out.extend_from_slice(input);
            return;
        }
        let len = input.len() as f64;
        while self.at <= len - 1. {
            let i = self.at.floor();
            let frac = (self.at - i) as f32;
            let sample = |k: f64| if k < 0. { self.last } else { input[k as usize] };
            let (a, b) = (sample(i), sample(i + 1.));
            out.push(a + (b - a) * frac);
            self.at += self.step;
        }
        self.at -= len;
        if let Some(l) = input.last() {
            self.last = *l;
        }
    }
}

/// `voice`: the microphone's, denoised as speech; else the system's sound, as music.
fn encode(shared: Arc<Shared>, stop: Arc<AtomicBool>, out: smol::channel::Sender<Packet>, voice: bool) {
    let Ok(mut enc) = OpusEncoder::new(48_000, 1, if voice { Application::Voip } else { Application::Audio }) else { return };
    let mut resampler = Resampler::new(shared.rate.load(Ordering::SeqCst) as f64, 48_000.);
    let mut pending: Vec<f32> = Vec::with_capacity(FRAME * 4);
    let mut packet = vec![0u8; MAX_PACKET_BYTES];
    let mut denoise = nnnoiseless::DenoiseState::new();
    let mut scaled = [0.0f32; nnnoiseless::FRAME_SIZE];
    let mut clean = [0.0f32; nnnoiseless::FRAME_SIZE];
    while !stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(10));
        let got = std::mem::take(&mut *shared.samples.lock().unwrap_or_else(|e| e.into_inner()));
        if !got.is_empty() {
            resampler.feed(&got, &mut pending);
        }
        while pending.len() >= FRAME {
            let mut frame: Vec<f32> = pending.drain(..FRAME).collect();
            if voice && NOISE_SUPPRESSION.load(Ordering::Relaxed) {
                // RNNoise reads 480-sample frames on the 16-bit scale.
                for half in frame.chunks_mut(nnnoiseless::FRAME_SIZE) {
                    for (o, i) in scaled.iter_mut().zip(half.iter()) {
                        *o = i * 32768.;
                    }
                    denoise.process_frame(&mut clean, &scaled);
                    for (o, i) in half.iter_mut().zip(clean.iter()) {
                        *o = i / 32768.;
                    }
                }
            }
            let level = (frame.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).sqrt();
            let Ok(n) = enc.encode(&frame, FRAME, &mut packet) else { continue };
            if out.try_send(Packet { data: packet[..n].to_vec(), level }).is_err() && out.is_closed() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_resampler_keeps_its_rate_across_blocks() {
        let mut r = Resampler::new(44_100., 48_000.);
        let mut out = vec![];
        for _ in 0..10 {
            r.feed(&vec![0.5; 4410], &mut out);
        }
        assert!((out.len() as i64 - 48_000).abs() <= 2, "{}", out.len());
        assert!(out[100..].iter().all(|s| (s - 0.5).abs() < 1e-6));
    }
}
