//! The faces the app ships (lib/fonts at the pinned commit, converted to TrueType), loaded before the first window.
use std::borrow::Cow;

macro_rules! font {
    ($f:literal) => {
        Cow::Borrowed(include_bytes!(concat!("../assets/fonts/", $f)).as_slice())
    };
}

pub fn load(cx: &gpui::App) {
    let fonts = vec![
        font!("inter-400-latin.ttf"),
        font!("inter-500-latin.ttf"),
        font!("inter-600-latin.ttf"),
        font!("inter-700-latin.ttf"),
        font!("roboto-400-latin.ttf"),
        font!("roboto-500-latin.ttf"),
        font!("roboto-700-latin.ttf"),
        // The browser's synthetic italic of Roboto, which the source ships without one (made by shearing each weight).
        font!("roboto-400-italic-latin.ttf"),
        font!("roboto-500-italic-latin.ttf"),
        font!("roboto-700-italic-latin.ttf"),
        // Twemoji (Twemoji Mozilla, COLR), which follows each face for the emoji in its text. GPUI's Linux text system
        // draws colour glyphs only from a font whose PostScript name is NotoColorEmoji, and drops a family with no `m`:
        // the file is the source's with that name and an empty `m`.
        font!("twemoji.ttf"),
        font!("fira-mono-400-latin.ttf"),
        font!("fira-mono-500-latin.ttf"),
        font!("fira-mono-700-latin.ttf"),
        font!("fraunces-lg.ttf"),
        font!("fraunces-md.ttf"),
        font!("fraunces-sm.ttf"),
        font!("fraunces-wordmark.ttf"),
    ];
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("fonts: {err:#}");
    }
}
