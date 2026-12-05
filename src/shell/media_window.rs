//! The voice controls' pop-out (lib/media-popout.svelte.ts, src/bun/media-window.ts, routes/voice-controls): a small
//! window of its own holding the call panel, on the desktop app. The call stays in the main window: popping the controls
//! out or back touches none of it. The window's strip drags it and holds Keep on top, Put back and its close (which puts
//! the controls back too); its frame and its pin are kept on this device. While it's out, the sidebar shows a slim row
//! in the panel's place, whose press brings the window forward, with Put back.
use gpui::{
    AnyElement, AppContext, Bounds, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled, TitlebarOptions, WeakEntity, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions,
    div, point, prelude::*, px, size,
};
use serde::{Deserialize, Serialize};

use crate::i18n::t;
use crate::shell::AppView;
use crate::theme::theme;
use crate::ui::{self, LitHover, Size, Variant, focus::FocusStop};

const PREFS_KEY: &str = "duvet.media_window.v1";
/// The window's size the first time: the call panel's, with the window's own strip.
const DEFAULT_SIZE: (f32, f32) = (320., 168.);
/// The smallest it is put back at: the one row and the strip.
const MIN_SIZE: (f32, f32) = (260., 96.);
/// How far from the main window's bottom left corner it first opens.
const FIRST_INSET: f32 = 24.;

/// What is kept of the window on this device.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Prefs {
    pub frame: Option<(f32, f32, f32, f32)>,
    pub pinned: bool,
}

pub fn prefs() -> Prefs {
    crate::storage::Storage::shared().get(PREFS_KEY).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save(p: Prefs) {
    if let Ok(s) = serde_json::to_string(&p) {
        crate::storage::Storage::shared().set(PREFS_KEY, &s);
    }
}

/// placeMediaWindow: the frame kept from last time, at least its smallest size; the first time, by the main window's
/// bottom left corner.
pub fn place(saved: Option<(f32, f32, f32, f32)>, main: Bounds<gpui::Pixels>) -> Bounds<gpui::Pixels> {
    let (x, y, w, h) = saved.unwrap_or_else(|| {
        let (mx, my, mh) = (f32::from(main.origin.x), f32::from(main.origin.y), f32::from(main.size.height));
        (mx + FIRST_INSET, my + mh - DEFAULT_SIZE.1 - FIRST_INSET, DEFAULT_SIZE.0, DEFAULT_SIZE.1)
    });
    Bounds { origin: point(px(x), px(y)), size: size(px(w.max(MIN_SIZE.0)), px(h.max(MIN_SIZE.1))) }
}

/// The pop-out's page: the strip, then the panel the main window draws, unframed.
pub struct MediaWindow {
    app: WeakEntity<AppView>,
    pinned: bool,
}

impl Render for MediaWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::ui::picture::forget_unseen(window, cx);
        let th = theme(cx).clone();
        // The frame, kept as it moves and resizes.
        let b = window.bounds();
        let frame = (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
        if prefs().frame != Some(frame) {
            save(Prefs { frame: Some(frame), pinned: self.pinned });
        }
        let panel = self.app.upgrade().and_then(|app| app.update(cx, |this, cx| this.voice_panel_unframed(cx)));
        let pinned = self.pinned;
        let app = self.app.clone();
        let strip = div()
            .id("media-window-strip")
            .relative()
            .h(px(36.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .pl(px(12.))
            .pr(px(6.))
            .on_mouse_down(gpui::MouseButton::Left, |_, window, _| window.start_window_move())
            .child(div().min_w_0().flex_1().truncate().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(t("call_voice_controls")))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        ui::icon_button("media-window-pin", if pinned { "pin-off" } else { "pin" }, Size::Sm, pinned, false, cx.listener(|this, _, window, cx| this.toggle_pin(window, cx)), cx)
                            .tooltip(ui::tooltip::tip(if pinned { t("call_stop_keeping_on_top") } else { t("call_keep_on_top") }, None)),
                    )
                    .child(ui::button("media-window-put-back", t("call_put_back"), Variant::Quiet, Size::Sm, false, cx).on_click({
                        let app = app.clone();
                        move |_, _, cx| {
                            let _ = app.update(cx, |this, cx| this.put_back_media(cx));
                        }
                    }))
                    .when(!cfg!(target_os = "macos"), |d| {
                        d.child(
                            ui::icon_button("media-window-close", "x", Size::Sm, false, false, move |_, _, cx| {
                                let _ = app.update(cx, |this, cx| this.put_back_media(cx));
                            }, cx)
                            .tooltip(ui::tooltip::tip(t("call_close_window"), None)),
                        )
                    }),
            );
        div()
            .id("media-window")
            .size_full()
            .flex()
            .flex_col()
            .bg(th.c.sb_bg)
            .text_color(th.c.ink)
            .font_family(crate::theme::faces::SANS).line_height(gpui::relative(1.5))
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                // The mute and deafen shortcuts work here too, while this window has the keyboard.
                if let Some(app) = this.app.upgrade() {
                    app.update(cx, |av, cx| av.voice_key(ev, cx));
                }
            }))
            .child(strip)
            .child(div().min_h_0().flex_1().px(px(10.)).pt(px(2.)).pb(px(10.)).children(panel))
    }
}

impl MediaWindow {
    /// Keep on top: the window again, as a pop-up the system keeps above the others, or as an ordinary one.
    fn toggle_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pinned = !self.pinned;
        let mut p = prefs();
        p.pinned = pinned;
        save(p);
        let app = self.app.clone();
        window.remove_window();
        if let Some(app) = app.upgrade() {
            app.update(cx, |this, cx| {
                this.media_window = None;
                this.open_media_window(cx);
            });
        }
    }
}

impl AppView {
    /// Pops the voice controls out into their own window.
    pub(crate) fn pop_out_media(&mut self, cx: &mut Context<Self>) {
        if self.media_window.is_none() {
            self.open_media_window(cx);
        }
        cx.notify();
    }

    /// Opens the window, once this view's update is over: its first frame draws the panel, which this view makes.
    pub(crate) fn open_media_window(&mut self, cx: &mut Context<Self>) {
        let p = prefs();
        let main = self.main_bounds.unwrap_or_else(|| Bounds { origin: point(px(0.), px(0.)), size: size(px(1280.), px(800.)) });
        let bounds = place(p.frame, main);
        let app = cx.entity().downgrade();
        cx.defer(move |cx| {
            let view = app.clone();
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(MIN_SIZE.0), px(MIN_SIZE.1))),
                    titlebar: Some(TitlebarOptions { title: Some(t("window_voice_controls").into()), appears_transparent: true, traffic_light_position: None }),
                    kind: if p.pinned { WindowKind::PopUp } else { WindowKind::Normal },
                    app_id: Some("com.duvet.desktop".into()),
                    ..Default::default()
                },
                |window, cx| {
                    crate::theme::apply(window, cx);
                    let store = crate::store::store(cx);
                    cx.new(|cx| {
                        cx.observe(&store, |_, _, cx| cx.notify()).detach();
                        MediaWindow { app: view, pinned: p.pinned }
                    })
                },
            );
            match opened {
                Ok(handle) => {
                    let _ = app.update(cx, |this, cx| {
                        this.media_window = Some(handle);
                        cx.notify();
                    });
                }
                Err(e) => log::warn!("[media] the pop-out didn't open: {e:#}"),
            }
        });
    }

    /// Puts the controls back in the sidebar, and closes the window.
    pub(crate) fn put_back_media(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.media_window.take() {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
        cx.notify();
    }

    /// Brings the window forward.
    pub(crate) fn show_media_window(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.media_window.as_ref() {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
        }
    }

    /// The slim row in the panel's place while the controls are out: a press brings the window forward, Put back docks
    /// them again.
    pub(crate) fn popped_out_row(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.media_window.as_ref()?;
        let th = theme(cx).clone();
        let hover_ink = th.c.ink;
        Some(
            div()
                .min_h(px(38.))
                .flex()
                .items_center()
                .gap(px(4.))
                .p(px(4.))
                .rounded(px(12.))
                .bg(th.c.sb_card)
                .child(
                    div()
                        .id("media-popped-out")
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .pl(px(6.))
                        .text_size(px(12.))
                        .text_color(th.c.ink2)
                        .cursor_pointer()
                        .lit_hover(move |s| s.text_color(hover_ink))
                        .tooltip(ui::tooltip::tip(t("call_show_voice_controls"), None))
                        .on_click(cx.listener(|this, _, _, cx| this.show_media_window(cx)))
                        .child(ui::lit_lucide("picture-in-picture-2", 15., th.c.ink2, hover_ink))
                        .child(div().min_w_0().flex_1().line_height(gpui::relative(1.25)).child(t("call_voice_controls_popped_out")))
                        // A button with the app's default ring, rounded-lg.
                        .focus_stop(px(8.), None),
                )
                .child(
                    ui::button("media-put-back", t("call_put_back"), Variant::Secondary, Size::Sm, false, cx)
                        .tooltip(ui::tooltip::tip(t("call_put_back_label"), None))
                        .on_click(cx.listener(|this, _, _, cx| this.put_back_media(cx))),
                )
                .into_any_element(),
        )
    }

    /// voiceKey: Ctrl Shift M mutes and Ctrl Shift D deafens (⇧⌘ on macOS), in the main window and in the pop-out.
    pub(crate) fn voice_key(&mut self, ev: &gpui::KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let m = &ev.keystroke.modifiers;
        let primary = if cfg!(target_os = "macos") { m.platform && !m.control } else { m.control && !m.platform };
        if !primary || !m.shift || m.alt {
            return false;
        }
        match ev.keystroke.key.to_lowercase().as_str() {
            "m" => {
                if crate::shell::voice_panel::voice_can_speak(&crate::store::store(cx).read(cx).state) {
                    crate::voice::toggle_mute();
                }
            }
            "d" => crate::voice::toggle_deafen(),
            _ => return false,
        }
        cx.notify();
        true
    }
}

/// The window's handle, kept by the main window's view.
pub type Handle = WindowHandle<MediaWindow>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_opens_by_the_main_windows_corner_and_keeps_its_smallest_size() {
        let main = Bounds { origin: point(px(100.), px(50.)), size: size(px(1200.), px(800.)) };
        let first = place(None, main);
        assert_eq!((f32::from(first.origin.x), f32::from(first.origin.y)), (124., 50. + 800. - 168. - 24.));
        let kept = place(Some((10., 20., 100., 50.)), main);
        assert_eq!((f32::from(kept.size.width), f32::from(kept.size.height)), (260., 96.));
    }
}
