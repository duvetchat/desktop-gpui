//! VolumeControl.svelte: a speaker that shows the volume (muted, low, high) and, while it's pointed at, a panel on the
//! floating card above it with a vertical slider of the volume and its percentage. The panel opens 80 ms after the
//! pointer reaches the speaker and closes 250 ms after it leaves both (bits-ui's LinkPreview delays); a press on the
//! track sets the volume where it lands, and a drag follows the pointer anywhere in the window until the button is
//! released.
//!
//! Each control's state is kept by its id, outside any view, so a message's player (drawn with no window at hand) has
//! one as the playback bar's does. Past `STATES_KEPT` controls, those left alone (pointed at by nothing, closed, not
//! dragged) go: each frame notes again where the controls shown are.
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use gpui::{
    AnyElement, App, Bounds, InteractiveElement, IntoElement, MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    SharedString, StatefulInteractiveElement, Styled, Window, canvas, deferred, div, px, relative,
};

use crate::i18n::format_percent;
use crate::theme::{radius, theme};
use crate::ui::LitHover;

const PANEL_W: f32 = 44.;

#[derive(Default, Clone, Copy)]
struct VolumeState {
    over_button: bool,
    over_panel: bool,
    open: bool,
    dragging: bool,
    /// Moves on every hover change, so a delay that ran out finds whether something changed meanwhile: unique across
    /// every control (`TURNS`), so a control forgotten and noted again never takes an older delay's turn.
    turn: u64,
    button: Bounds<Pixels>,
}

impl VolumeState {
    /// Nothing points at it, its panel is closed and nothing drags it: what it holds is noted again as it's drawn.
    fn left_alone(&self) -> bool {
        !(self.over_button || self.over_panel || self.open || self.dragging)
    }
}

/// The controls kept before those left alone go.
const STATES_KEPT: usize = 256;

static TURNS: AtomicU64 = AtomicU64::new(0);

fn states() -> std::sync::MutexGuard<'static, HashMap<String, VolumeState>> {
    static STATES: OnceLock<Mutex<HashMap<String, VolumeState>>> = OnceLock::new();
    STATES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn with<T>(id: &str, f: impl FnOnce(&mut VolumeState) -> T) -> T {
    let mut all = states();
    if all.len() >= STATES_KEPT && !all.contains_key(id) {
        all.retain(|_, s| !s.left_alone());
    }
    f(all.entry(id.to_string()).or_default())
}

/// A volume from 0 to 1 at a pointer's y on the track (its bottom 0, its top 1).
pub fn volume_at(y: f32, top: f32, height: f32) -> f32 {
    (1. - (y - top) / height.max(1.)).clamp(0., 1.)
}

/// A hover change: the panel opens after 80 ms, closes 250 ms after the pointer has left both.
fn hovered(id: &str, panel: bool, on: bool, cx: &mut App) {
    let turn = with(id, |s| {
        if panel {
            s.over_panel = on;
        } else {
            s.over_button = on;
        }
        s.turn = TURNS.fetch_add(1, Ordering::Relaxed) + 1;
        s.turn
    });
    let wait = if on { 80 } else { 250 };
    let id = id.to_string();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(wait)).await;
        with(&id, |s| {
            if s.turn == turn {
                s.open = s.over_button || s.over_panel || s.dragging;
            }
        });
        let _ = cx.update(|cx| cx.refresh_windows());
    })
    .detach();
}

/// The speaker for `value` (0 to 1), keyed by `id`, its slider `track` px tall (VolumeControl's `height`); `on_change`
/// gets each new value.
pub fn volume_control(id: &str, value: f32, track: f32, on_change: Rc<dyn Fn(f32, &mut Window, &mut App)>, cx: &App) -> AnyElement {
    let th = theme(cx).clone();
    let key = id.to_string();
    let percent = format_percent((value * 100.).round() as f64);
    let icon = if value == 0. {
        "volume-x"
    } else if value < 0.5 {
        "volume-1"
    } else {
        "volume-2"
    };
    let VolumeState { open, button: button_bounds, .. } = with(id, |s| *s);
    let hover = th.c.hover;
    let hover_ink = th.c.ink;
    let button = {
        let (k1, k2) = (key.clone(), key.clone());
        div()
            .id(SharedString::from(key.clone()))
            .relative()
            .size(px(26.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .cursor_pointer()
            .text_color(th.c.ink2)
            .lit_hover(move |s| s.bg(hover).text_color(hover_ink))
            .child(canvas(move |b, _, _| with(&k1, |s| s.button = b), |_, _, _, _| {}).absolute().size_full())
            .on_hover(move |on, _, cx| hovered(&k2, false, *on, cx))
            .child(crate::ui::lit_lucide(icon, 14., th.c.ink2, hover_ink))
    };
    let mut out = div().flex_none().child(button);
    if open {
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let set = {
            let (bounds, on_change) = (bounds.clone(), on_change.clone());
            move |y: Pixels, window: &mut Window, cx: &mut App| {
                let b = bounds.get();
                on_change(volume_at(f32::from(y), f32::from(b.origin.y), f32::from(b.size.height)), window, cx);
            }
        };
        let watch = {
            let (key, set, bounds) = (key.clone(), set.clone(), bounds.clone());
            canvas(
                move |b, _, _| bounds.set(b),
                move |_, _, window, _| {
                    let (k1, k2) = (key.clone(), key.clone());
                    let set = set.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, _, window, cx| {
                        if with(&k1, |s| s.dragging) && ev.pressed_button == Some(MouseButton::Left) {
                            set(ev.position.y, window, cx);
                        }
                    });
                    window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                        let ended = with(&k2, |s| {
                            let was = s.dragging;
                            s.dragging = false;
                            if was {
                                s.open = s.over_button || s.over_panel;
                            }
                            was
                        });
                        if ended {
                            cx.refresh_windows();
                        }
                    });
                },
            )
            .absolute()
            .size_full()
        };
        let pressing = key.clone();
        let slider = div()
            .id(SharedString::from(format!("{key}-track")))
            .relative()
            .w(px(14.))
            .h(px(track))
            .flex()
            .justify_center()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                cx.stop_propagation();
                with(&pressing, |s| s.dragging = true);
                set(ev.position.y, window, cx);
            })
            .child(watch)
            .child(
                div()
                    .relative()
                    .w(px(6.))
                    .h_full()
                    .rounded_full()
                    .bg(th.c.toggle_off)
                    .child(div().absolute().bottom_0().left_0().right_0().h(relative(value)).rounded_full().bg(th.c.accent)),
            )
            .child(div().absolute().left(px(-1.)).bottom(relative(value)).mb(px(-8. * value)).size(px(16.)).rounded_full().bg(gpui::white()).shadow(th.shadow.control.clone()));
        let panel_key = key.clone();
        // Centred over the speaker, 4 px off, or under it where there's no room above.
        let at = crate::ui::floating::Anchor::new(button_bounds, crate::ui::floating::Side::Top, crate::ui::floating::Align::Center, px(4.));
        out = out.child(
            deferred(
                // float-in and fade-in, and float-out once it's closed (#400).
                crate::ui::floating::floating(at).child(crate::motion::surface(
                    crate::motion::Surface::Float,
                    SharedString::from(format!("{key}-panel-shown")),
                    div()
                        .id(SharedString::from(format!("{key}-panel")))
                        .occlude()
                        .relative()
                        .w(px(PANEL_W))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.))
                        // FLOATING_CARD (#808): its edge is a border inside the box, its padding 1 px less (#800).
                        .p(px(7.))
                        .pb(px(9.))
                        .rounded(radius::PANEL)
                        .bg(th.c.card)
                        .shadow(th.shadow.float.clone())
                        .border_1()
                        .border_color(th.c.line)
                        .on_hover(move |on, _, cx| hovered(&panel_key, true, *on, cx))
                        .child(slider)
                        .child(div().text_size(px(10.5)).text_color(th.c.ink2).child(percent.clone())),
                )),
            )
            .with_priority(1000),
        );
    }
    out.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_left_alone_go_past_their_budget() {
        with("vol-test-open", |s| s.open = true);
        with("vol-test-dragged", |s| s.dragging = true);
        for i in 0..STATES_KEPT * 3 {
            with(&format!("vol-test-{i}"), |s| s.button = Bounds::default());
        }
        let all = states();
        assert!(all.len() <= STATES_KEPT + 2, "{} controls kept", all.len());
        assert!(all.get("vol-test-open").is_some_and(|s| s.open));
        assert!(all.get("vol-test-dragged").is_some_and(|s| s.dragging));
    }

    #[test]
    fn the_volume_rises_from_the_tracks_foot() {
        assert_eq!(volume_at(180., 100., 80.), 0.);
        assert_eq!(volume_at(100., 100., 80.), 1.);
        assert_eq!(volume_at(140., 100., 80.), 0.5);
        assert_eq!(volume_at(400., 100., 80.), 0.);
    }
}
