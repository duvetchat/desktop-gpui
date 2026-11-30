//! Others' video in voice: each video track the gateway forwards (a person's screen as the stream `<id>`, their camera as
//! `<id>.camera`) depacketised (RFC 7741), decoded (VP8, pure Rust), turned from I420 into the BGRA GPUI draws, and kept
//! as the stream's latest frame, which the tiles draw. A frame replaced or a stream gone is let go of by the view
//! (`Window::drop_image`), as each frame is a texture of its own.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::RenderImage;

/// The latest frame of each stream, with a count that moves with each one.
#[derive(Default)]
struct Frames {
    by_stream: HashMap<String, Arc<RenderImage>>,
}

fn frames() -> &'static Mutex<Frames> {
    static F: OnceLock<Mutex<Frames>> = OnceLock::new();
    F.get_or_init(Default::default)
}

/// A stream's latest frame: a person's camera (`<id>.camera`) or their screen (`<id>`).
pub fn frame(stream: &str) -> Option<Arc<RenderImage>> {
    frames().lock().unwrap_or_else(|e| e.into_inner()).by_stream.get(stream).cloned()
}

/// Every frame shown now, for the view to let go of those it no longer draws.
pub fn all_frames() -> Vec<Arc<RenderImage>> {
    frames().lock().unwrap_or_else(|e| e.into_inner()).by_stream.values().cloned().collect()
}

pub fn camera_stream(user: &str) -> String {
    format!("{user}.camera")
}

/// A frame of the user's own: their camera's (`<id>.camera`) or Settings' preview, mirrored as one sees oneself.
pub fn show_own(stream: &str, frame: &crate::capture::Frame) {
    show_local(stream, frame, true);
}

/// A frame of this client's own capture, mirrored or as it is (a screen).
pub fn show_local(stream: &str, frame: &crate::capture::Frame, mirror: bool) {
    let image = bgra_image_from(i420_to_bgra_mirrored(&frame.data, frame.width, frame.height, mirror), frame.width, frame.height);
    frames().lock().unwrap_or_else(|e| e.into_inner()).by_stream.insert(stream.to_string(), image);
}

/// Settings' camera preview's stream.
pub const PREVIEW: &str = "settings:preview";

/// A stream's video ended (its track, or voice): its frame goes.
pub fn forget(stream: &str) {
    frames().lock().unwrap_or_else(|e| e.into_inner()).by_stream.remove(stream);
}

pub fn forget_all() {
    frames().lock().unwrap_or_else(|e| e.into_inner()).by_stream.clear();
}

/// Plays one video track until it ends: RTP packets into VP8 frames, then pictures. `redraw` asks for a frame of the
/// windows; it's called at most once a frame interval.
pub async fn play(track: Arc<dyn webrtc::media_stream::track_remote::TrackRemote>, stream: String, alive: impl Fn() -> bool, redraw: impl Fn()) {
    use rtc::media::io::sample_builder::SampleBuilder;
    use rtc::rtp::codec::vp8::Vp8Packet;
    use webrtc::media_stream::track_remote::TrackRemoteEvent;
    use rtc::rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication;
    let mut builder = SampleBuilder::new(128, Vp8Packet::default(), 90_000);
    let mut decoder = vp8_decoder::Decoder::new();
    // Until a keyframe decodes (the first packets can come mid-way, and a loss breaks the chain), the sender is asked
    // for one, as a browser's receiver does: the gateway passes a receiver's PLI on to the sharer.
    let mut need_keyframe = true;
    let mut asked: Option<Instant> = None;
    while let Some(evt) = track.poll().await {
        if !alive() {
            break;
        }
        let TrackRemoteEvent::OnRtpPacket(packet) = evt else { continue };
        let media_ssrc = packet.header.ssrc;
        let now = Instant::now();
        builder.push(now, packet);
        while let Some(sample) = builder.pop(now) {
            // A frame after a gap would decode against a picture it never had, in blocks: the last good frame stays
            // until a keyframe comes (bit 0 of a VP8 frame's first byte is clear on a keyframe).
            let decode;
            (decode, need_keyframe) = decodable(need_keyframe, &sample.data, sample.prev_dropped_packets);
            if !decode {
                continue;
            }
            match decoder.decode(&sample.data) {
                Ok(Some(picture)) => {
                    need_keyframe = false;
                    let (w, h) = (picture.width, picture.height);
                    let image = bgra_image(&picture.to_i420(), w, h);
                    frames().lock().unwrap_or_else(|e| e.into_inner()).by_stream.insert(stream.clone(), image);
                    redraw();
                }
                Ok(None) => {}
                Err(vp8_decoder::DecodeError::NeedKeyframe) => need_keyframe = true,
                Err(err) => {
                    need_keyframe = true;
                    log::debug!("[voice] a frame of {stream} didn't decode: {err:?}");
                }
            }
        }
        if need_keyframe && asked.is_none_or(|at| at.elapsed() >= Duration::from_secs(1)) {
            asked = Some(now);
            if let Err(err) = track.write_rtcp(vec![Box::new(PictureLossIndication { sender_ssrc: 0, media_ssrc })]).await {
                log::debug!("[voice] couldn't ask {stream}'s sender for a keyframe: {err}");
            }
        }
    }
    forget(&stream);
    redraw();
}

/// Whether a frame is decoded, and whether a keyframe is still awaited: after a gap (packets dropped before it) or
/// before the first picture, only a keyframe (bit 0 of a VP8 frame's first byte clear) decodes.
fn decodable(need_keyframe: bool, data: &[u8], dropped: u16) -> (bool, bool) {
    let need = need_keyframe || dropped > 0;
    let keyframe = data.first().is_some_and(|b| b & 1 == 0);
    if need && !keyframe { (false, true) } else { (true, need) }
}

/// I420 (BT.601, limited range, as VP8 carries it) into the BGRA GPUI draws.
pub fn bgra_image(i420: &[u8], w: u32, h: u32) -> Arc<RenderImage> {
    bgra_image_from(i420_to_bgra(i420, w, h), w, h)
}

fn bgra_image_from(bgra: Vec<u8>, w: u32, h: u32) -> Arc<RenderImage> {
    let buffer = image::RgbaImage::from_raw(w, h, bgra).unwrap_or_else(|| image::RgbaImage::new(w.max(1), h.max(1)));
    Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(buffer)]))
}

pub fn i420_to_bgra(i420: &[u8], w: u32, h: u32) -> Vec<u8> {
    i420_to_bgra_mirrored(i420, w, h, false)
}

/// I420 into BGRA, flipped left to right when `mirror`.
pub fn i420_to_bgra_mirrored(i420: &[u8], w: u32, h: u32, mirror: bool) -> Vec<u8> {
    let (w, h) = (w as usize, h as usize);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let mut out = vec![0u8; w * h * 4];
    if i420.len() < w * h + 2 * cw * ch {
        return out;
    }
    let (y_plane, rest) = i420.split_at(w * h);
    let (u_plane, v_plane) = rest.split_at(cw * ch);
    for row in 0..h {
        for col in 0..w {
            let y = y_plane[row * w + col] as i32 - 16;
            let u = u_plane[(row / 2) * cw + col / 2] as i32 - 128;
            let v = v_plane[(row / 2) * cw + col / 2] as i32 - 128;
            let c = 298 * y;
            let r = ((c + 409 * v + 128) >> 8).clamp(0, 255) as u8;
            let g = ((c - 100 * u - 208 * v + 128) >> 8).clamp(0, 255) as u8;
            let b = ((c + 516 * u + 128) >> 8).clamp(0, 255) as u8;
            let at = (row * w + if mirror { w - 1 - col } else { col }) * 4;
            out[at] = b;
            out[at + 1] = g;
            out[at + 2] = r;
            out[at + 3] = 255;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grey_and_white_come_out_as_they_went_in() {
        // 2×2: Y 16 is black, 235 white; U and V 128 carry no colour.
        let i420 = [16, 235, 126, 126, 128, 128];
        let bgra = i420_to_bgra(&i420, 2, 2);
        assert_eq!(&bgra[0..4], &[0, 0, 0, 255]);
        assert_eq!(&bgra[4..8], &[255, 255, 255, 255]);
        assert!(bgra[8] > 120 && bgra[8] < 135);
    }

    #[test]
    fn after_a_gap_only_a_keyframe_decodes() {
        let (key, inter) = ([0x10u8, 0], [0x11u8, 0]);
        assert_eq!(decodable(true, &inter, 0), (false, true));
        assert_eq!(decodable(true, &key, 0), (true, true));
        assert_eq!(decodable(false, &inter, 0), (true, false));
        assert_eq!(decodable(false, &inter, 3), (false, true));
        assert_eq!(decodable(false, &key, 3), (true, true));
        assert_eq!(decodable(false, &[], 0), (true, false));
    }

    #[test]
    fn ones_own_picture_is_mirrored() {
        // 2×2: the left column black, the right one white; mirrored, the other way round.
        let i420 = [16, 235, 16, 235, 128, 128];
        let bgra = i420_to_bgra_mirrored(&i420, 2, 2, true);
        assert_eq!(&bgra[0..4], &[255, 255, 255, 255]);
        assert_eq!(&bgra[4..8], &[0, 0, 0, 255]);
    }

    #[test]
    fn a_short_buffer_is_black_not_a_panic() {
        assert_eq!(i420_to_bgra(&[0; 3], 4, 4).len(), 64);
    }
}
