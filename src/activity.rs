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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
