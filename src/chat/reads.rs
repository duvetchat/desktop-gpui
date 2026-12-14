//! A chat's read state as a pane shows it: its unread mark, its «new messages» line and its acks, as the source's
//! PaneView (a room's) and ConversationView (a conversation's) keep them with MessageList, lib/jumps.ts and lib/arrivals.ts.
//!
//! A chat is read only at the bottom of a list that reaches its newest message, while the panes show and the window is
//! focused (`pageVisible`). Opening it takes its unread mark off, and an unread one opens at its line; what someone else
//! sends while the reader is away from the bottom, or the window is, puts the line after the newest message they saw. A
//! list at its bottom goes to that line, and follows what comes with the window away only while the line stays in view.
//! Leaving it at its bottom acks it, and leaving it above its newest messages with a line leaves it unread.

use std::collections::{BTreeMap, HashMap, HashSet};

use gpui::{Context, ListOffset, ListState, px};

use crate::chat::model::GatewayMessage;
use crate::shell::AppView;
use crate::shell::pane::PaneLeaf;
use crate::store::state::{RoomList, State};
use crate::store::store;

/// readWhenLeft: whether a chat counts as read once left: the newest message its list has is read (this pane acked it, or
/// the read position is there already) and is the chat's newest, which after a jump, while newer messages are still to
/// load below its pages, only one that came live past those pages is.
pub(crate) fn read_when_left(newest: &str, more_below: bool, loaded_below_to: &str, acked: Option<&str>, read_up_to: Option<&str>) -> bool {
    let chats_newest = !more_below || newest > loaded_below_to;
    chats_newest && (acked == Some(newest) || read_up_to.unwrap_or("") >= newest)
}

/// leaving: what leaving a chat's list does, as (ack, unread). It acks the newest message only from the bottom of a list
/// that reaches it (the bottom of a jump's pages is no sign of having read them), and the chat stays unread when it has a
/// line and isn't read once left.
pub(crate) fn leaving(at_bottom: bool, newest: &str, more_below: bool, loaded_below_to: &str, unread_after: Option<&str>, acked: Option<&str>, read_up_to: Option<&str>) -> (bool, bool) {
    let ack = at_bottom && !more_below && !newest.is_empty();
    let read = read_when_left(newest, more_below, loaded_below_to, if ack { Some(newest) } else { acked }, read_up_to);
    (ack, unread_after.is_some() && !read)
}

/// dividerPastWindow: where the line goes once someone else's message came past a jump's pages, which the list shows only
/// when the pages below reach it: after the read position, or above everything ("0") when there's none. None when nothing
/// like that came: the user's own messages, one still being sent, a message the read position covers.
pub(crate) fn divider_past_window(messages: &[GatewayMessage], loaded_below_to: &str, me: Option<&str>, read_up_to: Option<&str>) -> Option<String> {
    let news = messages.iter().any(|m| m.id.as_str() > loaded_below_to && !m.is_pending() && Some(m.author().as_str()) != me && m.id.as_str() > read_up_to.unwrap_or(""));
    news.then(|| read_up_to.unwrap_or("0").to_string())
}

/// listEnd: a list's newest end: how many messages it has, its newest confirmed one (its ID and author), and how many are
/// being sent, whose IDs are their nonces and say nothing of when.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ListEnd {
    count: usize,
    newest: Option<(String, String)>,
    sending: usize,
}

impl ListEnd {
    pub(crate) fn of(messages: &[GatewayMessage]) -> Self {
        let mut end = ListEnd { count: messages.len(), ..Default::default() };
        for m in messages {
            if m.is_pending() {
                end.sending += 1;
            } else if end.newest.as_ref().is_none_or(|(id, _)| m.id > *id) {
                end.newest = Some((m.id.clone(), m.author()));
            }
        }
        end
    }

    fn newest_id(&self) -> Option<&str> {
        self.newest.as_ref().map(|(id, _)| id.as_str())
    }
}

/// arrival, and arrivalAction's «unread»: someone else's message came to the list's newest end while the reader doesn't
/// follow it (away from its bottom, or with the window away), at the chat's newest messages rather than below a jump's
/// pages (newer_below), and past what they read (read_up_to: a conversation's read position, which a seen call's notice
/// moves). A message this window sends, which takes the list down to it, isn't one; nor are the user's own that come some
/// other way.
pub(crate) fn came_unread(before: &ListEnd, after: &ListEnd, me: Option<&str>, following: bool, newer_below: bool, read_up_to: Option<&str>) -> bool {
    if before.count == 0 || after.count <= before.count || after.sending > before.sending {
        return false;
    }
    let Some((id, author)) = after.newest.as_ref() else { return false };
    if before.newest_id().is_some_and(|b| id.as_str() <= b) || newer_below || following || read_up_to.is_some_and(|r| id.as_str() <= r) {
        return false;
    }
    Some(author.as_str()) != me
}

/// MessageList's line: the index, oldest first, of the oldest message newer than `after`, the read position it goes after
/// ("0": above all of them). Messages being sent count as newer. None when no message is.
pub(crate) fn unread_from(messages: &[GatewayMessage], after: &str) -> Option<usize> {
    let from = messages.iter().rposition(|m| !m.is_pending() && m.id.as_str() <= after).map_or(0, |i| i + 1);
    (from < messages.len()).then_some(from)
}

/// Where a room's line goes as its messages come to a pane (loadFirstPage): after its read position when a newer message
/// is there, or above all of them when it has none and was unread.
pub(crate) fn room_divider(read_pos: Option<&str>, newest: Option<&str>, unread: bool) -> Option<String> {
    match read_pos {
        Some(r) => newest.is_some_and(|n| n > r).then(|| r.to_string()),
        None => unread.then(|| "0".to_string()),
    }
}

/// unreadAfterOf: where an unread conversation's line goes: after its read position, or above all of it when it was never
/// read; nowhere without READY's read positions (an older gateway).
pub(crate) fn conversation_divider(positions: Option<&BTreeMap<String, String>>, conversation: &str, newest: Option<&str>) -> Option<String> {
    match positions?.get(conversation) {
        None => Some("0".to_string()),
        Some(r) => newest.is_some_and(|n| n > r.as_str()).then(|| r.clone()),
    }
}

/// A pane's read state of the chats it shows: PaneView's channelUnreadAfter, ackedMsgIds and paneIsAtBottom, kept as the
/// pane goes from room to room, and a conversation view's own, which last its visit.
#[derive(Default)]
pub(crate) struct PaneReads {
    /// The chat the pane shows while the panes show (isActive): a text room or a conversation.
    shown: Option<String>,
    /// Whether the chat was unread as the pane came to it, and whether its line is still to work out from its messages.
    had_unread: bool,
    to_work_out: bool,
    /// The visit is placed (placeVisit): the list went to its line, or stayed at its bottom.
    placed: bool,
    /// MessageList's isAtBottom: the visit placed and the list following its end, as last drawn.
    at_bottom: bool,
    /// lastSeenMsgId: the newest message seen at the bottom with the window focused, which the line goes after for what
    /// comes while the reader is away; and the list's newest end as last drawn, and whether it had pages left below then.
    last_seen: Option<String>,
    end: Option<ListEnd>,
    newer_below: bool,
    /// The window went away (unfocused or hidden) since the list last drew with it focused: what it draws first on its
    /// return came while the reader wasn't looking, as a hidden window may draw nothing until it's focused again.
    away: bool,
    /// The lines this visit scrolled to (scrolledUnreadIds): one placed later is scrolled to once.
    scrolled: HashSet<String>,
    /// The list went to its line with the window away and shows its end, as all under the line fits (#492): it's kept at
    /// the line as more comes, until its reader moves it or comes back.
    pub(crate) at_line: bool,
    /// channelUnreadAfter: each chat's read position its line goes after ("0": above all of it).
    unread_after: HashMap<String, String>,
    /// ackedMsgIds: the newest message this pane acked in each chat.
    acked: HashMap<String, String>,
}

impl PaneReads {
    /// Whether the visit of `chat` is placed (placeVisit): before it is, its list keeps all it has (#865).
    pub(crate) fn placed_on(&self, chat: &str) -> bool {
        self.placed && self.shown.as_deref() == Some(chat)
    }
}

/// The chat a pane reads while the panes show: its active tab's text room, in a Space the app has, or its conversation.
fn read_chat(leaf: &PaneLeaf, st: &State) -> Option<String> {
    let tab = leaf.tabs.iter().find(|t| Some(&t.channel_id) == leaf.active_channel_id.as_ref())?;
    let shown = if tab.is_conversation() {
        st.conversations.iter().any(|c| c.id == tab.channel_id)
    } else {
        st.space(&tab.space_id).is_some_and(|s| s.rooms.iter().any(|r| r.id == tab.channel_id && r.kind == crate::model::ROOM_TEXT))
    };
    shown.then(|| tab.channel_id.clone())
}

fn is_conversation(st: &State, chat: &str) -> bool {
    st.conversations.iter().any(|c| c.id == chat)
}

/// The read position the chat's list goes by: a conversation's in lastReadConvs, a room's in lastReadRooms.
fn read_up_to<'a>(st: &'a State, chat: &str, conversation: bool) -> Option<&'a str> {
    let position = if conversation { st.last_read_convs.as_ref().and_then(|p| p.get(chat)) } else { st.last_read_rooms.get(chat) };
    position.map(String::as_str)
}

impl AppView {
    /// As a frame starts: each pane that came to a chat or left one while the panes show (PaneView's effects on the room
    /// it shows, a conversation view's mount and end), and the chats on screen, whose new messages aren't unread
    /// (activeTextRoomId, activeDMConvId).
    pub(crate) fn reads_frame(&mut self, cx: &mut Context<Self>) {
        let (showing, reading_was) = {
            let st = &store(cx).read(cx).state;
            let showing: Vec<(String, Option<String>)> = crate::shell::pane::leaves_of(&self.root).into_iter().map(|l| (l.id.clone(), if self.show_friends { None } else { read_chat(l, st) })).collect();
            (showing, st.reading.clone())
        };
        let gone: Vec<String> = self.pane_reads.keys().filter(|p| !showing.iter().any(|(id, _)| id == *p)).cloned().collect();
        for pane in gone {
            if let Some(chat) = self.pane_reads.get(&pane).and_then(|r| r.shown.clone()) {
                self.leave_chat(&pane, &chat, cx);
            }
            self.pane_reads.remove(&pane);
        }
        for (pane, now) in &showing {
            let was = self.pane_reads.get(pane).and_then(|r| r.shown.clone());
            if was == *now {
                continue;
            }
            if let Some(chat) = was {
                self.leave_chat(pane, &chat, cx);
            }
            if let Some(chat) = now {
                self.enter_chat(pane, chat, cx);
            }
        }
        let reading: HashSet<String> = showing.into_iter().filter_map(|(_, chat)| chat).collect();
        if reading != reading_was {
            cx.defer(move |cx| store(cx).update(cx, |s, _| s.state_mut().reading = reading));
        }
    }

    /// A pane came to a chat: its unread mark goes, and an unread one opens at its line once its messages are in.
    fn enter_chat(&mut self, pane: &str, chat: &str, cx: &mut Context<Self>) {
        let (conversation, had_unread) = {
            let st = &store(cx).read(cx).state;
            let conversation = is_conversation(st, chat);
            (conversation, if conversation { st.unread_conversations.contains(chat) } else { st.unread_rooms.contains(chat) })
        };
        let r = self.pane_reads.entry(pane.to_string()).or_default();
        let (unread_after, acked) = (std::mem::take(&mut r.unread_after), std::mem::take(&mut r.acked));
        *r = PaneReads { shown: Some(chat.to_string()), had_unread, to_work_out: true, unread_after, acked, ..Default::default() };
        // A conversation's view is its visit's: what it read and where its line was go with it.
        if conversation {
            r.unread_after.remove(chat);
            r.acked.remove(chat);
        }
        if had_unread {
            let chat = chat.to_string();
            cx.defer(move |cx| {
                store(cx).update(cx, |s, cx| {
                    let st = s.state_mut();
                    if conversation { st.unread_conversations.remove(&chat) } else { st.unread_rooms.remove(&chat) };
                    cx.notify();
                })
            });
        }
    }

    /// A pane left a chat (another chat in its place, the Friends view, the pane closed): from the bottom of a list that
    /// reaches its newest message it's acked; left above it with its line, it's unread again, as the server still has it.
    /// A conversation the user left, or a room gone, is neither: nothing could clear a mark there.
    fn leave_chat(&mut self, pane: &str, chat: &str, cx: &mut Context<Self>) {
        let st = &store(cx).read(cx).state;
        let conversation = is_conversation(st, chat);
        let listed = conversation || st.spaces.iter().any(|s| s.rooms.iter().any(|r| r.id == chat));
        let Some(r) = self.pane_reads.get_mut(pane) else { return };
        let list = st.room_messages.get(chat);
        let newest = list.and_then(|l| crate::chat::view::newest_confirmed(l.messages.iter())).unwrap_or_default();
        let (more_below, below_to) = list.map(|l| (l.has_more_below, l.loaded_below_to.as_str())).unwrap_or_default();
        let (ack, unread) = leaving(r.at_bottom, &newest, more_below, below_to, r.unread_after.get(chat).map(String::as_str), r.acked.get(chat).map(String::as_str), read_up_to(st, chat, conversation));
        r.shown = None;
        r.at_bottom = false;
        if !unread {
            r.unread_after.remove(chat);
        }
        if !listed {
            return;
        }
        if ack {
            self.ack_newest(pane, chat, &newest, cx);
        }
        if conversation {
            if let Some(r) = self.pane_reads.get_mut(pane) {
                r.unread_after.remove(chat);
                r.acked.remove(chat);
            }
        }
        if unread {
            let chat = chat.to_string();
            cx.defer(move |cx| {
                store(cx).update(cx, |s, cx| {
                    let st = s.state_mut();
                    if conversation { st.unread_conversations.insert(chat) } else { st.unread_rooms.insert(chat) };
                    cx.notify();
                })
            });
        }
    }

    /// ackNewest: the chat acked at its newest confirmed message, unless this pane acked that one already.
    fn ack_newest(&mut self, pane: &str, chat: &str, newest: &str, cx: &mut Context<Self>) {
        let r = self.pane_reads.entry(pane.to_string()).or_default();
        if newest.is_empty() || r.acked.get(chat).map(String::as_str) == Some(newest) {
            return;
        }
        r.acked.insert(chat.to_string(), newest.to_string());
        let (chat, id) = (chat.to_string(), newest.to_string());
        cx.defer(move |cx| store(cx).update(cx, |s, cx| s.ack_room(&chat, &id, cx)));
    }

    /// The chat's line as the pane draws it, before its rows: worked out once its messages are in (an unread chat's, after
    /// its read position), past a jump's pages, and for what came from someone else while the reader wasn't following the
    /// list as it last drew. The read position it goes after, if any.
    pub(crate) fn line_before_rows(&mut self, pane: &str, chat: &str, messages: &[GatewayMessage], list: Option<&RoomList>, st: &State) -> Option<String> {
        let conversation = is_conversation(st, chat);
        let me = st.me();
        let visible = self.window_active;
        let r = self.pane_reads.entry(pane.to_string()).or_default();
        if r.shown.as_deref() != Some(chat) {
            return r.unread_after.get(chat).cloned();
        }
        let loaded = list.is_some_and(|l| !l.loading);
        let (more_below, below_to) = list.map(|l| (l.has_more_below, l.loaded_below_to.as_str())).unwrap_or_default();
        if r.to_work_out && loaded {
            r.to_work_out = false;
            let newest = crate::chat::view::newest_confirmed(messages.iter());
            let line = if conversation {
                r.had_unread.then(|| conversation_divider(st.last_read_convs.as_ref(), chat, newest.as_deref())).flatten()
            } else if r.had_unread || !r.unread_after.contains_key(chat) {
                let read_pos = st.last_read_rooms.get(chat).or(r.acked.get(chat)).or(st.last_msg_rooms.get(chat));
                room_divider(read_pos.map(String::as_str), newest.as_deref(), r.had_unread)
            } else {
                r.unread_after.get(chat).cloned()
            };
            match line {
                Some(line) => r.unread_after.insert(chat.to_string(), line),
                None => r.unread_after.remove(chat),
            };
        }
        // A message that came past a jump's pages shows only when the pages below reach it, yet the chat is unread: its line
        // goes after the read position (this pane's ack, or the one READY gave), so leaving keeps the mark.
        if more_below && !r.unread_after.contains_key(chat) && (!conversation || st.last_read_convs.is_some()) {
            let read = read_up_to(st, chat, conversation);
            let acked = r.acked.get(chat).map(String::as_str);
            let read = if conversation { read } else { [read, acked].into_iter().flatten().max() };
            if let Some(at) = divider_past_window(messages, below_to, me, read) {
                r.unread_after.insert(chat.to_string(), at);
            }
        }
        // Someone else's message that came while the reader was up the list, or the window away: the line goes after the
        // newest message they saw.
        let end = ListEnd::of(messages);
        let before = r.end.replace(end.clone());
        let newer_below = std::mem::replace(&mut r.newer_below, more_below);
        let following = r.at_bottom && visible && !r.away;
        if visible {
            r.away = false;
        }
        if let Some(before) = before {
            let read = if conversation { read_up_to(st, chat, true) } else { None };
            if came_unread(&before, &end, me, following, newer_below, read) {
                if let Some(seen) = r.last_seen.clone() {
                    r.unread_after.entry(chat.to_string()).or_insert(seen);
                }
            }
        }
        r.unread_after.get(chat).cloned()
    }

    /// The chat's read state once its rows are laid out: the visit placed at its line, a line placed later scrolled to once
    /// when the list was at its bottom, and the chat acked at its bottom while the panes show and the window is focused,
    /// which takes its line away. `target` is the row the line's visit goes to (the message it goes after, else the line's
    /// own), counted in the list's items; `newest` is the chat's newest confirmed message drawn.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn read_after_rows(&mut self, pane: &str, chat: &str, newest: Option<&str>, list: Option<&RoomList>, list_state: &ListState, target: Option<usize>, jumping: bool, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let (visible, shown) = (self.window_active, !self.show_friends);
        let Some(r) = self.pane_reads.get_mut(pane).filter(|r| r.shown.as_deref() == Some(chat)) else { return };
        let loading = list.is_none_or(|l| l.loading);
        let more_below = list.is_some_and(|l| l.has_more_below);
        let line = r.unread_after.get(chat).cloned();
        let at_end = list_state.logical_scroll_top().item_ix >= list_state.item_count();
        r.at_line &= at_end;
        let mut moved = false;
        if !r.placed {
            if loading || newest.is_none() {
                r.at_bottom = false;
                return;
            }
            r.placed = true;
            if let (Some(line), Some(ix), false) = (line.as_ref(), target, jumping) {
                r.scrolled.insert(line.clone());
                list_state.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(0.) });
                moved = true;
            }
        } else if let (Some(line), Some(ix)) = (line.as_ref(), target) {
            // As the reader comes back to a list kept at its line, it goes there once more before anything counts as read:
            // the next frame says whether all that came shows (#492).
            if (r.at_bottom && !r.scrolled.contains(line)) || (r.at_line && visible) {
                r.scrolled.insert(line.clone());
                list_state.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(0.) });
                moved = true;
            }
        }
        if moved {
            // Its reader reads on down from the line, whichever way they went before it (rest_list, #488).
            if let Some(v) = self.pane_lists.get_mut(pane) {
                v.headed = false;
            }
            // The next frame reads where the list went: GPUI takes a list back to its end when what's below the line fits.
            r.at_bottom = false;
            r.at_line = !visible;
            window.request_animation_frame();
            return;
        }
        r.at_bottom = at_end;
        let newest_seen = r.end.as_ref().and_then(|e| e.newest_id().map(str::to_string));
        if r.at_bottom && (visible || r.last_seen.is_none()) && newest_seen.is_some() {
            r.last_seen = newest_seen;
        }
        if shown && visible && r.at_bottom && !loading && !more_below {
            if let Some(newest) = newest {
                r.unread_after.remove(chat);
                self.ack_newest(pane, chat, newest, cx);
            }
        }
    }

    /// The window went away: what comes to the chats on screen until they draw again with it focused comes unseen.
    pub(crate) fn window_went_away(&mut self) {
        for r in self.pane_reads.values_mut() {
            r.away = true;
        }
    }

    /// A room read up to the newest message its list has from elsewhere (Mark all as read moves its read position there)
    /// has nothing new after its line: the line goes, shown or kept from an earlier visit.
    pub(crate) fn drop_read_lines(&mut self, cx: &mut Context<Self>) {
        let st = &store(cx).read(cx).state;
        for r in self.pane_reads.values_mut() {
            r.unread_after.retain(|chat, _| {
                let list = st.room_messages.get(chat);
                let newest = list.and_then(|l| crate::chat::view::newest_confirmed(l.messages.iter())).unwrap_or_default();
                let (more_below, below_to) = list.map(|l| (l.has_more_below, l.loaded_below_to.as_str())).unwrap_or_default();
                !read_when_left(&newest, more_below, below_to, r.acked.get(chat).map(String::as_str), st.last_read_rooms.get(chat).map(String::as_str))
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: &str, author: &str) -> GatewayMessage {
        serde_json::from_value(serde_json::json!({"id": id, "room_id": "r", "author_id": author, "content": id})).unwrap()
    }

    fn sending(nonce: &str) -> GatewayMessage {
        serde_json::from_value(serde_json::json!({"id": nonce, "nonce": nonce, "room_id": "r", "author_id": "me", "content": "…"})).unwrap()
    }

    // readWhenLeft: the newest message read (acked, or the read position there), and the chat's newest; after a jump only
    // what came live past its pages is.
    #[test]
    fn a_chat_is_read_once_left_when_its_newest_message_is() {
        assert!(read_when_left("m3", false, "", Some("m3"), None));
        assert!(read_when_left("m3", false, "", None, Some("m3")));
        assert!(read_when_left("m3", false, "", Some("m2"), Some("m4")));
        assert!(!read_when_left("m3", false, "", Some("m2"), Some("m2")));
        assert!(!read_when_left("m3", true, "m5", Some("m3"), None));
        assert!(read_when_left("m6", true, "m5", Some("m6"), None));
        assert!(read_when_left("", false, "", None, None));
    }

    // leaving: the bottom of a list that reaches the newest message acks it; a line not read keeps the chat unread.
    #[test]
    fn leaving_acks_at_the_bottom_and_keeps_a_line_unread() {
        assert_eq!(leaving(true, "m3", false, "", Some("m1"), None, Some("m1")), (true, false));
        assert_eq!(leaving(false, "m3", false, "", Some("m1"), None, Some("m1")), (false, true));
        assert_eq!(leaving(false, "m3", false, "", None, None, Some("m1")), (false, false));
        assert_eq!(leaving(true, "m3", true, "m2", Some("m1"), None, Some("m1")), (false, true));
        assert_eq!(leaving(false, "m3", false, "", Some("m1"), Some("m3"), None), (false, false));
        assert_eq!(leaving(true, "", false, "", Some("m1"), None, None), (false, false));
    }

    // dividerPastWindow: someone else's message past the jump's pages, beyond the read position.
    #[test]
    fn a_message_past_a_jumps_pages_puts_the_line_after_the_read_position() {
        let list = [msg("m1", "bob"), msg("m2", "bob"), msg("m5", "bob")];
        assert_eq!(divider_past_window(&list, "m2", Some("me"), Some("m2")).as_deref(), Some("m2"));
        assert_eq!(divider_past_window(&list, "m2", Some("me"), None).as_deref(), Some("0"));
        assert_eq!(divider_past_window(&list, "m5", Some("me"), Some("m2")), None);
        assert_eq!(divider_past_window(&list, "m2", Some("me"), Some("m5")), None);
        assert_eq!(divider_past_window(&[msg("m1", "me"), msg("m5", "me")], "m2", Some("me"), None), None);
        assert_eq!(divider_past_window(&[msg("m1", "bob"), sending("zz")], "m2", Some("me"), None), None);
    }

    // arrivalAction's «unread»: someone else's newer message, while the reader doesn't follow the list's bottom.
    #[test]
    fn someone_elses_message_is_unread_only_while_the_list_isnt_followed() {
        let before = ListEnd::of(&[msg("m1", "bob"), msg("m2", "bob")]);
        let theirs = ListEnd::of(&[msg("m1", "bob"), msg("m2", "bob"), msg("m3", "bob")]);
        let mine = ListEnd::of(&[msg("m1", "bob"), msg("m2", "bob"), msg("m3", "me")]);
        let sent = ListEnd::of(&[msg("m1", "bob"), msg("m2", "bob"), sending("aa")]);
        let older = ListEnd::of(&[msg("m0", "bob"), msg("m1", "bob"), msg("m2", "bob")]);
        assert!(came_unread(&before, &theirs, Some("me"), false, false, None));
        assert!(!came_unread(&before, &theirs, Some("me"), true, false, None));
        assert!(!came_unread(&before, &theirs, Some("me"), false, true, None));
        assert!(!came_unread(&before, &theirs, Some("me"), false, false, Some("m3")));
        assert!(!came_unread(&before, &mine, Some("me"), false, false, None));
        assert!(!came_unread(&before, &sent, Some("me"), false, false, None));
        assert!(!came_unread(&before, &older, Some("me"), false, false, None));
        assert!(!came_unread(&ListEnd::default(), &theirs, Some("me"), false, false, None));
    }

    // MessageList's line: above the oldest message newer than the read position; "0" above them all; none when nothing is.
    #[test]
    fn the_line_goes_above_the_oldest_message_newer_than_the_read_position() {
        let list = [msg("m1", "bob"), msg("m2", "me"), msg("m3", "bob"), sending("00")];
        assert_eq!(unread_from(&list, "m1"), Some(1));
        assert_eq!(unread_from(&list, "0"), Some(0));
        assert_eq!(unread_from(&list[..3], "m3"), None);
        // A message being sent is newer, whatever its nonce says.
        assert_eq!(unread_from(&list, "m3"), Some(3));
    }

    // loadFirstPage's line and unreadAfterOf.
    #[test]
    fn an_unread_chat_opens_at_its_line() {
        assert_eq!(room_divider(Some("m1"), Some("m3"), true).as_deref(), Some("m1"));
        assert_eq!(room_divider(Some("m3"), Some("m3"), true), None);
        assert_eq!(room_divider(None, Some("m3"), true).as_deref(), Some("0"));
        assert_eq!(room_divider(None, Some("m3"), false), None);
        let positions = BTreeMap::from([("c1".to_string(), "m1".to_string())]);
        assert_eq!(conversation_divider(Some(&positions), "c1", Some("m3")).as_deref(), Some("m1"));
        assert_eq!(conversation_divider(Some(&positions), "c1", Some("m1")), None);
        assert_eq!(conversation_divider(Some(&positions), "c2", Some("m3")).as_deref(), Some("0"));
        assert_eq!(conversation_divider(None, "c1", Some("m3")), None);
    }
}
