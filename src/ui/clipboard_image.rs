//! The pictures a paste brings, as the files a browser's paste event has (ChatInput's handlePaste adds
//! `clipboardData.files` to the draft): GPUI's clipboard images, named `image.<ext>` as Chromium names a pasted picture.
//!
//! On Windows, GPUI 0.2.2 reads only the registered PNG, GIF, JFIF and SVG formats, and hands back the first one it
//! finds; a Print Screen or a Snipping Tool shot often puts nothing but a bitmap (`CF_DIB`), which it doesn't read, so
//! that one is read here and made a PNG.
use gpui::{ClipboardEntry, ClipboardItem, ImageFormat};

use crate::store::messages::DraftFile;

/// The extension and type a pasted picture of this format gets.
fn named(format: ImageFormat) -> (&'static str, &'static str) {
    match format {
        ImageFormat::Png => ("png", "image/png"),
        ImageFormat::Jpeg => ("jpeg", "image/jpeg"),
        ImageFormat::Webp => ("webp", "image/webp"),
        ImageFormat::Gif => ("gif", "image/gif"),
        ImageFormat::Svg => ("svg", "image/svg+xml"),
        ImageFormat::Bmp => ("bmp", "image/bmp"),
        ImageFormat::Tiff => ("tiff", "image/tiff"),
    }
}

/// The clipboard item's pictures, as files.
pub fn pasted_images(item: &ClipboardItem) -> Vec<DraftFile> {
    item.entries()
        .iter()
        .filter_map(|e| match e {
            ClipboardEntry::Image(img) if !img.bytes.is_empty() => {
                let (ext, content_type) = named(img.format);
                Some(DraftFile { name: format!("image.{ext}"), content_type: content_type.into(), bytes: img.bytes.clone() })
            }
            _ => None,
        })
        .collect()
}

/// A device-independent bitmap (`CF_DIB`: its header, colour table and pixels, without a file header) as a PNG. A
/// 32-bit bitmap whose alpha is all zero, as screenshots' often is, is drawn opaque.
pub fn dib_to_png(dib: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |at: usize| dib.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let u16_at = |at: usize| dib.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let header = u32_at(0)? as usize;
    if header < 40 || dib.len() < header {
        return None;
    }
    let bits = u16_at(14)? as u32;
    let compression = u32_at(16)?;
    let colors_used = u32_at(32)?;
    // Masks follow a 40-byte header for BI_BITFIELDS (3) and BI_ALPHABITFIELDS (6); a larger header holds them.
    let masks = match (header, compression) {
        (40, 3) => 12,
        (40, 6) => 16,
        _ => 0,
    };
    let palette = if bits <= 8 { (if colors_used == 0 { 1u32 << bits } else { colors_used }) as usize * 4 } else { 0 };
    let offset = 14 + header + masks + palette;
    let mut bmp = Vec::with_capacity(14 + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&((14 + dib.len()) as u32).to_le_bytes());
    bmp.extend_from_slice(&[0, 0, 0, 0]);
    bmp.extend_from_slice(&(offset as u32).to_le_bytes());
    bmp.extend_from_slice(dib);
    let mut picture = image::load_from_memory_with_format(&bmp, image::ImageFormat::Bmp).ok()?.into_rgba8();
    if bits == 32 && picture.pixels().all(|p| p.0[3] == 0) {
        picture.pixels_mut().for_each(|p| p.0[3] = 255);
    }
    let mut png = Vec::new();
    picture.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    Some(png)
}

/// Windows' clipboard bitmap, as a PNG file, when there is one.
#[cfg(windows)]
pub fn windows_bitmap() -> Option<DraftFile> {
    use std::ffi::c_void;
    const CF_DIB: u32 = 8;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(owner: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn GetClipboardData(format: u32) -> *mut c_void;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalLock(mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(mem: *mut c_void) -> i32;
        fn GlobalSize(mem: *mut c_void) -> usize;
    }
    // SAFETY: the clipboard is opened, read and closed on this thread; the locked block is copied before it's unlocked.
    let dib = unsafe {
        if IsClipboardFormatAvailable(CF_DIB) == 0 {
            return None;
        }
        // Another program can hold the clipboard a moment.
        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if !opened {
            return None;
        }
        let handle = GetClipboardData(CF_DIB);
        let bytes = if handle.is_null() {
            None
        } else {
            let at = GlobalLock(handle);
            let out = (!at.is_null()).then(|| std::slice::from_raw_parts(at as *const u8, GlobalSize(handle)).to_vec());
            if !at.is_null() {
                GlobalUnlock(handle);
            }
            out
        };
        CloseClipboard();
        bytes?
    };
    let png = dib_to_png(&dib)?;
    Some(DraftFile { name: "image.png".into(), content_type: "image/png".into(), bytes: png })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2×1 bottom-up 24-bit DIB: a red pixel, then a blue one, each row padded to 4 bytes.
    fn dib24() -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(&40u32.to_le_bytes());
        d.extend_from_slice(&2i32.to_le_bytes());
        d.extend_from_slice(&1i32.to_le_bytes());
        d.extend_from_slice(&1u16.to_le_bytes());
        d.extend_from_slice(&24u16.to_le_bytes());
        d.extend_from_slice(&[0; 24]);
        d.extend_from_slice(&[0, 0, 255, 255, 0, 0, 0, 0]);
        d
    }

    #[test]
    fn a_bitmap_becomes_a_png_of_its_pixels() {
        let png = dib_to_png(&dib24()).unwrap();
        let img = image::load_from_memory(&png).unwrap().into_rgba8();
        assert_eq!(img.dimensions(), (2, 1));
        assert_eq!(img.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(1, 0).0, [0, 0, 255, 255]);
    }

    #[test]
    fn a_32_bit_bitmap_without_alpha_is_opaque() {
        let mut d = Vec::new();
        d.extend_from_slice(&40u32.to_le_bytes());
        d.extend_from_slice(&1i32.to_le_bytes());
        d.extend_from_slice(&1i32.to_le_bytes());
        d.extend_from_slice(&1u16.to_le_bytes());
        d.extend_from_slice(&32u16.to_le_bytes());
        d.extend_from_slice(&[0; 24]);
        d.extend_from_slice(&[0, 255, 0, 0]);
        let img = image::load_from_memory(&dib_to_png(&d).unwrap()).unwrap().into_rgba8();
        assert_eq!(img.get_pixel(0, 0).0, [0, 255, 0, 255]);
    }

    #[test]
    fn what_isnt_a_bitmap_gives_nothing() {
        assert!(dib_to_png(&[]).is_none());
        assert!(dib_to_png(&[1, 2, 3, 4, 5]).is_none());
    }

    #[test]
    fn pictures_are_named_as_chromium_names_a_pasted_one() {
        assert_eq!(named(ImageFormat::Png), ("png", "image/png"));
        assert_eq!(named(ImageFormat::Jpeg), ("jpeg", "image/jpeg"));
    }
}
