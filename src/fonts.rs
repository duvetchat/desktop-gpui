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
}
