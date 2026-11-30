//! lib/voice-stage.ts and lib/watching.ts's viewersOf: what a voice room's or a call's view puts on its stage. A screen
//! share takes it, with everyone in a strip under it; without one the tiles are a grid that fills the pane. A press on a
//! tile puts it on the stage (the app's "focus"), and a press on the tile that is there gives the grid back.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileKind {
    Person,
    Screen,
}

/// A tile of the view: someone (keyed by their ID), or the screen they share (`<id>:screen`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tile {
    pub key: String,
    pub kind: TileKind,
    pub user: String,
}

/// A tile per person, and one more for each screen being shared.
pub fn tiles_of(people: &[(String, bool)]) -> Vec<Tile> {
    people
        .iter()
        .flat_map(|(user, sharing)| {
            let person = Tile { key: user.clone(), kind: TileKind::Person, user: user.clone() };
            if *sharing { vec![person, Tile { key: format!("{user}:screen"), kind: TileKind::Screen, user: user.clone() }] } else { vec![person] }
        })
        .collect()
}

/// What the user chose: nothing yet (a screen share takes the stage by itself), the grid, or a tile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    #[default]
    Auto,
    Grid,
    Tile(String),
}

/// stagedKey: the tile on the stage, or None for the grid. A chosen tile that is gone leaves the choice to the view.
pub fn staged_key(tiles: &[Tile], choice: &Choice) -> Option<String> {
    match choice {
        Choice::Grid => None,
        Choice::Tile(key) if tiles.iter().any(|t| &t.key == key) => Some(key.clone()),
        _ => tiles.iter().find(|t| t.kind == TileKind::Screen).map(|t| t.key.clone()),
    }
}

/// pressTile: the tile on the stage goes back to the grid, any other takes the stage.
pub fn press_tile(tiles: &[Tile], choice: &Choice, key: &str) -> Choice {
    if staged_key(tiles, choice).as_deref() == Some(key) { Choice::Grid } else { Choice::Tile(key.to_string()) }
}

/// afterTiles: a screen share that just started takes the stage from a grid the user chose, and a chosen tile that is
/// gone is forgotten.
pub fn after_tiles(choice: &Choice, before: &[Tile], now: &[Tile]) -> Choice {
    match choice {
        Choice::Tile(key) => {
            if now.iter().any(|t| &t.key == key) {
                choice.clone()
            } else {
                Choice::Auto
            }
        }
        Choice::Grid => {
            let new_share = now.iter().any(|t| t.kind == TileKind::Screen && !before.iter().any(|b| b.key == t.key));
            if new_share { Choice::Auto } else { Choice::Grid }
        }
        Choice::Auto => Choice::Auto,
    }
}

/// tilePlaces: where each tile sits, for the faces' eyes: the staged one above the strip's middle (y -1), the others
/// along the strip; with no tile staged, the grid's cells.
pub fn tile_places(tiles: &[Tile], staged: Option<&str>, columns: usize) -> Vec<(f32, f32)> {
    match staged {
        Some(staged) => {
            let strip = tiles.iter().filter(|t| t.key != staged).count();
            let mut i = 0;
            tiles
                .iter()
                .map(|t| {
                    if t.key == staged {
                        ((strip as f32 - 1.) / 2., -1.)
                    } else {
                        i += 1;
                        ((i - 1) as f32, 0.)
                    }
                })
                .collect()
        }
        None => (0..tiles.len()).map(|i| ((i % columns.max(1)) as f32, (i / columns.max(1)) as f32)).collect(),
    }
}

/// eyesToward: where each person's face looks, toward the speaker's tile, within 1 each way; straight ahead for the
/// speaker, in silence, or for a screen.
pub fn eyes_toward(tiles: &[Tile], places: &[(f32, f32)], speaker: Option<&str>) -> Vec<(f32, f32)> {
    let speaker_at = speaker.and_then(|s| tiles.iter().position(|t| t.kind == TileKind::Person && t.user == s)).map(|i| places[i]);
    tiles
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let Some((sx, sy)) = speaker_at else { return (0., 0.) };
            if t.kind != TileKind::Person || Some(t.user.as_str()) == speaker {
                return (0., 0.);
            }
            let (dx, dy) = (sx - places[i].0, sy - places[i].1);
            let dist = (dx * dx + dy * dy).sqrt();
            if dist == 0. { (0., 0.) } else { ((dx / dist).clamp(-1., 1.), (dy / dist).clamp(-1., 1.)) }
        })
        .collect()
}

/// viewersOf: who watches a screen share, by the states' `watching`; the user too while they watch it, before the
/// gateway's echo.
pub fn viewers_of(sharer: &str, states: &[(String, Vec<String>)], me: Option<(&str, &[String])>) -> Vec<String> {
    let mut viewers: Vec<String> = states
        .iter()
        .filter(|(user, watching)| {
            let list: &[String] = match me {
                Some((id, mine)) if id == user => mine,
                _ => watching,
            };
            user != sharer && list.iter().any(|w| w == sharer)
        })
        .map(|(u, _)| u.clone())
        .collect();
    if let Some((id, mine)) = me {
        if id != sharer && mine.iter().any(|w| w == sharer) && !viewers.iter().any(|v| v == id) {
            viewers.push(id.to_string());
        }
    }
    viewers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(people: &[(&str, bool)]) -> Vec<Tile> {
        tiles_of(&people.iter().map(|(u, s)| (u.to_string(), *s)).collect::<Vec<_>>())
    }

    #[test]
    fn a_screen_takes_the_stage_until_the_user_chooses() {
        let tiles = t(&[("a", false), ("b", true)]);
        assert_eq!(tiles.len(), 3);
        assert_eq!(staged_key(&tiles, &Choice::Auto).as_deref(), Some("b:screen"));
        assert_eq!(staged_key(&tiles, &Choice::Grid), None);
        assert_eq!(press_tile(&tiles, &Choice::Auto, "b:screen"), Choice::Grid);
        assert_eq!(press_tile(&tiles, &Choice::Auto, "a"), Choice::Tile("a".into()));
        assert_eq!(staged_key(&t(&[("a", false)]), &Choice::Auto), None);
    }

    #[test]
    fn a_new_share_takes_the_stage_back_from_the_grid() {
        let before = t(&[("a", false), ("b", false)]);
        let now = t(&[("a", false), ("b", true)]);
        assert_eq!(after_tiles(&Choice::Grid, &before, &now), Choice::Auto);
        assert_eq!(after_tiles(&Choice::Grid, &now, &now), Choice::Grid);
        assert_eq!(after_tiles(&Choice::Tile("c".into()), &now, &now), Choice::Auto);
    }

    #[test]
    fn places_put_the_stage_above_the_strips_middle() {
        let tiles = t(&[("a", false), ("b", true), ("c", false)]);
        let places = tile_places(&tiles, Some("b:screen"), 2);
        // a, b, b's screen (staged), c: the strip is a, b, c, and the stage above its middle.
        assert_eq!(places[1], (1., 0.));
        assert_eq!(places[2], (1., -1.));
        assert_eq!(places[3], (2., 0.));
        let grid = tile_places(&tiles, None, 2);
        assert_eq!(grid[3], (1., 1.));
    }

    #[test]
    fn viewers_are_those_who_watch_the_share() {
        let states = vec![("a".to_string(), vec!["s".to_string()]), ("b".to_string(), vec![]), ("s".to_string(), vec!["s".to_string()])];
        assert_eq!(viewers_of("s", &states, None), vec!["a".to_string()]);
        let mine = vec!["s".to_string()];
        assert_eq!(viewers_of("s", &states, Some(("b", &mine))), vec!["a".to_string(), "b".to_string()]);
    }
}
