//! lib/notifications.ts, lib/mention-notices.ts, MentionNotices.svelte and connection.ts' notifyMessage: what a
//! message notifies, its sound, and Duvet's notices at the top of the window.
//!
//! A message that may notify comes as MESSAGE_CREATE or DM_MESSAGE_CREATE (whole) or as MENTION_CREATE or
//! DM_MENTION_CREATE (its ID), in no set order; each notifies once. What it notifies is decided at once, from what the
//! event says, and its sound plays then; its notice follows with the message, fetched when its event hasn't come.
//!
//! The port has no system notification yet: without the focus a message shows as Duvet's notice, as the source's macOS
//! and Linux apps do (its Windows app shows a toast there).
use std::collections::{HashSet, VecDeque};

use gpui::{AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px, relative};

use crate::chat::model::GatewayMessage;
use crate::i18n::t;
use crate::shell::{AppView, SharedMenu, menu_handler};
use crate::store::store;
use crate::theme::{Theme, faces, theme};
use crate::ui::{self, focus::FocusStop};

/// How a message notifies: not at all, with Duvet's notice, or with the system's notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationKind {
    None,
    Notice,
    System,
}

/// What decides it (NotificationInput).
#[derive(Clone, Copy, Debug, Default)]
pub struct NotificationInput {
    /// The author is the user.
    pub own: bool,
    /// One of Duvet's notices (a pin's, a call's) or an ephemeral message.
    pub notice: bool,
    /// The place's level: 0 every message, 1 only mentions, 2 nothing.
    pub level: u8,
    pub mention: bool,
    /// The user's status is do not disturb.
    pub dnd: bool,
    /// Duvet's window is focused.
    pub focused: bool,
    /// A pane shows the message's chat.
    pub on_screen: bool,
    /// A system notification can show here.
    pub system: bool,
}

/// notificationKind: nothing for the user's own messages, Duvet's notices, do not disturb or a place at nothing, and at
/// only mentions nothing but a mention; otherwise, focused, Duvet's notice for another chat and nothing for the chat on
/// screen; without the focus, the system's notification where there is one, else Duvet's notice.
pub fn notification_kind(i: NotificationInput) -> NotificationKind {
    if i.own || i.notice || i.dnd || i.level == 2 || (i.level == 1 && !i.mention) {
        return NotificationKind::None;
    }
    if i.focused {
        return if i.on_screen { NotificationKind::None } else { NotificationKind::Notice };
    }
    if i.system { NotificationKind::System } else { NotificationKind::Notice }
}

/// What a notice's text reads its IDs as: its Space's members, the rooms the user can view, the custom emojis.
fn notice_names(notice: &MentionNotice, st: &crate::store::state::State) -> crate::chat::markdown::Names {
    let space = notice.space.as_deref().and_then(|s| st.space(s));
    crate::chat::markdown::Names {
        users: space.map(|s| crate::chat::members::space_members(s, st).into_iter().map(|m| (m.user_id, m.name)).collect()).unwrap_or_default(),
        rooms: st.spaces.iter().flat_map(|sp| crate::permissions::mentionable_rooms(sp).into_iter().map(|r| (r.id.clone(), r.name.clone())).collect::<Vec<_>>()).collect(),
        emojis: crate::chat::emoji_data::custom_emojis(st).into_iter().map(|e| (e.id, e.name)).collect(),
        colors: Default::default(),
        hits: vec![],
        on_click: None,
        on_menu: None,
        inert_mentions: false,
        duvet: false,
    }
}

/// A notice's toast: the author, the plain text (spoilers hidden), the place as its header, silent while Duvet plays its
/// own sound, and the link that opens the message.
fn toast_of(n: &MentionNotice, names: &crate::chat::markdown::Names) -> crate::toasts::ToastContent {
    let link = crate::toasts::Link {
        space: n.space.clone().unwrap_or_default(),
        room: n.room.clone().unwrap_or_default(),
        conversation: n.conversation.clone(),
        message: Some(n.id.clone()),
    };
    crate::toasts::ToastContent {
        tag: n.id.clone(),
        group: n.chat().to_string(),
        title: n.author_name.clone(),
        text: crate::chat::markdown::notice_text(&n.text, names).unwrap_or_else(|| crate::i18n::t("error_notification_without_text")),
        place: (!n.dm).then(|| if n.place_name.is_empty() { crate::i18n::t("shell_chat_group_untitled") } else { n.place_name.clone() }),
        avatar_path: None,
        launch: crate::toasts::open_url(&link),
        silent: true,
    }
}

/// The author's photo as a file for a toast (notification-avatars.ts), fetched once per picture and kept; 2 s at most.
fn toast_avatar(url: &str) -> Option<String> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut h);
    let dir = crate::storage::data_dir().join("notification-avatars");
    let path = dir.join(format!("{:016x}.png", h.finish()));
    if path.exists() {
        return Some(path.display().to_string());
    }
    let bytes = crate::presence::images::fetch_image_bytes(url)?;
    std::fs::create_dir_all(&dir).ok()?;
    std::fs::write(&path, bytes).ok()?;
    Some(path.display().to_string())
}

/// A message that may notify (NotifyTarget, with what its event said).
#[derive(Clone, Debug)]
pub struct Notify {
    pub room: Option<String>,
    pub conversation: Option<String>,
    pub message_id: String,
    pub author: Option<String>,
    pub mention: bool,
    /// The message, when its event brought it (a room's).
    pub message: Option<GatewayMessage>,
    /// The event says it's a notice (a pin's, a call's, a history share's) or ephemeral.
    pub notice: bool,
}

impl Notify {
    fn chat(&self) -> &str {
        self.room.as_deref().or(self.conversation.as_deref()).unwrap_or("")
    }
}

/// MentionNotice: who, where, and what they wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct MentionNotice {
    pub id: String,
    pub room: Option<String>,
    pub space: Option<String>,
    pub conversation: Option<String>,
    pub author_name: String,
    pub author_avatar: Option<String>,
    /// A direct message (the head says "in a direct message"), else a place by its name.
    pub dm: bool,
    /// "#room · Space", a group's name; "" for a group without one, which the head says as `shell_chat_group_untitled`.
    pub place_name: String,
    /// The message's text; "" for none.
    pub text: String,
}

impl MentionNotice {
    fn chat(&self) -> &str {
        self.room.as_deref().or(self.conversation.as_deref()).unwrap_or("")
    }
}

/// NOTICE_TIME and NOTICES_SHOWN: how long a notice shows, and how many at once.
pub const NOTICE_MS: u64 = 6000;
pub const NOTICES_SHOWN: usize = 3;
/// How many messages' IDs the guards keep (NOTIFIED_KEPT, SETTLED_KEPT), and the arrivals' (ARRIVED_KEPT).
const KEPT: usize = 500;
const ARRIVED_KEPT: usize = 100;

/// What the notices keep.
#[derive(Default)]
pub struct Notices {
    /// The notices showing, the newest first.
    pub shown: Vec<MentionNotice>,
    /// The messages that notified, each once.
    notified: VecDeque<String>,
    /// The messages whose notice showed, or never will (deleted).
    settled: VecDeque<String>,
    /// The messages that came last, for their mentions' notices.
    arrived: VecDeque<GatewayMessage>,
    /// What came before the first READY's lists (levelsComing): decided once they're in.
    waiting: Vec<Notify>,
    /// The stack fans out under the pointer.
    pub hovered: bool,
    /// The stack's focus, no tab stop: it fans out while the focus is in it too (group-focus-within), so a notice the
    /// keys reach shows whole, and a press on it between its buttons takes the focus there, as on the source's
    /// ContextMenu target (tabindex -1).
    focus: Option<gpui::FocusHandle>,
    /// The messages whose notification is the system's (a toast), not Duvet's notice.
    system: Vec<String>,
}

fn keep(list: &mut VecDeque<String>, id: &str) {
    list.push_back(id.to_string());
    while list.len() > KEPT {
        list.pop_front();
    }
}

impl Notices {
    /// claimNotice: a message's one notice, unless it has had one or was deleted.
    pub fn claim(&mut self, id: &str) -> bool {
        if self.settled.iter().any(|s| s == id) {
            return false;
        }
        keep(&mut self.settled, id);
        true
    }

    /// showMentionNotice: on top, the oldest past three going.
    pub fn show(&mut self, notice: MentionNotice) -> bool {
        if !self.claim(&notice.id) {
            return false;
        }
        self.shown.insert(0, notice);
        self.shown.truncate(NOTICES_SHOWN);
        true
    }

    /// dismissMentionNotice.
    pub fn dismiss(&mut self, id: &str) -> bool {
        let before = self.shown.len();
        self.shown.retain(|n| n.id != id);
        before != self.shown.len()
    }

    /// dropMentionNotice: a deleted message's notice goes, and one still on its way never shows.
    pub fn drop_message(&mut self, id: &str) {
        keep(&mut self.settled, id);
        self.dismiss(id);
    }

    fn arrive(&mut self, message: &GatewayMessage) {
        self.arrived.retain(|m| m.id != message.id);
        self.arrived.push_back(message.clone());
        while self.arrived.len() > ARRIVED_KEPT {
            self.arrived.pop_front();
        }
    }
}

impl AppView {
    /// chatsOnScreen: each pane's chat while the panes show (not under the Friends view).
    pub(crate) fn chats_on_screen(&self) -> HashSet<String> {
        if self.show_friends {
            return HashSet::new();
        }
        crate::shell::pane::leaves_of(&self.root).into_iter().filter_map(|l| l.active_channel_id.clone()).collect()
    }

    /// notifyMessage.
    pub(crate) fn take_notify(&mut self, n: Notify, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(m) = n.message.as_ref() {
            self.notices.arrive(m);
        }
        if self.notices.notified.iter().any(|id| *id == n.message_id) {
            return;
        }
        let st = &store(cx).read(cx).state;
        // levelsComing: until the first READY's lists are in, nothing is decided.
        if !st.friends_ready {
            self.notices.waiting.push(n);
            return;
        }
        let level = match (&n.room, &n.conversation) {
            (Some(room), _) => {
                let space = st.spaces.iter().find(|s| s.rooms.iter().any(|r| &r.id == room));
                crate::shell::room_level(&st.notification_levels, space.map(|s| s.id.as_str()).unwrap_or(""), space.and_then(|s| s.default_notifications), room)
            }
            (None, Some(conv)) => st.notification_levels.get(conv).copied().unwrap_or(0),
            _ => return,
        };
        let me = st.me().map(str::to_string);
        let notice = n.notice || n.message.as_ref().is_some_and(|m| m.is_notice() || m.is_ephemeral());
        let kind = notification_kind(NotificationInput {
            own: n.author.is_some() && n.author == me,
            notice,
            level,
            mention: n.mention,
            dnd: st.current_user.as_ref().and_then(|u| u.status) == Some(2),
            focused: window.is_window_active(),
            on_screen: self.chats_on_screen().contains(n.chat()),
            system: crate::toasts::available(),
        });
        if kind == NotificationKind::None {
            return;
        }
        keep(&mut self.notices.notified, &n.message_id);
        if kind == NotificationKind::System {
            self.notices.system.push(n.message_id.clone());
        }
        crate::sounds::play(crate::sounds::Sound::Notification);
        self.show_notification(n, cx);
    }

    /// What waited for the first READY's lists, decided now.
    pub(crate) fn notify_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.notices.waiting.is_empty() || !store(cx).read(cx).state.friends_ready {
            return;
        }
        for n in std::mem::take(&mut self.notices.waiting) {
            self.take_notify(n, window, cx);
        }
    }

    /// showNotification: once the message is here (the event's, the list's, an arrival's, else the API's), its
    /// notice, unless the user chose do not disturb meanwhile or its chat came on screen in a focused window.
    fn show_notification(&mut self, n: Notify, cx: &mut Context<Self>) {
        if let Some(room) = n.room.clone() {
            let known = n.message.clone().or_else(|| {
                let st = &store(cx).read(cx).state;
                st.room_messages
                    .get(&room)
                    .and_then(|l| l.messages.iter().find(|m| m.id == n.message_id).cloned())
                    .or_else(|| self.notices.arrived.iter().find(|m| m.id == n.message_id).cloned())
            });
            match known {
                Some(m) => self.show_room_notice(&room, m, cx),
                None => {
                    if !crate::common::is_uuid(&room) || !crate::common::is_uuid(&n.message_id) {
                        return;
                    }
                    let path = format!("/api/rooms/{room}/messages/{}", n.message_id);
                    cx.spawn(async move |this, cx| {
                        let got = cx.background_spawn(async move { crate::api::request("GET", &path, None, crate::api::ANSWER_MS) }).await;
                        let Some(m) = got.ok().and_then(|v| serde_json::from_value::<GatewayMessage>(v).ok()) else { return };
                        let _ = this.update(cx, |this, cx| this.show_room_notice(&room, m, cx));
                    })
                    .detach();
                }
            }
        } else if let Some(conv) = n.conversation.clone() {
            // A conversation's text is this device's (the encryption core's): read for 2 s at most after the event
            // (deviceText), else the notice says who wrote and that a message came.
            let st = &store(cx).read(cx).state;
            let c = st.conversations.iter().find(|c| c.id == conv);
            let author = n.author.clone().unwrap_or_default();
            let user = c.and_then(|c| c.members.iter().find(|m| m.user_id == author)).map(|m| m.user.clone());
            let name = user.as_ref().map(|u| u.alias.clone().unwrap_or_else(|| u.username.clone())).unwrap_or_else(|| author.chars().take(8).collect());
            let avatar = user.as_ref().and_then(|u| crate::common::avatar_url(u.avatar.as_deref()));
            let group = c.is_some_and(|c| c.kind == 2);
            let notice = MentionNotice {
                id: n.message_id.clone(),
                room: None,
                space: None,
                conversation: Some(conv),
                author_name: name,
                author_avatar: avatar,
                dm: !group,
                place_name: if group { c.and_then(|c| c.name.clone()).unwrap_or_default() } else { String::new() },
                text: String::new(),
            };
            let (id, conversation) = (n.message_id.clone(), notice.conversation.clone().unwrap_or_default());
            crate::e2e::content::want(&conversation, [id.clone()]);
            cx.spawn(async move |this, cx| {
                let mut notice = notice;
                for _ in 0..20 {
                    if let Some(row) = crate::e2e::content::shown_row(&conversation, &id, &author) {
                        notice.text = row.get("text").and_then(|t| t.as_str()).unwrap_or_default().to_string();
                        break;
                    }
                    crate::e2e::content::changed(&conversation, Some(std::slice::from_ref(&id)), None, &[]);
                    cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                }
                let _ = this.update(cx, |this, cx| this.push_notice(notice, cx));
            })
            .detach();
        }
    }

    fn show_room_notice(&mut self, room: &str, m: GatewayMessage, cx: &mut Context<Self>) {
        let st = store(cx).read(cx).state.clone();
        let Some(space) = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == room)) else { return };
        let Some(r) = space.rooms.iter().find(|r| r.id == room) else { return };
        let (author_name, author_avatar, _) = crate::chat::view::author_of(&m, Some(space));
        let notice = MentionNotice {
            id: m.id.clone(),
            room: Some(room.to_string()),
            space: Some(space.id.clone()),
            conversation: None,
            author_name,
            author_avatar,
            dm: false,
            place_name: format!("#{} · {}", r.name, space.name),
            text: m.text(),
        };
        self.push_notice(notice, cx);
    }

    fn push_notice(&mut self, notice: MentionNotice, cx: &mut Context<Self>) {
        if store(cx).read(cx).state.current_user.as_ref().and_then(|u| u.status) == Some(2) {
            return;
        }
        // Its chat came on screen, in a focused window, while its message was waited for.
        if self.window_active && self.chats_on_screen().contains(notice.chat()) {
            return;
        }
        // The system's notification, when it was decided so: a toast, or Duvet's notice when it can't show.
        if let Some(at) = self.notices.system.iter().position(|id| *id == notice.id) {
            self.notices.system.remove(at);
            let toast = toast_of(&notice, &notice_names(&notice, &store(cx).read(cx).state));
            let avatar = notice.author_avatar.clone();
            let fallback = notice.clone();
            cx.spawn(async move |this, cx| {
                let shown = cx.background_spawn(async move {
                    let mut toast = toast;
                    toast.avatar_path = avatar.and_then(|url| toast_avatar(&url));
                    crate::toasts::show(&toast)
                })
                .await;
                if !shown {
                    let _ = this.update(cx, |this, cx| {
                        if this.notices.show(fallback) {
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
            return;
        }
        let id = notice.id.clone();
        if !self.notices.show(notice) {
            return;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(NOTICE_MS)).await;
            let _ = this.update(cx, |this, cx| {
                if this.notices.dismiss(&id) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// A notice's click: it goes, and its message opens (openMentioned).
    /// openClicked: the message a toast opens, as Duvet's notice opens it.
    pub(crate) fn open_link(&mut self, link: crate::toasts::Link, cx: &mut Context<Self>) {
        match (&link.conversation, &link.message) {
            (Some(conv), _) => self.open_conversation(conv, crate::shell::pane::OpenHow::Here, cx),
            (None, message) => {
                self.open_room(&link.space, &link.room, crate::shell::pane::OpenHow::Here, cx);
                if let Some(id) = message.clone() {
                    let room = link.room.clone();
                    store(cx).update(cx, |s, cx| s.jump_to(&room, &id, cx));
                }
            }
        }
        cx.notify();
    }

    fn open_notice(&mut self, notice: MentionNotice, cx: &mut Context<Self>) {
        self.notices.dismiss(&notice.id);
        match (notice.room.as_deref(), notice.space.as_deref(), notice.conversation.as_deref()) {
            (Some(room), Some(space), _) => {
                self.open_room(space, room, crate::shell::pane::OpenHow::Here, cx);
                let (room, id) = (room.to_string(), notice.id.clone());
                store(cx).update(cx, |s, cx| s.jump_to(&room, &id, cx));
            }
            (_, _, Some(conv)) => self.open_conversation(conv, crate::shell::pane::OpenHow::Here, cx),
            _ => {}
        }
        cx.notify();
    }

    /// MentionNotices: at the top centre, under the title line, 420 px wide at most; the newest in front and the
    /// others behind it, each 10 px lower, a little narrower and fainter, fanned out one under another under the pointer.
    pub(crate) fn mention_notices_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.notices.shown.is_empty() {
            return None;
        }
        let th = theme(cx).clone();
        // noticePlace: 10 px under the title line (52 px), centred on the main column (from the docked sidebar's edge,
        // or the window's left while it's hidden, to the window's right), as wide as a notice (420) or as the column
        // leaves room for, 16 px from its sides.
        let column_left = if self.nav_docked() { self.sidebar_prefs.width } else { 0. };
        let column = f32::from(window.viewport_size().width) - column_left;
        let width = 420f32.min(column - 32.).max(0.);
        let left = column_left + (column - width) / 2.;
        let st = store(cx).read(cx).state.clone();
        let shown = self.notices.shown.clone();
        let focus = self.notices.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        let stack = if self.notices.hovered || focus.contains_focused(window, cx) {
            let mut col = div().flex().flex_col().gap(px(8.)).w(px(width));
            for (i, notice) in shown.into_iter().enumerate() {
                col = col.child(self.notice_card(notice, i, false, &st, &th, cx));
            }
            col
        } else {
            // Painted back to front: the oldest first, the newest in the flow, giving the stack its height. Tab reaches
            // the newest alone, the source's first, which fans the stack out for the others in their order.
            let mut stack = div().relative().w(px(width));
            for (i, notice) in shown.into_iter().enumerate().rev() {
                let card = self.notice_card(notice, i, i > 0, &st, &th, cx);
                let inset = width * 0.045 * i as f32 / 2.;
                stack = stack.child(if i == 0 {
                    div().relative().w_full().child(card)
                } else {
                    div().absolute().top(px(10. * i as f32)).left(px(inset)).right(px(inset)).opacity(1. - 0.3 * i as f32).child(card)
                });
            }
            stack
        };
        let view = cx.entity().downgrade();
        // Under the call card while it shows.
        let card = st.active_call.as_ref().is_some_and(|c| c.state != crate::store::calls::CallState::Connected);
        let top = if card { 62. + crate::shell::call_card::CARD_HEIGHT + 8. } else { 62. };
        Some(
            div()
                .absolute()
                .top(px(top))
                .left(px(left))
                .child(
                    div()
                        .id("mention-notices")
                        .track_focus(&focus)
                        .on_hover(move |hovered, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                if this.notices.hovered != *hovered {
                                    this.notices.hovered = *hovered;
                                    cx.notify();
                                }
                            });
                        })
                        .child(stack),
                )
                .into_any_element(),
        )
    }

    /// A notice (Notice.svelte's floating card, 18 px corners): the author's picture, who and where, and the text on
    /// two lines at most as a reply's quote draws it; its × shows under the pointer.
    #[allow(clippy::too_many_arguments)]
    fn notice_card(&mut self, notice: MentionNotice, i: usize, behind: bool, st: &crate::store::state::State, th: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let group = SharedString::from(format!("notice-{}", notice.id));
        let place = if notice.dm { "dm" } else { "named" };
        let name = if notice.place_name.is_empty() { t("shell_chat_group_untitled") } else { notice.place_name.clone() };
        let head = crate::i18n::rich(&crate::i18n::tv("chat_mention_notice_head", &[("author", notice.author_name.clone().into()), ("place", place.into()), ("name", name.into())]));
        let mut head_el = div().flex().min_w_0().items_baseline().text_size(px(12.)).line_height(relative(1.33));
        for piece in head {
            head_el = head_el.child(match piece {
                crate::i18n::Piece::Tag(tag, s) if tag == "who" => div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(s),
                crate::i18n::Piece::Tag(_, s) => div().min_w_0().truncate().text_color(th.c.ink2).child(s),
                crate::i18n::Piece::Plain(s) => div().flex_none().text_color(th.c.ink2).child(s.replace(' ', "\u{a0}")),
            });
        }
        let names = notice_names(&notice, st);
        let text: AnyElement = if notice.text.is_empty() {
            div().text_size(px(13.5)).line_height(relative(1.35)).italic().text_color(th.c.ink2).child(t("chat_quote_without_text")).into_any_element()
        } else {
            div().font_family(faces::CONTENT).text_size(px(13.5)).line_height(relative(1.35)).text_color(th.c.ink).child(crate::chat::markdown::render_lines(&notice.text, &names, 13.5, th.c.ink, crate::chat::markdown::Tone::Bare, th, i, 2)).into_any_element()
        };
        let open = notice.clone();
        let close = notice.id.clone();
        let hover = th.c.hover;
        // Its menu (#445): Open and Dismiss, as its click and its ×; it goes with the last notice.
        let menu: SharedMenu = {
            let notice = notice.clone();
            std::rc::Rc::new(crate::chat::context_menus::on_right_click(cx.entity().downgrade(), move |this, _, _| {
                use crate::chat::context_menus::Item;
                if this.notices.shown.is_empty() {
                    return vec![];
                }
                let (open, id) = (notice.clone(), notice.id.clone());
                vec![vec![
                    Item::new("external-link", t("shell_menu_open"), move |this, _, cx| this.open_notice(open.clone(), cx)),
                    Item::new("x", t("chat_mention_notice_dismiss"), move |this, _, _| {
                        this.notices.dismiss(&id);
                    }),
                ]]
            }))
        };
        // notice-in, and its `out:fly` 20 px up (#400).
        let shown = SharedString::from(format!("notice-shown-{}", notice.id));
        crate::motion::surface(crate::motion::Surface::Notice, shown, div()
            .id(SharedString::from(format!("notice-card-{}", notice.id)))
            .group(group.clone())
            .on_mouse_down(gpui::MouseButton::Right, menu_handler(menu.clone()))
            .occlude()
            .relative()
            .flex()
            .items_start()
            .rounded(px(18.))
            .bg(th.c.card)
            .shadow(th.shadow.float.clone())
            // FLOATING_CARD's edge (#808), a border inside the box: what's in it takes 1 px less padding, so it stays
            // put (#800).
            .border_1()
            .border_color(th.c.line)
            .text_color(th.c.ink)
            .child(
                div()
                    .id(SharedString::from(format!("notice-open-{}", notice.id)))
                    .relative()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .py(px(11.))
                    .pr(px(4.))
                    .pl(px(13.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.open_notice(open.clone(), cx)))
                    .child(div().flex_none().child(ui::avatar::avatar(SharedString::from(format!("notice-av-{}", notice.id)), notice.author_avatar.clone(), &notice.author_name, 36.)))
                    .child(div().min_w_0().flex_1().flex().flex_col().gap(px(2.)).child(head_el).child(text))
                    // A button marked its own way (focus-override): the accent's 2 px shadow right round its 17 px corners.
                    .focus_stop(px(17.), None)
                    .mark(ui::ring(2., th.c.accent, px(17.)))
                    .skip(behind)
                    .menu(menu_handler(menu.clone())),
            )
            .child(
                div()
                    .id(SharedString::from(format!("notice-x-{}", notice.id)))
                    .relative()
                    .m(px(9.))
                    .size(px(24.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .opacity(0.)
                    .group_hover(group, |s| s.opacity(1.))
                    .hover(move |s| s.bg(hover))
                    .tooltip(ui::tooltip::tip(t("chat_mention_notice_dismiss"), None))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.notices.dismiss(&close) {
                            cx.notify();
                        }
                    }))
                    .child(ui::lucide("x", 13., th.c.ink2))
                    // A button with the app's default ring, shown while the keyboard's focus is on it (focus-visible:opacity-100).
                    .when(ui::focus::keyed(), |d| d.focus(|s| s.opacity(1.)))
                    .focus_stop(px(8.), None)
                    .skip(behind)
                    .menu(menu_handler(menu)),
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> NotificationInput {
        NotificationInput { level: 0, focused: true, ..Default::default() }
    }

    #[test]
    fn what_notifies_follows_the_sources_rules() {
        // Another chat, focused: Duvet's notice; the chat on screen: nothing.
        assert_eq!(notification_kind(input()), NotificationKind::Notice);
        assert_eq!(notification_kind(NotificationInput { on_screen: true, ..input() }), NotificationKind::None);
        // Never: one's own, a notice, do not disturb, a place at nothing.
        assert_eq!(notification_kind(NotificationInput { own: true, ..input() }), NotificationKind::None);
        assert_eq!(notification_kind(NotificationInput { notice: true, ..input() }), NotificationKind::None);
        assert_eq!(notification_kind(NotificationInput { dnd: true, mention: true, ..input() }), NotificationKind::None);
        assert_eq!(notification_kind(NotificationInput { level: 2, mention: true, ..input() }), NotificationKind::None);
        // Only mentions: a mention notifies, anything else doesn't.
        assert_eq!(notification_kind(NotificationInput { level: 1, ..input() }), NotificationKind::None);
        assert_eq!(notification_kind(NotificationInput { level: 1, mention: true, ..input() }), NotificationKind::Notice);
        // Without the focus: the system's where there is one, else Duvet's, the chat on screen too.
        assert_eq!(notification_kind(NotificationInput { focused: false, on_screen: true, ..input() }), NotificationKind::Notice);
        assert_eq!(notification_kind(NotificationInput { focused: false, system: true, ..input() }), NotificationKind::System);
    }

    fn notice(id: &str) -> MentionNotice {
        MentionNotice { id: id.into(), room: None, space: None, conversation: None, author_name: "Ana".into(), author_avatar: None, dm: true, place_name: String::new(), text: String::new() }
    }

    #[test]
    fn notices_stack_three_at_most_each_once() {
        let mut n = Notices::default();
        for id in ["a", "b", "c", "d"] {
            assert!(n.show(notice(id)));
        }
        assert_eq!(n.shown.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["d", "c", "b"]);
        // Once per message, a dismissed one included.
        assert!(n.dismiss("c"));
        assert!(!n.show(notice("c")));
        // A deleted message's notice goes, and one on its way never shows.
        n.drop_message("b");
        assert!(!n.shown.iter().any(|x| x.id == "b"));
        n.drop_message("e");
        assert!(!n.show(notice("e")));
    }
}
