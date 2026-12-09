//! lib/message-window.ts (#865): what a chat's list keeps once its reader rests: the messages in view, and WINDOW_MARGIN
//! more out of view on the way the reader was going. The others go from the chat's list, and load again, with the list's
//! loading rows, as the reader comes back to them. Rows past the view on the other way stay too, as many as keep the
//! list from asking at once for the page the window just let go of: it asks once it shows an item within 2 of its ends
//! (pages_for), where the source asks once its loading row is in view.

/// How many messages a list keeps out of view, on the way its reader goes.
pub const WINDOW_MARGIN: usize = 25;
/// How long a list waits after its last scroll or change before it keeps only its window (ms).
pub const WINDOW_REST_MS: u64 = 1_000;
/// The rows kept above the view while the reader goes down: the item above the messages and these two keep the list's
/// top three items out of view, the older page's trigger.
const BEHIND_ABOVE: usize = 2;
/// The rows kept below the view while the reader goes up: with the row under the messages and the room under them, the
/// list's last items stay out of view, the newer page's trigger.
const BEHIND_BELOW: usize = 1;

/// The way a reader goes: toward older messages, up the list, or newer ones, down it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Heading {
    #[default]
    Up,
    Down,
}

/// keyHeading: the way a key that scrolls the list, or moves along its rows, goes (GPUI's names); none for any other.
/// Space isn't one: the port's list leaves it to the message box.
pub fn key_heading(key: &str) -> Option<Heading> {
    match key {
        "pageup" | "up" | "home" => Some(Heading::Up),
        "pagedown" | "down" | "end" => Some(Heading::Down),
        _ => None,
    }
}

/// windowRows: the rows a list keeps of its `count` rows (indices, oldest first), its reader seeing those from `first`
/// to `last`: those, and `ahead` more above them while the reader goes up, or below them while they go down (WINDOW_MARGIN
/// at a rest; all of them as a page lands, #871), and the few past them the other way. At its bottom, a list keeps all
/// of its bottom and goes up from there. A row that must stay (`stays`: a video playing, the list's keyboard focus)
/// keeps itself and the rows between it and the window. None when every row stays.
pub fn window_rows(count: usize, first: usize, last: usize, heading: Heading, at_bottom: bool, stays: impl Fn(usize) -> bool, ahead: usize) -> Option<(usize, usize)> {
    if last < first || last >= count {
        return None;
    }
    let up = at_bottom || heading == Heading::Up;
    let mut from = first.saturating_sub(if up { ahead } else { BEHIND_ABOVE });
    let mut to = if at_bottom { count - 1 } else { last.saturating_add(if up { BEHIND_BELOW } else { ahead }).min(count - 1) };
    if let Some(row) = (0..from).find(|row| stays(*row)) {
        from = row;
    }
    if let Some(row) = (to + 1..count).rev().find(|row| stays(*row)) {
        to = row;
    }
    (from > 0 || to < count - 1).then_some((from, to))
}

/// windowEnds: the window's ends as messages of the chat's list (`listed`: not one being sent, nor a bot's ephemeral
/// message, which no page brings), from the rows' IDs (oldest first): the oldest kept, none where nothing older goes,
/// and the newest kept, none where nothing newer goes. None when nothing would go.
pub fn window_ends(ids: &[&str], (from, to): (usize, usize), listed: impl Fn(&str) -> bool) -> Option<(Option<String>, Option<String>)> {
    let kept = ids.get(from..=to)?;
    let oldest = if from > 0 { kept.iter().find(|id| listed(**id)).map(|id| id.to_string()) } else { None };
    let newest = if to + 1 < ids.len() { kept.iter().rev().find(|id| listed(**id)).map(|id| id.to_string()) } else { None };
    (oldest.is_some() || newest.is_some()).then_some((oldest, newest))
}

#[cfg(test)]
mod tests {
    use super::*;

    // The rows kept up: those in view, 25 above and one below; down: 25 below and two above (two rows keep the port's
    // older page from being asked at once, one row the newer); at the bottom, all of the bottom and 25 above.
    #[test]
    fn the_window_keeps_the_rows_in_view_and_25_the_way_the_reader_goes() {
        let none = |_| false;
        assert_eq!(window_rows(300, 100, 112, Heading::Up, false, none, WINDOW_MARGIN), Some((75, 113)));
        assert_eq!(window_rows(300, 10, 22, Heading::Up, false, none, WINDOW_MARGIN), Some((0, 23)));
        assert_eq!(window_rows(300, 100, 112, Heading::Down, false, none, WINDOW_MARGIN), Some((98, 137)));
        assert_eq!(window_rows(300, 280, 292, Heading::Down, false, none, WINDOW_MARGIN), Some((278, 299)));
        assert_eq!(window_rows(100, 80, 99, Heading::Down, true, none, WINDOW_MARGIN), Some((55, 99)));
        // Nothing goes: every row stays.
        assert_eq!(window_rows(30, 3, 28, Heading::Up, false, none, WINDOW_MARGIN), None);
        assert_eq!(window_rows(30, 3, 20, Heading::Up, true, none, WINDOW_MARGIN), None);
        // A view that isn't in the rows.
        assert_eq!(window_rows(30, 20, 3, Heading::Up, false, none, WINDOW_MARGIN), None);
        assert_eq!(window_rows(30, 3, 30, Heading::Up, false, none, WINDOW_MARGIN), None);
    }

    // #871: as a page lands, the rows behind the reader go and all those ahead stay: the page just loaded among them.
    #[test]
    fn as_a_page_lands_every_row_ahead_stays() {
        let none = |_| false;
        assert_eq!(window_rows(300, 100, 112, Heading::Up, false, none, usize::MAX), Some((0, 113)));
        assert_eq!(window_rows(300, 100, 112, Heading::Down, false, none, usize::MAX), Some((98, 299)));
        // At its bottom nothing goes, as nothing is behind the reader; nor when the only rows behind are those that stay.
        assert_eq!(window_rows(100, 80, 99, Heading::Down, true, none, usize::MAX), None);
        assert_eq!(window_rows(300, 100, 298, Heading::Up, false, none, usize::MAX), None);
        // A row that must stay behind the reader still keeps itself and those between.
        assert_eq!(window_rows(300, 100, 112, Heading::Up, false, |row| row == 200, usize::MAX), Some((0, 200)));
    }

    // A row that must stay keeps itself and those between it and the window.
    #[test]
    fn a_row_that_must_stay_keeps_the_rows_between_it_and_the_window() {
        assert_eq!(window_rows(300, 100, 112, Heading::Up, false, |row| row == 10 || row == 250, WINDOW_MARGIN), Some((10, 250)));
        assert_eq!(window_rows(300, 100, 112, Heading::Down, false, |row| row == 50, WINDOW_MARGIN), Some((50, 137)));
        assert_eq!(window_rows(300, 100, 112, Heading::Down, false, |row| row == 0 || row == 299, WINDOW_MARGIN), None);
    }

    // The ends as listed messages: none on a side where nothing goes, and messages being sent are no end.
    #[test]
    fn the_window_ends_are_listed_messages() {
        let ids = ["a", "b", "c", "d", "e", "sending"];
        let listed = |id: &str| id != "sending";
        assert_eq!(window_ends(&ids, (1, 3), listed), Some((Some("b".to_string()), Some("d".to_string()))));
        assert_eq!(window_ends(&ids, (0, 3), listed), Some((None, Some("d".to_string()))));
        assert_eq!(window_ends(&ids, (2, 5), listed), Some((Some("c".to_string()), None)));
        assert_eq!(window_ends(&ids, (0, 5), listed), None);
        // A window of only messages being sent has no listed end to keep from.
        assert_eq!(window_ends(&["a", "x", "y"], (1, 2), |id| id == "a"), None);
    }

    #[test]
    fn the_keys_say_which_way_the_reader_goes() {
        for k in ["pageup", "up", "home"] {
            assert_eq!(key_heading(k), Some(Heading::Up), "{k}");
        }
        for k in ["pagedown", "down", "end"] {
            assert_eq!(key_heading(k), Some(Heading::Down), "{k}");
        }
        for k in ["space", "enter", "left", "tab"] {
            assert_eq!(key_heading(k), None, "{k}");
        }
    }
}
