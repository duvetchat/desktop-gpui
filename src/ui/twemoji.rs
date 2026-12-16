//! lib/emoji.ts: Unicode emojis drawn as Twemoji's pictures from its CDN, as the source swaps every emoji for an
//! `<img>` (its 72×72 PNG, or its SVG for a large one). A picture that doesn't load shows the emoji in the Twemoji font,
//! as before. What counts as an emoji follows EMOJI_REGEX: a keycap, a flag's two letters, an emoji presented as one
//! (or any emoji with U+FE0F), a skin tone on its base, and ZWJ sequences of those, each a grapheme cluster.
use std::collections::HashSet;
use std::ops::Range;
use std::sync::{LazyLock, Mutex};

use gpui::{AnyElement, App, Bounds, IntoElement, ObjectFit, ParentElement, Pixels, Styled, StyledImage, Window, div, px};
use unicode_properties::{EmojiStatus, UnicodeEmoji};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::faces;

pub(crate) const TWEMOJI_ASSETS: &str = "https://cdn.jsdelivr.net/gh/jdecked/twemoji@16.0.1/assets";

fn presented(c: char) -> bool {
    matches!(c.emoji_status(), EmojiStatus::EmojiPresentation | EmojiStatus::EmojiPresentationAndModifierBase | EmojiStatus::EmojiPresentationAndEmojiComponent | EmojiStatus::EmojiPresentationAndModifierAndEmojiComponent)
}

fn modifier_base(c: char) -> bool {
    matches!(c.emoji_status(), EmojiStatus::EmojiModifierBase | EmojiStatus::EmojiPresentationAndModifierBase)
}

fn emoji(c: char) -> bool {
    !matches!(c.emoji_status(), EmojiStatus::NonEmoji | EmojiStatus::NonEmojiButEmojiComponent)
}

/// Whether a grapheme cluster is an emoji, as EMOJI_REGEX matches one.
pub fn is_emoji(g: &str) -> bool {
    let mut chars = g.chars();
    let Some(first) = chars.next() else { return false };
    let second = chars.next();
    if g.contains('\u{20E3}') && (first.is_ascii_digit() || first == '#' || first == '*') {
        return true;
    }
    let skin = |c: Option<char>| c.is_some_and(|c| ('\u{1F3FB}'..='\u{1F3FF}').contains(&c));
    presented(first) || (emoji(first) && second == Some('\u{FE0F}')) || (modifier_base(first) && skin(second))
}

/// A text cut into emojis, one grapheme each, and the text between them: (range, is emoji).
pub fn emoji_graphemes(text: &str) -> Vec<(Range<usize>, bool)> {
    let mut out: Vec<(Range<usize>, bool)> = vec![];
    for (i, g) in text.grapheme_indices(true) {
        let e = is_emoji(g);
        match out.last_mut() {
            Some((r, false)) if !e => r.end = i + g.len(),
            _ => out.push((i..i + g.len(), e)),
        }
    }
    out
}

/// toTwemojiUrl: the emoji's lowercase code points joined by "-", without U+FE0F unless it's a ZWJ sequence; its 72 px
/// PNG, or its SVG when large.
pub fn twemoji_url(emoji: &str, large: bool) -> String {
    let name = if emoji == "\u{1F441}\u{FE0F}\u{200D}\u{1F5E8}\u{FE0F}" {
        "1f441-200d-1f5e8".to_string()
    } else {
        let zwj = emoji.contains('\u{200D}');
        emoji.chars().filter(|c| zwj || *c != '\u{FE0F}').map(|c| format!("{:x}", c as u32)).collect::<Vec<_>>().join("-")
    };
    if large { format!("{TWEMOJI_ASSETS}/svg/{name}.svg") } else { format!("{TWEMOJI_ASSETS}/72x72/{name}.png") }
}

/// The room an emoji's picture takes in a line of text, in Roboto's widths (faces::CONTENT): an em space and a caret,
/// 1.44 em, about the source's `.emoji-img` with its margins (1.415 em). Its run is transparent, as the picture goes over
/// it. A line breaks before it and never inside it: GPUI takes the caret for a character of a word, so it stays with
/// the space, where a second space began a line of its own (#511).
pub const ROOM: &str = "\u{2003}^";

/// The picture's side, in ems: `.emoji-img`'s.
pub const SIDE: f32 = 1.375;

/// Where an emoji's picture goes, from where its layout puts the two ends of its room: at the room's start, which for the
/// first emoji of a wrapped line is the line's own (`left`). There, the place of the room's first index is the end of
/// the line before, as a caret's (#511).
pub fn drawn_at(start: gpui::Point<Pixels>, end: gpui::Point<Pixels>, left: Pixels) -> gpui::Point<Pixels> {
    if end.y > start.y { gpui::point(left, end.y) } else { start }
}

/// The pictures that didn't load, by URL: their emojis show in the font.
static FAILED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

pub fn failed(url: &str) -> bool {
    FAILED.lock().map(|f| f.contains(url)).unwrap_or(false)
}

/// An emoji as a `size` px picture, the font's glyph while it loads or when it doesn't.
pub fn emoji_element(text: &str, size: f32) -> AnyElement {
    let url = twemoji_url(text, size > 36.);
    let glyph = move |t: String| div().size(px(size)).flex_none().flex().items_center().justify_center().font_family(faces::EMOJI).text_size(px(size * 0.9)).line_height(px(size)).child(t);
    if failed(&url) {
        return glyph(text.to_string()).into_any_element();
    }
    let (loading, fallback) = (text.to_string(), text.to_string());
    crate::ui::picture::picture(url, size, size, ObjectFit::Contain)
        .size(px(size))
        .flex_none()
        .with_loading(move || glyph(loading.clone()).into_any_element())
        .with_fallback(move || glyph(fallback.clone()).into_any_element())
        .into_any_element()
}

/// Paints a picture in `bounds` (contained, an animated one's frames in turn); false while it loads. One that fails is
/// marked, and the window draws again (the text then shows its glyph).
pub fn paint_picture(url: &str, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> bool {
    let scale = window.scale_factor();
    let side = f32::from(bounds.size.width.max(bounds.size.height));
    let source = crate::ui::picture::Sized { src: url.to_string().into(), width: (side * scale).ceil() as u32, height: (side * scale).ceil() as u32, fit: crate::ui::picture::Fit::Contain };
    let out = window.use_asset::<crate::ui::picture::PictureLoader>(&source, cx);
    crate::ui::picture::note_drawn::<crate::ui::picture::PictureLoader>(window, &source, &out, cx);
    match out {
        Some(Ok(frames)) => {
            let image = frames.now(window, cx);
            let d = image.size(0);
            let (w, h) = (d.width.0 as f32, d.height.0 as f32);
            let (bw, bh) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let k = (bw / w.max(1.)).min(bh / h.max(1.));
            let (dw, dh) = (w * k, h * k);
            let origin = gpui::point(bounds.origin.x + px((bw - dw) / 2.), bounds.origin.y + px((bh - dh) / 2.));
            if let Err(e) = window.paint_image(Bounds::new(origin, gpui::size(px(dw), px(dh))), gpui::Corners::default(), image, 0, false) {
                log::warn!("[twemoji] A picture wasn't drawn: {e}");
            }
            true
        }
        Some(Err(_)) => {
            if let Ok(mut f) = FAILED.lock() {
                f.insert(url.to_string());
            }
            window.refresh();
            false
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emojis_are_told_apart_as_emoji_regex_does() {
        for e in ["😀", "❤️", "👍🏽", "🇫🇷", "1️⃣", "❤️‍🔥", "👩‍💻", "☝🏽", "✅"] {
            assert!(is_emoji(e), "{e}");
        }
        // Text-default symbols without U+FE0F, digits and letters aren't.
        for t in ["✓", "©", "1", "a", "™", "❤"] {
            assert!(!is_emoji(t), "{t}");
        }
    }

    // #511: the first emoji of a wrapped line was drawn at the end of the line before, and its room could be cut in two.
    #[test]
    fn a_lines_first_emoji_is_drawn_at_its_start_and_its_room_is_never_cut() {
        let at = |x: f32, y: f32| gpui::point(px(x), px(y));
        assert_eq!(drawn_at(at(40., 23.), at(63., 23.), px(8.)), at(40., 23.));
        assert_eq!(drawn_at(at(520., 23.), at(23., 46.), px(8.)), at(8., 46.));
        // GPUI breaks a line before whatever is no character of a word: the room's space, not its caret.
        assert_eq!(ROOM, "\u{2003}^");
        let wrapper = include_str!("../../vendor/gpui/src/text_system/line_wrapper.rs");
        let words = &wrapper[wrapper.find("fn is_word_char(").unwrap()..wrapper.find("fn width_for_char(").unwrap()];
        assert!(words.contains("'^'") && !words.contains("2003"));
    }

    #[test]
    fn a_text_is_cut_at_each_emoji() {
        let text = "hi 👍🏽🎉 ✓";
        let cut: Vec<(&str, bool)> = emoji_graphemes(text).into_iter().map(|(r, e)| (&text[r], e)).collect();
        assert_eq!(cut, vec![("hi ", false), ("👍🏽", true), ("🎉", true), (" ✓", false)]);
    }

    #[test]
    fn urls_follow_twemojis_file_names() {
        assert_eq!(twemoji_url("😀", false), format!("{TWEMOJI_ASSETS}/72x72/1f600.png"));
        assert_eq!(twemoji_url("❤️", false), format!("{TWEMOJI_ASSETS}/72x72/2764.png"));
        assert_eq!(twemoji_url("❤️‍🔥", true), format!("{TWEMOJI_ASSETS}/svg/2764-fe0f-200d-1f525.svg"));
        assert_eq!(twemoji_url("👁️‍🗨️", false), format!("{TWEMOJI_ASSETS}/72x72/1f441-200d-1f5e8.png"));
        assert_eq!(twemoji_url("🇫🇷", false), format!("{TWEMOJI_ASSETS}/72x72/1f1eb-1f1f7.png"));
    }
}
