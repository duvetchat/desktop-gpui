//! A conversation's files (engine/files.ts and the conventions between clients, conventions.ts): going out, each is
//! sealed by the core with a key drawn for it alone, under an ID this device gives it, beside the SHA-256 of what it was;
//! its thumbnail rides in the message when it's 8 KiB or less, else it's a file of its own. Coming back, a file is
//! downloaded from the API's signed URL, opened by the core and checked against what its message says of it. What a
//! sender writes of a file is theirs: its name is cleaned, its type only says how it's waited for (its bytes say what
//! it is), its size bounds what's downloaded, and a dimension, a duration or a waveform that doesn't read as one goes.
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::cbor::{canonical_bytes, visible};
use super::core::Core;

/// How much of a file both apps read to tell its type: its first 64 KiB.
pub const SNIFF_PREFIX: usize = 64 << 10;
/// A voice note's waveform: 64 samples of a byte.
pub const WAVEFORM_SAMPLES: usize = 64;
/// The most characters a file's name keeps, counted by code point.
pub const MAX_FILE_NAME: usize = 255;
/// A thumbnail's longer side, at most.
pub const THUMBNAIL_SIDE: u32 = 320;
/// The most a thumbnail inside a message holds (the core's).
pub const MAX_THUMBNAIL: usize = 8 << 10;
/// The most a thumbnail of its own holds.
pub const MAX_THUMBNAIL_FILE: u64 = 512 << 10;
/// A file's parts as the core seals them, and each part's tag.
pub const ATTACHMENT_PART: usize = 65_536;
pub const PART_TAG: usize = 16;
/// The most a request carries (the API's 32 MiB).
pub const MAX_REQUEST_BYTES: u64 = 32 * 1024 * 1024;
const MAX_SIDE: u64 = 65_535;
const MAX_DURATION_MS: u64 = 86_400_000;
const OCTET_STREAM: &str = "application/octet-stream";

/// A file's name as a client may show or use it, whoever wrote it: its last part after any / or \, without the
/// characters that hide what it is, trimmed, 255 characters at most; "file" when nothing of it is left.
pub fn clean_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let kept: String = visible(last).trim().chars().take(MAX_FILE_NAME).collect();
    let kept = kept.trim();
    if kept.is_empty() || kept == "." || kept == ".." { "file".into() } else { kept.to_string() }
}

/// A file's type, read from its first 64 KiB at most: one of the media both apps draw, or else
/// application/octet-stream. What its sender says it is counts for nothing.
pub fn sniff_type(file: &[u8]) -> String {
    let b = &file[..file.len().min(SNIFF_PREFIX)];
    let at = |o: usize, e: &[u8]| b.len() >= o + e.len() && &b[o..o + e.len()] == e;
    if at(0, &[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]) {
        return "image/png".into();
    }
    if at(0, &[0xff, 0xd8, 0xff]) {
        return "image/jpeg".into();
    }
    if at(0, b"GIF87a") || at(0, b"GIF89a") {
        return "image/gif".into();
    }
    if at(0, b"RIFF") && at(8, b"WEBP") {
        return "image/webp".into();
    }
    if at(0, b"RIFF") && at(8, b"WAVE") {
        return "audio/wav".into();
    }
    if at(4, b"ftyp") && b.len() >= 12 {
        let brand = &b[8..12];
        let t = match brand {
            b"M4A " => "audio/mp4",
            b"qt  " => "video/quicktime",
            b"avif" => "image/avif",
            b"isom" | b"iso2" | b"iso4" | b"iso5" | b"iso6" | b"mp41" | b"mp42" | b"avc1" | b"M4V " | b"dash" | b"mmp4" | b"3gp4" | b"3gp5" | b"3gp6" => "video/mp4",
            _ => OCTET_STREAM,
        };
        return t.into();
    }
    if at(0, &[0x1a, 0x45, 0xdf, 0xa3]) {
        return webm_type(b).unwrap_or(OCTET_STREAM).into();
    }
    if at(0, b"OggS") {
        return "audio/ogg".into();
    }
    if at(0, b"fLaC") {
        return "audio/flac".into();
    }
    if at(0, b"ID3") || (b.len() >= 2 && b[0] == 0xff && [0xfb, 0xfa, 0xf3, 0xf2].contains(&b[1])) {
        return "audio/mpeg".into();
    }
    OCTET_STREAM.into()
}

/// A WebM's type, by its tracks: audio when none is video, else video; None for anything else.
fn webm_type(bytes: &[u8]) -> Option<&'static str> {
    const EBML: u64 = 0x1a45dfa3;
    const DOC_TYPE: u64 = 0x4282;
    const SEGMENT: u64 = 0x18538067;
    const TRACKS: u64 = 0x1654ae6b;
    const TRACK_ENTRY: u64 = 0xae;
    const TRACK_TYPE: u64 = 0x83;
    const CLUSTER: u64 = 0x1f43b675;
    let mut at = 0usize;
    let vint = |at: &mut usize, id: bool| -> Option<u64> {
        let first = *bytes.get(*at)?;
        if first == 0 {
            return None;
        }
        let length = first.leading_zeros() as usize + 1;
        if *at + length > bytes.len() {
            return None;
        }
        let mut value = if id { first as u64 } else { (first & 0xffu8.checked_shr(length as u32).unwrap_or(0)) as u64 };
        for i in 1..length {
            value = value * 256 + bytes[*at + i] as u64;
        }
        *at += length;
        Some(value)
    };
    let element = |at: &mut usize| -> Option<(u64, usize)> {
        let id = vint(at, true)?;
        let size = vint(at, false)?;
        Some((id, (*at).saturating_add(size as usize).min(bytes.len())))
    };
    let (id, end) = element(&mut at)?;
    if id != EBML {
        return None;
    }
    let mut webm = false;
    while at < end {
        let (cid, cend) = element(&mut at)?;
        if cid == DOC_TYPE {
            webm = cend - at == 4 && &bytes[at..at + 4] == b"webm";
        }
        at = cend;
    }
    let (sid, send) = element(&mut at)?;
    if !webm || sid != SEGMENT {
        return None;
    }
    let mut audio = false;
    while at < send {
        let Some((cid, cend)) = element(&mut at) else { break };
        if cid == CLUSTER {
            break;
        }
        while cid == TRACKS && at < cend {
            let (eid, eend) = element(&mut at)?;
            while eid == TRACK_ENTRY && at < eend {
                let (fid, fend) = element(&mut at)?;
                if fid == TRACK_TYPE && fend == at + 1 && bytes[at] == 1 {
                    return Some("video/webm");
                }
                if fid == TRACK_TYPE && fend == at + 1 && bytes[at] == 2 {
                    audio = true;
                }
                at = fend;
            }
            at = eend;
        }
        at = cend;
    }
    audio.then_some("audio/webm")
}

/// A PNG's or a JPEG's width and height from its header, read before anything decodes it.
pub fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.starts_with(&[0x89, 0x50, 0x4e, 0x47]) && bytes.len() >= 24 && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        return Some((w, h));
    }
    if bytes.starts_with(&[0xff, 0xd8]) {
        let mut i = 2;
        while i + 4 <= bytes.len() {
            if bytes[i] != 0xff {
                return None;
            }
            let marker = bytes[i + 1];
            if marker == 0xff {
                i += 1;
                continue;
            }
            let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
            // SOF0..SOF15, but DHT (C4), JPG (C8) and DAC (CC).
            if (0xc0..=0xcf).contains(&marker) && ![0xc4, 0xc8, 0xcc].contains(&marker) {
                if i + 9 > bytes.len() {
                    return None;
                }
                let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
                return Some((w, h));
            }
            i += 2 + len;
        }
    }
    None
}

/// Whether a thumbnail's bytes are drawn: a JPEG or a PNG whose header says it's THUMBNAIL_SIDE a side at most.
pub fn thumbnail_drawn(bytes: &[u8]) -> bool {
    let t = sniff_type(bytes);
    let size = if t == "image/jpeg" || t == "image/png" { image_size(bytes) } else { None };
    size.is_some_and(|(w, h)| w > 0 && h > 0 && w.max(h) <= THUMBNAIL_SIDE)
}

/// What a message the core shows is drawn as (drawnAs): a voice note, the sticker of an empty envelope, nothing, or a
/// message.
pub fn drawn_as(text: Option<&str>, attachments: &[Value], sticker: bool) -> &'static str {
    let text = text.filter(|t| !t.is_empty());
    let Some(file) = attachments.first() else {
        return if text.is_none() { if sticker { "sticker" } else { "nothing" } } else { "message" };
    };
    let voice = text.is_none()
        && attachments.len() == 1
        && file.get("type").and_then(Value::as_str).is_some_and(|t| t.starts_with("audio/"))
        && file.get("duration_ms").is_some_and(Value::is_number)
        && file.get("waveform").and_then(Value::as_str).and_then(canonical_bytes).is_some_and(|w| w.len() == WAVEFORM_SAMPLES);
    if voice { "voice_note" } else { "message" }
}

/// What a file of `size` bytes is once sealed: each part of 64 KiB with its tag, and an empty file one part.
pub fn sealed_size(size: u64) -> u64 {
    size + PART_TAG as u64 * (size.div_ceil(ATTACHMENT_PART as u64)).max(1)
}

fn sha256_b64(bytes: &[u8]) -> String {
    STANDARD.encode(Sha256::digest(bytes))
}

fn side(v: Option<u64>) -> Option<u64> {
    v.filter(|s| *s > 0 && *s <= MAX_SIDE)
}

/// A file the person sends: its bytes, its name as picked, and what the app could tell of it.
#[derive(Clone, Debug, Default)]
pub struct OutgoingFile {
    pub bytes: Vec<u8>,
    pub name: String,
    pub width: Option<u64>,
    pub height: Option<u64>,
    pub duration_ms: Option<u64>,
    /// A voice note's 64 peaks, a byte each.
    pub waveform: Option<Vec<u8>>,
    /// Its picture's thumbnail: a JPEG, or a PNG with transparency.
    pub thumbnail: Option<Vec<u8>>,
}

/// Bytes sealed through the core's parts, in order.
fn seal_bytes(core: &Core, key: &str, id: &str, plain: &[u8]) -> anyhow::Result<Vec<u8>> {
    let chunks: Vec<&[u8]> = if plain.is_empty() { vec![&[][..]] } else { plain.chunks(ATTACHMENT_PART).collect() };
    let mut out = Vec::with_capacity(sealed_size(plain.len() as u64) as usize);
    for (n, part) in chunks.iter().enumerate() {
        let sealed = core.file_parts(true, key, id, n as u64, &[STANDARD.encode(part)], n == chunks.len() - 1)?;
        out.extend(STANDARD.decode(sealed[0].as_bytes())?);
    }
    Ok(out)
}

/// Bytes opened through the core's parts, each sealed part 64 KiB and its tag.
pub fn open_bytes(core: &Core, key: &str, id: &str, sealed: &[u8]) -> anyhow::Result<Vec<u8>> {
    let size = ATTACHMENT_PART + PART_TAG;
    let chunks: Vec<&[u8]> = sealed.chunks(size).collect();
    let mut out = Vec::with_capacity(sealed.len());
    for (n, part) in chunks.iter().enumerate() {
        let opened = core.file_parts(false, key, id, n as u64, &[STANDARD.encode(part)], n == chunks.len() - 1)?;
        out.extend(STANDARD.decode(opened[0].as_bytes())?);
    }
    Ok(out)
}

/// One file sealed under a key and an ID of its own: what a message names it by, and what goes up.
fn seal_one(core: &Core, plain: &[u8]) -> anyhow::Result<(Value, Vec<u8>)> {
    let key = core.handle(&json!({ "cmd": "attachment_key" }))?.get("key").and_then(Value::as_str).unwrap_or_default().to_string();
    let id = super::engine::uuidv7();
    let sealed = seal_bytes(core, &key, &id, plain)?;
    Ok((json!({ "id": id, "key": key, "sha256": sha256_b64(plain), "size": plain.len() }), sealed))
}

/// A message's files sealed: what its envelope says of each, and the bytes that go up by their IDs, the message's files
/// first, then the thumbnails of their own.
#[derive(Clone, Debug, Default)]
pub struct SealedFiles {
    pub attachments: Vec<Value>,
    pub ids: Vec<String>,
    pub blobs: Vec<Vec<u8>>,
}

impl SealedFiles {
    pub fn of(core: &Core, files: &[OutgoingFile]) -> anyhow::Result<SealedFiles> {
        let mut attachments = vec![];
        let mut main: Vec<(String, Vec<u8>)> = vec![];
        let mut apart: Vec<(String, Vec<u8>)> = vec![];
        for one in files {
            let kind = sniff_type(&one.bytes);
            let (mut attachment, sealed) = seal_one(core, &one.bytes)?;
            attachment["name"] = json!(clean_name(&one.name));
            attachment["type"] = json!(kind);
            if let (Some(w), Some(h)) = (side(one.width), side(one.height)) {
                attachment["width"] = json!(w);
                attachment["height"] = json!(h);
            }
            if let Some(d) = one.duration_ms.filter(|d| *d <= MAX_DURATION_MS) {
                attachment["duration_ms"] = json!(d);
            }
            if let Some(w) = one.waveform.as_ref().filter(|w| w.len() == WAVEFORM_SAMPLES) {
                attachment["waveform"] = json!(STANDARD.encode(w));
            }
            let pictured = kind.starts_with("image/") || kind.starts_with("video/");
            let thumbnail = one.thumbnail.as_ref().filter(|t| pictured && (t.len() as u64) <= MAX_THUMBNAIL_FILE && ["image/jpeg", "image/png"].contains(&sniff_type(t).as_str()));
            if let Some(t) = thumbnail {
                if t.len() > MAX_THUMBNAIL {
                    let (r, s) = seal_one(core, t)?;
                    apart.push((r["id"].as_str().unwrap_or_default().to_string(), s));
                    attachment["thumbnail_ref"] = r;
                } else {
                    attachment["thumbnail"] = json!(STANDARD.encode(t));
                }
            }
            main.push((attachment["id"].as_str().unwrap_or_default().to_string(), sealed));
            attachments.push(attachment);
        }
        let mut ids = vec![];
        let mut blobs = vec![];
        for (id, b) in main.into_iter().chain(apart) {
            ids.push(id);
            blobs.push(b);
        }
        Ok(SealedFiles { attachments, ids, blobs })
    }
}

/// What a message says of a file, as a view may use it (shownFile): None for one without an ID or a key. Its type is
/// only its sender's word (`said`).
#[derive(Clone, Debug, PartialEq)]
pub struct ShownFile {
    pub id: String,
    pub key: String,
    pub sha256: String,
    pub name: String,
    pub said: String,
    pub size: u64,
    pub width: Option<u64>,
    pub height: Option<u64>,
    pub duration_ms: Option<u64>,
    pub waveform: Option<String>,
    pub thumbnail: Option<String>,
    /// A thumbnail of its own: its ID, key, hash and size.
    pub thumbnail_ref: Option<(String, String, String, u64)>,
}

fn is_uuid(s: &str) -> bool {
    s.len() == 36 && s.chars().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() && !c.is_ascii_uppercase() })
}

pub fn shown_file(raw: &Value) -> Option<ShownFile> {
    let s = |k: &str| raw.get(k).and_then(Value::as_str);
    let id = s("id").filter(|i| is_uuid(i))?.to_string();
    let key = s("key")?.to_string();
    let sha256 = s("sha256")?.to_string();
    let size = raw.get("size").and_then(Value::as_u64)?;
    let mut file = ShownFile { id, key, sha256, name: clean_name(s("name").unwrap_or("")), said: s("type").unwrap_or(OCTET_STREAM).to_string(), size, width: None, height: None, duration_ms: None, waveform: None, thumbnail: None, thumbnail_ref: None };
    if let (Some(w), Some(h)) = (side(raw.get("width").and_then(Value::as_u64)), side(raw.get("height").and_then(Value::as_u64))) {
        file.width = Some(w);
        file.height = Some(h);
    }
    file.duration_ms = raw.get("duration_ms").and_then(Value::as_u64).filter(|d| *d <= MAX_DURATION_MS);
    file.waveform = s("waveform").filter(|w| canonical_bytes(w).is_some_and(|b| b.len() == WAVEFORM_SAMPLES)).map(str::to_string);
    file.thumbnail = s("thumbnail").filter(|t| canonical_bytes(t).is_some_and(|b| b.len() <= MAX_THUMBNAIL)).map(str::to_string);
    if file.thumbnail.is_none() {
        if let Some(r) = raw.get("thumbnail_ref") {
            let rs = |k: &str| r.get(k).and_then(Value::as_str);
            if let (Some(id), Some(key), Some(sha), Some(size)) = (rs("id").filter(|i| is_uuid(i)), rs("key"), rs("sha256"), r.get("size").and_then(Value::as_u64)) {
                if size <= MAX_THUMBNAIL_FILE {
                    file.thumbnail_ref = Some((id.to_string(), key.to_string(), sha.to_string(), size));
                }
            }
        }
    }
    Some(file)
}

/// Why a file isn't shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileFailure {
    Unavailable,
    Size,
    Hash,
    Download,
    Open,
}

/// The bytes at a signed URL, through the API itself (`stream=1`), with none of the app's headers: `most` at most.
pub fn download(url: &str, most: u64) -> Result<Vec<u8>, FileFailure> {
    use std::io::Read;
    let signed = if url.starts_with("http") { url.to_string() } else { format!("{}{url}", crate::common::host_url()) };
    let at = format!("{signed}{}stream=1", if signed.contains('?') { "&" } else { "?" });
    let agent = ureq::AgentBuilder::new().timeout_connect(std::time::Duration::from_secs(20)).timeout_read(std::time::Duration::from_secs(60)).build();
    for waited in 0..=3 {
        match agent.get(&at).call() {
            Ok(res) => {
                let mut out = Vec::new();
                res.into_reader().take(most + 1).read_to_end(&mut out).map_err(|_| FileFailure::Download)?;
                if out.len() as u64 > most {
                    return Err(FileFailure::Size);
                }
                return Ok(out);
            }
            Err(ureq::Error::Status(429, res)) if waited < 3 => {
                let secs = res.header("Retry-After").and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(1).clamp(1, 60);
                std::thread::sleep(std::time::Duration::from_secs(secs));
            }
            Err(_) => return Err(FileFailure::Download),
        }
    }
    Err(FileFailure::Download)
}

/// A file of a message, opened and checked before anything uses it: a size no request could carry is never
/// downloaded, the download stops past what a file of its size holds, the core must open it to that many bytes, and
/// their SHA-256 must be the one its message says. Its bytes and their own type.
pub fn open_sealed(id: &str, key: &str, sha256: &str, size: u64, url: Option<&str>, open: impl FnOnce(&str, &str, &[u8]) -> anyhow::Result<Vec<u8>>) -> Result<(Vec<u8>, String), FileFailure> {
    let Some(url) = url else { return Err(FileFailure::Unavailable) };
    let most = sealed_size(size);
    if most > MAX_REQUEST_BYTES {
        return Err(FileFailure::Size);
    }
    let sealed = download(url, most)?;
    if sealed.len() as u64 != most {
        return Err(FileFailure::Size);
    }
    let plain = open(key, id, &sealed).map_err(|e| {
        let fin = e.downcast_ref::<super::core::CoreError>().is_some_and(|c| c.code == "decrypt_failed" || c.code == "bad_command");
        if fin { FileFailure::Open } else { FileFailure::Download }
    })?;
    if plain.len() as u64 != size {
        return Err(FileFailure::Size);
    }
    if sha256_b64(&plain) != sha256 {
        return Err(FileFailure::Hash);
    }
    let t = sniff_type(&plain);
    Ok((plain, t))
}

/// The element a decrypted file is drawn in, by its bytes' own type: a picture, a video, an audio player, or else none.
pub fn drawn_by(t: &str) -> &'static str {
    const DRAWN: [&str; 15] = ["image/png", "image/jpeg", "image/gif", "image/webp", "image/avif", "video/mp4", "video/webm", "video/quicktime", "audio/mp4", "audio/wav", "audio/webm", "audio/ogg", "audio/flac", "audio/mpeg", ""];
    if t.is_empty() || !DRAWN.contains(&t) {
        return "download";
    }
    if t.starts_with("image/") {
        "image"
    } else if t.starts_with("video/") {
        "video"
    } else {
        "audio"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("testdata/e2e-conventions.json")).unwrap()
    }

    #[test]
    fn names_types_thumbnails_and_drawings_follow_the_conventions_both_apps_share() {
        let f = fixture();
        assert_eq!(f["sniff_prefix"].as_u64(), Some(SNIFF_PREFIX as u64));
        for c in f["names"].as_array().unwrap() {
            assert_eq!(clean_name(c["name"].as_str().unwrap()), c["clean"].as_str().unwrap(), "{}", c["case"]);
        }
        for c in f["types"].as_array().unwrap() {
            let bytes = STANDARD.decode(c["bytes"].as_str().unwrap()).unwrap();
            assert_eq!(sniff_type(&bytes), c["type"].as_str().unwrap(), "{}", c["case"]);
        }
        assert_eq!(f["thumbnails"]["most_side"].as_u64(), Some(THUMBNAIL_SIDE as u64));
        for c in f["thumbnails"]["cases"].as_array().unwrap() {
            let bytes = STANDARD.decode(c["bytes"].as_str().unwrap()).unwrap();
            assert_eq!(thumbnail_drawn(&bytes), c["drawn"].as_bool().unwrap(), "{}", c["case"]);
        }
        for c in f["messages"].as_array().unwrap() {
            let m = &c["message"];
            let atts = m["attachments"].as_array().cloned().unwrap_or_default();
            assert_eq!(drawn_as(m["text"].as_str(), &atts, c["sticker"].as_bool().unwrap_or(false)), c["drawn"].as_str().unwrap(), "{}", c["case"]);
        }
    }

    #[test]
    fn a_sealed_file_is_its_parts_and_their_tags() {
        assert_eq!(sealed_size(0), 16);
        assert_eq!(sealed_size(65_536), 65_552);
        assert_eq!(sealed_size(65_537), 65_569);
        assert_eq!(drawn_by("image/png"), "image");
        assert_eq!(drawn_by("application/pdf"), "download");
    }
}
