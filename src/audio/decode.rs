//! A voice note's samples: an Ogg Opus file (the mobile app's, and Android's, whose pages carry their packets' starts
//! as granule positions and whose stream never ends: lib/audio/ogg.ts) or a WebM Opus one (a browser's recording), each
//! decoded whole to mono at 48 kHz, Opus's own rate. Granule positions aren't read: every packet is decoded and the
//! header's pre-skip dropped from the front, so Android's notes need no repair.
use opus_pure::{MAX_PACKET_SAMPLES, OggOpusReader, OpusDecoder};

/// The rate notes are decoded at.
pub const RATE: u32 = 48_000;

/// A note's samples, mono at `RATE`.
#[derive(Clone, Debug)]
pub struct Decoded {
    pub samples: Vec<f32>,
}

/// Any audio a player reads, at its own rate and channels, interleaved.
#[derive(Clone, Debug)]
pub struct Audio {
    pub channels: u16,
    pub rate: u32,
    pub data: Vec<f32>,
}

impl Audio {
    pub fn frames(&self) -> usize {
        self.data.len() / self.channels.max(1) as usize
    }

    pub fn duration(&self) -> f64 {
        self.frames() as f64 / self.rate.max(1) as f64
    }

    /// Its channels mixed to one, for its bars.
    pub fn mono(&self) -> Vec<f32> {
        let c = self.channels.max(1) as usize;
        if c == 1 {
            return self.data.clone();
        }
        self.data.chunks(c).map(|f| f.iter().sum::<f32>() / c as f32).collect()
    }
}

/// An audio file or a voice note: Opus (in Ogg or WebM) through `decode`, anything else (MP3, AAC in MP4, FLAC, WAV,
/// Ogg Vorbis) through rodio's decoders, as a browser's audio element plays them.
pub fn decode_any(bytes: Vec<u8>) -> Result<Audio, String> {
    let opus = (bytes.starts_with(b"OggS") && bytes.windows(8).take(200).any(|w| w == b"OpusHead")) || bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]);
    if opus {
        if let Ok(d) = decode(&bytes) {
            return Ok(Audio { channels: 1, rate: RATE, data: d.samples });
        }
    }
    let decoder = rodio::Decoder::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let channels = rodio::Source::channels(&decoder);
    let rate = rodio::Source::sample_rate(&decoder);
    let data: Vec<f32> = decoder.map(|s: i16| s as f32 / 32768.).collect();
    if data.is_empty() {
        return Err("no audio".into());
    }
    Ok(Audio { channels, rate, data })
}

/// Decodes a voice note by its first bytes: `OggS` an Ogg stream, the EBML mark a WebM one.
pub fn decode(bytes: &[u8]) -> Result<Decoded, String> {
    if bytes.starts_with(b"OggS") {
        decode_ogg(bytes)
    } else if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        decode_webm(bytes)
    } else {
        Err("not an Ogg or WebM file".into())
    }
}

/// Decodes packets in order, dropping `pre_skip` samples from the front. A packet that doesn't decode ends the note
/// there, as a browser plays a truncated file up to its break; none at all is an error.
fn decode_packets<'a>(packets: impl Iterator<Item = Vec<u8>> + 'a, pre_skip: usize) -> Result<Decoded, String> {
    let mut decoder = OpusDecoder::new(RATE as i32, 1).map_err(|e| e.to_string())?;
    let mut block = vec![0.0f32; MAX_PACKET_SAMPLES];
    let mut samples = Vec::new();
    let mut any = false;
    for packet in packets {
        match decoder.decode(&packet, MAX_PACKET_SAMPLES, &mut block) {
            Ok(n) => {
                any = true;
                samples.extend_from_slice(&block[..n]);
            }
            Err(e) if any => {
                log::warn!("[voice notes] a packet didn't decode, the note ends there: {e}");
                break;
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    if !any {
        return Err("no audio".into());
    }
    let skip = pre_skip.min(samples.len());
    samples.drain(..skip);
    Ok(Decoded { samples })
}

fn decode_ogg(bytes: &[u8]) -> Result<Decoded, String> {
    let mut reader = OggOpusReader::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let pre_skip = reader.head().pre_skip as usize;
    let mut packets = Vec::new();
    loop {
        match reader.read_packet() {
            Ok(Some(p)) => packets.push(p.data),
            Ok(None) => break,
            // A stream cut short (an upload's last page), or one that never ends: what came before plays.
            Err(e) => {
                if packets.is_empty() {
                    return Err(e.to_string());
                }
                log::warn!("[voice notes] the Ogg stream breaks off: {e}");
                break;
            }
        }
    }
    decode_packets(packets.into_iter(), pre_skip)
}

/// An EBML element's ID (its length marker kept), from `at`; with how many bytes it took.
fn element_id(b: &[u8], at: usize) -> Option<(u32, usize)> {
    let first = *b.get(at)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 4 {
        return None;
    }
    let mut id = 0u32;
    for i in 0..len {
        id = (id << 8) | *b.get(at + i)? as u32;
    }
    Some((id, len))
}

/// An EBML element's size, its marker taken off (`None` inside for an unknown size); with how many bytes it took.
fn element_size(b: &[u8], at: usize) -> Option<(Option<u64>, usize)> {
    let first = *b.get(at)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 {
        return None;
    }
    let mut v = (first as u64) & (0xFF >> len);
    let mut unknown = v == (0xFF >> len);
    for i in 1..len {
        let byte = *b.get(at + i)?;
        unknown &= byte == 0xFF;
        v = (v << 8) | byte as u64;
    }
    Some((if unknown { None } else { Some(v) }, len))
}

/// A browser's WebM recording: its blocks' Opus packets in order, and the pre-skip from its track's OpusHead. The
/// containers (the segment, its tracks and clusters, a block group) are read into, whatever their size says (a
/// recording's segment and clusters have none), and anything else is stepped over.
fn decode_webm(b: &[u8]) -> Result<Decoded, String> {
    const MASTERS: [u32; 5] = [0x18538067, 0x1654AE6B, 0xAE, 0x1F43B675, 0xA0];
    const SIMPLE_BLOCK: u32 = 0xA3;
    const BLOCK: u32 = 0xA1;
    const CODEC_PRIVATE: u32 = 0x63A2;
    let mut at = 0;
    let mut pre_skip = 0usize;
    let mut packets = Vec::new();
    while at < b.len() {
        let Some((id, id_len)) = element_id(b, at) else { break };
        let Some((size, size_len)) = element_size(b, at + id_len) else { break };
        let data = at + id_len + size_len;
        if MASTERS.contains(&id) {
            at = data;
            continue;
        }
        let Some(size) = size else { break };
        let end = (data as u64).saturating_add(size).min(b.len() as u64) as usize;
        let body = &b[data.min(end)..end];
        match id {
            CODEC_PRIVATE if body.starts_with(b"OpusHead") && body.len() >= 12 => pre_skip = u16::from_le_bytes([body[10], body[11]]) as usize,
            SIMPLE_BLOCK | BLOCK => {
                // The track's number, a 2-byte timecode, then the flags; a laced block (a recorder writes none) is skipped.
                if let Some((_, track_len)) = element_size(body, 0) {
                    let head = track_len + 3;
                    if body.len() > head && body[track_len + 2] & 0x06 == 0 {
                        packets.push(body[head..].to_vec());
                    }
                }
            }
            _ => {}
        }
        at = end.max(data);
        if data >= b.len() {
            break;
        }
    }
    decode_packets(packets.into_iter(), pre_skip)
}

/// analyzeWaveform's bars: the mean level of each of `count` stretches, as a share of the loudest (0.08 to 1).
pub fn bars(samples: &[f32], count: usize) -> Option<Vec<f32>> {
    let block = samples.len() / count.max(1);
    if block == 0 {
        return None;
    }
    let levels: Vec<f32> = (0..count).map(|i| samples[i * block..(i + 1) * block].iter().map(|s| s.abs()).sum::<f32>() / block as f32).collect();
    let max = levels.iter().cloned().fold(0.001f32, f32::max);
    Some(levels.iter().map(|v| 0.08 + (v / max) * 0.92).collect())
}

/// fallbackBars: bars made up from the note's URL until its own are known, as the source's 32-bit hash makes them.
pub fn fallback_bars(seed: &str, count: usize) -> Vec<f32> {
    let mut hash: i32 = 0;
    for unit in seed.encode_utf16() {
        hash = (hash << 5).wrapping_sub(hash).wrapping_add(unit as i32);
    }
    (0..count)
        .map(|i| {
            hash = (hash << 5).wrapping_sub(hash).wrapping_add((i * 7) as i32);
            0.15 + ((hash as u32 % 100) as f32 / 100.) * 0.85
        })
        .collect()
}

/// formatDuration: m:ss.
pub fn format_duration(secs: f64) -> String {
    if !secs.is_finite() || secs < 0. {
        return "0:00".into();
    }
    let m = (secs / 60.).floor() as u64;
    let s = (secs % 60.).floor() as u64;
    format!("{m}:{s:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use opus_pure::{Application, MAX_PACKET_BYTES, OggOpusWriter, OpusEncoder, OpusHead};

    /// A second of a 440 Hz tone at 48 kHz, as Opus packets of 20 ms.
    fn tone_packets() -> (Vec<Vec<u8>>, OpusHead) {
        let mut enc = OpusEncoder::new(48_000, 1, Application::Voip).unwrap();
        let head = OpusHead::for_encoder(&enc, 48_000);
        let pcm: Vec<f32> = (0..48_000).map(|i| (i as f32 * 440. * std::f32::consts::TAU / 48_000.).sin() * 0.5).collect();
        let mut out = vec![0u8; MAX_PACKET_BYTES];
        let packets = pcm
            .chunks_exact(960)
            .map(|f| {
                let n = enc.encode(f, 960, &mut out).unwrap();
                out[..n].to_vec()
            })
            .collect();
        (packets, head)
    }

    #[test]
    fn an_ogg_note_decodes_to_its_length() {
        let (packets, head) = tone_packets();
        let mut w = OggOpusWriter::new(Vec::new(), head).unwrap();
        for p in &packets {
            w.write_packet(p).unwrap();
        }
        let bytes = w.finish().unwrap();
        let d = decode(&bytes).unwrap();
        let secs = d.samples.len() as f64 / RATE as f64;
        assert!((secs - 1.0).abs() < 0.02, "{secs}");
        // The tone comes back: its level is the input's, near 0.5 × 2/π.
        let mean = d.samples[4800..].iter().map(|s| s.abs()).sum::<f32>() / (d.samples.len() - 4800) as f32;
        assert!(mean > 0.2 && mean < 0.45, "{mean}");
    }

    #[test]
    fn a_cut_ogg_note_plays_up_to_its_break() {
        let (packets, head) = tone_packets();
        let mut w = OggOpusWriter::new(Vec::new(), head).unwrap();
        w.set_page_target(400);
        for p in &packets {
            w.write_packet(p).unwrap();
        }
        let bytes = w.finish().unwrap();
        let cut = &bytes[..bytes.len() * 2 / 3];
        let d = decode(cut).unwrap();
        let secs = d.samples.len() as f64 / RATE as f64;
        assert!(secs > 0.3 && secs < 0.9, "{secs}");
    }

    /// A WebM as a recorder writes it: a segment and a cluster of unknown size, an OpusHead, simple blocks.
    fn webm(packets: &[Vec<u8>], pre_skip: u16) -> Vec<u8> {
        fn el(id: &[u8], body: &[u8]) -> Vec<u8> {
            let mut v = id.to_vec();
            v.extend_from_slice(&[0x01, 0, 0, 0, 0, 0, 0, 0]);
            v[id.len() + 1..id.len() + 8].copy_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
            v.extend_from_slice(body);
            v
        }
        let mut head = b"OpusHead".to_vec();
        head.extend_from_slice(&[1, 1]);
        head.extend_from_slice(&pre_skip.to_le_bytes());
        head.extend_from_slice(&48_000u32.to_le_bytes());
        head.extend_from_slice(&[0, 0, 0]);
        let mut out = el(&[0x1A, 0x45, 0xDF, 0xA3], &el(&[0x42, 0x82], b"webm"));
        out.extend_from_slice(&[0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        let entry = [el(&[0x86], b"A_OPUS"), el(&[0x63, 0xA2], &head)].concat();
        out.extend(el(&[0x16, 0x54, 0xAE, 0x6B], &el(&[0xAE], &entry)));
        out.extend_from_slice(&[0x1F, 0x43, 0xB6, 0x75, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        out.extend(el(&[0xE7], &[0]));
        for (i, p) in packets.iter().enumerate() {
            let mut block = vec![0x81];
            block.extend_from_slice(&((i * 20) as i16).to_be_bytes());
            block.push(0x80);
            block.extend_from_slice(p);
            out.extend(el(&[0xA3], &block));
        }
        out
    }

    #[test]
    fn a_webm_note_decodes_without_its_pre_skip() {
        let (packets, head) = tone_packets();
        let d = decode(&webm(&packets, head.pre_skip)).unwrap();
        assert_eq!(d.samples.len(), 48_000 - head.pre_skip as usize);
        assert!(decode(b"RIFF....").is_err());
    }

    #[test]
    fn the_bars_and_the_times_read_as_the_sources() {
        let samples: Vec<f32> = (0..100).map(|i| if i < 50 { 0.1 } else { 0.4 }).collect();
        let b = bars(&samples, 2).unwrap();
        assert!((b[0] - (0.08 + 0.25 * 0.92)).abs() < 1e-4 && (b[1] - 1.0).abs() < 1e-4);
        assert!(bars(&samples[..1], 50).is_none());
        assert_eq!(format_duration(0.), "0:00");
        assert_eq!(format_duration(65.9), "1:05");
        let f = fallback_bars("https://x/attachments/1", 50);
        assert_eq!(f.len(), 50);
        assert!(f.iter().all(|v| (0.15..=1.0).contains(v)));
    }
}
