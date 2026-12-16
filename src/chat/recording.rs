//! ChatInput's voice recording: the empty box's microphone starts one, and the field gives its place to a row that
//! discards it, says how long it is (whole seconds, a pause stopping the count) with a pulsing dot and bars that bob,
//! pauses or resumes it, and sends it. A recording tells the room every 3 s while it goes on (the "recording" notice,
//! lib/typing.ts' noticeDue), and goes when its box does. A microphone that can't open does nothing, as the source's
//! catch does.
use std::time::{Duration, Instant};

use gpui::{Animation, AnyElement, AppContext as _, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, div, px};

use crate::motion::Moving;
use crate::audio::record::Recorder;
use crate::i18n::t;
use crate::shell::AppView;
use crate::store::messages::{DraftFile, Outgoing};
use crate::store::store;
use crate::theme::Theme;
use crate::ui::{self, LitHover, focus::FocusStop};

/// How often a recording says so to the room.
const NOTICE_EVERY: Duration = Duration::from_secs(3);

/// The bars of a recording's wave.
const BARS: usize = 36;

/// rec-bar: how tall a bar is at `turn` (0 to 1) of the 1.4 s it takes from 6 to 22 px and back. The bars share out one
/// turn, so the row is one wave from end to end (desktop#901).
fn bar_height(bar: usize, turn: f32) -> f32 {
    let t = (turn + bar as f32 / BARS as f32).fract();
    let up = 1. - (2. * t - 1.).abs();
    6. + 16. * up * up * (3. - 2. * up)
}

pub struct Recording {
    recorder: Option<Recorder>,
    /// How long it has recorded before its last pause, and since when it records now.
    banked: Duration,
    since: Option<Instant>,
}

impl Recording {
    pub fn paused(&self) -> bool {
        self.since.is_none()
    }

    /// recordingDuration: the whole seconds it has recorded.
    pub fn seconds(&self) -> u64 {
        (self.banked + self.since.map(|s| s.elapsed()).unwrap_or_default()).as_secs()
    }
}

impl AppView {
    /// startRecording: the microphone opened, the box's field replaced by the recording's row.
    pub(crate) fn start_recording(&mut self, room: &str, cx: &mut Context<Self>) {
        if self.recordings.contains_key(room) {
            return;
        }
        let room = room.to_string();
        cx.spawn(async move |this, cx| {
            let opened = cx.background_spawn(async move { Recorder::start() }).await;
            let _ = this.update(cx, |this, cx| {
                let recorder = match opened {
                    Ok(r) => r,
                    Err(e) => {
                        log::warn!("[recording] the microphone didn't open: {e}");
                        return;
                    }
                };
                this.recordings.insert(room.clone(), Recording { recorder: Some(recorder), banked: Duration::ZERO, since: Some(Instant::now()) });
                cx.notify();
                this.keep_recording_notices(room.clone(), cx);
            });
        })
        .detach();
    }

    /// onRecording: a notice as it starts and every 3 s after while it isn't paused, as long as it's there.
    fn keep_recording_notices(&mut self, room: String, cx: &mut Context<Self>) {
        let base = crate::store::store(cx).read(cx).chat_base(&room);
        cx.spawn(async move |this, cx| {
            let mut last: Option<Instant> = None;
            loop {
                let state = this.update(cx, |this, cx| {
                    let paused = this.recordings.get(&room).map(|r| r.paused());
                    if paused == Some(false) {
                        this.note_own_typing(&room, true, cx);
                    }
                    paused
                });
                match state {
                    Ok(Some(false)) => {
                        if last.is_none_or(|at| at.elapsed() >= NOTICE_EVERY) {
                            last = Some(Instant::now());
                            let path = format!("{base}/recording");
                            cx.background_spawn(async move {
                                let _ = crate::api::request("POST", &path, None, crate::api::ANSWER_MS);
                            })
                            .detach();
                        }
                    }
                    Ok(Some(true)) => {}
                    _ => return,
                }
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
        })
        .detach();
    }

    /// togglePause.
    fn toggle_recording_pause(&mut self, room: &str, cx: &mut Context<Self>) {
        let Some(r) = self.recordings.get_mut(room) else { return };
        match r.since.take() {
            Some(since) => r.banked += since.elapsed(),
            None => r.since = Some(Instant::now()),
        }
        if let Some(rec) = &r.recorder {
            rec.set_paused(r.since.is_none());
        }
        cx.notify();
    }

    /// cancelRecording.
    fn cancel_recording(&mut self, room: &str, cx: &mut Context<Self>) {
        if let Some(mut r) = self.recordings.remove(room) {
            if let Some(rec) = r.recorder.take() {
                rec.cancel();
            }
        }
        cx.notify();
    }

    /// stopRecording, then onVoiceNote: the recording ended and sent as the room's voice note (sendVoiceNote), with the
    /// pending copy and the Retry every send has.
    fn send_recording(&mut self, room: &str, cx: &mut Context<Self>) {
        let Some(mut r) = self.recordings.remove(room) else { return };
        cx.notify();
        let Some(recorder) = r.recorder.take() else { return };
        let room = room.to_string();
        cx.spawn(async move |_, cx| {
            let file = cx.background_spawn(async move { recorder.stop() }).await;
            match file {
                Ok(bytes) => {
                    let out = Outgoing { voice: true, files: vec![DraftFile { name: "voice-note.ogg".into(), content_type: "audio/ogg".into(), bytes }], ..Default::default() };
                    let _ = cx.update(|cx| store(cx).update(cx, |s, cx| s.send_room_message(&room, out, cx)));
                }
                Err(e) => log::warn!("[recording] nothing to send: {e}"),
            }
        })
        .detach();
    }

    /// The recording's row, in the field's place. Its discard, pause and send are tab stops, as the source's buttons
    /// are, which Tab out of the message list reaches (#339), Enter and Space pressing them.
    pub(crate) fn recording_row(&mut self, room: &str, th: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let r = self.recordings.get(room)?;
        let paused = r.paused();
        let seconds = r.seconds();
        let (hover, hover_ink) = (th.c.hover, th.c.ink);
        let (r1, r2, r3) = (room.to_string(), room.to_string(), room.to_string());
        let square = |id: &'static str| div().id(id).my(px(7.)).size(px(34.)).flex_none().flex().items_center().justify_center().rounded(px(12.)).cursor_pointer();
        let discard = square("rec-cancel")
            .hover(move |s| s.bg(hover))
            .tooltip(ui::tooltip::tip(t("chat_recording_cancel"), None))
            .on_click(cx.listener(move |this, _, _, cx| this.cancel_recording(&r1, cx)))
            .child(ui::lucide("trash-2", 18., th.c.danger))
            .focus_stop(px(12.), None);
        let dot = div().size(px(9.)).flex_none().rounded_full().bg(if paused { th.c.ink2 } else { th.c.call_red });
        // rec-pulse: down to 35% halfway through each 1.2 s.
        let dot: AnyElement = if paused {
            dot.into_any_element()
        } else {
            dot.moving("rec-dot", Animation::new(Duration::from_millis(1200)).repeat(), |d, t| d.opacity(1. - 0.65 * (1. - (2. * t - 1.).abs())))
        };
        let time = div().flex_none().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(crate::audio::decode::format_duration(seconds as f64));
        let mut bars = div().flex().flex_1().min_w_0().h(px(22.)).items_center().gap(px(2.)).overflow_hidden();
        for i in 0..BARS {
            let bar = div().w(px(2.5)).h(px(6.)).flex_none().rounded_full().bg(th.c.accent_text);
            bars = bars.child(if paused {
                bar.into_any_element()
            } else {
                bar.moving(SharedString::from(format!("rec-bar-{i}")), Animation::new(Duration::from_millis(1400)).repeat(), move |d, t| d.h(px(bar_height(i, t))))
            });
        }
        let state = div().flex_none().text_size(px(12.)).text_color(th.c.ink2).child(if paused { t("chat_recording_paused") } else { t("chat_recording_on") });
        let pause = square("rec-pause")
            .lit_hover(move |s| s.bg(hover).text_color(hover_ink))
            .tooltip(ui::tooltip::tip(if paused { t("chat_recording_resume") } else { t("chat_recording_pause") }, None))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_recording_pause(&r2, cx)))
            .child(ui::lit_lucide(if paused { "play-filled" } else { "pause-filled" }, 16., th.c.ink2, hover_ink))
            .focus_stop(px(12.), None);
        let send = div()
            .id("rec-send")
            .my(px(7.))
            .size(px(34.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(th.c.accent)
            .shadow(th.shadow.control.clone())
            .cursor_pointer()
            .tooltip(ui::tooltip::tip(t("chat_recording_send"), None))
            .on_click(cx.listener(move |this, _, _, cx| this.send_recording(&r3, cx)))
            .child(ui::lucide("arrow-up", 18., th.c.on_accent))
            .focus_stop(px(17.), None);
        Some(
            // The message box's field while it records, its 48 px flush with the bar as the field is (desktop#803).
            div()
                .min_h(px(48.))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(4.))
                .child(discard)
                .child(dot)
                .child(time)
                .child(bars)
                .child(state)
                .child(pause)
                .child(send)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // #507: the bars drew one short wave four times over, as their nine phases came again every nine bars.
    #[test]
    fn the_bars_are_one_wave_from_end_to_end() {
        for turn in [0., 0.31, 0.72] {
            let row: Vec<f32> = (0..BARS).map(|bar| bar_height(bar, turn)).collect();
            let crests = (0..BARS).filter(|&i| row[i] > row[(i + BARS - 1) % BARS] && row[i] >= row[(i + 1) % BARS]).count();
            assert_eq!(crests, 1, "{row:?}");
            assert!(row.iter().all(|h| (6. ..=22.).contains(h)), "{row:?}");
        }
        assert_eq!((bar_height(0, 0.), bar_height(0, 0.5), bar_height(BARS / 2, 0.)), (6., 22., 22.));
    }

    #[test]
    fn a_pause_stops_the_count() {
        let r = Recording { recorder: None, banked: Duration::from_millis(4_900), since: None };
        assert!(r.paused());
        assert_eq!(r.seconds(), 4);
        let r = Recording { recorder: None, banked: Duration::from_secs(2), since: Some(Instant::now() - Duration::from_millis(1_500)) };
        assert_eq!(r.seconds(), 3);
    }
}
