//! Settings → Voice and video (VoiceVideoSettings.svelte): the microphone voice uses, a test that shows it hears the
//! user, noise suppression, and the camera voice uses with a preview of it. The microphone test opens the mic only
//! while it runs, and plays nothing back: it draws the input's level, so the user hears no echo and needs no
//! headphones. The lists follow the devices plugged in or out while the section is open.
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{AnyElement, AppContext, StyledImage, Bounds, Context, IntoElement, ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px, relative};

use super::recipes;
use crate::audio::input::{self, Meter};
use crate::camera::{self, Camera};
use crate::i18n::t;
use crate::shell::AppView;
use crate::theme::{radius, theme};
use crate::ui::{self, Size, Variant};

/// What the camera's preview shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preview {
    /// Until the camera opens, the preview says so: an empty box first would look like a camera that sees nothing.
    Opening,
    /// The camera's frames, mirrored, as they come.
    Live,
    Failed(String),
}

#[derive(Default)]
pub struct VoiceVideoForm {
    test: Option<Meter>,
    /// The meter's level, eased toward what the microphone hears.
    level: f32,
    /// The test couldn't open the microphone: the row says so under its button.
    test_failed: bool,
    /// The microphone the test ran on: another picked stops it.
    tested_mic: String,
    cameras: Vec<Camera>,
    cameras_loaded: bool,
    preview: Option<Preview>,
    /// The preview's camera while it's open; dropping it closes the camera.
    capture: Option<crate::capture::Capture>,
    /// The camera the preview is of: another picked opens that one.
    previewed: Option<String>,
    mic_field: Rc<Cell<Bounds<Pixels>>>,
    camera_field: Rc<Cell<Bounds<Pixels>>>,
    open: Option<Field>,
    /// Whether the section's device watch runs.
    watching: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Mic,
    Camera,
}

impl VoiceVideoForm {
    /// What runs while the section is open ends with it: the test's microphone, the preview, the watch.
    pub fn close(&mut self) {
        self.test = None;
        self.level = 0.;
        self.preview = None;
        self.capture = None;
        crate::voice::video::forget(crate::voice::video::PREVIEW);
        self.previewed = None;
        self.open = None;
        self.watching = false;
    }
}

impl AppView {
    fn voice_form(&mut self) -> Option<&mut VoiceVideoForm> {
        self.settings.as_mut().map(|s| &mut s.voice)
    }

    /// The section opened: the lists looked for, again every few seconds while it stays open (devicechange), and the
    /// preview of the camera picked.
    pub(crate) fn open_voice_video(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.voice_form() else { return };
        f.watching = true;
        self.refresh_mics(cx);
        self.refresh_cameras(cx);
        self.start_preview(cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let Ok(on) = this.update(cx, |this, cx| {
                    let on = this.settings_section == super::Section::VoiceVideo && this.voice_form().is_some_and(|f| f.watching);
                    if on {
                        this.refresh_mics(cx);
                        this.refresh_cameras(cx);
                    }
                    on
                }) else {
                    return;
                };
                if !on {
                    return;
                }
            }
        })
        .detach();
    }

    fn refresh_cameras(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async { camera::cameras() }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(f) = this.voice_form() {
                    if f.cameras != found || !f.cameras_loaded {
                        f.cameras = found;
                        f.cameras_loaded = true;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn start_preview(&mut self, cx: &mut Context<Self>) {
        let id = camera::chosen();
        let Some(f) = self.voice_form() else { return };
        f.previewed = Some(id.clone());
        f.preview = Some(Preview::Opening);
        // The camera before goes first: one device, one capture.
        f.capture = None;
        crate::voice::video::forget(crate::voice::video::PREVIEW);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let opened = cx
                .background_spawn({
                    let id = id.clone();
                    async move {
                        crate::capture::open_camera(&id, |event| {
                            if let crate::capture::Event::Frame(frame) = event {
                                crate::voice::video::show_own(crate::voice::video::PREVIEW, &frame);
                            }
                        })
                    }
                })
                .await;
            let live = this
                .update(cx, |this, cx| {
                    // A preview asked for twice: the one for the camera picked now is the one that counts.
                    let Some(f) = this.voice_form().filter(|f| f.previewed.as_deref() == Some(id.as_str())) else { return false };
                    let live = opened.is_ok();
                    match opened {
                        Ok(capture) => {
                            f.capture = Some(capture);
                            f.preview = Some(Preview::Live);
                        }
                        Err(e) => f.preview = Some(Preview::Failed(camera::error_message(e))),
                    }
                    cx.notify();
                    live
                })
                .unwrap_or(false);
            // Drawn again as frames come, while this preview stays open.
            while live {
                cx.background_executor().timer(Duration::from_millis(33)).await;
                let Ok(on) = this.update(cx, |this, cx| {
                    let on = this.voice_form().is_some_and(|f| f.capture.is_some() && f.previewed.as_deref() == Some(id.as_str()));
                    if on {
                        cx.notify();
                    }
                    on
                }) else {
                    return;
                };
                if !on {
                    return;
                }
            }
        })
        .detach();
    }

    fn stop_test(&mut self, cx: &mut Context<Self>) {
        if let Some(f) = self.voice_form() {
            f.test = None;
            f.level = 0.;
        }
        cx.notify();
    }

    fn start_test(&mut self, cx: &mut Context<Self>) {
        let mic = input::chosen();
        let Some(f) = self.voice_form() else { return };
        f.test = None;
        f.test_failed = false;
        f.tested_mic = mic.clone();
        match Meter::open(&mic) {
            Ok(m) => f.test = Some(m),
            Err(e) => {
                log::warn!("[settings] the microphone test: {e}");
                f.test_failed = true;
                cx.notify();
                return;
            }
        }
        // The ask filled in the microphones' names: the list shows them now.
        self.refresh_mics(cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let Ok(on) = this.update(cx, |this, cx| {
                    let Some(f) = this.voice_form() else { return false };
                    let Some(heard) = f.test.as_ref().map(Meter::heard) else { return false };
                    // Eased, so it doesn't flicker between frames.
                    let next = f.level + (heard - f.level) * 0.35;
                    if (next - f.level).abs() > 0.001 {
                        f.level = next;
                        cx.notify();
                    }
                    true
                }) else {
                    return;
                };
                if !on {
                    return;
                }
            }
        })
        .detach();
    }

    pub(crate) fn voice_video_section(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let picked_mic = input::chosen();
        let picked_camera = camera::chosen();
        // A different microphone is a different test: changing it stops the one under way.
        if self.voice_form().is_some_and(|f| f.test.is_some() && f.tested_mic != picked_mic) {
            self.stop_test(cx);
        }
        // A different camera is a different preview: changing it opens that one.
        if self.voice_form().is_some_and(|f| f.previewed.is_some() && f.previewed.as_deref() != Some(picked_camera.as_str())) {
            self.start_preview(cx);
        }
        let (mics, mics_loaded) = (self.mics.clone(), self.mics_loaded);
        let Some(f) = self.settings.as_ref().map(|s| &s.voice) else { return vec![] };
        let testing = f.test.is_some();
        let level = f.level.clamp(0., 1.);
        let test_failed = f.test_failed;
        let (cameras, cameras_loaded) = (f.cameras.clone(), f.cameras_loaded);
        let preview = f.preview.clone();
        let (mic_field, camera_field) = (f.mic_field.clone(), f.camera_field.clone());

        // The microphone's select: System default, then each one.
        let mic_label = mics.iter().enumerate().find(|(_, m)| !picked_mic.is_empty() && m.id == picked_mic).map(|(i, m)| crate::shell::voice_panel::mic_name(m, i)).unwrap_or_else(|| t("settings_device_default"));
        let mic_select = ui::select::select_field("voice-microphone", mic_label, mic_field, cx)
            .max_w(px(224.))
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(f) = this.voice_form() {
                    f.open = if f.open == Some(Field::Mic) { None } else { Some(Field::Mic) };
                }
                cx.notify();
            }))
            .into_any_element();
        let mic_row = recipes::row(Some("mic"), t("settings_mic_label"), Some(if mics_loaded && mics.is_empty() { t("settings_mic_none") } else { t("settings_mic_line") }), false, vec![mic_select], cx);

        // The input level: the meter and its test.
        let meter = div().w(px(128.)).h(px(6.)).flex_none().rounded_full().overflow_hidden().bg(th.c.toggle_off).child(div().h_full().rounded_full().bg(th.c.alive).w(relative(level)));
        let test_button = ui::button("voice-mic-test", if testing { t("settings_mic_test_stop") } else { t("settings_mic_test") }, Variant::Secondary, Size::Sm, false, cx)
            .on_click(cx.listener(move |this, _, _, cx| if testing { this.stop_test(cx) } else { this.start_test(cx) }))
            .into_any_element();
        let level_control = div()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(4.))
            .child(div().flex().items_center().gap(px(8.)).child(meter).child(test_button))
            .when(test_failed, |d| d.child(div().text_size(px(12.)).text_color(th.c.danger).child(t("settings_mic_test_failed"))))
            .into_any_element();
        let level_row = recipes::row(Some("audio-waveform"), t("settings_input_level"), Some(t("settings_input_level_line")), false, vec![level_control], cx);

        let noise_toggle = ui::toggle("voice-noise", crate::voice::noise_suppression(), false, cx)
            .on_click(cx.listener(|_, _, _, cx| {
                crate::voice::toggle_noise_suppression();
                cx.notify();
            }))
            .into_any_element();
        let noise_row = recipes::row(Some("audio-lines"), t("settings_noise_suppression"), Some(t("settings_noise_suppression_line")), false, vec![noise_toggle], cx);

        // The camera's preview, 16:9 (aspect-video: its height follows the width it was last laid out at), then its
        // select.
        let preview_frame = crate::voice::video::frame(crate::voice::video::PREVIEW);
        if let Some(frame) = &preview_frame {
            self.shown_frames.shown(crate::voice::video::PREVIEW, frame);
        }
        let inner = match preview {
            Some(Preview::Live) => match preview_frame {
                Some(frame) => gpui::img(gpui::ImageSource::Render(frame)).absolute().inset_0().size_full().object_fit(gpui::ObjectFit::Cover).into_any_element(),
                None => div().into_any_element(),
            },
            None | Some(Preview::Opening) => div().child(t("settings_camera_opening")).into_any_element(),
            Some(Preview::Failed(why)) => div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .child(div().text_color(th.c.ink).child(why))
                .child(ui::button("voice-camera-retry", t("settings_camera_retry"), Variant::Secondary, Size::Sm, false, cx).on_click(cx.listener(|this, _, _, cx| this.start_preview(cx))))
                .into_any_element(),
        };
        let height = PREVIEW_HEIGHT.with(Cell::get);
        // The preview's hairline is a border outside its 16:9 (box-content), pulled back by as much (-m-px): the box is
        // as wide as the group's inside and 2 px more, its 16:9 inside the border, its corners 1 px rounder and its fill
        // within the line (#800).
        let preview_box = div().p(px(14.)).child(
            div()
                .relative()
                .m(px(-1.))
                .h(px(height + 2.))
                .rounded(radius::TILE + px(1.))
                .overflow_hidden()
                .border_1()
                .border_color(th.c.line)
                .child(ui::padding_fill(th.c.sunk, radius::TILE))
                .child(
                    gpui::canvas(
                        |b, window, _| {
                            let h = (f32::from(b.size.width) * 9. / 16.).round();
                            if PREVIEW_HEIGHT.with(|c| c.replace(h)) != h {
                                window.refresh();
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .p(px(16.))
                .text_center()
                .text_size(px(13.))
                .line_height(relative(1.45))
                .text_color(th.c.ink2)
                .child(inner),
        );
        let camera_label = cameras.iter().enumerate().find(|(_, c)| !picked_camera.is_empty() && c.id == picked_camera).map(|(i, c)| camera::name(c, i)).unwrap_or_else(|| t("settings_device_default"));
        let camera_select = ui::select::select_field("video-camera", camera_label, camera_field, cx)
            .max_w(px(224.))
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(f) = this.voice_form() {
                    f.open = if f.open == Some(Field::Camera) { None } else { Some(Field::Camera) };
                }
                cx.notify();
            }))
            .into_any_element();
        let camera_row = recipes::row(Some("video"), t("settings_camera_label"), Some(if cameras_loaded && cameras.is_empty() { t("settings_cameras_none") } else { t("settings_camera_line") }), false, vec![camera_select], cx);

        vec![
            recipes::group(Some(t("settings_voice_title")), Some(t("settings_voice_note")), false, vec![mic_row, level_row, noise_row], cx),
            recipes::group(Some(t("settings_video_title")), Some(t("settings_video_note")), false, vec![preview_box.into_any_element(), camera_row], cx),
        ]
    }

    /// The open select's options, drawn beside the sheet (a deferred menu can't be drawn inside another): System
    /// default, then each device, the one picked ticked.
    pub(crate) fn voice_device_menu(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.settings_section != super::Section::VoiceVideo {
            return None;
        }
        let f = self.settings.as_ref().map(|s| &s.voice)?;
        let which = f.open?;
        let cameras = f.cameras.clone();
        let mics = self.mics.clone();
        let (picked_mic, picked_camera) = (input::chosen(), camera::chosen());
        let mut choices: Vec<(String, String)> = vec![(String::new(), t("settings_device_default"))];
        let form = self.settings.as_ref().map(|s| (s.voice.mic_field.get(), s.voice.camera_field.get())).unwrap_or_default();
        let (picked, field) = match which {
            Field::Mic => {
                // The system's own default is the empty choice already.
                choices.extend(mics.iter().enumerate().filter(|(_, m)| m.id != input::DEFAULT_ID).map(|(i, m)| (m.id.clone(), crate::shell::voice_panel::mic_name(m, i))));
                (picked_mic.to_string(), form.0)
            }
            Field::Camera => {
                choices.extend(cameras.iter().enumerate().map(|(i, c)| (c.id.clone(), camera::name(c, i))));
                (picked_camera.to_string(), form.1)
            }
        };
        let options = choices
            .into_iter()
            .enumerate()
            .map(|(i, (id, label))| {
                let chosen = id == picked;
                ui::menu::check_item(SharedString::from(format!("voice-device-{i}")), None, label, chosen, cx.listener(move |this, _, _, cx| {
                    match which {
                        Field::Mic => crate::voice::select_mic(&id),
                        Field::Camera => camera::set_chosen(&id),
                    }
                    if let Some(f) = this.voice_form() {
                        f.open = None;
                    }
                    cx.notify();
                }), cx)
            })
            .collect();
        let view = cx.entity().downgrade();
        Some(ui::select::select_menu(field, options, None, move |_, cx| {
            let _ = view.update(cx, |this, cx| {
                if let Some(f) = this.voice_form() {
                    f.open = None;
                }
                cx.notify();
            });
        }, cx))
    }
}

thread_local! {
    /// The preview's height, 9/16 of its width as last laid out.
    static PREVIEW_HEIGHT: Cell<f32> = const { Cell::new(270.) };
}
