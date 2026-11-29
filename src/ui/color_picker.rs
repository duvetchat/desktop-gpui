//! `<input type="color">`, which the source's role editor draws as a well that opens the system's picker. GPUI has no
//! picker, so the well opens one of the app's own: a field of saturation (across) and value (down) in the hue chosen, a
//! hue strip under it, and the hex code, each applied as it changes, as the native input's `oninput` does.
use std::cell::Cell;
use std::rc::Rc;

use gpui::{Bounds, Hsla, Pixels, Point, Rgba};

/// A colour as the API keeps it, 0xRRGGBB, and its hue, saturation and value (h 0–360, s and v 0–1).
pub fn rgb_to_hsv(rgb: u32) -> (f32, f32, f32) {
    let (r, g, b) = (((rgb >> 16) & 0xff) as f32 / 255., ((rgb >> 8) & 0xff) as f32 / 255., (rgb & 0xff) as f32 / 255.);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0. {
        0.
    } else if max == r {
        60. * (((g - b) / d).rem_euclid(6.))
    } else if max == g {
        60. * ((b - r) / d + 2.)
    } else {
        60. * ((r - g) / d + 4.)
    };
    let s = if max == 0. { 0. } else { d / max };
    (h, s, max)
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> u32 {
    let h = h.rem_euclid(360.);
    let c = v * s;
    let x = c * (1. - ((h / 60.).rem_euclid(2.) - 1.).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.) as u32 {
        0 => (c, x, 0.),
        1 => (x, c, 0.),
        2 => (0., c, x),
        3 => (0., x, c),
        4 => (x, 0., c),
        _ => (c, 0., x),
    };
    let byte = |f: f32| ((f + m) * 255.).round().clamp(0., 255.) as u32;
    (byte(r) << 16) | (byte(g) << 8) | byte(b)
}

/// `#rrggbb`, as the input's value is.
pub fn hex_of(rgb: u32) -> String {
    format!("#{:06x}", rgb & 0xff_ffff)
}

/// A typed hex code: `#rrggbb` or `rrggbb` (and the three-digit form), any case.
pub fn parse_hex(text: &str) -> Option<u32> {
    let t = text.trim().trim_start_matches('#');
    match t.len() {
        6 => u32::from_str_radix(t, 16).ok(),
        3 => {
            let v = u32::from_str_radix(t, 16).ok()?;
            let (r, g, b) = ((v >> 8) & 0xf, (v >> 4) & 0xf, v & 0xf);
            Some((r * 17) << 16 | (g * 17) << 8 | b * 17)
        }
        _ => None,
    }
}

pub fn color(rgb: u32) -> Hsla {
    Rgba { r: ((rgb >> 16) & 0xff) as f32 / 255., g: ((rgb >> 8) & 0xff) as f32 / 255., b: (rgb & 0xff) as f32 / 255., a: 1. }.into()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Field,
    Hue,
}

/// The open picker: its colour as h, s and v (the hue kept while s or v is 0), what's being dragged, and the boxes
/// of its field and hue strip, which a press reads its point against.
pub struct Picker {
    pub h: f32,
    pub s: f32,
    pub v: f32,
    pub drag: Option<Part>,
    pub field: Rc<Cell<Bounds<Pixels>>>,
    pub hue: Rc<Cell<Bounds<Pixels>>>,
}

impl Picker {
    pub fn new(rgb: u32) -> Self {
        let (h, s, v) = rgb_to_hsv(rgb);
        Picker { h, s, v, drag: None, field: Default::default(), hue: Default::default() }
    }

    pub fn rgb(&self) -> u32 {
        hsv_to_rgb(self.h, self.s, self.v)
    }

    /// A point pressed or dragged over `part`: the colour there, clamped to it.
    pub fn point_at(&mut self, part: Part, at: Point<Pixels>) {
        let b = match part {
            Part::Field => self.field.get(),
            Part::Hue => self.hue.get(),
        };
        let (w, h) = (f32::from(b.size.width).max(1.), f32::from(b.size.height).max(1.));
        let x = ((f32::from(at.x) - f32::from(b.origin.x)) / w).clamp(0., 1.);
        let y = ((f32::from(at.y) - f32::from(b.origin.y)) / h).clamp(0., 1.);
        match part {
            Part::Field => {
                self.s = x;
                self.v = 1. - y;
            }
            Part::Hue => self.h = x * 360.,
        }
    }

    /// A hex code typed: the picker takes it, keeping its hue for a grey.
    pub fn set_rgb(&mut self, rgb: u32) {
        let (h, s, v) = rgb_to_hsv(rgb);
        if s > 0. {
            self.h = h;
        }
        self.s = s;
        self.v = v;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_round_trip() {
        for rgb in [0x7b83f5, 0xff0000, 0x00ff00, 0x0000ff, 0x123456, 0xffffff, 0x000000, 0xe44fcb] {
            let (h, s, v) = rgb_to_hsv(rgb);
            assert_eq!(hsv_to_rgb(h, s, v), rgb, "{}", hex_of(rgb));
        }
    }

    #[test]
    fn hex_codes_read() {
        assert_eq!(parse_hex("#7B83F5"), Some(0x7b83f5));
        assert_eq!(parse_hex("7b83f5"), Some(0x7b83f5));
        assert_eq!(parse_hex("#fa0"), Some(0xffaa00));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("zzzzzz"), None);
        assert_eq!(hex_of(0x7b83f5), "#7b83f5");
    }

    #[test]
    fn a_point_picks_the_colour_there() {
        let mut p = Picker::new(0xff0000);
        p.field.set(Bounds { origin: Point { x: gpui::px(10.), y: gpui::px(10.) }, size: gpui::size(gpui::px(100.), gpui::px(100.)) });
        // The top right corner: the hue at full saturation and value.
        p.point_at(Part::Field, Point { x: gpui::px(200.), y: gpui::px(0.) });
        assert_eq!(p.rgb(), 0xff0000);
        // The bottom: black, whatever the hue.
        p.point_at(Part::Field, Point { x: gpui::px(60.), y: gpui::px(110.) });
        assert_eq!(p.rgb(), 0x000000);
    }
}
