//! lib/emoji-data.ts: emoji-datasource 16.0.0's emoji that Twemoji draws, by category in its sort order, with their
//! names and keywords (`assets/emoji/emoji.json`, the fields the source's slim build keeps), and searchEmojis' ranking.
use std::sync::OnceLock;

use serde_json::Value;

/// EmojiEntry.
#[derive(Clone, Debug, PartialEq)]
pub struct EmojiEntry {
    pub emoji: String,
    pub name: String,
    pub keywords: Vec<String>,
}

/// The picker's categories: their message key and their tab's icon.
pub const CATEGORIES: [(&str, &str); 9] = [
    ("emoji_smileys", "😀"),
    ("emoji_people", "👋"),
    ("emoji_animals", "🐶"),
    ("emoji_food", "🍕"),
    ("emoji_travel", "✈️"),
    ("emoji_activities", "⚽"),
    ("emoji_objects", "💡"),
    ("emoji_symbols", "❤️"),
    ("emoji_flags", "🏳️"),
];

/// Each category's emoji, in CATEGORIES' order.
pub fn categories() -> &'static [Vec<EmojiEntry>] {
    static DATA: OnceLock<Vec<Vec<EmojiEntry>>> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut cats: Vec<Vec<EmojiEntry>> = vec![vec![]; CATEGORIES.len()];
        let raw: Value = serde_json::from_str(include_str!("../../assets/emoji/emoji.json")).unwrap_or(Value::Null);
        for e in raw.as_array().into_iter().flatten() {
            let (Some(emoji), Some(name), Some(cat)) = (e[0].as_str(), e[1].as_str(), e[3].as_u64()) else { continue };
            let keywords = e[2].as_array().map(|k| k.iter().filter_map(|s| s.as_str().map(str::to_string)).collect()).unwrap_or_default();
            if let Some(c) = cats.get_mut(cat as usize) {
                c.push(EmojiEntry { emoji: emoji.into(), name: name.into(), keywords });
            }
        }
        cats
    })
}

pub fn all() -> impl Iterator<Item = &'static EmojiEntry> {
    categories().iter().flatten()
}

/// searchEmojis: by name, then keyword, ranked by how well they match, then the shorter name.
pub fn search(query: &str) -> Vec<&'static EmojiEntry> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let mut scored: Vec<(&EmojiEntry, u32)> = all()
        .filter_map(|e| {
            let score = if e.name == q {
                100
            } else if e.name.starts_with(&q) {
                80
            } else if e.name.contains(&q) {
                50
            } else {
                let mut s = 0;
                for k in &e.keywords {
                    if *k == q {
                        s = 70;
                        break;
                    } else if k.starts_with(&q) {
                        s = s.max(40);
                    } else if k.contains(&q) {
                        s = s.max(20);
                    }
                }
                s
            };
            (score > 0).then_some((e, score))
        })
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.name.len().cmp(&b.0.name.len())));
    scored.into_iter().map(|(e, _)| e).collect()
}

/// A Space's custom emoji, as the lists give them.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomEmoji {
    pub id: String,
    pub name: String,
    pub attachment_id: String,
    pub space_id: String,
}

/// Every custom emoji the user's Spaces have, by ID, with its name: what a custom status reads once its picture is gone.
pub fn emoji_names(st: &crate::store::state::State) -> std::collections::HashMap<String, String> {
    custom_emojis(st).into_iter().map(|e| (e.id, e.name)).collect()
}

/// Every custom emoji the user's Spaces have (everyEmoji), from the store's lists.
pub fn custom_emojis(st: &crate::store::state::State) -> Vec<CustomEmoji> {
    st.emojis
        .iter()
        .flat_map(|(space, list)| {
            list.iter().filter_map(move |e| {
                Some(CustomEmoji {
                    id: e["id"].as_str()?.to_string(),
                    name: e["name"].as_str()?.to_string(),
                    attachment_id: e["attachment_id"].as_str().unwrap_or("").to_string(),
                    space_id: e["space_id"].as_str().map(str::to_string).unwrap_or_else(|| space.clone()),
                })
            })
        })
        .collect()
}

fn match_score(name: &str, q: &str) -> u32 {
    if name == q {
        100
    } else if name.starts_with(q) {
        80
    } else if name.contains(q) {
        50
    } else {
        0
    }
}

/// emojiSuggestions: the custom emoji whose name holds the query, the current Space's first.
pub fn custom_suggestions(query: &str, emojis: &[CustomEmoji], current: Option<&str>) -> Vec<CustomEmoji> {
    let q = query.to_lowercase();
    let mut scored: Vec<(CustomEmoji, u32, bool)> = emojis
        .iter()
        .map(|e| (e.clone(), match_score(&e.name.to_lowercase(), &q), Some(e.space_id.as_str()) == current))
        .filter(|s| s.1 > 0)
        .collect();
    scored.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.cmp(&a.1)).then(a.0.name.len().cmp(&b.0.name.len())));
    scored.into_iter().map(|s| s.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dataset_loads_and_ranks() {
        assert_eq!(categories().len(), 9);
        assert!(categories()[0].len() > 100);
        assert_eq!(categories()[0][0].emoji, "😀");
        let found = search("joy");
        assert_eq!(found[0].emoji, "😂");
        let fire = search("fire");
        assert_eq!(fire[0].emoji, "🔥");
    }
}
