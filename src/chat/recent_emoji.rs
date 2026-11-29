//! lib/recent-emoji.ts: the emoji this device used, ranked by a score that fades with a week's half-life, plus a fresh
//! boost that fades in an hour, kept in `duvet.emoji.recent.v1` as `{emoji: [score, at]}`.
use std::collections::HashMap;

use serde_json::{Map, Value, json};

pub const RECENT_EMOJI_KEY: &str = "duvet.emoji.recent.v1";
const HALF_LIFE: f64 = 7. * 24. * 60. * 60. * 1000.;
const MAX_SCORE: f64 = 10.;
const FRESH_HALF_LIFE: f64 = 60. * 60. * 1000.;
pub const RECENT_SHOWN: usize = 24;
const TRACKED: usize = 96;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EmojiUse {
    pub score: f64,
    pub at: f64,
}

fn fade(age: f64, half: f64) -> f64 {
    0.5f64.powf(age / half)
}

pub fn ranked(uses: &HashMap<String, EmojiUse>, now: f64) -> Vec<String> {
    let mut v: Vec<(String, f64)> = uses
        .iter()
        .map(|(e, u)| {
            let age = (now - u.at).max(0.);
            (e.clone(), u.score * fade(age, HALF_LIFE) + MAX_SCORE * fade(age, FRESH_HALF_LIFE))
        })
        .collect();
    v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
    v.into_iter().map(|(e, _)| e).collect()
}

pub fn with_use(uses: &HashMap<String, EmojiUse>, emoji: &str, now: f64) -> HashMap<String, EmojiUse> {
    let mut next = uses.clone();
    let faded = uses.get(emoji).map(|b| b.score * fade((now - b.at).max(0.), HALF_LIFE)).unwrap_or(0.);
    next.insert(emoji.to_string(), EmojiUse { score: (faded + 1.).min(MAX_SCORE), at: now });
    if next.len() > TRACKED {
        let others: Vec<String> = ranked(&next, now).into_iter().filter(|e| e != emoji).collect();
        for lowest in others.into_iter().skip(TRACKED - 1) {
            next.remove(&lowest);
        }
    }
    next
}

pub fn parse_uses(raw: Option<&str>) -> HashMap<String, EmojiUse> {
    let mut uses = HashMap::new();
    let Some(Value::Object(data)) = raw.and_then(|r| serde_json::from_str::<Value>(r).ok()) else { return uses };
    for (emoji, v) in data {
        let Some([score, at]) = v.as_array().and_then(|a| <&[Value; 2]>::try_from(a.as_slice()).ok()) else { continue };
        let (Some(score), Some(at)) = (score.as_f64(), at.as_f64()) else { continue };
        if score <= 0. || !score.is_finite() || at.fract() != 0. {
            continue;
        }
        uses.insert(emoji, EmojiUse { score: score.min(MAX_SCORE), at });
    }
    uses
}

fn now() -> f64 {
    crate::common::now_ms() as f64
}

/// recentEmoji: the device's emoji, most used first.
pub fn recent_emoji() -> Vec<String> {
    ranked(&parse_uses(crate::storage::Storage::shared().get(RECENT_EMOJI_KEY).as_deref()), now())
}

/// emojiUsed: counts a use and keeps it.
pub fn emoji_used(emoji: &str) {
    let uses = with_use(&parse_uses(crate::storage::Storage::shared().get(RECENT_EMOJI_KEY).as_deref()), emoji, now());
    let map: Map<String, Value> = uses.into_iter().map(|(e, u)| (e, json!([u.score, u.at as i64]))).collect();
    crate::storage::Storage::shared().set(RECENT_EMOJI_KEY, &Value::Object(map).to_string());
}

/// quickReactions: the recent Unicode emoji first, then the row's own, as many as the row has.
pub fn quick_reactions(row: &[&str], recent: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for e in recent.iter().filter(|e| !e.starts_with("<:")).cloned().chain(row.iter().map(|s| s.to_string())) {
        if !out.contains(&e) {
            out.push(e);
        }
    }
    out.truncate(row.len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_use_ranks_first_and_quick_rows_keep_their_length() {
        let mut uses = HashMap::new();
        uses = with_use(&uses, "😂", 0.);
        uses = with_use(&uses, "😂", 1.);
        uses = with_use(&uses, "🔥", 1000. * 60. * 60. * 24. * 3.);
        assert_eq!(ranked(&uses, 1000. * 60. * 60. * 24. * 3.)[0], "🔥");
        assert_eq!(quick_reactions(&["😂", "❤️", "👍"], &["🔥".into()]), vec!["🔥", "😂", "❤️"]);
        let parsed = parse_uses(Some(r#"{"😀":[2,5],"bad":[0,1],"x":[1,1.5]}"#));
        assert_eq!(parsed.len(), 1);
    }
}
