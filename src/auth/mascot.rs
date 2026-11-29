//! AuthMascot.svelte: the Duvet ghost saying hello, its eyes following the field typed in, shut on a password and one
//! open while it shows. Drawn as the source's SVG with each theme's fills, rasterised by GPUI.
use gpui::{IntoElement, Pixels, Styled};

use crate::auth_form::Mood;
use crate::theme::Mode;

pub const GHOST_BODY: &str = "M24 50 C24 35.6 35.6 24 50 24 C64.4 24 76 35.6 76 50 V74 Q69.5 84 63 74 Q56.5 84 50 74 Q43.5 84 37 74 Q33 80 25 86 Q24 78 24 68 Z";
const SPARKLE: &str = "M0 -5 L1.4 -1.4 L5 0 L1.4 1.4 L0 5 L-1.4 1.4 L-5 0 L-1.4 -1.4 Z";

pub fn svg(mood: Mood, look: f32, mode: Mode) -> String {
    let light = mode == Mode::Light;
    let pick = |dark: &str, lit: &str| if light { lit.to_string() } else { dark.to_string() };
    let shade = pick("#262633", "#c9d4ff");
    let face = pick("#f7f6f3", "#ffffff");
    let shift = if mood == Mood::Awake { look.clamp(-1.0, 1.0) * 2.6 } else { 0.0 };
    let shut = 0.14;
    let right = if mood == Mood::Shy { shut } else { 1.0 };
    let left = if mood == Mood::Awake { 1.0 } else { shut };
    // An eye scales about its own centre, as `transform-box: fill-box` does.
    let eye = |cx: f32, sy: f32| {
        format!(
            r##"<ellipse cx="{cx}" cy="50" rx="4.4" ry="6" fill="#7a6ad8" transform="translate(0 50) scale(1 {sy}) translate(0 -50)"/>"##
        )
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="120" viewBox="0 0 120 120">
<defs><clipPath id="b"><path d="{GHOST_BODY}"/></clipPath></defs>
<path d="{SPARKLE}" fill="{s1}" transform="translate(22 24)"/>
<path d="{SPARKLE}" fill="{s2}" transform="translate(100 88) scale(0.7)"/>
<ellipse cx="62" cy="104" rx="20" ry="3" fill="{floor}"/>
<g transform="translate(15 8) scale(0.9)">
<path d="M77.5 60 C83.5 58 88.5 51 90.5 45 C91.5 41 87.5 39.5 86.0 42.5 C84.0 47 80.5 51 75.5 53 Z" fill="{shade}" transform="translate(0 4)"/>
<path d="{GHOST_BODY}" fill="{shade}" transform="translate(3.5 4)"/>
<path d="{GHOST_BODY}" fill="{rim}"/>
<g clip-path="url(#b)"><path d="{GHOST_BODY}" fill="{face}" transform="translate(-3.2 -2.6)"/></g>
<path d="M74 60 C80 58 85 51 87 45 C88 41 84 39.5 82.5 42.5 C80.5 47 77 51 72 53 Z" fill="{face}"/>
<g transform="translate({shift} 0)">{e1}{e2}</g>
</g></svg>"##,
        s1 = pick("#2a3050", "#b9c6ff"),
        s2 = pick("#3d3266", "#c9b8f5"),
        floor = pick("#1a1a22", "#d5deff"),
        rim = pick("#c9cbe0", "#dcd6ff"),
        e1 = eye(42.0, left),
        e2 = eye(59.0, right),
    )
}

pub fn mascot(mood: Mood, look: f32, mode: Mode, size: Pixels) -> impl IntoElement {
    crate::ui::svg_image::svg_image(&svg(mood, look, mode)).size(size)
}
