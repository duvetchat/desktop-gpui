//! `<video controls>` as the app's web view draws it: the poster (an embed's picture, an attachment's first picture),
//! then the video's pictures, and Chromium's controls over a gradient at the bottom, shown while it's paused or the
//! pointer is on it: play or pause, the time and the length, then the volume (mute, its slider on hover; greyed on a
//! video without sound), full screen and ⋮ (Download, Playback speed); under them, the timeline (the part played white,
//! the part loaded lighter), which seeks where it's pressed or dragged. Picture in picture has no window here. A file
//! no decoder here takes (VP9, HEVC, AV1) hands its play to the system's player, as the port did before.
use std::cell::Cell;
use std::rc::Rc;

use gpui::{AnyElement, App, Bounds, InteractiveElement, IntoElement, ObjectFit, ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled, StyledImage, div, img, linear_color_stop, linear_gradient, prelude::FluentBuilder, px};

use super::player::{self, Load};
use crate::theme::Theme;
use crate::ui::{self, focus::FocusStop};

/// Where a video's element is.
pub struct VideoSpec {
    /// The player's key: one player for each.
    pub key: String,
    pub url: String,
    /// `poster`: what shows before the first picture.
    pub poster: Option<String>,
    /// `preload`: an attachment's element loads its first picture as it shows; an embed's waits for its play.
    pub preload: bool,
    /// A gifv plays without its sound.
    pub muted: bool,
    pub fit: ObjectFit,
    pub radius: Pixels,
    /// Its box, which the poster's picture is decoded for.
    pub size: (f32, f32),
}

/// Where a control is drawn, which its handlers read: one for each control of each render, which its canvas sets as the
/// frame is laid out and which goes with that frame's element. A map by video kept every video's controls.
type Placed = Rc<Cell<Bounds<Pixels>>>;

/// A canvas that notes where it's laid out.
fn placed(at: Placed) -> gpui::Canvas<()> {
    gpui::canvas(move |b, _, _| at.set(b), |_, _, _, _| {})
}

/// The ⋮ menu open: its video's key and URL, and the button it opens from.
static MENU: std::sync::Mutex<Option<(String, String, Bounds<Pixels>)>> = std::sync::Mutex::new(None);

/// Chromium's playback speeds.
const RATES: [f32; 8] = [0.25, 0.5, 0.75, 1., 1.25, 1.5, 1.75, 2.];

/// The ⋮ menu, at the root: Download, then Playback speed's choices.
pub fn menu_view(cx: &App) -> Option<AnyElement> {
    let (key, url, at) = MENU.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    let th = crate::theme::theme(cx);
    let rate = player::view(&key).rate;
    let close = || {
        *MENU.lock().unwrap_or_else(|e| e.into_inner()) = None;
    };
    let mut items = vec![ui::menu::menu_item("video-download", Some("download"), "Download", None, false, false, move |_, _, cx| {
        close();
        cx.open_url(&url);
        cx.refresh_windows();
    }, cx)];
    items.push(ui::menu::menu_separator(cx));
    items.push(div().px(px(8.)).pt(px(4.)).pb(px(6.)).text_size(px(11.5)).text_color(th.c.ink2).child("Playback speed").into_any_element());
    for r in RATES {
        let k = key.clone();
        let label = if r == 1. { "Normal".to_string() } else { format!("{r}") };
        items.push(ui::menu::check_item(SharedString::from(format!("video-rate-{r}")), None, label, (rate - r).abs() < 0.001, move |_, _, cx| {
            close();
            player::set_rate(&k, r);
            cx.refresh_windows();
        }, cx));
    }
    let pos = gpui::point(at.origin.x + at.size.width, at.origin.y - px(6.));
    Some(ui::menu::popover_panel(ui::menu::Place::At(pos, gpui::Corner::BottomRight), items, None, ui::menu::Keys::Media, move |_, cx| {
        close();
        cx.refresh_windows();
    }, cx).into_any_element())
}

/// The video at full screen, which the app draws over everything (its key, its URL, its sound).
static FULL_SCREEN: std::sync::Mutex<Option<(String, String, bool)>> = std::sync::Mutex::new(None);

pub fn full_screen() -> Option<(String, String, bool)> {
    FULL_SCREEN.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn leave_full_screen() {
    *FULL_SCREEN.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Where `x` falls along a control laid out at `b`, from 0 to 1; none before it's laid out.
fn fraction(b: Bounds<Pixels>, x: Pixels) -> Option<f32> {
    let w = f32::from(b.size.width);
    (w > 0.).then(|| (f32::from(x - b.origin.x) / w).clamp(0., 1.))
}

/// The element; its box is the caller's.
pub fn video(spec: VideoSpec, full: bool, th: &Theme, _cx: &App) -> AnyElement {
    // Before a play, `preload` shows the first picture as a poster of ui::picture's, and the controls what it told of
    // the file: no player holds the file until it's played or sought (player::view_of).
    let v = player::view_of(&spec.key, &spec.url, spec.preload);
    let key = spec.key.clone();
    let group = SharedString::from(format!("video-{key}"));
    let ink = gpui::white();
    let showing_frame = v.frame.is_some() && (v.started || spec.poster.is_none());
    let mut el = div().id(SharedString::from(format!("video-el-{key}"))).group(group.clone()).relative().size_full().overflow_hidden().rounded(spec.radius).bg(gpui::black());
    // The poster, then the pictures.
    if showing_frame {
        if let Some(frame) = v.frame.clone() {
            // The player's picture, noted as on screen where it's drawn: a player no longer on screen goes
            // (player::let_go).
            let shown = key.clone();
            let load = move |window: &mut gpui::Window, _: &mut App| {
                crate::ui::picture::note_shown(window, &shown);
                Some(Ok(frame.clone()))
            };
            el = el.child(img(gpui::ImageSource::Custom(std::sync::Arc::new(load))).absolute().inset_0().size_full().object_fit(spec.fit).rounded(spec.radius));
        }
    } else if let Some(poster) = &spec.poster {
        el = el.child(crate::ui::picture::picture(poster.clone(), spec.size.0, spec.size.1, spec.fit).absolute().inset_0().size_full().rounded(spec.radius));
    } else if spec.preload {
        el = el.child(crate::ui::picture::poster(spec.url.clone(), spec.size.0, spec.size.1, spec.fit).absolute().inset_0().size_full().rounded(spec.radius));
    }
    let failed = v.load == Load::Failed;
    // A click on the picture plays or pauses, as on the web view's element.
    {
        let (key, url, muted) = (key.clone(), spec.url.clone(), spec.muted);
        el = el.on_click(move |_, _, cx| {
            cx.stop_propagation();
            if failed {
                cx.open_url(&url);
            } else {
                player::toggle(&key, &url, muted);
            }
        });
    }
    if v.load == Load::Loading && v.started {
        el = el.child(div().absolute().inset_0().flex().items_center().justify_center().child(ui::spinner(SharedString::from(format!("video-load-{key}")), 32., gpui::hsla(0., 0., 1., 0.3), ink)));
    }
    let paused = !v.playing;
    let shown_always = paused || failed;
    // The controls: a gradient, the timeline, then the row.
    let loaded = v.load == Load::Ready;
    let played = if v.duration > 0. { (v.position / v.duration).clamp(0., 1.) as f32 } else { 0. };
    let timeline = {
        let k = key.clone();
        let k2 = key.clone();
        let (url, url2, muted) = (spec.url.clone(), spec.url.clone(), spec.muted);
        let at = Placed::default();
        let (at_down, at_move) = (at.clone(), at.clone());
        div()
            .id(SharedString::from(format!("video-time-{key}")))
            .relative()
            .h(px(16.))
            .mx(px(16.))
            .mb(px(8.))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(placed(at).absolute().size_full())
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(4.))
                    .rounded_full()
                    .bg(gpui::hsla(0., 0., 1., 0.3))
                    // What's loaded: the whole file, once it's in.
                    .when(loaded, |d| d.child(div().absolute().inset_0().rounded_full().bg(gpui::hsla(0., 0., 1., 0.45))))
                    .child(div().absolute().left_0().top_0().bottom_0().w(gpui::relative(played)).rounded_full().bg(ink)),
            )
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(gpui::MouseButton::Left, move |e, _, cx| {
                cx.stop_propagation();
                if let Some(f) = fraction(at_down.get(), e.position.x) {
                    player::seek_to(&k, &url, muted, f);
                }
            })
            .on_mouse_move(move |e, _, _| {
                if e.pressed_button == Some(gpui::MouseButton::Left) {
                    if let Some(f) = fraction(at_move.get(), e.position.x) {
                        player::seek_to(&k2, &url2, muted, f);
                    }
                }
            })
    };
    // Chromium's control buttons take the keyboard's focus, as tab stops; only full screen's here, as a message's video
    // lives in a list that walks its rows with keys of its own (#316).
    let button = |id: String, icon: &'static str| {
        div()
            .id(SharedString::from(id))
            .size(px(32.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .hover(|s| s.bg(gpui::hsla(0., 0., 1., 0.16)))
            .child(ui::lucide(icon, 18., ink))
            .focus_stop(px(16.), None)
            .skip(!full)
    };
    let play_icon = if v.ended { "rotate-ccw" } else if v.playing { "pause" } else { "play" };
    let play = {
        let (key, url, muted) = (key.clone(), spec.url.clone(), spec.muted);
        button(format!("video-play-{key}"), play_icon).on_click(move |_, _, cx| {
            cx.stop_propagation();
            if failed {
                cx.open_url(&url);
            } else {
                player::toggle(&key, &url, muted);
            }
        })
    };
    let time = format!("{} / {}", player::clock_text(v.position), player::clock_text(v.duration));
    let volume_icon = if v.muted || v.volume == 0. { "volume-x" } else if v.volume < 0.5 { "volume-1" } else { "volume-2" };
    let volume = {
        let k = key.clone();
        let k2 = key.clone();
        let at = Placed::default();
        let at_down = at.clone();
        let muted = v.muted;
        let level = if v.muted { 0. } else { v.volume };
        let vol_group = SharedString::from(format!("video-vol-{key}"));
        let silent = v.load == Load::Ready && !v.has_audio;
        let vol_group = if silent { SharedString::from(format!("video-vol-none-{key}")) } else { vol_group };
        div()
            .group(vol_group.clone())
            .flex()
            .items_center()
            .child(if silent {
                // A video without sound: the button's there, greyed, and does nothing.
                div().id(SharedString::from(format!("video-mute-{key}"))).size(px(32.)).flex_none().flex().items_center().justify_center().opacity(0.4).child(ui::lucide(volume_icon, 18., ink)).on_click(|_, _, cx| cx.stop_propagation()).into_any_element()
            } else {
                button(format!("video-mute-{key}"), volume_icon)
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        player::set_muted(&k, !muted);
                    })
                    .into_any_element()
            })
            // The slider, as wide as Chromium's while the pointer is on the volume.
            .child(
                div()
                    .id(SharedString::from(format!("video-vol-slider-{key}")))
                    .relative()
                    .w(px(0.))
                    .h(px(16.))
                    .overflow_hidden()
                    .group_hover(vol_group, |s| s.w(px(56.)).mr(px(6.)))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .child(placed(at).absolute().size_full())
                    .child(div().relative().w_full().h(px(4.)).rounded_full().bg(gpui::hsla(0., 0., 1., 0.3)).child(div().absolute().left_0().top_0().bottom_0().w(gpui::relative(level)).rounded_full().bg(ink)))
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .on_mouse_down(gpui::MouseButton::Left, move |e, _, cx| {
                        cx.stop_propagation();
                        if let Some(f) = fraction(at_down.get(), e.position.x) {
                            player::set_volume(&k2, f);
                        }
                    }),
            )
    };
    let screen = {
        let (key, url, muted) = (key.clone(), spec.url.clone(), spec.muted);
        button(format!("video-full-{key}"), if full { "minimize" } else { "maximize" }).on_click(move |_, _, cx| {
            cx.stop_propagation();
            let mut f = FULL_SCREEN.lock().unwrap_or_else(|e| e.into_inner());
            *f = if full { None } else { Some((key.clone(), url.clone(), muted)) };
            drop(f);
            cx.refresh_windows();
        })
    };
    let more = {
        let (key, url) = (key.clone(), spec.url.clone());
        let at = Placed::default();
        let at_click = at.clone();
        button(format!("video-more-{key}"), "ellipsis-vertical")
            .child(placed(at).absolute().size_full())
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let at = at_click.get();
                let mut m = MENU.lock().unwrap_or_else(|e| e.into_inner());
                *m = if m.as_ref().is_some_and(|(k, _, _)| *k == key) { None } else { Some((key.clone(), url.clone(), at)) };
                drop(m);
                cx.refresh_windows();
            })
    };
    let controls = div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .pt(px(24.))
        .rounded_b(spec.radius)
        .bg(linear_gradient(180., linear_color_stop(gpui::hsla(0., 0., 0., 0.), 0.), linear_color_stop(gpui::hsla(0., 0., 0., 0.55), 1.)))
        .flex()
        .flex_col()
        .when(!shown_always, |d| d.invisible().group_hover(group.clone(), |s| s.visible()))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .px(px(6.))
                .pb(px(4.))
                .child(play)
                .when(!failed, |d| d.child(div().px(px(6.)).text_size(px(13.)).text_color(ink).child(time)))
                .child(div().flex_1())
                .child(volume)
                .when(!failed, |d| d.child(screen))
                .child(more),
        )
        .when(!failed, |d| d.child(timeline));
    el.child(controls).into_any_element()
}
