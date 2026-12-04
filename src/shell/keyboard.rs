//! lib/keyboard.ts and KeyboardLayer.svelte: the app's keyboard. Shortcuts with a modifier work wherever the keys are,
//! but over a dialog or a menu, whose keys they stay: ⌘ on macOS or Ctrl elsewhere with 1 to 9 for the focused pane's
//! tabs.
use gpui::Context;

use crate::shell::AppView;
use crate::shell::pane;

/// tabAt: the tab a digit picks, by its place; -1 the last.
pub(crate) fn tab_at<T>(tabs: &[T], index: i32) -> Option<&T> {
    if index < 0 { tabs.last() } else { tabs.get(index as usize) }
}

/// tabDigit: the digit that, with ⌘ or Ctrl, picks the tab at `index` of `count` open ones, as the keys read it: 1 to 8
/// for the first eight, 9 for the last one after them. None for a tab between the eighth and the last, which no digit
/// picks.
pub(crate) fn tab_digit(index: usize, count: usize) -> Option<usize> {
    if index >= count {
        return None;
    }
    if index < 8 {
        return Some(index + 1);
    }
    (index == count - 1).then_some(9)
}

/// TabBar's keysOf (#420): the key a tab shows in its trailing slot, on macOS alone; elsewhere the tabs show none.
pub(crate) fn tab_keys(index: usize, count: usize, mac: bool) -> Option<String> {
    tab_digit(index, count).filter(|_| mac).map(|d| format!("⌘{d}"))
}

impl AppView {
    /// run's "tab": the focused pane's tab the digit picks, shown as a click on it shows it, under the Friends view too
    /// (the focused pane's tabs are still there).
    pub(crate) fn open_tab_at(&mut self, index: i32, cx: &mut Context<Self>) {
        let Some(leaf) = pane::find_leaf(&self.root, &self.focused) else { return };
        if let Some(id) = tab_at(&leaf.tabs, index).map(|t| t.channel_id.clone()) {
            self.activate_tab(&id, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minus_one_is_the_last_tab_and_a_tab_past_the_end_is_none() {
        assert_eq!(tab_at(&["a", "b", "c"], -1), Some(&"c"));
        assert_eq!(tab_at(&["a", "b", "c"], 0), Some(&"a"));
        assert_eq!(tab_at(&["a", "b"], 4), None);
        assert_eq!(tab_at::<&str>(&[], -1), None);
    }

    #[test]
    fn the_first_eight_tabs_have_1_to_8_the_last_one_after_them_9_and_those_between_none() {
        let digits = |count: usize| (0..count).map(|i| tab_digit(i, count)).collect::<Vec<_>>();
        assert_eq!(digits(1), [Some(1)]);
        assert_eq!(digits(8), (1..=8).map(Some).collect::<Vec<_>>());
        assert_eq!(digits(9), (1..=9).map(Some).collect::<Vec<_>>());
        let mut twelve: Vec<_> = (1..=8).map(Some).collect();
        twelve.extend([None, None, None, Some(9)]);
        assert_eq!(digits(12), twelve);
        // A place with no tab has none.
        assert_eq!((tab_digit(0, 0), tab_digit(3, 3)), (None, None));
    }

    // A tab's digit is one that picks it: the binding's index, through tabAt, lands on that tab.
    #[test]
    fn a_tabs_digit_is_one_that_picks_it() {
        let index_of = |digit: usize| if digit == 9 { -1 } else { digit as i32 - 1 };
        for count in [1, 3, 8, 9, 12] {
            let tabs: Vec<usize> = (0..count).collect();
            for at in 0..count {
                if let Some(digit) = tab_digit(at, count) {
                    assert_eq!(tab_at(&tabs, index_of(digit)), Some(&at), "{at} of {count}");
                }
            }
        }
    }

    // On macOS each tab shows its ⌘ digit; elsewhere, and on a tab no digit picks, none.
    #[test]
    fn macos_tabs_show_their_cmd_digit_and_the_others_none() {
        assert_eq!(tab_keys(0, 3, true).as_deref(), Some("⌘1"));
        assert_eq!(tab_keys(11, 12, true).as_deref(), Some("⌘9"));
        assert_eq!(tab_keys(9, 12, true), None);
        assert_eq!(tab_keys(0, 3, false), None);
    }
}
