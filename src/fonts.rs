//! The faces the app ships (lib/fonts at the pinned commit, converted to TrueType), loaded before the first window.
use std::borrow::Cow;

macro_rules! font {
    ($f:literal) => {
        Cow::Borrowed(include_bytes!(concat!("../assets/fonts/", $f)).as_slice())
    };
}

/// Inter at its regular weight, the interface's face, which an SVG's text is drawn in too (ui::picture's `svg_frames`).
pub static INTER: &[u8] = include_bytes!("../assets/fonts/inter-400.ttf");

pub fn load(cx: &gpui::App) {
    let fonts = vec![
        // Each weight with every subset the source ships of it, in one file (tools/fonts.py): GPUI's text systems take a
        // face whole, where the browser picks a family's file by its unicode-range.
        Cow::Borrowed(INTER),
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
        // The titles' families also at weight 500, for the titles the source sets at font-medium (#359): GPUI takes the
        // face of a family nearest the weight asked for, and makes none of its own.
        font!("fraunces-lg-500.ttf"),
        font!("fraunces-md-500.ttf"),
        font!("fraunces-sm-500.ttf"),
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

    /// A Windows record of its `name` table, by its ID: 1 the family, 2 the style, 6 the PostScript name.
    fn name(font: &[u8], id: usize) -> Option<String> {
        let be16 = |at: usize| u16::from_be_bytes([font[at], font[at + 1]]) as usize;
        let table = tables(font).into_iter().find(|(t, _)| t == "name")?.1;
        let (count, strings) = (be16(table + 2), table + be16(table + 4));
        (0..count).map(|i| table + 6 + i * 12).find(|r| be16(*r) == 3 && be16(r + 6) == id).map(|r| {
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
            (include_bytes!("../assets/fonts/fraunces-lg-500.ttf").as_slice(), faces::SERIF_LG),
            (include_bytes!("../assets/fonts/fraunces-md-500.ttf").as_slice(), faces::SERIF),
            (include_bytes!("../assets/fonts/fraunces-sm-500.ttf").as_slice(), faces::SERIF_SM),
            (include_bytes!("../assets/fonts/fraunces-wordmark.ttf").as_slice(), faces::WORDMARK),
        ] {
            assert!(!tables(file).iter().any(|(t, _)| t == "STAT"), "{face} has a STAT table");
            assert_eq!(name(file, 1).as_deref(), Some(face));
        }
    }

    /// Its OS/2 weight class, which tells a family's faces apart.
    fn weight(font: &[u8]) -> u16 {
        let os2 = tables(font).into_iter().find(|(t, _)| t == "OS/2").expect("an OS/2 table").1;
        u16::from_be_bytes([font[os2 + 4], font[os2 + 5]])
    }

    /// #359: the source sets some titles in Fraunces at font-medium, weight 500, which the browser draws from the variable
    /// font. GPUI takes the face of a family nearest the weight asked for and makes none of its own, so each title's family
    /// has a regular face and a medium one: the family's name on both, told apart by their weight, each with a PostScript
    /// name of its own, which GPUI's macOS text system keeps a face by.
    #[test]
    fn each_title_family_has_a_regular_and_a_medium_face() {
        use crate::theme::faces;
        for (regular, medium, face) in [
            (include_bytes!("../assets/fonts/fraunces-sm.ttf").as_slice(), include_bytes!("../assets/fonts/fraunces-sm-500.ttf").as_slice(), faces::SERIF_SM),
            (include_bytes!("../assets/fonts/fraunces-md.ttf").as_slice(), include_bytes!("../assets/fonts/fraunces-md-500.ttf").as_slice(), faces::SERIF),
            (include_bytes!("../assets/fonts/fraunces-lg.ttf").as_slice(), include_bytes!("../assets/fonts/fraunces-lg-500.ttf").as_slice(), faces::SERIF_LG),
        ] {
            assert_eq!((name(regular, 1).as_deref(), name(medium, 1).as_deref()), (Some(face), Some(face)));
            assert_eq!((weight(regular), weight(medium)), (400, 500), "{face}");
            assert_eq!((name(regular, 2).as_deref(), name(medium, 2).as_deref()), (Some("Regular"), Some("Medium")), "{face}");
            assert_ne!(name(regular, 6), name(medium, 6), "{face}: one PostScript name for both faces");
        }
    }

    /// Whether it's italic, by OS/2's fsSelection (bit 0), as fontdb reads a face's style.
    fn italic(font: &[u8]) -> bool {
        let os2 = tables(font).into_iter().find(|(t, _)| t == "OS/2").expect("an OS/2 table").1;
        font[os2 + 63] & 1 != 0
    }

    /// #363: GPUI gathers a family's faces by the family fontdb reads from their names (ID 16, else ID 1), and the port
    /// asks only for the families theme::faces names. The source's medium and semibold files were families of their own
    /// («Inter Medium»), so those weights drew at 400 or 700: each family has a face at each weight the source ships.
    #[test]
    fn each_family_has_a_face_at_each_weight_the_source_ships() {
        use crate::theme::faces;
        let files = [
            include_bytes!("../assets/fonts/inter-400.ttf").as_slice(),
            include_bytes!("../assets/fonts/inter-500.ttf").as_slice(),
            include_bytes!("../assets/fonts/inter-600.ttf").as_slice(),
            include_bytes!("../assets/fonts/inter-700.ttf").as_slice(),
            include_bytes!("../assets/fonts/roboto-400.ttf").as_slice(),
            include_bytes!("../assets/fonts/roboto-500.ttf").as_slice(),
            include_bytes!("../assets/fonts/roboto-700.ttf").as_slice(),
            include_bytes!("../assets/fonts/roboto-400-italic.ttf").as_slice(),
            include_bytes!("../assets/fonts/roboto-500-italic.ttf").as_slice(),
            include_bytes!("../assets/fonts/roboto-700-italic.ttf").as_slice(),
            include_bytes!("../assets/fonts/fira-mono-400.ttf").as_slice(),
            include_bytes!("../assets/fonts/fira-mono-500.ttf").as_slice(),
            include_bytes!("../assets/fonts/fira-mono-700.ttf").as_slice(),
        ];
        // A family's faces, by weight and whether they're italic.
        let faces_of = |family: &str| -> Vec<(u16, bool)> {
            let mut got: Vec<(u16, bool)> = files.iter().filter(|f| name(f, 16).or_else(|| name(f, 1)).as_deref() == Some(family)).map(|f| (weight(f), italic(f))).collect();
            got.sort();
            got
        };
        assert_eq!(faces_of(faces::SANS), [(400, false), (500, false), (600, false), (700, false)]);
        assert_eq!(faces_of(faces::CONTENT), [(400, false), (400, true), (500, false), (500, true), (700, false), (700, true)]);
        assert_eq!(faces_of(faces::MONO), [(400, false), (500, false), (700, false)]);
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
    /// #297: Fraunces' cuts too, each made of every subset at its axes.
    #[test]
    fn each_face_has_every_subset_the_source_ships_of_it() {
        // A character of each subset but the latin: latin-ext, cyrillic, cyrillic-ext, greek, greek-ext, vietnamese and
        // symbols; Fira Mono's has no vietnamese, and its symbols2 is box drawing. Fraunces' are latin-ext, vietnamese,
        // cyrillic and symbols, whose cyrillic has no letter (only № and the combining acute): the source draws a title in
        // Cyrillic in its fallback face too.
        let (text, mono, serif) = ("ĀПѢΩἀệ℃", "ĀПѢΩἀ─", "łőệ№≠");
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
            ("fraunces-sm", include_bytes!("../assets/fonts/fraunces-sm.ttf").as_slice(), serif),
            ("fraunces-md", include_bytes!("../assets/fonts/fraunces-md.ttf").as_slice(), serif),
            ("fraunces-lg", include_bytes!("../assets/fonts/fraunces-lg.ttf").as_slice(), serif),
            ("fraunces-sm-500", include_bytes!("../assets/fonts/fraunces-sm-500.ttf").as_slice(), serif),
            ("fraunces-md-500", include_bytes!("../assets/fonts/fraunces-md-500.ttf").as_slice(), serif),
            ("fraunces-lg-500", include_bytes!("../assets/fonts/fraunces-lg-500.ttf").as_slice(), serif),
            ("fraunces-wordmark", include_bytes!("../assets/fonts/fraunces-wordmark.ttf").as_slice(), serif),
        ] {
            assert_ne!(glyph(font, 'a'), 0, "{name} has no latin");
            for c in chars.chars() {
                assert_ne!(glyph(font, c), 0, "{name} has no {c}");
            }
        }
    }

    /// A font's composite glyphs (TrueType's `glyf`): each one's ID, with its components' glyphs and offsets.
    fn composites(font: &[u8]) -> Vec<(usize, Vec<(usize, i32, i32)>)> {
        let be16 = |at: usize| u16::from_be_bytes([font[at], font[at + 1]]) as usize;
        let be32 = |at: usize| u32::from_be_bytes([font[at], font[at + 1], font[at + 2], font[at + 3]]) as usize;
        let table = |tag: &str| tables(font).into_iter().find(|(t, _)| t == tag).expect(tag).1;
        let (head, maxp, loca, glyf) = (table("head"), table("maxp"), table("loca"), table("glyf"));
        let long = be16(head + 50) == 1;
        let offset = |i: usize| if long { be32(loca + i * 4) } else { be16(loca + i * 2) * 2 };
        (0..be16(maxp + 4))
            // An empty glyph has no record, and a composite's count of contours is negative.
            .filter(|&i| offset(i + 1) > offset(i) && (be16(glyf + offset(i)) as i16) < 0)
            .map(|i| {
                let (mut at, mut parts) = (glyf + offset(i) + 10, Vec::new());
                loop {
                    let flags = be16(at);
                    assert_ne!(flags & 0x2, 0, "glyph {i} places a component by its points");
                    let (dx, dy, args) = if flags & 0x1 != 0 {
                        (be16(at + 4) as i16 as i32, be16(at + 6) as i16 as i32, 4)
                    } else {
                        (font[at + 4] as i8 as i32, font[at + 5] as i8 as i32, 2)
                    };
                    parts.push((be16(at + 2), dx, dy));
                    // After the offsets, a scale, an x and a y scale, or a two by two matrix.
                    at += 4 + args + [(0x8, 2), (0x40, 4), (0x80, 8)].iter().find(|(bit, _)| flags & bit != 0).map_or(0, |&(_, n)| n);
                    if flags & 0x20 == 0 {
                        return (i, parts);
                    }
                }
            })
            .collect()
    }

    /// #296: Roboto's slanted cuts shear a composite glyph whole, as the browser skews a glyph as it's drawn: each
    /// component's place moves by a quarter of its height too, so the acute of Á leans over the A's top, and the colon's
    /// upper dot sits to the right of its lower one, where they stood upright when only the components were sheared.
    #[test]
    fn a_slanted_composite_moves_its_parts_with_the_shear() {
        for (upright, italic) in [
            (include_bytes!("../assets/fonts/roboto-400.ttf").as_slice(), include_bytes!("../assets/fonts/roboto-400-italic.ttf").as_slice()),
            (include_bytes!("../assets/fonts/roboto-500.ttf").as_slice(), include_bytes!("../assets/fonts/roboto-500-italic.ttf").as_slice()),
            (include_bytes!("../assets/fonts/roboto-700.ttf").as_slice(), include_bytes!("../assets/fonts/roboto-700-italic.ttf").as_slice()),
        ] {
            let (upright, italic) = (composites(upright), composites(italic));
            assert_eq!(upright.len(), italic.len());
            let mut moved = 0;
            for ((id, parts), slanted) in upright.iter().zip(&italic) {
                // x + y / 4, rounded half up as tools/fonts.py rounds it.
                let sheared = parts.iter().map(|&(glyph, dx, dy)| (glyph, dx + (dy + 2).div_euclid(4), dy)).collect();
                assert_eq!(slanted, &(*id, sheared), "glyph {id}");
                moved += parts.iter().filter(|p| p.2 != 0).count();
            }
            assert!(moved > 1000, "only {moved} components are placed above or below their glyph's origin");
        }
    }
}
