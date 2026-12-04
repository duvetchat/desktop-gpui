//! A video file as a `<video>` element reads it: demuxed whole (MP4 and QuickTime with H.264, WebM and Matroska with
//! VP8), its sound decoded to samples (AAC through rodio's decoders, Opus as voice decodes it), and its pictures
//! decoded one after another (OpenH264, vp8-decoder) into the BGRA GPUI draws, in the order they show.
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::io::Cursor;

use crate::audio::decode::Audio;

/// The picture's codec, and what it needs to start.
pub enum Codec {
    /// H.264 in MP4: its parameter sets, and the size of each NAL unit's length.
    H264 { sps: Vec<Vec<u8>>, pps: Vec<Vec<u8>>, length_size: usize },
    Vp8,
}

/// One coded picture, in decode order, with the time it shows at.
pub struct Sample {
    pub time: f64,
    pub keyframe: bool,
    pub data: Vec<u8>,
}

pub struct Movie {
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub codec: Codec,
    pub samples: Vec<Sample>,
    pub audio: Option<Audio>,
}

impl Movie {
    /// The keyframe a seek to `t` decodes from: the last one at or before it.
    pub fn keyframe_before(&self, t: f64) -> usize {
        let mut at = 0;
        for (i, s) in self.samples.iter().enumerate() {
            if s.keyframe && s.time <= t + 1e-6 {
                at = i;
            }
        }
        at
    }
}

/// Reads a file by its first bytes: the EBML mark is Matroska or WebM, anything else is tried as MP4.
pub fn demux(bytes: &[u8]) -> Result<Movie, String> {
    demux_with(bytes, true).map(|(movie, _)| movie)
}

/// Its pictures alone, for a poster: the sound isn't decoded, only told of (whether the file has a track a play
/// decodes).
pub fn demux_pictures(bytes: &[u8]) -> Result<(Movie, bool), String> {
    demux_with(bytes, false)
}

fn demux_with(bytes: &[u8], sound: bool) -> Result<(Movie, bool), String> {
    if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) { demux_webm(bytes, sound) } else { demux_mp4(bytes, sound) }
}

fn demux_mp4(bytes: &[u8], sound: bool) -> Result<(Movie, bool), String> {
    let mut reader = mp4::Mp4Reader::read_header(Cursor::new(bytes), bytes.len() as u64).map_err(|e| e.to_string())?;
    let (id, timescale, width, height, sps, pps, length_size) = {
        let track = reader.tracks().values().find(|t| matches!(t.media_type(), Ok(mp4::MediaType::H264))).ok_or("no H.264 picture")?;
        let avc = track.trak.mdia.minf.stbl.stsd.avc1.as_ref().ok_or("no avc1")?;
        let sps = avc.avcc.sequence_parameter_sets.iter().map(|n| n.bytes.clone()).collect::<Vec<_>>();
        let pps = avc.avcc.picture_parameter_sets.iter().map(|n| n.bytes.clone()).collect::<Vec<_>>();
        (track.track_id(), track.timescale().max(1) as f64, track.width() as u32, track.height() as u32, sps, pps, avc.avcc.length_size_minus_one as usize + 1)
    };
    // rodio's MP4 reader panics on a file with no sound: only one with an AAC track goes to it.
    let has_aac = reader.tracks().values().any(|t| matches!(t.media_type(), Ok(mp4::MediaType::AAC)));
    let count = reader.sample_count(id).map_err(|e| e.to_string())?;
    let mut samples = Vec::with_capacity(count as usize);
    let mut duration: f64 = 0.;
    for n in 1..=count {
        let Some(s) = reader.read_sample(id, n).map_err(|e| e.to_string())? else { continue };
        let time = (s.start_time as f64 + s.rendering_offset as f64) / timescale;
        duration = duration.max((s.start_time + s.duration as u64) as f64 / timescale);
        samples.push(Sample { time, keyframe: s.is_sync, data: s.bytes.to_vec() });
    }
    // The first picture shows at 0, whatever offset an edit list would have taken off.
    let first = samples.iter().map(|s| s.time).fold(f64::INFINITY, f64::min);
    if first.is_finite() && first > 0. {
        for s in &mut samples {
            s.time -= first;
        }
    }
    let audio = if has_aac && sound { std::panic::catch_unwind(|| crate::audio::decode::decode_any(bytes.to_vec())).ok().and_then(Result::ok) } else { None };
    if let Some(a) = &audio {
        duration = duration.max(a.duration());
    }
    Ok((Movie { width, height, duration, codec: Codec::H264 { sps, pps, length_size }, samples, audio }, has_aac))
}

fn demux_webm(bytes: &[u8], sound: bool) -> Result<(Movie, bool), String> {
    use matroska_demuxer::{Frame, MatroskaFile, TrackType};
    let mut file = MatroskaFile::open(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let scale = file.info().timestamp_scale().get() as f64 / 1e9;
    let video = file.tracks().iter().find(|t| t.track_type() == TrackType::Video && codec_is(t.codec_id(), "V_VP8")).ok_or("no VP8 picture")?;
    let (video_track, width, height) = (video.track_number().get(), video.video().map(|v| v.pixel_width().get() as u32).unwrap_or(0), video.video().map(|v| v.pixel_height().get() as u32).unwrap_or(0));
    let opus = file.tracks().iter().find(|t| t.track_type() == TrackType::Audio && codec_is(t.codec_id(), "A_OPUS")).map(|t| t.track_number().get());
    let mut duration = file.info().duration().map(|d| d * scale).unwrap_or(0.);
    let mut samples = vec![];
    let mut decoder = opus.filter(|_| sound).and_then(|_| opus_pure::OpusDecoder::new(48_000, 1).ok());
    let mut pcm = vec![0.0f32; opus_pure::MAX_PACKET_SAMPLES];
    let mut sound: Vec<f32> = vec![];
    let mut frame = Frame::default();
    while file.next_frame(&mut frame).map_err(|e| e.to_string())? {
        let time = frame.timestamp as f64 * scale;
        if frame.track == video_track {
            // Bit 0 of a VP8 frame's first byte is clear on a keyframe.
            let keyframe = frame.is_keyframe.unwrap_or_else(|| frame.data.first().is_some_and(|b| b & 1 == 0));
            duration = duration.max(time);
            samples.push(Sample { time, keyframe, data: std::mem::take(&mut frame.data) });
        } else if Some(frame.track) == opus {
            if let Some(d) = decoder.as_mut() {
                if let Ok(n) = d.decode(&frame.data, opus_pure::MAX_PACKET_SAMPLES, &mut pcm) {
                    sound.extend_from_slice(&pcm[..n]);
                }
            }
        }
    }
    let audio = (!sound.is_empty()).then(|| Audio { channels: 1, rate: 48_000, data: sound });
    if let Some(a) = &audio {
        duration = duration.max(a.duration());
    }
    Ok((Movie { width, height, duration, codec: Codec::Vp8, samples, audio }, opus.is_some()))
}

/// A track's codec ID, which some muxers (GStreamer's) end with a NUL.
fn codec_is(id: &str, want: &str) -> bool {
    id.trim_end_matches('\0') == want
}

/// A picture decoded: its size, its BGRA pixels, and when it shows.
pub struct Picture {
    pub time: f64,
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Decodes a movie's pictures in order, handing them out in the order they show: H.264 can send a picture before one
/// that shows ahead of it, so each picture out takes the earliest time of those sent in and not yet out.
pub struct Decoder {
    inner: Inner,
    pending: BinaryHeap<Reverse<u64>>,
}

enum Inner {
    H264 { decoder: Box<openh264::decoder::Decoder>, sps: Vec<Vec<u8>>, pps: Vec<Vec<u8>>, length_size: usize, started: bool },
    Vp8(Box<vp8_decoder::Decoder>),
}

/// OpenH264 without its flush after each decode: a picture held back for a B-frame stays held until its turn, which
/// the flush broke (every picture after the first B-frame failed).
fn h264_decoder() -> Result<openh264::decoder::Decoder, String> {
    let config = openh264::decoder::DecoderConfig::new().flush_after_decode(openh264::decoder::Flush::NoFlush);
    openh264::decoder::Decoder::with_api_config(openh264::OpenH264API::from_source(), config).map_err(|e| e.to_string())
}

/// Times as whole microseconds, for the heap.
fn micros(t: f64) -> u64 {
    (t.max(0.) * 1e6).round() as u64
}

impl Decoder {
    pub fn new(movie: &Movie) -> Result<Self, String> {
        let inner = match &movie.codec {
            Codec::H264 { sps, pps, length_size } => Inner::H264 { decoder: Box::new(h264_decoder()?), sps: sps.clone(), pps: pps.clone(), length_size: *length_size, started: false },
            Codec::Vp8 => Inner::Vp8(Box::new(vp8_decoder::Decoder::new())),
        };
        Ok(Self { inner, pending: BinaryHeap::new() })
    }

    /// Sends one sample in; a picture may come out (not necessarily this one).
    pub fn decode(&mut self, sample: &Sample) -> Option<Picture> {
        match &mut self.inner {
            Inner::H264 { decoder, sps, pps, length_size, started } => {
                let mut annex_b = vec![];
                // The parameter sets go before the first keyframe, and before each one after, as a stream carries them.
                if sample.keyframe || !*started {
                    for nal in sps.iter().chain(pps.iter()) {
                        annex_b.extend_from_slice(&[0, 0, 0, 1]);
                        annex_b.extend_from_slice(nal);
                    }
                    *started = true;
                }
                annex_b.extend(avcc_to_annex_b(&sample.data, *length_size));
                self.pending.push(Reverse(micros(sample.time)));
                let yuv = decoder.decode(&annex_b).ok().flatten()?;
                use openh264::formats::YUVSource;
                let (w, h) = yuv.dimensions();
                let mut rgba = vec![0u8; w * h * 4];
                yuv.write_rgba8(&mut rgba);
                for px in rgba.chunks_exact_mut(4) {
                    px.swap(0, 2);
                }
                let time = self.pending.pop().map(|Reverse(t)| t as f64 / 1e6).unwrap_or(sample.time);
                Some(Picture { time, width: w as u32, height: h as u32, bgra: rgba })
            }
            Inner::Vp8(decoder) => {
                let picture = decoder.decode(&sample.data).ok().flatten()?;
                let (w, h) = (picture.width, picture.height);
                Some(Picture { time: sample.time, width: w, height: h, bgra: crate::voice::video::i420_to_bgra(&picture.to_i420(), w, h) })
            }
        }
    }

    /// The pictures still held back once every sample went in, in the order they show.
    pub fn flush(&mut self) -> Vec<Picture> {
        let Inner::H264 { decoder, .. } = &mut self.inner else { return vec![] };
        use openh264::formats::YUVSource;
        let mut out = vec![];
        if let Ok(left) = decoder.flush_remaining() {
            for yuv in left {
                let (w, h) = yuv.dimensions();
                let mut rgba = vec![0u8; w * h * 4];
                yuv.write_rgba8(&mut rgba);
                for px in rgba.chunks_exact_mut(4) {
                    px.swap(0, 2);
                }
                let time = self.pending.pop().map(|Reverse(t)| t as f64 / 1e6).unwrap_or(0.);
                out.push(Picture { time, width: w as u32, height: h as u32, bgra: rgba });
            }
        }
        out
    }

    /// A seek: what was sent in and never came out is forgotten.
    pub fn reset_order(&mut self) {
        self.pending.clear();
    }
}

/// AVCC's length-prefixed NAL units as Annex B's start codes.
pub fn avcc_to_annex_b(data: &[u8], length_size: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 16);
    let mut at = 0;
    while at + length_size <= data.len() {
        let len = data[at..at + length_size].iter().fold(0usize, |n, b| (n << 8) | *b as usize);
        at += length_size;
        if len == 0 || at + len > data.len() {
            break;
        }
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(&data[at..at + len]);
        at += len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avcc_units_become_start_codes() {
        let avcc = [0, 0, 0, 2, 0x65, 0x88, 0, 0, 0, 1, 0x41];
        assert_eq!(avcc_to_annex_b(&avcc, 4), vec![0, 0, 0, 1, 0x65, 0x88, 0, 0, 0, 1, 0x41]);
        // A length past the end stops it.
        assert_eq!(avcc_to_annex_b(&[0, 0, 0, 9, 1], 4), Vec::<u8>::new());
    }

    #[test]
    fn a_seek_starts_at_the_keyframe_before() {
        let samples = [(0., true), (0.5, false), (1., true), (1.5, false)].iter().map(|(t, k)| Sample { time: *t, keyframe: *k, data: vec![] }).collect();
        let movie = Movie { width: 2, height: 2, duration: 2., codec: Codec::Vp8, samples, audio: None };
        assert_eq!(movie.keyframe_before(0.7), 0);
        assert_eq!(movie.keyframe_before(1.2), 2);
        assert_eq!(movie.keyframe_before(1.), 2);
    }

    /// Files on disk (`DUVET_TEST_VIDEOS`, a folder of them): each demuxed, and every picture decoded in time order.
    #[test]
    #[ignore]
    fn decodes_the_files_given() {
        let dir = std::env::var("DUVET_TEST_VIDEOS").expect("DUVET_TEST_VIDEOS");
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let bytes = std::fs::read(entry.path()).unwrap();
            let movie = demux(&bytes).unwrap_or_else(|e| panic!("{:?}: {e}", entry.path()));
            let mut d = Decoder::new(&movie).unwrap();
            let mut times = vec![];
            for s in &movie.samples {
                if let Some(p) = d.decode(s) {
                    assert_eq!(p.bgra.len(), (p.width * p.height * 4) as usize);
                    times.push(p.time);
                }
            }
            times.extend(d.flush().iter().map(|p| p.time));
            eprintln!("{:?}: {}x{} {:.2}s, {} samples, {} pictures, audio {:?}", entry.path().file_name().unwrap(), movie.width, movie.height, movie.duration, movie.samples.len(), times.len(), movie.audio.as_ref().map(|a| (a.channels, a.rate, a.duration())));
            assert_eq!(times.len(), movie.samples.len(), "every picture decodes");
            assert!(times.windows(2).all(|w| w[0] <= w[1]), "pictures come out in time order");
        }
    }
}
