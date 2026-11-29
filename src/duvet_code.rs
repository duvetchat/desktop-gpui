//! lib/duvet-code.ts: a person's Duvet code, the QR a friend scans with Duvet on their phone to find them. It holds
//! the user ID in upper case (alphanumeric mode: version 4 at error correction H, 33 modules a side). Each dark module
//! is a square dot a little smaller than its module; the finder patterns are eyes with soft corners in violet; the
//! centre nine modules by nine are cleared for the avatar. Lengths are in modules, with a quiet zone of three.
use qrcode::{EcLevel, Version};

pub const VERSION: i16 = 4;
pub const MODULES: usize = 17 + 4 * VERSION as usize;
pub const QUIET: usize = 3;
pub const SIDE: usize = MODULES + 2 * QUIET;
pub const DOT: f64 = 0.84;
pub const CLEARING: usize = 9;
pub const AVATAR: f64 = 3.63;
pub const TILE_RADIUS: f64 = 1.32;
const FINDER: usize = 7;
const EYE: f64 = 1.32;
const EYE_INSIDE: f64 = 0.66;
pub const INK: &str = "#15172b";
pub const EYE_INK: &str = "#5048b0";

pub fn code_text(id: &str) -> String {
    id.to_uppercase()
}

pub fn in_finder(row: usize, col: usize) -> bool {
    let far = MODULES - FINDER;
    (row < FINDER && col < FINDER) || (row < FINDER && col >= far) || (row >= far && col < FINDER)
}

pub fn in_clearing(row: usize, col: usize) -> bool {
    let centre = (MODULES as f64 - 1.) / 2.;
    let reach = (CLEARING as f64 - 1.) / 2.;
    (row as f64 - centre).abs() <= reach && (col as f64 - centre).abs() <= reach
}

/// The dark modules of the user's code, row by row, as qrcode-generator makes them: one alphanumeric segment, and the
/// mask its own penalty picks (`lost_point`, on the matrix with its format modules left light, as its test pass draws
/// it), so the code reads the same dots as the source's. None when the ID doesn't fit version 4.
pub fn modules(id: &str) -> Option<Vec<Vec<bool>>> {
    use qrcode::bits::Bits;
    use qrcode::canvas::{Canvas, MaskPattern};
    let version = Version::Normal(VERSION);
    let mut bits = Bits::new(version);
    bits.push_alphanumeric_data(code_text(id).as_bytes()).ok()?;
    bits.push_terminator(EcLevel::H).ok()?;
    let (data, ec) = qrcode::ec::construct_codewords(&bits.into_bytes(), version, EcLevel::H).ok()?;
    let mut canvas = Canvas::new(version, EcLevel::H);
    canvas.draw_all_functional_patterns();
    canvas.draw_data(&data, &ec);
    let masks = [
        MaskPattern::Checkerboard,
        MaskPattern::HorizontalLines,
        MaskPattern::VerticalLines,
        MaskPattern::DiagonalLines,
        MaskPattern::LargeCheckerboard,
        MaskPattern::Fields,
        MaskPattern::Diamonds,
        MaskPattern::Meadow,
    ];
    let rows = |c: &Canvas| -> Vec<Vec<bool>> { c.to_bools().chunks(MODULES).map(|r| r.to_vec()).collect() };
    let mut best: Option<(f64, MaskPattern)> = None;
    for mask in masks {
        let mut tested = canvas.clone();
        tested.apply_mask(mask);
        let mut m = rows(&tested);
        blank_format(&mut m);
        let lost = lost_point(&m);
        if best.is_none_or(|(b, _)| lost < b) {
            best = Some((lost, mask));
        }
    }
    canvas.apply_mask(best?.1);
    Some(rows(&canvas))
}

/// qrcode-generator's test pass leaves the format information and the dark module light.
fn blank_format(m: &mut [Vec<bool>]) {
    let n = MODULES;
    for i in 0..15 {
        let v = if i < 6 { i } else if i < 8 { i + 1 } else { n - 15 + i };
        m[v][8] = false;
        let h = if i < 8 { n - i - 1 } else if i < 9 { 15 - i } else { 15 - i - 1 };
        m[8][h] = false;
    }
    m[n - 8][8] = false;
}

/// QRUtil.getLostPoint (qrcode-generator): its penalty, which isn't the standard's.
fn lost_point(m: &[Vec<bool>]) -> f64 {
    let n = m.len();
    let dark = |r: usize, c: usize| m[r][c];
    let mut lost = 0.0;
    for row in 0..n {
        for col in 0..n {
            let d = dark(row, col);
            let mut same = 0;
            for dr in -1i32..=1 {
                for dc in -1i32..=1 {
                    if dr == 0 && dc == 0 {
                        continue;
                    }
                    let (r, c) = (row as i32 + dr, col as i32 + dc);
                    if r < 0 || c < 0 || r >= n as i32 || c >= n as i32 {
                        continue;
                    }
                    if dark(r as usize, c as usize) == d {
                        same += 1;
                    }
                }
            }
            if same > 5 {
                lost += (3 + same - 5) as f64;
            }
        }
    }
    for row in 0..n - 1 {
        for col in 0..n - 1 {
            let count = [dark(row, col), dark(row + 1, col), dark(row, col + 1), dark(row + 1, col + 1)].iter().filter(|d| **d).count();
            if count == 0 || count == 4 {
                lost += 3.0;
            }
        }
    }
    let pattern = |get: &dyn Fn(usize) -> bool| get(0) && !get(1) && get(2) && get(3) && get(4) && !get(5) && get(6);
    for row in 0..n {
        for col in 0..n - 6 {
            if pattern(&|k| dark(row, col + k)) {
                lost += 40.0;
            }
        }
    }
    for col in 0..n {
        for row in 0..n - 6 {
            if pattern(&|k| dark(row + k, col)) {
                lost += 40.0;
            }
        }
    }
    let dark_count = m.iter().flatten().filter(|d| **d).count() as f64;
    let ratio = (100.0 * dark_count / n as f64 / n as f64 - 50.0).abs() / 5.0;
    lost + ratio * 10.0
}

fn n(v: f64) -> String {
    let r = (v * 1000.).round() / 1000.;
    if r.fract() == 0. { format!("{}", r as i64) } else { format!("{r}") }
}

fn square(x: f64, y: f64, side: f64, r: f64, clockwise: bool) -> String {
    let arc = |tx: f64, ty: f64| format!("A{} {} 0 0 {} {} {}", n(r), n(r), if clockwise { 1 } else { 0 }, n(tx), n(ty));
    let (right, bottom) = (x + side, y + side);
    if !clockwise {
        return format!(
            "M{} {}{}V{}{}H{}{}V{}{}Z",
            n(x + r),
            n(y),
            arc(x, y + r),
            n(bottom - r),
            arc(x + r, bottom),
            n(right - r),
            arc(right, bottom - r),
            n(y + r),
            arc(right - r, y)
        );
    }
    format!(
        "M{} {}H{}{}V{}{}H{}{}V{}{}Z",
        n(x + r),
        n(y),
        n(right - r),
        arc(right, y + r),
        n(bottom - r),
        arc(right - r, bottom),
        n(x + r),
        arc(x, bottom - r),
        n(y + r),
        arc(x + r, y)
    )
}

/// The code as an SVG of SIDE modules a side: its dots in ink, its eyes in violet, on a transparent ground.
pub fn svg(id: &str) -> String {
    let mut dots = String::new();
    if let Some(m) = modules(id) {
        let inset = QUIET as f64 + (1. - DOT) / 2.;
        for (row, line) in m.iter().enumerate() {
            for (col, dark) in line.iter().enumerate() {
                if *dark && !in_finder(row, col) && !in_clearing(row, col) {
                    dots += &format!("M{} {}h{DOT}v{DOT}h-{DOT}z", n(col as f64 + inset), n(row as f64 + inset));
                }
            }
        }
    }
    let mut eyes = String::new();
    for (row, col) in [(0, 0), (0, MODULES - FINDER), (MODULES - FINDER, 0)] {
        let (x, y) = ((col + QUIET) as f64, (row + QUIET) as f64);
        eyes += &square(x, y, FINDER as f64, EYE, true);
        eyes += &square(x + 1., y + 1., FINDER as f64 - 2., EYE_INSIDE, false);
        eyes += &square(x + 2., y + 2., FINDER as f64 - 4., EYE_INSIDE, true);
    }
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {SIDE} {SIDE}" width="{w}" height="{w}"><path d="{dots}" fill="{INK}"/><path d="{eyes}" fill="{EYE_INK}"/></svg>"#,
        w = SIDE * 5
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_uuid_fits_version_4_h() {
        let m = modules("0198c2f4-8a1b-7c3d-9e4f-123456789abc").expect("fits");
        assert_eq!(m.len(), MODULES);
        assert!(m[0][0] && m[0][6] && m[6][0]);
    }

    #[test]
    fn the_clearing_is_nine_modules() {
        let c = (MODULES - 1) / 2;
        assert!(in_clearing(c - 4, c + 4));
        assert!(!in_clearing(c - 5, c));
    }
}
