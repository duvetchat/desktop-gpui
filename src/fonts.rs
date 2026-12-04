//! The faces the app ships (lib/fonts at the pinned commit, converted to TrueType), loaded before the first window.
use std::borrow::Cow;

macro_rules! font {
    ($f:literal) => {
        Cow::Borrowed(include_bytes!(concat!("../assets/fonts/", $f)).as_slice())
    };
}

pub fn load(cx: &gpui::App) {
    let fonts = vec![
        // Each weight with every subset the source ships of it, in one file (tools/fonts.py): GPUI's text systems take a
        // face whole, where the browser picks a family's file by its unicode-range.
        font!("inter-400.ttf"),
        font!("inter-500.ttf"),
        font!("inter-600.ttf"),
        font!("inter-700.ttf"),
        font!("roboto-400.ttf"),
        font!("roboto-500.ttf"),
        font!("roboto-700.ttf"),
        // The browser's synthetic italic of Roboto, which the source ships without one (made by shearing each weight).
        font!("roboto-400-italic.ttf"),
        font!("roboto-500-italic.ttf"),
        font!("roboto-700-italic.ttf"),
        // Twemoji (Twemoji Mozilla, COLR), which follows each face for the emoji in its text. GPUI's Linux text system
        // draws colour glyphs only from a font whose PostScript name is NotoColorEmoji, and drops a family with no `m`:
        // the file is the source's with that name and an empty `m`.
        font!("twemoji.ttf"),
        font!("fira-mono-400.ttf"),
        font!("fira-mono-500.ttf"),
        font!("fira-mono-700.ttf"),
        font!("fraunces-lg.ttf"),
        font!("fraunces-md.ttf"),
        font!("fraunces-sm.ttf"),
        font!("fraunces-wordmark.ttf"),
    ];
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("fonts: {err:#}");
    }
}

#[cfg(test)]
mod tests {
    /// A font's tables, by their tags (its table directory).
    fn tables(font: &[u8]) -> Vec<(String, usize)> {
        let be16 = |at: usize| u16::from_be_bytes([font[at], font[at + 1]]) as usize;
        let be32 = |at: usize| u32::from_be_bytes([font[at], font[at + 1], font[at + 2], font[at + 3]]) as usize;
        (0..be16(4)).map(|i| 12 + i * 16).map(|r| (String::from_utf8_lossy(&font[r..r + 4]).into_owned(), be32(r + 8))).collect()
    }

    /// Its `name` table's Windows family name (name ID 1).
    fn family(font: &[u8]) -> Option<String> {
        let be16 = |at: usize| u16::from_be_bytes([font[at], font[at + 1]]) as usize;
        let name = tables(font).into_iter().find(|(t, _)| t == "name")?.1;
        let (count, strings) = (be16(name + 2), name + be16(name + 4));
        (0..count).map(|i| name + 6 + i * 12).find(|r| be16(*r) == 3 && be16(r + 6) == 1).map(|r| {
            let (len, off) = (be16(r + 8), be16(r + 10));
            let units: Vec<u16> = font[strings + off..strings + off + len].chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&units)
        })
    }

    /// GPUI's Windows text system finds a family by DirectWrite's weight-stretch-style family name, which a `STAT` table
    /// (kept from the variable font the Fraunces files were cut from) makes "Fraunces 36 Soft NonWonky": no face was
    /// found, and the titles fell back to Segoe UI (#57). Without it the name is the `name` table's, the faces' own.
    #[test]
    fn fraunces_is_found_by_the_family_the_faces_name() {
        use crate::theme::faces;
        for (file, face) in [
            (include_bytes!("../assets/fonts/fraunces-lg.ttf").as_slice(), faces::SERIF_LG),
            (include_bytes!("../assets/fonts/fraunces-md.ttf").as_slice(), faces::SERIF),
            (include_bytes!("../assets/fonts/fraunces-sm.ttf").as_slice(), faces::SERIF_SM),
            (include_bytes!("../assets/fonts/fraunces-wordmark.ttf").as_slice(), faces::WORDMARK),
        ] {
            assert!(!tables(file).iter().any(|(t, _)| t == "STAT"), "{face} has a STAT table");
            assert_eq!(family(file).as_deref(), Some(face));
        }
    }

    /// The glyph a character maps to in a font's Windows `cmap` subtables (formats 4 and 12), 0 for none.
    fn glyph(font: &[u8], c: char) -> u32 {
        let be16 = |at: usize| u16::from_be_bytes([font[at], font[at + 1]]) as u32;
        let be32 = |at: usize| u32::from_be_bytes([font[at], font[at + 1], font[at + 2], font[at + 3]]);
        let cmap = tables(font).into_iter().find(|(t, _)| t == "cmap").expect("a cmap table").1;
        let c = c as u32;
        for record in (0..be16(cmap + 2) as usize).map(|i| cmap + 4 + i * 8).filter(|r| be16(*r) == 3) {
            let sub = cmap + be32(record + 4) as usize;
            match be16(sub) {
                12 => {
                    for group in (0..be32(sub + 12) as usize).map(|i| sub + 16 + i * 12) {
                        if (be32(group)..=be32(group + 4)).contains(&c) {
                            return be32(group + 8) + c - be32(group);
                        }
                    }
                }
                4 => {
                    let segments = be16(sub + 6) as usize / 2;
                    let (ends, starts) = (sub + 14, sub + 16 + segments * 2);
                    let (deltas, ranges) = (starts + segments * 2, starts + segments * 4);
                    for s in 0..segments {
                        let (start, end) = (be16(starts + s * 2), be16(ends + s * 2));
                        if !(start..=end).contains(&c) {
                            continue;
                        }
                        let (delta, range) = (be16(deltas + s * 2), be16(ranges + s * 2) as usize);
                        let id = if range == 0 { c } else { be16(ranges + s * 2 + range + (c - start) as usize * 2) };
                        return if range != 0 && id == 0 { 0 } else { (id + delta) & 0xFFFF };
                    }
                }
                _ => {}
            }
        }
        0
    }

    /// #288: each face holds every subset the source ships of it (lib/fonts), not the latin alone, so a word in Cyrillic,
    /// Greek or Vietnamese, or a Central European letter, is drawn in the face rather than in the system's fallback.
    #[test]
    fn each_face_has_every_subset_the_source_ships_of_it() {
        // A character of each subset but the latin: latin-ext, cyrillic, cyrillic-ext, greek, greek-ext, vietnamese and
        // symbols; Fira Mono's has no vietnamese, and its symbols2 is box drawing.
        let (text, mono) = ("ĀПѢΩἀệ℃", "ĀПѢΩἀ─");
        for (name, font, chars) in [
            ("inter-400", include_bytes!("../assets/fonts/inter-400.ttf").as_slice(), text),
            ("inter-500", include_bytes!("../assets/fonts/inter-500.ttf").as_slice(), text),
            ("inter-600", include_bytes!("../assets/fonts/inter-600.ttf").as_slice(), text),
            ("inter-700", include_bytes!("../assets/fonts/inter-700.ttf").as_slice(), text),
            ("roboto-400", include_bytes!("../assets/fonts/roboto-400.ttf").as_slice(), text),
            ("roboto-500", include_bytes!("../assets/fonts/roboto-500.ttf").as_slice(), text),
            ("roboto-700", include_bytes!("../assets/fonts/roboto-700.ttf").as_slice(), text),
            ("roboto-400-italic", include_bytes!("../assets/fonts/roboto-400-italic.ttf").as_slice(), text),
            ("roboto-500-italic", include_bytes!("../assets/fonts/roboto-500-italic.ttf").as_slice(), text),
            ("roboto-700-italic", include_bytes!("../assets/fonts/roboto-700-italic.ttf").as_slice(), text),
            ("fira-mono-400", include_bytes!("../assets/fonts/fira-mono-400.ttf").as_slice(), mono),
            ("fira-mono-500", include_bytes!("../assets/fonts/fira-mono-500.ttf").as_slice(), mono),
            ("fira-mono-700", include_bytes!("../assets/fonts/fira-mono-700.ttf").as_slice(), mono),
        ] {
            assert_ne!(glyph(font, 'a'), 0, "{name} has no latin");
            for c in chars.chars() {
                assert_ne!(glyph(font, c), 0, "{name} has no {c}");
            }
        }
    }
}
