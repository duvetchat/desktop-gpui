//! lib/activity.ts: what a person is doing, as the gateway shares it (USER_ACTIVITY_UPDATE, SPACE_CREATE's
//! activities): an IPC app's game or Spotify's song.
use serde_json::Value;

use crate::common::now_ms;
use crate::i18n::tv;

pub const PLAYING: u64 = 0;
pub const LISTENING: u64 = 2;

/// A song this long past its end is one whose app stopped updating it (closed, asleep), not one still playing.
const STALE_AFTER_MS: f64 = 30_000.;

fn kind(a: &Value) -> u64 {
    a.get("type").and_then(Value::as_u64).unwrap_or(PLAYING)
}

fn text<'a>(a: &'a Value, key: &str) -> Option<&'a str> {
    a.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// Spotify's activity (src/bun/spotify.ts): the song in details, the artist in state.
pub fn is_spotify(a: &Value) -> bool {
    kind(a) == LISTENING && text(a, "name") == Some("Spotify")
}

/// The activities worth showing: all but a Spotify song that ended a while ago.
pub fn shown_activities(list: Option<&Value>, now: f64) -> Vec<Value> {
    let Some(items) = list.and_then(Value::as_array) else { return vec![] };
    items
        .iter()
        .filter(|a| {
            let end = a.get("timestamps").and_then(|t| t.get("end")).and_then(Value::as_f64);
            !is_spotify(a) || end.is_none_or(|e| now <= e + STALE_AFTER_MS)
        })
        .cloned()
        .collect()
}

pub fn shown_now(list: Option<&Value>) -> Vec<Value> {
    shown_activities(list, now_ms() as f64)
}

/// An activity in a line, for a friend's row beside its icon: the song and its artist, or what's played or listened
/// to. True when it's listening.
pub fn activity_line(a: &Value) -> (bool, String) {
    if is_spotify(a) {
        if let Some(song) = text(a, "details") {
            let line = match text(a, "state") {
                Some(artist) => tv("people_activity_song", &[("song", song.into()), ("artist", artist.into())]),
                None => song.to_string(),
            };
            return (true, line);
        }
    }
    (kind(a) == LISTENING, text(a, "name").unwrap_or("").to_string())
}

/// lib/activity-icons.ts' FALLBACK_SVG: a "?" on grey, for a large image that isn't inline.
const FALLBACK_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect width="24" height="24" rx="4" fill="#555"/><text x="12" y="17" text-anchor="middle" font-size="14" fill="#999" font-family="sans-serif">?</text></svg>"##;

/// inlineActivityImage: an image an activity may show, a data URI of one of the types the gateway keeps (PNG, JPEG,
/// GIF, WebP, SVG), its bytes decoded (base64, or `%XX` escapes); nothing otherwise. Never a URL: its host would learn
/// the viewer's IP.
pub fn inline_image(value: Option<&str>) -> Option<(gpui::ImageFormat, Vec<u8>)> {
    use base64::Engine as _;
    let rest = value?.strip_prefix("data:")?;
    let (head, data) = rest.split_once(',')?;
    let media = head.split(';').next()?.to_ascii_lowercase();
    let format = match media.as_str() {
        "image/png" => gpui::ImageFormat::Png,
        "image/jpeg" => gpui::ImageFormat::Jpeg,
        "image/gif" => gpui::ImageFormat::Gif,
        "image/webp" => gpui::ImageFormat::Webp,
        "image/svg+xml" => gpui::ImageFormat::Svg,
        _ => return None,
    };
    let bytes = if head.split(';').any(|p| p.eq_ignore_ascii_case("base64")) {
        base64::engine::general_purpose::STANDARD.decode(data).ok()?
    } else {
        let mut out = Vec::with_capacity(data.len());
        let b = data.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' && i + 2 < b.len() {
                out.push(u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).ok()?, 16).ok()?);
                i += 3;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        out
    };
    Some((format, bytes))
}

/// An activity image as GPUI draws it, one `Image` per distinct value so its decode is kept; the "?" for a large image
/// that isn't inline (resolveActivityIcon).
pub fn image_of(value: Option<&str>, fallback: bool) -> Option<std::sync::Arc<gpui::Image>> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    static KEPT: OnceLock<Mutex<HashMap<String, Arc<gpui::Image>>>> = OnceLock::new();
    let (key, made) = match inline_image(value) {
        Some((format, bytes)) => (value.unwrap_or_default().to_string(), (format, bytes)),
        None if fallback => ("?".to_string(), (gpui::ImageFormat::Svg, FALLBACK_SVG.as_bytes().to_vec())),
        None => return None,
    };
    let mut kept = KEPT.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if kept.len() > 256 {
        kept.clear();
    }
    Some(kept.entry(key).or_insert_with(|| Arc::new(gpui::Image::from_bytes(made.0, made.1))).clone())
}

/// formatPlaybackTime: m:ss, or h:mm:ss from an hour on.
pub fn format_playback_time(ms: f64) -> String {
    let total = (ms / 1000.).floor().max(0.) as u64;
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// ElapsedTime: "12:34 elapsed" since `start` (ms).
pub fn elapsed_text(start: f64, now: f64) -> String {
    tv("call_activity_elapsed", &[("time", format_playback_time(now - start).into())])
}

/// spotifySearchUrl: Spotify's search for the song and its artist.
pub fn spotify_search_url(a: &Value) -> String {
    let query: Vec<&str> = [text(a, "details"), text(a, "state")].into_iter().flatten().collect();
    let encoded: String = query.join(" ").bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("https://open.spotify.com/search/{encoded}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_inline_images_of_the_gateways_types_show() {
        assert!(matches!(inline_image(Some("data:image/png;base64,iVBORw0KGgo=")), Some((gpui::ImageFormat::Png, _))));
        assert!(matches!(inline_image(Some("DATA:image/png;base64,AA")), None));
        assert_eq!(inline_image(Some("data:image/svg+xml,%3Csvg%3E")).map(|(_, b)| b), Some(b"<svg>".to_vec()));
        assert!(inline_image(Some("https://img.example/a.png")).is_none());
        assert!(inline_image(Some("data:text/html;base64,AA")).is_none());
        assert!(image_of(None, true).is_some() && image_of(None, false).is_none());
        assert_eq!(format_playback_time(65_000.), "1:05");
        assert_eq!(format_playback_time(3_725_000.), "1:02:05");
        assert_eq!(spotify_search_url(&json!({ "details": "Song A", "state": "Ñu" })), "https://open.spotify.com/search/Song%20A%20%C3%91u");
    }

    #[test]
    fn a_song_long_past_its_end_isnt_shown() {
        let list = json!([{ "type": 2, "name": "Spotify", "details": "A", "timestamps": { "end": 1000 } }, { "type": 0, "name": "Game" }]);
        assert_eq!(shown_activities(Some(&list), 20_000.).len(), 2);
        assert_eq!(shown_activities(Some(&list), 40_000.).len(), 1);
    }

    #[test]
    fn spotify_reads_song_and_artist() {
        let a = json!({ "type": 2, "name": "Spotify", "details": "Song", "state": "Artist" });
        assert_eq!(activity_line(&a), (true, "Song — Artist".to_string()));
        assert_eq!(activity_line(&json!({ "type": 0, "name": "Game" })), (false, "Game".to_string()));
    }
}
