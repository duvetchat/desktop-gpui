//! VoiceChat's toggleScreenShare. The screen the system's picker gives (getDisplayMedia's) goes on a track of its
//! own, added to the connection: a renegotiation, WEBRTC_RENEGOTIATE_OFFER with the camera's label, so the gateway
//! takes the untagged video for the user's screen (`<id>`) and forwards it while VOICE_SYNC says `screen_sharing`.
//! Stopping removes the track (another renegotiation). The user sees their own screen on its tile, as it's captured.
use std::sync::Arc;

use webrtc::media_stream::track_local::TrackLocal;

use webrtc::media_stream::MediaStreamTrack;
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;

use super::camera::{Encoding, send_on, video_track};
use super::{Out, current, engine, out, runtime, sync};

/// What a screen is sent at: its own size (within 1920x1080), up to 30 fps, about what Chromium gives a screen.
const BITRATE: u32 = 2_500_000;
const FPS: u32 = crate::capture::SCREEN_FPS;

/// The screen being shared: its capture, and the sender its track went on (for its removal); with its audio, the
/// system's sound and its own sender.
pub(super) struct Sharing {
    pub _capture: crate::capture::Capture,
    pub sender: Option<Arc<dyn webrtc::rtp_transceiver::RtpSender>>,
    pub _audio: Option<super::mic::Mic>,
    pub audio_sender: Option<Arc<dyn webrtc::rtp_transceiver::RtpSender>>,
}

/// The screen's sound's track: Opus, as the microphone's, on a stream of its own.
fn audio_track() -> Result<(Arc<TrackLocalStaticSample>, u32), String> {
    let ssrc = super::random_ssrc();
    let track = Arc::new(
        TrackLocalStaticSample::new(
            std::time::Instant::now(),
            MediaStreamTrack::new(
                "duvet-screen".to_string(),
                "duvet-screen-audio".to_string(),
                "screen".to_string(),
                rtc::rtp_transceiver::rtp_sender::RtpCodecKind::Audio,
                vec![rtc::rtp_transceiver::rtp_sender::RTCRtpEncodingParameters {
                    rtp_coding_parameters: rtc::rtp_transceiver::rtp_sender::RTCRtpCodingParameters { ssrc: Some(ssrc), ..Default::default() },
                    codec: super::opus_codec(),
                    ..Default::default()
                }],
            ),
        )
        .map_err(|e| e.to_string())?,
    );
    Ok((track, ssrc))
}

/// isScreenSharing.
pub fn sharing() -> bool {
    engine().snap.screen
}

/// share(withAudio): the picker, then the screen picked sent; with its audio, the system's sound too (audio/loopback.rs,
/// Windows only): where it can't be captured, the share goes on without it and says so, as the source does when the
/// browser gives no audio track.
pub fn share(with_audio: bool) {
    let (generation, me) = {
        let e = engine();
        if e.snap.room.is_none() || e.screen.is_some() || e.pc.is_none() {
            return;
        }
        (e.generation, e.me.clone())
    };
    std::thread::spawn(move || {
        let Ok((track, ssrc)) = video_track("screen") else { return };
        let keyframe = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let (tx, rx) = smol::channel::bounded::<Vec<u8>>(8);
        let own = me.clone();
        let mut encoding = Encoding::new(FPS, BITRATE);
        let encoder_keyframe = keyframe.clone();
        let opened = crate::capture::open_screen(move |event| match event {
            crate::capture::Event::Frame(frame) => {
                if !current(generation) {
                    return;
                }
                if let Some(own) = &own {
                    super::video::show_local(own, &frame, false);
                }
                if let Some(data) = encoding.encode(&frame, &encoder_keyframe) {
                    let _ = tx.try_send(data);
                }
            }
            // The capture ended (the window closed, the portal's stop): the share stops, as the track's onended.
            crate::capture::Event::Lost => {
                if current(generation) && sharing() {
                    stop();
                }
            }
        });
        let Some(capture) = opened else { return };
        // The system's sound, asked for: its packets wait for its track.
        let (audio_tx, audio_rx) = smol::channel::bounded::<super::mic::Packet>(50);
        let audio = if with_audio {
            match super::mic::open_system_audio(audio_tx) {
                Ok(m) => Some(m),
                Err(e) => {
                    log::info!("[voice] the screen's sound isn't captured: {e}");
                    None
                }
            }
        } else {
            None
        };
        let with_sound = audio.is_some();
        let pc = {
            let mut e = engine();
            // Left (or another share) while the picker was open: this capture belongs to no voice.
            if e.generation != generation || e.snap.room.is_none() || e.screen.is_some() {
                return;
            }
            e.snap.screen = true;
            e.screen = Some(Sharing { _capture: capture, sender: None, _audio: audio, audio_sender: None });
            e.pc.clone()
        };
        out(Out::Sound(crate::sounds::Sound::ScreenSharingOn));
        resync();
        if with_audio && !with_sound {
            out(Out::Notice(crate::i18n::t("call_screen_audio_not_captured")));
        }
        let Some(pc) = pc else { return };
        runtime().spawn(Box::pin(async move {
            let sender = match pc.add_track(track.clone() as Arc<dyn TrackLocal>).await {
                Ok(s) => s,
                Err(err) => {
                    log::warn!("[voice] the screen's track didn't go on: {err}");
                    return;
                }
            };
            // What sends the encoded frames from the capture's channel.
            send_on(track, ssrc, sender.clone(), generation, FPS, keyframe, rx);
            let kept = {
                let mut e = engine();
                let current = e.generation == generation;
                match e.screen.as_mut() {
                    Some(s) if current => {
                        s.sender = Some(sender.clone());
                        true
                    }
                    _ => false,
                }
            };
            // Stopped meanwhile: the track goes again.
            if !kept {
                let _ = pc.remove_track(&sender).await;
            }
            if with_sound && kept {
                send_sound(&pc, generation, audio_rx).await;
            }
            super::renegotiate();
        }));
    });
}

/// Stops the share: the capture closed, the track removed (a renegotiation), VOICE_SYNC and the sound.
pub fn stop() {
    let (sharing, pc, me) = {
        let mut e = engine();
        let Some(sharing) = e.screen.take() else { return };
        e.snap.screen = false;
        (sharing, e.pc.clone(), e.me.clone())
    };
    if let Some(me) = me {
        super::video::forget(&me);
    }
    out(Out::Sound(crate::sounds::Sound::ScreenSharingOff));
    resync();
    if let Some(pc) = pc {
        let senders: Vec<_> = sharing.sender.into_iter().chain(sharing.audio_sender).collect();
        if !senders.is_empty() {
            runtime().spawn(Box::pin(async move {
                for sender in senders {
                    if let Err(err) = pc.remove_track(&sender).await {
                        log::warn!("[voice] the screen's track didn't come off: {err}");
                    }
                }
                super::renegotiate();
            }));
        }
    }
    out(Out::Redraw);
}

fn resync() {
    let e = engine();
    if let Some(room) = e.snap.room.clone() {
        let snap = e.snap.clone();
        drop(e);
        sync(&room, &snap);
    }
    out(Out::Redraw);
}

/// The gateway turned the screen off (VOICE_VIDEO_REFUSED of kind screen).
pub(super) fn refused(data: &serde_json::Value) {
    if !sharing() {
        return;
    }
    stop();
    let place = if engine().call { "call" } else { "room" };
    super::camera::off_notice(super::camera::refused_message(data, place));
}

/// The screen's sound on a track of its own beside its video (the source's addTrack of the screen's audio track): its
/// packets go as they come once the connection is ready, whatever the microphone's mute says.
async fn send_sound(pc: &Arc<dyn webrtc::peer_connection::PeerConnection>, generation: u64, rx: smol::channel::Receiver<super::mic::Packet>) {
    let Ok((track, ssrc)) = audio_track() else { return };
    let sender = match pc.add_track(track.clone() as Arc<dyn TrackLocal>).await {
        Ok(s) => s,
        Err(err) => {
            log::warn!("[voice] the screen's sound didn't go on: {err}");
            return;
        }
    };
    let kept = {
        let mut e = engine();
        let current = e.generation == generation;
        match e.screen.as_mut() {
            Some(s) if current => {
                s.audio_sender = Some(sender.clone());
                true
            }
            _ => false,
        }
    };
    if !kept {
        if let Err(err) = pc.remove_track(&sender).await {
            log::debug!("[voice] the screen's sound didn't come off: {err}");
        }
        return;
    }
    runtime().spawn(Box::pin(async move {
        let mut payload_type = None;
        while let Ok(packet) = rx.recv().await {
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
            let sample = rtc::media::Sample { data: bytes::Bytes::from(packet.data), duration: std::time::Duration::from_millis(20), ..rtc::media::Sample::new(std::time::Instant::now()) };
            if let Err(err) = track.sample_writer(ssrc, pt).write_sample(&sample).await {
                log::debug!("[voice] a packet of the screen's sound didn't go: {err}");
            }
        }
    }));
}
