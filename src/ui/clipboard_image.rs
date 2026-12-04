//! The pictures a paste brings, as the files a browser's paste event has (ChatInput's handlePaste adds
//! `clipboardData.files` to the draft): GPUI's clipboard images, named `image.<ext>` as Chromium names a pasted picture.
//!
//! Files copied in a file manager come as files too, as a browser's paste gives them: on Windows the clipboard's file
//! list (`CF_HDROP`), which GPUI doesn't read; elsewhere a text of nothing but `file://` URIs (a uri-list), as file
//! managers copy files.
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

/// The files a pasted text names when it's nothing but `file://` URIs, one a line (a uri-list, whose `#` lines are
/// comments; a `copy` or `cut` first line, as GNOME's copied-files format has, is skipped); None for any other text.
pub fn uri_list_paths(text: &str) -> Option<Vec<std::path::PathBuf>> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).peekable();
    if lines.peek().is_some_and(|l| *l == "copy" || *l == "cut") {
        lines.next();
    }
    let mut paths = vec![];
    for line in lines {
        let rest = line.strip_prefix("file://")?;
        // file:///path, or file://localhost/path.
        let path = rest.strip_prefix("localhost").unwrap_or(rest);
        if !path.starts_with('/') {
            return None;
        }
        let decoded = percent_decode(path)?;
        #[cfg(windows)]
        let decoded = decoded.strip_prefix('/').map(|p| p.replace('/', "\\")).unwrap_or(decoded);
        paths.push(std::path::PathBuf::from(decoded));
    }
    (!paths.is_empty()).then_some(paths)
}

/// decodeURIComponent: each `%XX` its byte, the bytes UTF-8; None, where the source's throws, for a `%` without two hex
/// digits after it or bytes that aren't UTF-8.
pub(crate) fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3).filter(|h| h.iter().all(u8::is_ascii_hexdigit))?;
            out.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The files at these paths, read as a draft's files (named by their file names, typed by their extensions); a
/// folder or a file that can't be read is left out.
pub fn read_files(paths: Vec<std::path::PathBuf>) -> Vec<DraftFile> {
    paths
        .into_iter()
        .filter(|p| p.is_file())
        .filter_map(|p| {
            let bytes = std::fs::read(&p).ok()?;
            let name = p.file_name()?.to_string_lossy().to_string();
            Some(DraftFile { content_type: crate::store::messages::content_type_of(&name), name, bytes })
        })
        .collect()
}

/// The clipboard's file list (`CF_HDROP`), which a copy in Explorer puts there.
#[cfg(windows)]
pub fn windows_files() -> Vec<std::path::PathBuf> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStringExt;
    const CF_HDROP: u32 = 15;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(owner: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn GetClipboardData(format: u32) -> *mut c_void;
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn DragQueryFileW(drop: *mut c_void, file: u32, name: *mut u16, len: u32) -> u32;
    }
    // SAFETY: the clipboard is opened, read and closed on this thread; each name is copied out before it's closed.
    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP) == 0 {
            return vec![];
        }
        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if !opened {
            return vec![];
        }
        let drop = GetClipboardData(CF_HDROP);
        let mut paths = vec![];
        if !drop.is_null() {
            let count = DragQueryFileW(drop, u32::MAX, std::ptr::null_mut(), 0);
            for i in 0..count {
                let len = DragQueryFileW(drop, i, std::ptr::null_mut(), 0);
                let mut name = vec![0u16; len as usize + 1];
                let got = DragQueryFileW(drop, i, name.as_mut_ptr(), len + 1);
                name.truncate(got as usize);
                paths.push(std::path::PathBuf::from(std::ffi::OsString::from_wide(&name)));
            }
        }
        CloseClipboard();
        paths
    }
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

    #[test]
    fn a_uri_list_names_files_and_other_text_doesnt() {
        #[cfg(not(windows))]
        {
            let paths = uri_list_paths("file:///home/ana/Pictures/a%20b.png\r\nfile:///tmp/x.txt\r\n").unwrap();
            assert_eq!(paths, vec![std::path::PathBuf::from("/home/ana/Pictures/a b.png"), std::path::PathBuf::from("/tmp/x.txt")]);
            assert_eq!(uri_list_paths("copy\nfile://localhost/tmp/x.txt").unwrap(), vec![std::path::PathBuf::from("/tmp/x.txt")]);
        }
        assert_eq!(uri_list_paths("see file:///tmp/x.txt"), None);
        assert_eq!(uri_list_paths("file:///tmp/x.txt\nand some text"), None);
        assert_eq!(uri_list_paths("/tmp/x.txt"), None);
        assert_eq!(uri_list_paths(""), None);
    }

    #[test]
    fn folders_and_missing_files_are_left_out() {
        let dir = std::env::temp_dir().join(format!("duvet-paste-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("note.txt");
        std::fs::write(&file, b"hi").unwrap();
        let files = read_files(vec![dir.clone(), file.clone(), dir.join("gone.txt")]);
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_dir(&dir).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "note.txt");
        assert_eq!(files[0].bytes, b"hi");
    }
}
