//! Duvet's design tokens (app.css at the pinned commit): the palette in both themes, the shadows, the radii and the
//! faces. Views read the palette through `cx.global::<Theme>()`.
mod tokens;

use gpui::{App, BoxShadow, Global, Hsla, Pixels, point, px};
pub use tokens::Palette;

pub fn rgba_u(hex: u32, alpha: f32) -> Hsla {
    let mut c: Hsla = gpui::rgb(hex).into();
    c.a = alpha;
    c
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Dark,
    Light,
}

/// One layer of an app.css shadow: x, y, blur, spread, colour (hex), alpha.
type Layer = (f32, f32, f32, f32, u32, f32);

fn layers(list: &[Layer]) -> Vec<BoxShadow> {
    list.iter()
        .map(|&(x, y, blur, spread, hex, a)| BoxShadow {
            color: rgba_u(hex, a),
            offset: point(px(x), px(y)),
            blur_radius: px(blur),
            spread_radius: px(spread),
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct Shadows {
    pub raised: Vec<BoxShadow>,
    pub float: Vec<BoxShadow>,
    pub control: Vec<BoxShadow>,
    pub lifted: Vec<BoxShadow>,
    pub prism: Vec<BoxShadow>,
}

fn shadows(mode: Mode) -> Shadows {
    // app.css's --duvet-shadow-* (inset ones, press and well, are drawn as borders where they're used).
    match mode {
        Mode::Dark => Shadows {
            raised: layers(&[(0., 1., 2., 0., 0, 0.3), (0., 4., 12., 0., 0, 0.25)]),
            float: layers(&[(0., 4., 8., 0., 0, 0.4), (0., 24., 56., 0., 0, 0.55)]),
            control: layers(&[(0., 1., 2., 0., 0, 0.35), (0., 6., 16., 0., 0, 0.35)]),
            lifted: layers(&[(0., 2., 4., 0., 0, 0.35), (0., 12., 32., 0., 0, 0.4)]),
            prism: layers(&[(0., 8., 26., -14., 0x8b6cff, 0.45)]),
        },
        Mode::Light => Shadows {
            raised: layers(&[(0., 1., 2., 0., 0x15172b, 0.039), (0., 4., 12., 0., 0x2f4cff, 0.059)]),
            float: layers(&[(0., 4., 8., 0., 0x15172b, 0.039), (0., 24., 56., 0., 0x2f4cff, 0.122)]),
            control: layers(&[(0., 1., 2., 0., 0x15172b, 0.059), (0., 6., 16., 0., 0x2f4cff, 0.078)]),
            lifted: layers(&[(0., 2., 4., 0., 0x15172b, 0.039), (0., 12., 32., 0., 0x2f4cff, 0.078)]),
            prism: layers(&[(0., 8., 24., -8., 0x7a68e8, 0.45)]),
        },
    }
}

/// app.css's radii.
pub mod radius {
    use gpui::{Pixels, px};
    pub const CARD: Pixels = px(16.);
    pub const CARD_LG: Pixels = px(20.);
    pub const CARD_SM: Pixels = px(10.);
    pub const INPUT: Pixels = px(9.);
    pub const BUTTON: Pixels = px(5.);
    pub const ROW: Pixels = px(12.);
    pub const CONTROL: Pixels = px(11.);
    pub const TILE: Pixels = px(9.);
    pub const CHIP: Pixels = px(7.);
    pub const PANEL: Pixels = px(14.);
}

/// The faces app.css sets: Inter the interface, Roboto what people write, Fraunces the titles, Fira Mono code.
pub mod faces {
    pub const SANS: &str = "Inter";
    pub const CONTENT: &str = "Roboto";
    pub const MONO: &str = "Fira Mono";
    pub const SERIF: &str = "Fraunces 36";
    pub const SERIF_SM: &str = "Fraunces 24";
    pub const SERIF_LG: &str = "Fraunces 72";
    /// The wordmark (theme.dart's): Fraunces at opsz 144 with -0.03em of tracking set into its advances.
    pub const WORDMARK: &str = "Fraunces Wordmark";
    /// The emoji face that follows the others (`--font-content`'s and `--font-sans`' "Twemoji").
    pub const EMOJI: &str = "Twemoji Mozilla";
}

#[derive(Clone, Debug)]
pub struct Theme {
    pub mode: Mode,
    pub c: Palette,
    pub shadow: Shadows,
}

impl Global for Theme {}

impl Theme {
    pub fn new(mode: Mode) -> Self {
        let c = match mode {
            Mode::Dark => tokens::dark(),
            Mode::Light => tokens::light(),
        };
        Theme { mode, c, shadow: shadows(mode) }
    }
}

pub fn theme(cx: &App) -> &Theme {
    cx.global::<Theme>()
}

/// `color-mix(in oklab, a p%, transparent)`, close enough as an alpha scale.
pub fn mix_alpha(c: Hsla, share: f32) -> Hsla {
    Hsla { a: c.a * share, ..c }
}

/// `color-mix(in oklab, a share, b)`, mixed in sRGB.
pub fn mix(a: Hsla, b: Hsla, share: f32) -> Hsla {
    let (x, y) = (a.to_rgb(), b.to_rgb());
    let m = |p: f32, q: f32| p * share + q * (1. - share);
    gpui::Rgba { r: m(x.r, y.r), g: m(x.g, y.g), b: m(x.b, y.b), a: m(x.a, y.a) }.into()
}

pub fn px_(v: f32) -> Pixels {
    px(v)
}

/// lib/theme.ts: the theme the user picked, saved on this device.
pub const THEME_KEY: &str = "duvet.theme.v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pref {
    System,
    Light,
    Dark,
}

pub fn parse_pref(raw: Option<&str>) -> Pref {
    match raw {
        Some("light") => Pref::Light,
        Some("dark") => Pref::Dark,
        _ => Pref::System,
    }
}

/// With System, the system's appearance: light when it says light, dark otherwise.
pub fn resolve(pref: Pref, system_light: bool) -> Mode {
    match pref {
        Pref::Light => Mode::Light,
        Pref::Dark => Mode::Dark,
        Pref::System if system_light => Mode::Light,
        Pref::System => Mode::Dark,
    }
}

pub fn system_light(window: &gpui::Window) -> bool {
    matches!(window.appearance(), gpui::WindowAppearance::Light | gpui::WindowAppearance::VibrantLight)
}

pub fn stored_pref() -> Pref {
    // DUVET_THEME overrides the saved pick, for screenshots of either theme.
    if let Ok(v) = std::env::var("DUVET_THEME") {
        return parse_pref(Some(&v));
    }
    parse_pref(crate::storage::Storage::shared().get(THEME_KEY).as_deref())
}

/// Applies the saved pick to the app, against the window's appearance.
pub fn apply(window: &gpui::Window, cx: &mut gpui::App) {
    let mode = resolve(stored_pref(), system_light(window));
    if cx.try_global::<Theme>().map(|t| t.mode) != Some(mode) {
        cx.set_global(Theme::new(mode));
    }
}

pub fn set_pref(pref: Pref, window: &mut gpui::Window, cx: &mut gpui::App) {
    let raw = match pref {
        Pref::System => "system",
        Pref::Light => "light",
        Pref::Dark => "dark",
    };
    crate::storage::Storage::shared().set(THEME_KEY, raw);
    apply(window, cx);
    window.refresh();
}
