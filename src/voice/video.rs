//! Others' video in voice: each video track the gateway forwards (a person's screen as the stream `<id>`, their camera as
//! `<id>.camera`) depacketised (RFC 7741), decoded (VP8, pure Rust), turned from I420 into the BGRA GPUI draws, and kept
//! as the stream's latest frame, which the tiles draw. A frame replaced or a stream gone is let go of by the view
//! (`Window::drop_image`), as each frame is a texture of its own.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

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
    let mut builder = SampleBuilder::new(128, Vp8Packet::default(), 90_000);
    let mut decoder = vp8_decoder::Decoder::new();
    while let Some(evt) = track.poll().await {
        if !alive() {
            break;
        }
        let TrackRemoteEvent::OnRtpPacket(packet) = evt else { continue };
        let now = Instant::now();
        builder.push(now, packet);
        while let Some(sample) = builder.pop(now) {
            match decoder.decode(&sample.data) {
                Ok(Some(picture)) => {
                    let (w, h) = (picture.width, picture.height);
                    let image = bgra_image(&picture.to_i420(), w, h);
                    frames().lock().unwrap_or_else(|e| e.into_inner()).by_stream.insert(stream.clone(), image);
                    redraw();
                }
                Ok(None) => {}
                Err(vp8_decoder::DecodeError::NeedKeyframe) => {}
                Err(err) => log::debug!("[voice] a frame of {stream} didn't decode: {err:?}"),
            }
        }
    }
    forget(&stream);
    redraw();
}

/// I420 (BT.601, limited range, as VP8 carries it) into the BGRA GPUI draws.
pub fn bgra_image(i420: &[u8], w: u32, h: u32) -> Arc<RenderImage> {
    let bgra = i420_to_bgra(i420, w, h);
    let buffer = image::RgbaImage::from_raw(w, h, bgra).unwrap_or_else(|| image::RgbaImage::new(w.max(1), h.max(1)));
    Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(buffer)]))
}

pub fn i420_to_bgra(i420: &[u8], w: u32, h: u32) -> Vec<u8> {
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
            let at = (row * w + col) * 4;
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
    fn a_short_buffer_is_black_not_a_panic() {
        assert_eq!(i420_to_bgra(&[0; 3], 4, 4).len(), 64);
    }
}
