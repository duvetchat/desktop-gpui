//! settings/Slider.svelte: a 150 px slider, a 4 px track in the accent up to its value under an 18 px white thumb in a
//! half-pixel border (a 19 px box, its fill inside the border: #800), as the browser's range input draws it
//! (DESIGN-MAP.md S-47). A press on it sets the value where it lands, and dragging from there follows the pointer
//! anywhere in the window until the button is released; values are its steps, whole ones but where a menu's slider asks
//! for others (`slider_full`).
use std::cell::Cell;
use std::rc::Rc;

use gpui::{AnyElement, App, BoxShadow, Bounds, ElementId, InteractiveElement, IntoElement, Length, MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Styled, Window, canvas, div, hsla, point, px, relative};

use super::focus::FocusStop;
use crate::theme::theme;

/// Whether a slider is being dragged.
#[derive(Default)]
struct Dragging(bool);

/// The value at a pointer's x: the 19 px thumb's centre travels from 9.5 px in to 9.5 px from the end, as a range
/// input's does; steps of `step` between `min` and `max`.
pub fn value_at(x: f32, left: f32, width: f32, min: f32, max: f32, step: f32) -> f32 {
    let travel = (width - 19.).max(1.);
    let share = ((x - left - 9.5) / travel).clamp(0., 1.);
    on_step(min + share * (max - min), min, step)
}

/// The step nearest `value`, counted from `min`.
fn on_step(value: f32, min: f32, step: f32) -> f32 {
    min + ((value - min) / step).round() * step
}

/// A key's new value for the range input that has the focus (Chromium's RangeInputType): the arrows a step, Page Up and
/// Page Down a tenth of the range, Home and End its ends, within them. None for any other key.
pub fn key_value(key: &str, value: f32, min: f32, max: f32, step: f32) -> Option<f32> {
    let big = ((max - min) / 10.).max(step);
    let to = match key {
        "up" | "right" => value + step,
        "down" | "left" => value - step,
        "pageup" => value + big,
        "pagedown" => value - big,
        "home" => min,
        "end" => max,
        _ => return None,
    };
    Some(on_step(to, min, step).clamp(min, max))
}

/// The slider, keyed by `id` (its drag lasts across frames); `on_change` gets each new value. A tab stop, as the range
/// input is, its keys its own (`key_value`), :focus-visible's ring round its 4 px track.
pub fn slider(id: impl Into<ElementId>, value: f32, min: f32, max: f32, on_change: Rc<dyn Fn(f32, &mut Window, &mut App)>, window: &mut Window, cx: &mut App) -> AnyElement {
    let keys = on_change.clone();
    let accent = theme(cx).c.accent;
    track(id, value, min, max, 1., px(150.).into(), on_change, window, cx)
        .focus_stop(px(2.), None)
        .mark(div().absolute().left(px(-4.)).right(px(-4.)).top(px(3.)).bottom(px(3.)).rounded(px(6.)).border(px(2.)).border_color(accent))
        .on_key_down(move |ev, window, cx| {
            if let Some(v) = key_value(ev.keystroke.key.as_str(), value, min, max, 1.) {
                cx.stop_propagation();
                keys(v, window, cx);
            }
        })
        .into_any_element()
}

/// The slider `width` wide (Slider's `w-full!` where its place sets it), with no tab stop: the deafen menu's bar takes
/// the keyboard through its menu's own focus.
#[allow(clippy::too_many_arguments)]
pub fn slider_wide(id: impl Into<ElementId>, value: f32, min: f32, max: f32, width: f32, on_change: Rc<dyn Fn(f32, &mut Window, &mut App)>, window: &mut Window, cx: &mut App) -> AnyElement {
    track(id, value, min, max, 1., px(width).into(), on_change, window, cx).into_any_element()
}

/// The slider as wide as what holds it, in steps of `step`: a menu's (`menu::menu_slider`), whose item takes its keys.
#[allow(clippy::too_many_arguments)]
pub fn slider_full(id: impl Into<ElementId>, value: f32, min: f32, max: f32, step: f32, on_change: Rc<dyn Fn(f32, &mut Window, &mut App)>, window: &mut Window, cx: &mut App) -> gpui::Stateful<gpui::Div> {
    track(id, value, min, max, step, relative(1.).into(), on_change, window, cx)
}

/// The slider's element: its track, its thumb and the press that drags it.
#[allow(clippy::too_many_arguments)]
fn track(id: impl Into<ElementId>, value: f32, min: f32, max: f32, step: f32, width: Length, on_change: Rc<dyn Fn(f32, &mut Window, &mut App)>, window: &mut Window, cx: &mut App) -> gpui::Stateful<gpui::Div> {
    let id: ElementId = id.into();
    let th = theme(cx).clone();
    let state = window.use_keyed_state(id.clone(), cx, |_, _| Dragging(false));
    let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let fill = if max > min { ((value - min) / (max - min)).clamp(0., 1.) } else { 0. };
    let set = {
        let (bounds, on_change) = (bounds.clone(), on_change.clone());
        move |x: Pixels, window: &mut Window, cx: &mut App| {
            let b = bounds.get();
            on_change(value_at(f32::from(x), f32::from(b.origin.x), f32::from(b.size.width), min, max, step), window, cx);
        }
    };
    let watch = {
        let (state, set, bounds) = (state.clone(), set.clone(), bounds.clone());
        canvas(
            move |b, _, _| bounds.set(b),
            move |_, _, window, _| {
                let (moving, ending) = (state.clone(), state.clone());
                let set = set.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, _, window, cx| {
                    if moving.read(cx).0 && ev.pressed_button == Some(MouseButton::Left) {
                        // The drag has the pointer, as Chromium gives it to the thumb: what it passes over, a menu's other
                        // items, hears nothing of it.
                        cx.stop_propagation();
                        set(ev.position.x, window, cx);
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                    if ending.read(cx).0 {
                        ending.update(cx, |s, _| s.0 = false);
                    }
                });
            },
        )
        .absolute()
        .size_full()
    };
    let thumb_shadow = vec![BoxShadow { color: hsla(0., 0., 0., 0.28), offset: point(px(0.), px(1.)), blur_radius: px(3.), spread_radius: px(0.) }];
    div()
        .id(id)
        .relative()
        .w(width)
        .h(px(18.))
        .flex_none()
        .flex()
        .items_center()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
            state.update(cx, |s, _| s.0 = true);
            set(ev.position.x, window, cx);
        })
        .child(watch)
        .child(div().w_full().h(px(4.)).rounded(px(2.)).bg(th.c.toggle_off).child(div().h_full().w(relative(fill)).rounded(px(2.)).bg(th.c.accent)))
        .child(
            // The thumb's centre: 9.5 px in, plus its share of the travel; its 19 px box half a pixel over and under the
            // 18 px it used to take, so its fill stays where it was.
            div()
                .absolute()
                .top(px(-0.5))
                .left(relative(fill))
                .ml(px(-19. * fill))
                .size(px(19.))
                .rounded_full()
                .border(px(0.5))
                .border_color(hsla(0., 0., 0., 0.12))
                .child(crate::ui::padding_fill(gpui::white(), px(9.)))
                .shadow(thumb_shadow),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_value_follows_the_thumbs_travel_in_whole_steps() {
        // 150 px wide at x 100: the 19 px thumb's centre runs from 109.5 to 240.5.
        assert_eq!(value_at(109.5, 100., 150., 0., 200., 1.), 0.);
        assert_eq!(value_at(240.5, 100., 150., 0., 200., 1.), 200.);
        assert_eq!(value_at(175., 100., 150., 0., 200., 1.), 100.);
        // Past either end, the end.
        assert_eq!(value_at(0., 100., 150., 0., 200., 1.), 0.);
        assert_eq!(value_at(999., 100., 150., 0., 200., 1.), 200.);
    }

    // A focused range input's own keys: a step, a tenth, the ends, never past them; anything else isn't its.
    #[test]
    fn the_arrows_page_keys_home_and_end_move_it_within_its_range() {
        assert_eq!(key_value("right", 50., 0., 100., 1.), Some(51.));
        assert_eq!(key_value("up", 50., 0., 100., 1.), Some(51.));
        assert_eq!(key_value("left", 50., 0., 100., 1.), Some(49.));
        assert_eq!(key_value("down", 50., 0., 100., 1.), Some(49.));
        assert_eq!(key_value("pageup", 50., 0., 100., 1.), Some(60.));
        assert_eq!(key_value("pagedown", 50., 0., 100., 1.), Some(40.));
        assert_eq!(key_value("home", 50., 0., 100., 1.), Some(0.));
        assert_eq!(key_value("end", 50., 0., 100., 1.), Some(100.));
        assert_eq!(key_value("right", 100., 0., 100., 1.), Some(100.));
        assert_eq!(key_value("pagedown", 4., 0., 100., 1.), Some(0.));
        assert_eq!(key_value("pageup", 3., 0., 5., 1.), Some(4.));
        assert_eq!(key_value("escape", 50., 0., 100., 1.), None);
        assert_eq!(key_value("a", 50., 0., 100., 1.), None);
    }

    // desktop#696: a person's volume, 0 to 200 in steps of 5, by the pointer and the keys alike.
    #[test]
    fn a_step_of_its_own_is_what_the_pointer_and_the_keys_move_it_by() {
        // 219 px wide at x 0: a unit a pixel, from 9.5.
        assert_eq!(value_at(109.5, 0., 219., 0., 200., 5.), 100.);
        assert_eq!(value_at(111.9, 0., 219., 0., 200., 5.), 100.);
        assert_eq!(value_at(112.1, 0., 219., 0., 200., 5.), 105.);
        assert_eq!(value_at(999., 0., 219., 0., 200., 5.), 200.);
        assert_eq!(key_value("right", 100., 0., 200., 5.), Some(105.));
        assert_eq!(key_value("left", 100., 0., 200., 5.), Some(95.));
        assert_eq!(key_value("pageup", 100., 0., 200., 5.), Some(120.));
        assert_eq!(key_value("left", 0., 0., 200., 5.), Some(0.));
        // One kept off its steps comes back onto them.
        assert_eq!(key_value("right", 73., 0., 200., 5.), Some(80.));
    }
}
