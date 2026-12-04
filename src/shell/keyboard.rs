//! lib/keyboard.ts and KeyboardLayer.svelte: the app's keyboard. Shortcuts with a modifier work wherever the keys are,
//! but over a dialog or a menu, whose keys they stay: ⌘ on macOS or Ctrl elsewhere with 1 to 9 for the focused pane's
//! tabs; Alt with ↓ or ↑ for its next or previous tab, and Alt+Shift+↓ for the next chat with unread messages.
use std::collections::HashSet;
use std::time::Duration;

use gpui::Context;

use crate::i18n::t;
use crate::permissions::shown_rooms;
use crate::shell::AppView;
use crate::shell::pane::{self, OpenHow};
use crate::shell::{conversation_quiet, room_quiet};
use crate::store::state::State;
use crate::store::store;
use crate::ui::toast::Kind;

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

/// nextUnread: the place in `order` of the first chat with unread messages after the one shown, going round; none when
/// the only ones are the one shown.
pub(crate) fn next_unread(order: &[&str], unread: &HashSet<String>, shown: Option<&str>) -> Option<usize> {
    let n = order.len() as isize;
    let start = shown.and_then(|s| order.iter().position(|id| *id == s)).map_or(-1, |at| at as isize);
    (1..=n).map(|i| ((start + i + n) % n) as usize).find(|&at| Some(order[at]) != shown && unread.contains(order[at]))
}

/// The page's unreadOrder and unreadChats: every conversation, then each Space's rooms, as the store has them, each
/// room with its Space; and those of them with unread messages, but the quiet ones (shownUnreadConversations,
/// shownUnreadRooms).
fn chats_and_unread(st: &State) -> (Vec<(String, Option<String>)>, HashSet<String>) {
    let levels = &st.notification_levels;
    let mut chats: Vec<(String, Option<String>)> = st.conversations.iter().map(|c| (c.id.clone(), None)).collect();
    let mut unread: HashSet<String> = st.unread_conversations.iter().filter(|c| !conversation_quiet(levels, c)).cloned().collect();
    for space in &st.spaces {
        for room in shown_rooms(space) {
            chats.push((room.id.clone(), Some(space.id.clone())));
            if st.unread_rooms.contains(&room.id) && !room_quiet(levels, &space.id, space.default_notifications, &room.id) {
                unread.insert(room.id.clone());
            }
        }
    }
    (chats, unread)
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

    /// run's "unread": the next chat with unread messages after the one shown, opened as its row opens it (openChat); with
    /// none, a note says so for 2 s.
    pub(crate) fn open_next_unread(&mut self, cx: &mut Context<Self>) {
        let (chats, unread) = chats_and_unread(&store(cx).read(cx).state);
        let order: Vec<&str> = chats.iter().map(|(id, _)| id.as_str()).collect();
        match next_unread(&order, &unread, self.active_channel().as_deref()).map(|at| chats[at].clone()) {
            Some((id, None)) => self.open_conversation(&id, OpenHow::Here, cx),
            Some((id, Some(space))) => self.open_room(&space, &id, OpenHow::Here, cx),
            None => self.toast_with(t("shell_nothing_unread"), Kind::Info, Duration::from_millis(2000), None, cx),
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

    #[test]
    fn the_next_unread_chat_is_the_first_after_the_one_shown_going_round() {
        let order = ["a", "b", "c", "d"];
        let set = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<HashSet<_>>();
        assert_eq!(next_unread(&order, &set(&["a", "d"]), Some("b")), Some(3));
        assert_eq!(next_unread(&order, &set(&["a"]), Some("c")), Some(0));
        assert_eq!(next_unread(&order, &set(&["c"]), None), Some(2));
        // A chat shown that isn't in the order starts from the top.
        assert_eq!(next_unread(&order, &set(&["b"]), Some("x")), Some(1));
    }

    #[test]
    fn nothing_is_next_when_only_the_chat_shown_is_unread_or_none_is() {
        let order = ["a", "b", "c", "d"];
        assert_eq!(next_unread(&order, &HashSet::from(["b".to_string()]), Some("b")), None);
        assert_eq!(next_unread(&order, &HashSet::new(), Some("b")), None);
        assert_eq!(next_unread(&[], &HashSet::from(["b".to_string()]), None), None);
    }

    // The chats in the column's order, the conversations first, then each Space's rooms; the quiet ones aren't unread.
    #[test]
    fn the_chats_go_conversations_first_then_each_spaces_rooms_and_quiet_ones_arent_unread() {
        use crate::model::{Conversation, GatewayMember, GatewayRoom, Space};
        let mut st = State::default();
        st.conversations = ["c1", "c2"].map(|id| Conversation { id: id.into(), ..Default::default() }).to_vec();
        let room = |id: &str| GatewayRoom { id: id.into(), ..Default::default() };
        let me = Some(GatewayMember { user_id: "me".into(), ..Default::default() });
        st.spaces = vec![Space { id: "s".into(), owner_id: "me".into(), member: me, rooms: vec![room("r1"), room("r2")], ..Default::default() }];
        st.unread_rooms = HashSet::from(["r1".to_string(), "r2".to_string()]);
        st.unread_conversations = HashSet::from(["c2".to_string()]);
        st.notification_levels.insert("r1".into(), 2);
        let (chats, unread) = chats_and_unread(&st);
        let ids: Vec<&str> = chats.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["c1", "c2", "r1", "r2"]);
        assert_eq!((chats[0].1.as_deref(), chats[3].1.as_deref()), (None, Some("s")));
        assert_eq!(unread, HashSet::from(["c2".to_string(), "r2".to_string()]));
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
