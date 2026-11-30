//! activity-images.ts and lib/activity-thumbnail.ts: the images an IPC app names by URL, sent inline instead. The
//! gateway keeps an activity's images only as small data URIs (gateway#134), so an image by URL is fetched here, on the
//! user's own computer, where only the host the user's own app picked learns the user's IP, then made a square,
//! centre-cropped thumbnail: a JPEG of 80 px down to 48 for an opaque image, a PNG of 48 px down to 24 for one with
//! transparency, 8 KiB at most as a data URI. One that can't be made is left out of its activity, never sent as its
//! URL. Images are kept by URL (64, the most recently used), a failed one tried again 2 minutes later, two made at once.
use std::collections::VecDeque;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::Value;

use super::MAX_IMAGE_BYTES;

/// MAX_SOURCE_BYTES: the most an image's file may have, counted as it's read.
pub const MAX_SOURCE_BYTES: u64 = 4 << 20;
/// MAX_DECODED_SIDE: an image whose header says more a side isn't decoded.
const MAX_SIDE: u32 = 4096;
const FETCH_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_REDIRECTS: usize = 3;
const KEPT: usize = 64;
pub const RETRY_FAILED: Duration = Duration::from_secs(120);
const MAKING_AT_ONCE: usize = 2;

#[derive(Default)]
struct Cache {
    kept: VecDeque<(String, String)>,
    failed: VecDeque<(String, Instant)>,
    running: usize,
}

fn cache() -> &'static (Mutex<Cache>, Condvar) {
    static C: OnceLock<(Mutex<Cache>, Condvar)> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// A URL's inline image once made (`Some(Some)`), `Some(None)` while one that couldn't be waits to be tried again,
/// `None` to make.
pub fn known(url: &str) -> Option<Option<String>> {
    let mut c = cache().0.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(at) = c.kept.iter().position(|(u, _)| u == url) {
        // The most recently used goes last, so it's the last to go.
        let item = c.kept.remove(at)?;
        let image = item.1.clone();
        c.kept.push_back(item);
        return Some(Some(image));
    }
    c.failed.iter().find(|(u, _)| u == url).filter(|(_, at)| at.elapsed() < RETRY_FAILED).map(|_| None)
}

/// Makes a URL's inline image, unless `stop` is set first: none when it isn't made. Waits for one of the places.
pub fn inline(url: &str, stop: &AtomicBool) -> Option<String> {
    if let Some(k) = known(url) {
        return k;
    }
    let (lock, ready) = cache();
    {
        let mut c = lock.lock().unwrap_or_else(|e| e.into_inner());
        while c.running >= MAKING_AT_ONCE {
            if stop.load(Ordering::SeqCst) {
                return None;
            }
            c = ready.wait_timeout(c, Duration::from_millis(100)).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
        }
        c.running += 1;
    }
    let made = if stop.load(Ordering::SeqCst) { None } else { known(url).map(Some).unwrap_or_else(|| make(url, stop)) };
    {
        let mut c = lock.lock().unwrap_or_else(|e| e.into_inner());
        c.running -= 1;
    }
    ready.notify_one();
    made.flatten()
}

/// Fetches and thumbnails one image: `Some(image)` made, `Some(None)` a failure (kept), `None` stopped meanwhile.
fn make(url: &str, stop: &AtomicBool) -> Option<Option<String>> {
    let bytes = fetch_image_bytes(url);
    if stop.load(Ordering::SeqCst) {
        return None;
    }
    let image = bytes.as_deref().filter(|b| decodable(b)).and_then(thumbnail);
    let mut c = cache().0.lock().unwrap_or_else(|e| e.into_inner());
    match &image {
        Some(img) => {
            c.failed.retain(|(u, _)| u != url);
            c.kept.retain(|(u, _)| u != url);
            c.kept.push_back((url.to_string(), img.clone()));
            if c.kept.len() > KEPT {
                c.kept.pop_front();
            }
        }
        None => {
            let why = if bytes.is_none() { "not fetched" } else { "not an image this size or kind" };
            log::warn!("[activity images] no inline image from {}: {why}", host_of(url));
            c.failed.retain(|(u, _)| u != url);
            c.failed.push_back((url.to_string(), Instant::now()));
            if c.failed.len() > KEPT {
                c.failed.pop_front();
            }
        }
    }
    Some(image)
}

/// Only the host goes into the log: an image's URL can carry what signs it.
fn host_of(url: &str) -> String {
    url.split("://").nth(1).and_then(|r| r.split(['/', '?', '#']).next()).filter(|h| !h.is_empty()).unwrap_or("a URL that doesn't parse").to_string()
}

fn is_web(url: &str) -> bool {
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// fetchImageBytes: the bytes at an http(s) URL, or none when its answer isn't a 2xx within 10 s and 3 redirects (each
/// to an http(s) URL too), or it has more than 4 MiB, or it's compressed (the host is asked for none).
pub fn fetch_image_bytes(url: &str) -> Option<Vec<u8>> {
    fetch_bytes(url, FETCH_TIMEOUT, MAX_SOURCE_BYTES)
}

/// The same fetch, within `timeout` and `max` bytes (Discord's API answers, discord.rs).
pub fn fetch_bytes(url: &str, timeout: Duration, max: u64) -> Option<Vec<u8>> {
    let agent = ureq::AgentBuilder::new().redirects(0).timeout(timeout).build();
    let started = Instant::now();
    let mut target = url.to_string();
    for redirects in 0..=MAX_REDIRECTS {
        if !is_web(&target) {
            return None;
        }
        let left = timeout.checked_sub(started.elapsed())?;
        let res = match agent.get(&target).timeout(left).set("Accept-Encoding", "identity").call() {
            Ok(r) => r,
            Err(ureq::Error::Status(code, r)) if (300..400).contains(&code) => r,
            Err(_) => return None,
        };
        if (300..400).contains(&res.status()) {
            let location = res.header("location")?.to_string();
            if redirects == MAX_REDIRECTS {
                return None;
            }
            target = gpui_http_client::Url::parse(&target).ok()?.join(&location).ok()?.to_string();
            continue;
        }
        let encoding = res.header("content-encoding").map(|e| e.trim().to_ascii_lowercase());
        if encoding.as_deref().is_some_and(|e| !e.is_empty() && e != "identity") || res.header("content-length").and_then(|l| l.parse::<u64>().ok()).is_some_and(|l| l > max) {
            return None;
        }
        let mut bytes = Vec::new();
        res.into_reader().take(max + 1).read_to_end(&mut bytes).ok()?;
        return (bytes.len() as u64 <= max).then_some(bytes);
    }
    None
}

/// decodable: an image whose header says it's a PNG, JPEG, GIF, WebP or BMP of 4096 px a side at most.
pub fn decodable(bytes: &[u8]) -> bool {
    let Ok(reader) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format() else { return false };
    reader.format().is_some() && reader.into_dimensions().is_ok_and(|(w, h)| w > 0 && h > 0 && w <= MAX_SIDE && h <= MAX_SIDE)
}

/// activityThumbnail: a square cropped to its centre, as a JPEG when it's opaque and a PNG when it has transparency,
/// at the first size whose data URI fits 8 KiB; never larger than the image itself.
pub fn thumbnail(bytes: &[u8]) -> Option<String> {
    let img = image::load_from_memory(bytes).ok()?;
    let crop = img.width().min(img.height());
    if crop == 0 {
        return None;
    }
    let square = img.crop_imm((img.width() - crop) / 2, (img.height() - crop) / 2, crop, crop);
    let opaque = square.to_rgba8().pixels().all(|p| p.0[3] == 255);
    let steps: &[(u32, Option<u8>)] = if opaque { &[(80, Some(85)), (64, Some(80)), (48, Some(75))] } else { &[(48, None), (40, None), (32, None), (24, None)] };
    for &(side, quality) in steps {
        let size = side.min(crop);
        let small = square.resize_exact(size, size, image::imageops::FilterType::Lanczos3);
        let mut out = Vec::new();
        let (kind, ok) = match quality {
            Some(q) => ("image/jpeg", image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q).encode_image(&small.to_rgb8()).is_ok()),
            None => ("image/png", small.to_rgba8().write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).is_ok()),
        };
        if !ok {
            continue;
        }
        let uri = format!("data:{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(&out));
        if uri.len() <= MAX_IMAGE_BYTES {
            return Some(uri);
        }
    }
    None
}

/// imageUrls: the images an activity names by URL.
pub fn image_urls(activity: &Value) -> Vec<String> {
    ["large_image", "small_image"].iter().filter_map(|k| activity.get("assets")?.get(*k)?.as_str()).filter(|u| is_web(u)).map(str::to_string).collect()
}

/// withKnownImages: each image named by URL inline once made, left out until then or when it can't be, never as its
/// URL; any other value as the app sent it (a data URI, which the gateway checks).
pub fn with_known_images(activity: &Value) -> Value {
    let mut out = activity.clone();
    if let Some(assets) = out.get_mut("assets").and_then(Value::as_object_mut) {
        for k in ["large_image", "small_image"] {
            let url = assets.get(k).and_then(Value::as_str).filter(|u| is_web(u)).map(str::to_string);
            if let Some(url) = url {
                match known(&url).flatten() {
                    Some(img) => {
                        assets.insert(k.into(), Value::String(img));
                    }
                    None => {
                        assets.remove(k);
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32, alpha: u8) -> Vec<u8> {
        let img = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([(x * 7 % 255) as u8, (y * 13 % 255) as u8, ((x + y) % 255) as u8, alpha]));
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn an_image_becomes_a_small_square_inline() {
        let opaque = thumbnail(&png(300, 200, 255)).unwrap();
        assert!(opaque.starts_with("data:image/jpeg;base64,") && opaque.len() <= MAX_IMAGE_BYTES);
        let back = image::load_from_memory(&base64::engine::general_purpose::STANDARD.decode(&opaque[23..]).unwrap()).unwrap();
        assert_eq!((back.width(), back.height()), (80, 80));
        let clear = thumbnail(&png(64, 64, 128)).unwrap();
        assert!(clear.starts_with("data:image/png;base64,") && clear.len() <= MAX_IMAGE_BYTES);
        // Never larger than the image.
        let tiny = thumbnail(&png(20, 30, 255)).unwrap();
        let back = image::load_from_memory(&base64::engine::general_purpose::STANDARD.decode(&tiny[23..]).unwrap()).unwrap();
        assert_eq!(back.width(), 20);
        assert!(thumbnail(b"not an image").is_none());
    }

    #[test]
    fn only_a_small_enough_image_is_decoded() {
        assert!(decodable(&png(64, 64, 255)));
        assert!(!decodable(&png(4097, 1, 255)));
        assert!(!decodable(b"GIF8"));
    }

    #[test]
    fn urls_are_left_out_until_their_images_are_made() {
        let a = serde_json::json!({ "name": "Code", "assets": { "large_image": "https://img.example/x.png", "small_image": "data:image/png;base64,AA", "large_text": "x" } });
        assert_eq!(image_urls(&a), ["https://img.example/x.png"]);
        let shown = with_known_images(&a);
        assert!(shown["assets"].get("large_image").is_none());
        assert_eq!(shown["assets"]["small_image"], "data:image/png;base64,AA");
        assert_eq!(host_of("https://img.example:8443/a/b?sig=1"), "img.example:8443");
        assert_eq!(fetch_image_bytes("ftp://x/y"), None);
    }
}
