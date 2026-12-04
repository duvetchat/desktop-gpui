//! lib/keyboard.ts and KeyboardLayer.svelte: the app's keyboard. Shortcuts with a modifier work wherever the keys are,
//! but over a dialog or a menu, whose keys they stay: ⌘ on macOS or Ctrl elsewhere with 1 to 9 for the focused pane's
//! tabs; Alt with ↓ or ↑ for its next or previous tab, and Alt+Shift+↓ for the next chat with unread messages; ⌘/ or
//! Ctrl+/ for the sheet of shortcuts, which Esc closes before the key does anything else.
use std::collections::HashSet;
use std::time::Duration;

use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, KeyContext, Keystroke, ParentElement,
    StatefulInteractiveElement, Styled, Subscription, Window, deferred, div, prelude::FluentBuilder, px,
};

use crate::auth::mascot::mascot;
use crate::auth_form::Mood;
use crate::i18n::{Piece, rich, t};
use crate::permissions::shown_rooms;
use crate::shell::AppView;
use crate::shell::pane::{self, OpenHow};
use crate::shell::{conversation_quiet, room_quiet};
use crate::store::state::State;
use crate::store::store;
use crate::theme::{Theme, faces, radius, theme};
use crate::ui;
use crate::ui::toast::Kind;

/// KeyboardLayer's own state: whether the sheet of shortcuts shows (`help`), and the window's keys it hears first.
#[derive(Default)]
pub(crate) struct Keyboard {
    pub(crate) help: bool,
    pub(crate) hearing: Option<Subscription>,
}

/// KeyboardLayer listens before the chats do (the window's keydown, in its capture phase): this window's keys come to
/// layer_key before any binding or listener hears them, and those it takes go no further. Other windows' keys (the
/// pop-outs') aren't its.
pub(crate) fn hear_keys(window: &mut Window, cx: &mut Context<AppView>) -> Subscription {
    let view = cx.entity().downgrade();
    let main = window.window_handle();
    cx.intercept_keystrokes(move |ev, window, cx| {
        if window.window_handle() == main {
            let _ = view.update(cx, |this, cx| this.layer_key(&ev.keystroke, &ev.context_stack, window, cx));
        }
    })
}

/// A line of the shortcuts sheet: what it does, its single keys while navigating (`nav`), and the shortcut with a
/// modifier that always works (`always`), when there's one (KeyboardLayer's Action).
#[derive(Debug, PartialEq)]
pub(crate) struct SheetLine {
    pub(crate) what: String,
    pub(crate) nav: Option<Vec<String>>,
    pub(crate) always: Option<Vec<String>>,
}

/// The sheet's groups, by place (KeyboardLayer's groups). The modifiers are words elsewhere (German writes Strg) and
/// macOS's symbols there; the single keys are keys.
pub(crate) fn sheet_groups(mac: bool) -> [(String, Vec<SheetLine>); 2] {
    let (m, alt, shift) = if mac { ("⌘".to_string(), "⌥".to_string(), "⇧".to_string()) } else { (t("keys_ctrl"), t("keys_alt"), t("keys_shift")) };
    let (m, alt, shift, esc) = (m.as_str(), alt.as_str(), shift.as_str(), t("keys_esc"));
    let keys = |k: &[&str]| Some(k.iter().map(|k| k.to_string()).collect::<Vec<_>>());
    let line = |what: &str, nav: Option<Vec<String>>, always: Option<Vec<String>>| SheetLine { what: t(what), nav, always };
    [
        (
            t("keys_go_to"),
            vec![
                line("keys_anything", None, keys(&[m, "K"])),
                line("keys_open_chat", keys(&["1–9"]), keys(&[m, "1–9"])),
                line("keys_chat_step", keys(&["J", "K"]), keys(&[alt, "↓", "↑"])),
                line("keys_next_unread", keys(&["u"]), keys(&[alt, shift, "↓"])),
                line("keys_mark", keys(&["f"]), None),
            ],
        ),
        (
            t("keys_messages"),
            vec![
                line("keys_leave_box", keys(&[esc.as_str()]), None),
                line("keys_message_step", keys(&["j", "k"]), None),
                line("keys_newest", keys(&["G"]), None),
                line("keys_reply", keys(&["r"]), None),
                line("keys_edit", keys(&["e"]), None),
                line("keys_write", keys(&["i"]), None),
            ],
        ),
    ]
}

/// The keycaps snippet: a set of keys, faded while they don't work yet (keyboard navigation off).
fn keycaps(keys: &[String], dim: bool, th: &Theme) -> Div {
    div().flex().items_center().gap(px(4.)).when(dim, |d| d.opacity(0.4)).children(keys.iter().map(|k| {
        div()
            .h(px(24.))
            .min_w(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .px(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_b_3()
            .border_color(th.c.line)
            .bg(th.c.card)
            .shadow(th.shadow.raised.clone())
            .text_size(px(12.))
            .line_height(px(12.))
            .font_weight(FontWeight::BOLD)
            .text_color(th.c.ink)
            .child(k.clone())
    }))
}

/// Rich with the sheet's two tags: a sentence's words (its own, keys_either's "or") between the single keys and the
/// shortcut. A flex row drops the spaces around them, as the page's does.
fn with_keys(key: &str, single: Option<Div>, shortcut: Option<Div>) -> Vec<AnyElement> {
    let (mut single, mut shortcut) = (single, shortcut);
    rich(&t(key))
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Tag(name, _) if name == "single" => single.take().map(IntoElement::into_any_element),
            Piece::Tag(name, _) if name == "shortcut" => shortcut.take().map(IntoElement::into_any_element),
            Piece::Tag(_, words) | Piece::Plain(words) => Some(words.trim().to_string()).filter(|w| !w.is_empty()).map(|w| div().child(w).into_any_element()),
        })
        .collect()
}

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

    /// The sheet of shortcuts shows or hides (run's "help").
    pub(crate) fn toggle_help(&mut self, cx: &mut Context<Self>) {
        self.keyboard.help = !self.keyboard.help;
        cx.notify();
    }

    /// KeyboardLayer's onKeydown, before anything else hears the key: with the shortcuts shown, Esc closes them and goes
    /// no further, the message box's own Esc (a reply's, its menu's) and a dialog's included.
    fn layer_key(&mut self, ks: &Keystroke, _: &[KeyContext], _: &mut Window, cx: &mut Context<Self>) {
        if self.keyboard.help && ks.key == "escape" {
            cx.stop_propagation();
            self.toggle_help(cx);
        }
    }

    /// The sheet of shortcuts: at the top, over the oldest messages (the cursor starts at the newest, at the bottom),
    /// the mascot peeking over its edge; its two groups side by side from 640 px, one above the other under it; the
    /// single keys faded while keyboard navigation is off, which its note says.
    pub(crate) fn help_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.keyboard.help {
            return None;
        }
        let th = theme(cx).clone();
        let vp = window.viewport_size();
        let nav_on = self.layout.keyboard_navigation;
        let mac = cfg!(target_os = "macos");
        let m = if mac { "⌘".to_string() } else { t("keys_ctrl") };
        let groups = sheet_groups(mac).into_iter().map(|(title, lines)| {
            let rows = lines.into_iter().map(|line| {
                let single = line.nav.map(|k| keycaps(&k, !nav_on, &th));
                let shortcut = line.always.map(|k| keycaps(&k, false, &th));
                let keys = if single.is_some() && shortcut.is_some() { with_keys("keys_either", single, shortcut) } else { single.or(shortcut).into_iter().map(IntoElement::into_any_element).collect() };
                div()
                    .min_h(px(36.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(4.))
                    .child(div().min_w_0().flex_1().text_size(px(13.)).text_color(th.c.ink).child(line.what))
                    .child(div().flex().flex_none().items_center().gap(px(6.)).text_size(px(11.)).text_color(th.c.ink2).children(keys))
            });
            // The sunk well, its inset shadow drawn as a darker top edge (shadow-duvet-press).
            let edge = crate::theme::mix_alpha(gpui::black(), if th.mode == crate::theme::Mode::Light { 0.08 } else { 0.35 });
            div()
                .flex_1()
                .min_w_0()
                .p(px(12.))
                .rounded(px(14.))
                .bg(th.c.sunk)
                .border_t_1()
                .border_color(edge)
                .child(div().mb(px(8.)).px(px(4.)).text_size(px(13.)).font_weight(FontWeight::BOLD).text_color(th.c.ink2).child(title))
                .child(div().flex().flex_col().children(rows))
        });
        let wide = vp.width >= px(640.);
        let (bg, ink) = (th.c.bg, th.c.ink);
        let close = ui::lit(div().id("keys-sheet-close"))
            .size(px(32.))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .cursor_pointer()
            .lit_hover(move |s| s.bg(bg).text_color(ink))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_help(cx)))
            .child(ui::lit_lucide("x", 16., th.c.ink2, th.c.ink));
        let card = div()
            .id("keys-sheet")
            .occlude()
            .relative()
            .w(px(760.).min(vp.width - px(32.)))
            .px(px(20.))
            .pt(px(20.))
            .pb(px(16.))
            .rounded(radius::CARD)
            .bg(th.c.card)
            .shadow(th.shadow.float.clone())
            .text_color(th.c.ink)
            .font_family(faces::SANS)
            .child(div().absolute().top(px(-44.)).left(px(28.)).child(mascot(Mood::Awake, 0.4, th.mode, px(64.))))
            .child(
                div()
                    .mb(px(16.))
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(div().text_size(px(16.)).line_height(px(24.)).font_weight(FontWeight::BOLD).child(t("keys_sheet_title")))
                            .child(div().mt(px(2.)).text_size(px(13.)).text_color(th.c.ink2).child(t(if nav_on { "keys_sheet_note_on" } else { "keys_sheet_note_off" }))),
                    )
                    .child(close),
            )
            .child(div().flex().gap(px(12.)).when(!wide, |d| d.flex_col()).children(groups))
            .child(
                div()
                    .mt(px(12.))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(th.c.ink2)
                    .children(with_keys("keys_sheet_again", Some(keycaps(&["?".to_string()], !nav_on, &th)), Some(keycaps(&[m, "/".to_string()], false, &th)))),
            );
        // Over the chats and their popovers' place, under the dialogs (z-[350]).
        Some(deferred(div().absolute().top(px(96.)).left_0().w(vp.width).flex().justify_center().child(card)).with_priority(350).into_any_element())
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

    // KeyboardLayer's groups: Go to's five lines and Messages' six, each with its single keys and its shortcut; macOS's
    // modifiers as symbols, the other systems' as their words.
    #[test]
    fn the_sheet_lists_each_action_with_its_single_keys_and_its_shortcut() {
        let keys = |k: &[&str]| Some(k.iter().map(|k| k.to_string()).collect::<Vec<_>>());
        let [(go, to), (messages, lines)] = sheet_groups(true);
        assert_eq!((go, messages), (t("keys_go_to"), t("keys_messages")));
        assert_eq!(to, [
            SheetLine { what: t("keys_anything"), nav: None, always: keys(&["⌘", "K"]) },
            SheetLine { what: t("keys_open_chat"), nav: keys(&["1–9"]), always: keys(&["⌘", "1–9"]) },
            SheetLine { what: t("keys_chat_step"), nav: keys(&["J", "K"]), always: keys(&["⌥", "↓", "↑"]) },
            SheetLine { what: t("keys_next_unread"), nav: keys(&["u"]), always: keys(&["⌥", "⇧", "↓"]) },
            SheetLine { what: t("keys_mark"), nav: keys(&["f"]), always: None },
        ]);
        let single: Vec<_> = lines.iter().map(|l| (l.what.clone(), l.nav.clone(), l.always.is_none())).collect();
        let esc = t("keys_esc");
        let want = [("keys_leave_box", vec![esc.as_str()]), ("keys_message_step", vec!["j", "k"]), ("keys_newest", vec!["G"]), ("keys_reply", vec!["r"]), ("keys_edit", vec!["e"]), ("keys_write", vec!["i"])];
        assert_eq!(single, want.iter().map(|(what, k)| (t(what), keys(k), true)).collect::<Vec<_>>());
        let [(_, to), _] = sheet_groups(false);
        let (ctrl, alt, shift) = (t("keys_ctrl"), t("keys_alt"), t("keys_shift"));
        assert_eq!((to[0].always.clone(), to[2].always.clone()), (keys(&[ctrl.as_str(), "K"]), keys(&[alt.as_str(), "↓", "↑"])));
        assert_eq!(to[3].always, keys(&[alt.as_str(), shift.as_str(), "↓"]));
    }

    // with_keys puts the keys in their tags' places: every language's two sentences hold both, in its own order.
    #[test]
    fn every_languages_sentences_hold_both_sets_of_keys() {
        let words = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/messages");
        let mut files = 0;
        for file in std::fs::read_dir(words).unwrap() {
            let path = file.unwrap().path();
            if path.file_name().is_some_and(|n| n == "descriptions.json") {
                continue;
            }
            let text: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            for key in ["keys_either", "keys_sheet_again"] {
                let mut tags: Vec<String> = rich(text[key].as_str().unwrap()).into_iter().filter_map(|p| if let Piece::Tag(name, _) = p { Some(name) } else { None }).collect();
                tags.sort();
                assert_eq!(tags, ["shortcut", "single"], "{key} in {path:?}");
            }
            files += 1;
        }
        assert!(files >= 17);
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
