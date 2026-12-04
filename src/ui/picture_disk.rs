//! The bytes of pictures that never change, kept on disk: an attachment, a copy of another host's image and a default
//! sticker by the API's address without its signature, and Twemoji's pictures at their pinned version; a video
//! attachment's file too, up to the 64 MiB a play reads, which its poster (ui::picture::poster) and its play
//! (media::player) read. A picture let go
//! of in memory (ui::picture's UNSEEN_KEPT), or shown again after a restart, is read here instead of downloaded again,
//! as the source's webview reads its HTTP cache. Only the bytes as fetched are kept: nothing decrypted (an encrypted
//! conversation's files are drawn from memory, never through this cache), and nothing decoded.
//!
//! Each file is named by the SHA-256 of its address and starts with the address itself, which a read checks. The folder
//! holds `DISK_MAX` at most, the files read longest ago going first, and signing out empties it.
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

use sha2::{Digest, Sha256};

/// What the folder holds at most; past it, the files read or written longest ago go until it's down to three quarters.
const DISK_MAX: u64 = 256 * 1024 * 1024;

/// A picture larger than this isn't kept (a photo's original, which a message shows shrunk).
const FILE_MAX: usize = 16 * 1024 * 1024;

/// A video's file larger than this isn't kept: the largest a play reads (media::player's `MAX_BYTES`).
const VIDEO_FILE_MAX: usize = 64 * 1024 * 1024;

/// The API's paths whose files never change under their address.
const STEADY: &[&str] = &["/attachments/", "/media/", "/stickers/"];

/// The folder: the system's cache folder, per channel as the data folder is.
fn dir() -> PathBuf {
    let channel = std::env::var("DUVET_CHANNEL").unwrap_or_else(|_| "stable".into());
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("duvet").join(channel).join("pictures")
}

/// Whether a picture's address (as ui::picture::kept_by gives it) is one whose file never changes.
pub fn keeps(address: &str, api: &str) -> bool {
    if address.starts_with(crate::ui::twemoji::TWEMOJI_ASSETS) {
        return true;
    }
    address.strip_prefix(api).is_some_and(|path| STEADY.iter().any(|p| path.starts_with(p)))
}

fn file_of(address: &str) -> PathBuf {
    let digest = Sha256::digest(address.as_bytes());
    dir().join(digest.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

/// What the folder holds, once it's been counted (the first write counts it).
static TOTAL: LazyLock<Mutex<Option<u64>>> = LazyLock::new(|| Mutex::new(None));

/// A file's bytes after the address it starts with: `<length as 4 bytes, little-endian><address><bytes>`.
fn body<'a>(file: &'a [u8], address: &str) -> Option<&'a [u8]> {
    let len = u32::from_le_bytes(file.get(..4)?.try_into().ok()?) as usize;
    let rest = file.get(4..)?;
    (rest.get(..len)? == address.as_bytes()).then(|| &rest[len..])
}

/// A kept picture's bytes, or none. Reading it marks it read now, so it goes last.
pub fn read(address: &str) -> Option<Vec<u8>> {
    let path = file_of(address);
    // Writable too, as Windows marks a file's time only through a handle that may change it.
    let mut file = std::fs::OpenOptions::new().read(true).write(true).open(&path).ok()?;
    let mut all = vec![];
    file.read_to_end(&mut all).ok()?;
    let Some(bytes) = body(&all, address) else {
        // Another address's file under this name, or one cut short: it goes.
        if let Err(e) = std::fs::remove_file(&path) {
            log::warn!("[pictures on disk] {}: {e}", path.display());
        }
        return None;
    };
    if let Err(e) = file.set_modified(SystemTime::now()) {
        log::debug!("[pictures on disk] {e}");
    }
    Some(bytes.to_vec())
}

/// Whether a picture is kept, without reading it.
pub fn has(address: &str) -> bool {
    file_of(address).is_file()
}

/// Keeps a picture's bytes: written beside its place, then moved there whole.
pub fn write(address: &str, bytes: &[u8]) {
    write_up_to(address, bytes, FILE_MAX);
}

/// Keeps a video's file, as `write` keeps a picture's bytes: its poster and its play read it here.
pub fn write_video(address: &str, bytes: &[u8]) {
    write_up_to(address, bytes, VIDEO_FILE_MAX);
}

fn write_up_to(address: &str, bytes: &[u8], max: usize) {
    if bytes.is_empty() || bytes.len() > max {
        return;
    }
    let path = file_of(address);
    if path.is_file() {
        return;
    }
    let d = dir();
    if let Err(e) = std::fs::create_dir_all(&d) {
        log::warn!("[pictures on disk] {}: {e}", d.display());
        return;
    }
    // A name of its own for each write: two loaders can fetch one picture at once (two sizes of it).
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = path.with_extension(format!("{}-{}.part", std::process::id(), WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let wrote = std::fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(&(address.len() as u32).to_le_bytes())?;
        f.write_all(address.as_bytes())?;
        f.write_all(bytes)
    });
    if let Err(e) = wrote.and_then(|_| std::fs::rename(&tmp, &path)) {
        log::warn!("[pictures on disk] {}: {e}", path.display());
        if let Err(e) = std::fs::remove_file(&tmp) {
            log::debug!("[pictures on disk] {}: {e}", tmp.display());
        }
        return;
    }
    let added = (4 + address.len() + bytes.len()) as u64;
    let Ok(mut total) = TOTAL.lock() else { return };
    let now = match *total {
        Some(t) => t + added,
        None => counted(&d),
    };
    *total = Some(if now > DISK_MAX { trimmed(&d, DISK_MAX * 3 / 4) } else { now });
}

/// What the folder's files take.
fn counted(d: &std::path::Path) -> u64 {
    std::fs::read_dir(d).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum()
}

/// The files read or written longest ago deleted until what's left fits in `keep`; what's left.
fn trimmed(d: &std::path::Path, keep: u64) -> u64 {
    let mut files: Vec<(SystemTime, u64, PathBuf)> = std::fs::read_dir(d)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok().filter(|m| m.is_file())?;
            Some((m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort_by_key(|f| f.0);
    for (_, len, path) in files {
        if total <= keep {
            break;
        }
        match std::fs::remove_file(&path) {
            Ok(()) => total -= len,
            Err(e) => log::warn!("[pictures on disk] {}: {e}", path.display()),
        }
    }
    total
}

/// Signing out: every kept picture goes, on a thread of its own.
pub fn clear() {
    if let Ok(mut total) = TOTAL.lock() {
        *total = Some(0);
    }
    std::thread::spawn(|| {
        let d = dir();
        if let Err(e) = std::fs::remove_dir_all(&d) {
            if e.kind() != std::io::ErrorKind::NotFound {
                log::warn!("[pictures on disk] {}: {e}", d.display());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_that_never_change_are_kept() {
        let api = "https://api.duvet.chat";
        assert!(keeps("https://api.duvet.chat/attachments/0193", api));
        assert!(keeps("https://api.duvet.chat/media/0193.png", api));
        assert!(keeps("https://api.duvet.chat/stickers/ghost/wave/dark.webp?v=3", api));
        assert!(keeps(&format!("{}/72x72/1f600.png", crate::ui::twemoji::TWEMOJI_ASSETS), api));
        // A custom emoji's link follows the emoji, which can be deleted; the video proxy and other hosts aren't kept.
        assert!(!keeps("https://api.duvet.chat/emojis/0193", api));
        assert!(!keeps("https://api.duvet.chat/api/proxy/video?url=x", api));
        assert!(!keeps("https://img.example/attachments/0193", api));
    }

    #[test]
    fn a_file_reads_only_as_the_address_it_was_written_for() {
        let mut file = vec![];
        file.extend_from_slice(&3u32.to_le_bytes());
        file.extend_from_slice(b"abc");
        file.extend_from_slice(b"bytes");
        assert_eq!(body(&file, "abc"), Some(&b"bytes"[..]));
        assert_eq!(body(&file, "abd"), None);
        assert_eq!(body(&file[..5], "abc"), None);
        assert_eq!(body(&[], "abc"), None);
    }

    #[test]
    fn the_files_used_longest_ago_go_first() {
        let d = std::env::temp_dir().join(format!("duvet-pictures-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let at = |secs: u64| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000 + secs);
        for (name, secs) in [("old", 1), ("new", 3), ("mid", 2)] {
            let f = std::fs::File::create(d.join(name)).unwrap();
            f.set_len(10).unwrap();
            f.set_modified(at(secs)).unwrap();
        }
        assert_eq!(trimmed(&d, 15), 10);
        assert!(d.join("new").exists() && !d.join("mid").exists() && !d.join("old").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
