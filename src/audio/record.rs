//! A voice note's recording (ChatInput's MediaRecorder): the system's default microphone, mixed to mono, as long as it
//! goes on; a pause drops what comes meanwhile. Stopped, it's resampled to 48 kHz and encoded as Ogg Opus, the format
//! the mobile app sends and every player reads. One thread owns the input stream (cpal's can't cross threads).
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use opus_pure::{Application, MAX_PACKET_BYTES, OggOpusWriter, OpusEncoder, OpusHead};

use super::decode::RATE;

/// A recording under way.
pub struct Recorder {
    tx: Sender<Cmd>,
    shared: Arc<Shared>,
}

struct Shared {
    samples: Mutex<Vec<f32>>,
    paused: AtomicBool,
    rate: AtomicU32,
}

enum Cmd {
    Stop(Sender<Result<Vec<u8>, String>>),
    Cancel,
}

impl Recorder {
    /// The microphone opened and recording; an error when there's none, or it can't open.
    pub fn start() -> Result<Recorder, String> {
        let shared = Arc::new(Shared { samples: Mutex::new(Vec::new()), paused: AtomicBool::new(false), rate: AtomicU32::new(RATE) });
        let (tx, rx) = channel::<Cmd>();
        let (ready_tx, ready_rx) = channel::<Result<(), String>>();
        let held = shared.clone();
        std::thread::Builder::new().name("recording".into()).spawn(move || run(held, rx, ready_tx)).map_err(|e| e.to_string())?;
        ready_rx.recv().map_err(|e| e.to_string())??;
        Ok(Recorder { tx, shared })
    }

    /// togglePause: what the microphone hears while paused isn't kept.
    pub fn set_paused(&self, paused: bool) {
        self.shared.paused.store(paused, Ordering::SeqCst);
    }

    /// The recording, ended, as an Ogg Opus file; an error when nothing was heard.
    pub fn stop(self) -> Result<Vec<u8>, String> {
        let (back, rx) = channel();
        self.tx.send(Cmd::Stop(back)).map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?
    }

    /// cancelRecording: the microphone closed, nothing kept.
    pub fn cancel(self) {
        let _ = self.tx.send(Cmd::Cancel);
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Cancel);
    }
}

fn run(shared: Arc<Shared>, rx: Receiver<Cmd>, ready: Sender<Result<(), String>>) {
    let stream = match open(&shared) {
        Ok(s) => s,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    match rx.recv() {
        Ok(Cmd::Stop(back)) => {
            drop(stream);
            let samples = std::mem::take(&mut *shared.samples.lock().unwrap_or_else(|e| e.into_inner()));
            let rate = shared.rate.load(Ordering::SeqCst);
            let _ = back.send(encode(&resample(&samples, rate, RATE)));
        }
        Ok(Cmd::Cancel) | Err(_) => drop(stream),
    }
}

/// The default input, its own rate and format, each block mixed to mono into the shared samples.
fn open(shared: &Arc<Shared>) -> Result<cpal::Stream, String> {
    let device = cpal::default_host().default_input_device().ok_or("no microphone")?;
    let config = device.default_input_config().map_err(|e| e.to_string())?;
    shared.rate.store(config.sample_rate().0, Ordering::SeqCst);
    let channels = config.channels().max(1) as usize;
    let err = |e: cpal::StreamError| log::warn!("[recording] {e}");
    fn push<T: Copy>(shared: &Shared, data: &[T], channels: usize, to_f32: impl Fn(T) -> f32) {
        if shared.paused.load(Ordering::Relaxed) {
            return;
        }
        let mut out = shared.samples.lock().unwrap_or_else(|e| e.into_inner());
        out.extend(data.chunks(channels).map(|frame| frame.iter().map(|s| to_f32(*s)).sum::<f32>() / channels as f32));
    }
    let stream_config: cpal::StreamConfig = config.clone().into();
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => {
            let s = shared.clone();
            device.build_input_stream(&stream_config, move |d: &[f32], _: &_| push(&s, d, channels, |v| v), err, None)
        }
        cpal::SampleFormat::I16 => {
            let s = shared.clone();
            device.build_input_stream(&stream_config, move |d: &[i16], _: &_| push(&s, d, channels, |v| v as f32 / 32768.), err, None)
        }
        cpal::SampleFormat::U16 => {
            let s = shared.clone();
            device.build_input_stream(&stream_config, move |d: &[u16], _: &_| push(&s, d, channels, |v| (v as f32 - 32768.) / 32768.), err, None)
        }
        cpal::SampleFormat::I32 => {
            let s = shared.clone();
            device.build_input_stream(&stream_config, move |d: &[i32], _: &_| push(&s, d, channels, |v| v as f32 / 2_147_483_648.), err, None)
        }
        other => return Err(format!("the microphone's format ({other}) isn't one the app reads")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

/// Linear resampling, plenty for a voice.
pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let len = (input.len() as u64 * to as u64 / from as u64) as usize;
    let step = from as f64 / to as f64;
    (0..len)
        .map(|i| {
            let at = i as f64 * step;
            let j = at as usize;
            let frac = (at - j as f64) as f32;
            let a = input[j.min(input.len() - 1)];
            let b = input[(j + 1).min(input.len() - 1)];
            a + (b - a) * frac
        })
        .collect()
}

/// Mono samples at 48 kHz as an Ogg Opus file, its last frame filled out with silence.
pub fn encode(samples: &[f32]) -> Result<Vec<u8>, String> {
    if samples.is_empty() {
        return Err("nothing was recorded".into());
    }
    let mut enc = OpusEncoder::new(RATE as i32, 1, Application::Voip).map_err(|e| e.to_string())?;
    let head = OpusHead::for_encoder(&enc, RATE);
    let mut w = OggOpusWriter::new(Vec::new(), head).map_err(|e| e.to_string())?;
    let mut packet = vec![0u8; MAX_PACKET_BYTES];
    const FRAME: usize = (RATE / 50) as usize;
    let mut frame = vec![0.0f32; FRAME];
    for chunk in samples.chunks(FRAME) {
        frame[..chunk.len()].copy_from_slice(chunk);
        frame[chunk.len()..].fill(0.);
        let n = enc.encode(&frame, FRAME, &mut packet).map_err(|e| e.to_string())?;
        w.write_packet(&packet[..n]).map_err(|e| e.to_string())?;
    }
    w.finish().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_comes_back_as_a_note_of_its_length() {
        let at_44k: Vec<f32> = (0..44_100 * 2).map(|i| (i as f32 * 220. * std::f32::consts::TAU / 44_100.).sin() * 0.3).collect();
        let at_48k = resample(&at_44k, 44_100, RATE);
        assert_eq!(at_48k.len(), 96_000);
        let file = encode(&at_48k).unwrap();
        let back = super::super::decode::decode(&file).unwrap();
        let secs = back.samples.len() as f64 / RATE as f64;
        assert!((secs - 2.0).abs() < 0.03, "{secs}");
        assert!(encode(&[]).is_err());
    }
}
