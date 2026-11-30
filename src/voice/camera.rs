//! VoiceChat's camera. Its sendonly transceiver is made with the connection (cameraTransceiver), and VOICE_JOIN names
//! it by its mid (`tracks: {mid: "camera"}`), so turning the camera on or off starts or stops sending on it, never a
//! renegotiation. The camera picked opens at up to 640x360 and 30 fps (cameraConstraints), each frame is VP8-encoded at
//! 500 kbit/s (CAMERA_MAX_BITRATE, one encoding: the gateway forwards what it gets) and shown, mirrored, on the user's
//! own tile; a PLI from the gateway (a new viewer, a loss) makes the next frame a keyframe. VOICE_SYNC's `camera` tells
//! the gateway to forward it.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::media_stream::track_local::{TrackLocal, TrackLocalEvent};
use webrtc::media_stream::MediaStreamTrack;
use webrtc::peer_connection::PeerConnection;

use super::{Out, current, engine, out, runtime, sync};

/// CAMERA_MAX_BITRATE and CAMERA_MAX_FRAMERATE.
const BITRATE: u32 = 500_000;
const FPS: u32 = crate::capture::CAMERA_FPS;

/// What a video sender takes: encoded frames, and keyframe requests.
pub(super) struct Sending {
    pub tx: smol::channel::Sender<Vec<u8>>,
    pub keyframe: Arc<AtomicBool>,
}

fn vp8_codec() -> rtc::rtp_transceiver::rtp_sender::RTCRtpCodec {
    rtc::rtp_transceiver::rtp_sender::RTCRtpCodec {
        mime_type: rtc::peer_connection::configuration::media_engine::MIME_TYPE_VP8.to_string(),
        clock_rate: 90_000,
        channels: 0,
        sdp_fmtp_line: String::new(),
        rtcp_feedback: vec![],
    }
}

/// A VP8 track of this client's (the camera, a screen), with its SSRC.
pub(super) fn video_track(id: &str) -> Result<(Arc<TrackLocalStaticSample>, u32), String> {
    let ssrc = super::random_ssrc();
    let track = Arc::new(
        TrackLocalStaticSample::new(
            Instant::now(),
            MediaStreamTrack::new(
                format!("duvet-{id}"),
                format!("duvet-{id}-video"),
                id.to_string(),
                rtc::rtp_transceiver::rtp_sender::RtpCodecKind::Video,
                vec![rtc::rtp_transceiver::rtp_sender::RTCRtpEncodingParameters {
                    rtp_coding_parameters: rtc::rtp_transceiver::rtp_sender::RTCRtpCodingParameters { ssrc: Some(ssrc), ..Default::default() },
                    codec: vp8_codec(),
                    ..Default::default()
                }],
            ),
        )
        .map_err(|e| e.to_string())?,
    );
    Ok((track, ssrc))
}

/// The tasks that send what's encoded on a track once the connection is ready, and turn the gateway's keyframe
/// requests for it (a viewer joined, or lost a frame) into the next frame's keyframe.
pub(super) fn send_on(track: Arc<TrackLocalStaticSample>, ssrc: u32, sender: Arc<dyn webrtc::rtp_transceiver::RtpSender>, generation: u64, fps: u32, keyframe: Arc<AtomicBool>, rx: smol::channel::Receiver<Vec<u8>>) {
    {
        let (track, keyframe) = (track.clone(), keyframe.clone());
        runtime().spawn(Box::pin(async move {
            while let Some(TrackLocalEvent::OnRtcpPacket(packets)) = track.poll().await {
                if !current(generation) {
                    break;
                }
                if packets.iter().any(|p| super::keyframes::is_keyframe_request(p.as_ref())) {
                    keyframe.store(true, Ordering::SeqCst);
                }
            }
        }));
    }
    runtime().spawn(Box::pin(async move {
        let mut payload_type = None;
        let frame = Duration::from_secs(1) / fps;
        while let Ok(data) = rx.recv().await {
            if !current(generation) {
                break;
            }
            if !engine().ready {
                continue;
            }
            if payload_type.is_none() {
                payload_type = sender.get_parameters().await.ok().and_then(|p| p.rtp_parameters.codecs.first().map(|c| c.payload_type));
            }
            let Some(pt) = payload_type else { continue };
            let sample = rtc::media::Sample { data: bytes::Bytes::from(data), duration: frame, ..rtc::media::Sample::new(Instant::now()) };
            if let Err(err) = track.sample_writer(ssrc, pt).write_sample(&sample).await {
                log::debug!("[voice] a video frame didn't go: {err}");
            }
        }
    }));
}

/// The camera's transceiver, sendonly, and what sends on it. Returns the transceiver (for its mid, once the offer is
/// set) and where the frames go.
pub(super) async fn add(pc: &Arc<dyn PeerConnection>, generation: u64) -> Result<(Arc<dyn webrtc::rtp_transceiver::RtpTransceiver>, Sending), String> {
    let (track, ssrc) = video_track("camera")?;
    let transceiver = pc
        .add_transceiver_from_track(
            track.clone() as Arc<dyn TrackLocal>,
            Some(rtc::rtp_transceiver::RTCRtpTransceiverInit { direction: rtc::rtp_transceiver::RTCRtpTransceiverDirection::Sendonly, streams: vec![], send_encodings: vec![] }),
        )
        .await
        .map_err(|e| e.to_string())?;
    let sender = transceiver.sender().await.map_err(|e| e.to_string())?.ok_or("no camera sender")?;
    let keyframe = Arc::new(AtomicBool::new(true));
    let (tx, rx) = smol::channel::bounded::<Vec<u8>>(8);
    send_on(track, ssrc, sender, generation, FPS, keyframe.clone(), rx);
    Ok((transceiver, Sending { tx, keyframe }))
}

/// Encodes a stream's frames for its sender: a new size (another camera or screen, the device's own change) is a new
/// encoder, whose first frame is a keyframe; a keyframe request makes the next one a keyframe.
pub(super) struct Encoding {
    encoder: Option<vp8_encoder::Encoder>,
    fps: u32,
    bitrate: u32,
}

impl Encoding {
    pub fn new(fps: u32, bitrate: u32) -> Self {
        Self { encoder: None, fps, bitrate }
    }

    pub fn encode(&mut self, frame: &crate::capture::Frame, keyframe: &AtomicBool) -> Option<Vec<u8>> {
        if self.encoder.as_ref().is_none_or(|e| (e.config().width, e.config().height) != (frame.width, frame.height)) {
            self.encoder = vp8_encoder::Encoder::new(vp8_encoder::EncoderConfig::new(frame.width, frame.height, self.fps, self.bitrate)).ok();
        }
        let enc = self.encoder.as_mut()?;
        let picture = vp8_encoder::Picture::from_i420(&frame.data, frame.width, frame.height)?;
        match enc.encode(&picture, keyframe.swap(false, Ordering::SeqCst)) {
            Ok(Some(encoded)) => Some(encoded.data.to_vec()),
            Ok(None) => None,
            Err(err) => {
                log::debug!("[voice] a frame didn't encode: {err:?}");
                None
            }
        }
    }
}

/// isCameraOn.
pub fn on() -> bool {
    engine().snap.camera
}

/// toggleCamera: on while in voice, off.
pub fn toggle() {
    if on() { stop() } else { start() }
}

/// startCamera: the camera picked (or the default one, that one gone) opened off the UI thread, then sent and shown.
/// A failure to open says why; a camera opened after voice moved on is closed again.
pub fn start() {
    let (generation, tx, keyframe, me) = {
        let e = engine();
        let Some(sending) = e.camera_sending.as_ref() else { return };
        if e.snap.room.is_none() || e.camera.is_some() {
            return;
        }
        (e.generation, sending.tx.clone(), sending.keyframe.clone(), e.me.clone())
    };
    std::thread::spawn(move || {
        let own = me.as_deref().map(super::video::camera_stream);
        let mut encoding = Encoding::new(FPS, BITRATE);
        let opened = crate::capture::open_camera(&crate::camera::chosen(), move |event| match event {
            crate::capture::Event::Frame(frame) => {
                if !current(generation) {
                    return;
                }
                if let Some(own) = &own {
                    super::video::show_own(own, &frame);
                }
                if let Some(data) = encoding.encode(&frame, &keyframe) {
                    let _ = tx.try_send(data);
                }
            }
            crate::capture::Event::Lost => {
                if current(generation) && on() {
                    stop();
                    out(Out::Notice(crate::i18n::t("call_camera_disconnected")));
                }
            }
        });
        match opened {
            Ok(capture) => {
                let mut e = engine();
                // Left, or joined elsewhere, while it opened: it closes again (dropped).
                if e.generation != generation || e.snap.room.is_none() || e.camera.is_some() {
                    return;
                }
                e.camera = Some(capture);
                e.snap.camera = true;
                if let Some(sending) = &e.camera_sending {
                    sending.keyframe.store(true, Ordering::SeqCst);
                }
                let (room, snap) = (e.snap.room.clone(), e.snap.clone());
                drop(e);
                if let Some(room) = room {
                    sync(&room, &snap);
                }
                out(Out::Redraw);
            }
            Err(err) => {
                log::warn!("[voice] the camera didn't open: {err:?}");
                if current(generation) {
                    // A switch whose camera didn't open leaves none on.
                    let mut e = engine();
                    if e.snap.camera && e.camera.is_none() {
                        e.snap.camera = false;
                        let (room, snap) = (e.snap.room.clone(), e.snap.clone());
                        drop(e);
                        if let Some(own) = me.as_deref().map(super::video::camera_stream) {
                            super::video::forget(&own);
                        }
                        if let Some(room) = room {
                            sync(&room, &snap);
                        }
                    }
                    out(Out::Notice(crate::camera::error_message(err)));
                }
            }
        }
    });
}

/// stopCamera: the camera closed (its light off) and nothing more sent; VOICE_SYNC says so.
pub fn stop() {
    let mut e = engine();
    let Some(capture) = e.camera.take() else { return };
    e.snap.camera = false;
    let own = e.me.as_deref().map(super::video::camera_stream);
    let (room, snap) = (e.snap.room.clone(), e.snap.clone());
    drop(e);
    drop(capture);
    if let Some(own) = own {
        super::video::forget(&own);
    }
    if let Some(room) = room {
        sync(&room, &snap);
    }
    out(Out::Redraw);
}

/// Another camera picked in the menu while this one is on: it takes its place on the same transceiver, the camera
/// staying on for the others (one that doesn't open turns it off, with why).
pub fn switch() {
    let mut e = engine();
    if e.camera.take().is_none() {
        return;
    }
    drop(e);
    start();
}

/// videoRefusedMessage: why the gateway turned the camera off (VOICE_VIDEO_REFUSED), in a room or a call.
pub fn refused_message(data: &serde_json::Value, place: &str) -> String {
    use crate::i18n::{t, tv};
    let limit = data.get("limit").and_then(serde_json::Value::as_i64);
    match data.get("reason").and_then(serde_json::Value::as_str) {
        // The gateway can be set to allow no cameras at all (VOICE_MAX_CAMERAS=0).
        Some("limit") => match limit {
            Some(0) => tv("call_video_cameras_off", &[("place", place.into())]),
            None => tv("call_video_camera_limit_reached", &[("place", place.into())]),
            Some(n) => tv("call_video_camera_limit", &[("place", place.into()), ("limit", n.into())]),
        },
        Some("permission") => tv("call_video_not_allowed", &[("place", place.into())]),
        Some("bitrate") => tv("call_video_bitrate", &[("place", place.into())]),
        _ => t("call_camera_turned_off"),
    }
}

/// videoOffNotice: a permission's loss turns the camera and the screen off at once, each with its own refusal: one
/// notice for both.
pub fn off_notice(message: String) {
    static LAST: std::sync::Mutex<Option<(String, Instant)>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_ref().is_some_and(|(m, at)| *m == message && at.elapsed() < Duration::from_secs(3)) {
        return;
    }
    *last = Some((message.clone(), Instant::now()));
    out(Out::Notice(message));
}

/// The gateway turned the camera off, or never let it on (VOICE_VIDEO_REFUSED): the room has its most cameras on,
/// this user has no Video there, or the camera sent more than the gateway allows.
pub(super) fn refused(data: &serde_json::Value) {
    // The screen's are the screen share's.
    if data.get("kind").and_then(serde_json::Value::as_str) == Some("screen") || !on() {
        return;
    }
    stop();
    let place = if engine().call { "call" } else { "room" };
    off_notice(refused_message(data, place));
}

/// Video lost in the room mid-call: the camera goes off, as the gateway turns it off.
pub fn video_lost() {
    if !on() {
        return;
    }
    stop();
    off_notice(crate::i18n::tv("call_video_not_allowed", &[("place", "room".into())]));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_refusal_says_why() {
        assert_eq!(refused_message(&json!({"reason": "limit", "limit": 0}), "room"), "Cameras are turned off in this room");
        assert_eq!(refused_message(&json!({"reason": "limit"}), "call"), "This call already has as many cameras on as it can");
        assert_eq!(refused_message(&json!({"reason": "limit", "limit": 8}), "room"), "This room already has 8 cameras on");
        assert_eq!(refused_message(&json!({"reason": "permission"}), "call"), "You can't use video in this call");
        assert_eq!(refused_message(&json!({"reason": "bitrate"}), "room"), "Your camera was turned off: it was sending more video than this room allows");
        assert_eq!(refused_message(&json!({}), "room"), "Your camera was turned off");
    }
}
