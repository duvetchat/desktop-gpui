//! lib/context-menus.ts (desktop#445): the right-click menus of what has actions of its own, beside the default menu
//! (chat/default_menu.rs) and the member menu (chat/member_menu.rs): what each one offers where it opens. An item the
//! user can't use isn't there, rather than greyed out, and an item does what the thing's own button or click does, by
//! the same name.
//!
//! ContextMenu is ui/ContextMenu.svelte's state: a menu at the pointer, its items worked out again at each draw from
//! the app's state, so what it says follows what it's about (a voice note's speed, a reaction's toggle).
use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::{AnyElement, App, ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Point, SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window, div};

use crate::chat::calls::CallBack;
use crate::chat::emoji_data::CustomEmoji;
use crate::chat::model::{GatewayMessage, MessageReaction, ReferencedMessage, kind};
use crate::model::{GatewayRoom, Space};
use crate::shell::AppView;
use crate::shell::pane::Tab;
use crate::ui::menu;

// ── Links ────────────────────────────────────────────────────────────────────

/// MessageLink: a message a jump goes to, or its link names: a room's, in its Space, or a conversation's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MessageLink {
    pub space: String,
    pub room: String,
    pub message: String,
    pub conversation: Option<String>,
}

/// messageIn (lib/jumps.ts): a message of a list, as a jump to it or its link names it: a room's, of its Space, or, in a
/// list without a Space, a conversation's, the list's channel being the conversation.
pub fn message_in(space: &str, channel: &str, message: &str) -> MessageLink {
    if space.is_empty() {
        MessageLink { message: message.into(), conversation: Some(channel.into()), ..Default::default() }
    } else {
        MessageLink { space: space.into(), room: channel.into(), message: message.into(), conversation: None }
    }
}

/// quoteJump (lib/jumps.ts): where a reply's quote goes, the message it quotes in the reply's own room or conversation:
/// a conversation's list names the conversation, a room's the room and Space its reference gives, or else the list's.
/// Nothing for a quote that names no message.
pub fn quote_jump(r: &ReferencedMessage, space: &str, channel: &str) -> Option<MessageLink> {
    let message = r.message_id.clone()?;
    if space.is_empty() {
        return Some(MessageLink { message, conversation: Some(channel.into()), ..Default::default() });
    }
    Some(MessageLink { space: r.space_id.clone().unwrap_or_else(|| space.into()), room: r.room_id.clone().unwrap_or_else(|| channel.into()), message, conversation: None })
}

/// duvetLinkUrl (lib/urls.ts) of a message: its link on duvet.chat, as Copy message link gives it.
pub fn message_link_url(link: &MessageLink) -> String {
    let domain = crate::common::DUVET_DOMAIN;
    match &link.conversation {
        Some(conversation) => format!("{domain}/conversations/{conversation}/{}", link.message),
        None => format!("{domain}/channels/{}/{}/{}", link.space, link.room, link.message),
    }
}

// ── Chat and messages ────────────────────────────────────────────────────────

/// A notice's menu: a pin's jump to the message it pinned and its chat's pins, a call's call button, and Delete.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeMenu {
    pub jump: bool,
    pub pins: bool,
    /// What the call history's button does for the notice's conversation (call_back_action): call it, or join its call.
    pub call: Option<CallBack>,
    pub delete: bool,
}

/// noticeMenu: what a notice's right-click offers: a pin notice its message (while it names one) and the chat's pinned
/// messages; a call notice the call history's Call or Join, as `call_back` says; any notice Delete, for whoever may
/// delete it (`can_delete`: Manage Messages in a room, a group's owner, either member of a DM). None where nothing is
/// left.
pub fn notice_menu(m: &GatewayMessage, can_delete: bool, call_back: Option<CallBack>) -> Option<NoticeMenu> {
    let pin = m.kind == kind::PIN_NOTICE;
    let menu = NoticeMenu {
        jump: pin && m.referenced_message.as_ref().is_some_and(|r| r.message_id.is_some()),
        pins: pin,
        call: if m.kind == kind::CALL { call_back } else { None },
        delete: can_delete,
    };
    (menu.jump || menu.pins || menu.call.is_some() || menu.delete).then_some(menu)
}

/// canMention (Chat.svelte): nobody to mention in a reply to one's own message, a webhook's, or a notice (a pin's or a
/// call's is the room's or the conversation's, not its pinner's or caller's).
pub fn can_mention(m: &GatewayMessage, me: Option<&str>) -> bool {
    m.author_id.as_deref() != me && m.webhook_id.is_none() && !m.is_notice()
}

/// The reply bar's @ (draftBars), the chat's and a thread's: whether the reply mentions its author, where it may
/// (canMention); none where it can't, as on a reply to one's own message, a webhook's or a notice.
pub fn reply_toggle(m: &GatewayMessage, me: Option<&str>, mention: bool) -> Option<bool> {
    can_mention(m, me).then_some(mention)
}

/// The reply bar's line (draftBars' chat_reply_to), the chat's and a thread's: whom the reply is to, by `name`, or
/// yourself on a reply to one's own message, in its `b` tag, which the bars draw in bold (recipes::rich_text).
pub fn reply_line(m: &GatewayMessage, me: Option<&str>, name: &str) -> String {
    let own = m.author_id.as_deref() == me;
    crate::i18n::tv("chat_reply_to", &[("own", if own { "yes" } else { "no" }.into()), ("name", name.into())])
}

/// repliedInThread: whether a message of a thread is replied to from it, as its Reply button is there: not a notice, a
/// bot's ephemeral one, nor one still being sent (its ID is its nonce).
pub fn replied_in_thread(m: &GatewayMessage) -> bool {
    !m.is_notice() && !m.is_ephemeral() && !m.is_pending()
}

// ── Message parts ────────────────────────────────────────────────────────────

/// What a reaction's first item does, as its click does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    React,
    Remove,
}

/// A reaction's menu: React with it, or Remove reaction when the user's is among it; and what Copy puts on the
/// clipboard, which it names after it: a Unicode emoji itself, or a custom one's name as `:name:`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReactionMenu {
    pub toggle: Toggle,
    pub custom: bool,
    pub copy: String,
}

/// reactionMenu.
pub fn reaction_menu(r: &MessageReaction, me: Option<&str>) -> ReactionMenu {
    let custom = r.emoji_id.as_deref().is_some_and(|id| !id.is_empty());
    ReactionMenu {
        toggle: if me.is_some_and(|me| r.users.iter().any(|u| u == me)) { Toggle::Remove } else { Toggle::React },
        custom,
        copy: if custom { format!(":{}:", r.emoji_name) } else { r.emoji_name.clone() },
    }
}

/// emojiOf: a custom emoji of a message's text, by its ID: what Copy puts on the clipboard, its `:name:` as the text
/// names it (`unknown`'s for one the user's Spaces don't have), and its Space while it's one of the user's.
pub fn emoji_of(id: &str, emojis: &[CustomEmoji], unknown: &str) -> (String, Option<String>) {
    match emojis.iter().find(|e| e.id == id) {
        Some(e) => (format!(":{}:", e.name), Some(e.space_id.clone())),
        None => (format!(":{unknown}:"), None),
    }
}

/// stickerOf: a Space's sticker a message shows, by its attachment: its name and its Space, when it's one of the user's
/// Spaces' (`stickers`, by Space).
pub fn sticker_of(attachment: &str, stickers: &BTreeMap<String, Vec<serde_json::Value>>) -> Option<(String, String)> {
    stickers.iter().find_map(|(space, list)| {
        let s = list.iter().find(|s| s["attachment_id"].as_str() == Some(attachment))?;
        Some((s["name"].as_str().unwrap_or("").to_string(), s["space_id"].as_str().unwrap_or(space).to_string()))
    })
}

/// referenceLink: the message a reply's quote, a command's line or a forward's label jumps to, as its click does, for Jump
/// to message and Copy message link: the quoted message while it's there (a deleted one's quote has no date), the message
/// whose component was used, in the room, or a forward's original (#375), in the room it's in, while the user can view
/// that one. None for none of them.
pub fn reference_link(m: &GatewayMessage, space: &str, channel: &str, spaces: &[Space]) -> Option<MessageLink> {
    if let Some(from) = &m.forwarded_from {
        viewable_room(spaces, &from.room_id)?;
        return Some(MessageLink { space: from.space_id.clone(), room: from.room_id.clone(), message: from.message_id.clone(), conversation: None });
    }
    if let Some(r) = &m.referenced_message {
        return r.created_at.as_ref().and_then(|_| quote_jump(r, space, channel));
    }
    let used = m.interaction_metadata.as_ref()?.get("interacted_message_id")?.as_str()?;
    Some(MessageLink { space: space.into(), room: channel.into(), message: used.into(), conversation: None })
}

/// jumpToQuoted (MessageReference): where a click on a reply's quote goes, the message it quotes, as its menu's Jump to
/// message does; none once that message is deleted. A forward's label goes to its original. A command's line has a click of
/// its own.
pub fn quote_click(m: &GatewayMessage, space: &str, channel: &str, spaces: &[Space]) -> Option<MessageLink> {
    if m.referenced_message.is_none() && m.forwarded_from.is_none() {
        return None;
    }
    reference_link(m, space, channel, spaces)
}

/// viewableRoom: a room a mention names, with its Space, while the user can view it (as its click opens it); none once
/// it's gone or out of sight since the message was drawn.
pub fn viewable_room<'a>(spaces: &'a [Space], room: &str) -> Option<(&'a Space, &'a GatewayRoom)> {
    let space = spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == room))?;
    let found = space.rooms.iter().find(|r| r.id == room)?;
    crate::permissions::can_view_room(space, found).then_some((space, found))
}

// ── Voice and calls ──────────────────────────────────────────────────────────

/// A voice tile's first own item, as its click does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileFocus {
    Focus,
    Grid,
}

/// Watch stream or Stop watching, as a screen's buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileStream {
    Watch,
    Stop,
}

/// What a tile is: someone's screen, the user's own.
#[derive(Clone, Copy, Debug, Default)]
pub struct TileOf {
    pub screen: bool,
    pub own: bool,
}

/// Where the tile is now: on the stage, in the voice the user is in, with their incoming video on, among the streams
/// they watch.
#[derive(Clone, Copy, Debug, Default)]
pub struct TileNow {
    pub staged: bool,
    pub connected: bool,
    pub incoming_video: bool,
    pub watched: bool,
}

/// tileMenu: a voice tile's own items, after its person's member menu: Focus, or Back to grid for the tile on the stage,
/// as its click does; on someone else's screen, Watch stream or Stop watching, as its buttons, from the voice the user
/// is in and while their incoming video is on.
pub fn tile_menu(tile: TileOf, now: TileNow) -> (TileFocus, Option<TileStream>) {
    let stream = tile.screen && !tile.own && now.connected && now.incoming_video;
    (if now.staged { TileFocus::Grid } else { TileFocus::Focus }, stream.then_some(if now.watched { TileStream::Stop } else { TileStream::Watch }))
}

// ── The sidebar, the panes and the emoji picker (#753) ───────────────────────

/// A strip tab's menu: Separate split view in a split, else Split with's tabs; and what each Close closes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabMenu {
    pub separate: bool,
    pub split_with: Vec<Tab>,
    pub others: Vec<String>,
    pub left: Vec<String>,
    pub right: Vec<String>,
}

/// The menu of one of the focused pane's tabs in the title line's strip (TabBar.svelte's). In a split, Separate split
/// view stands in Split with's place; else Split with lists the pane's other tabs, No other tabs alone without any.
/// Close other tabs, and those to the left or to the right, close the tabs there are (their IDs), disabled where there
/// are none.
pub fn tab_menu(tabs: &[Tab], channel: &str, split: bool) -> TabMenu {
    let at = tabs.iter().position(|t| t.channel_id == channel);
    let ids = |list: &[Tab]| list.iter().map(|t| t.channel_id.clone()).collect::<Vec<_>>();
    let others: Vec<Tab> = tabs.iter().filter(|t| t.channel_id != channel).cloned().collect();
    TabMenu {
        separate: split,
        split_with: if split { vec![] } else { others.clone() },
        others: ids(&others),
        left: at.map(|i| ids(&tabs[..i])).unwrap_or_default(),
        right: at.map(|i| ids(&tabs[i + 1..])).unwrap_or_default(),
    }
}

/// What a Space's menu has beside what it always has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpaceMenu {
    pub create_room: bool,
    pub leave: bool,
}

/// spaceMenu: a Space's menu, from its row in the spaces column, beside what it always has (Pin to top or Unpin, Space
/// settings, Mark all as read, Notifications): Create room for ManageChannels in it, as the API creates a room for it,
/// and Leave Space for anyone but its owner, who can only delete it.
pub fn space_menu(space: Option<&Space>, me: Option<&str>) -> SpaceMenu {
    SpaceMenu {
        create_room: space.is_some_and(|s| crate::permissions::has_space_permission(s, crate::permissions::flag::MANAGE_CHANNELS)),
        leave: space.is_none_or(|s| Some(s.owner_id.as_str()) != me),
    }
}

/// A room's own items in a pane's title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoomMenu {
    pub invite: bool,
    pub notifications: bool,
    pub settings: bool,
}

/// roomMenu: a room's own items after what opens it, as its row in the spaces column has them: Copy room ID always;
/// Invite people for CreateInvites in it, as the API creates an invite for it; Notifications for a text room, the only
/// kind that holds messages to notify of; Room settings for ManageChannels in it.
pub fn room_menu(space: &Space, room: &GatewayRoom) -> RoomMenu {
    use crate::permissions::{flag, has_permission};
    RoomMenu {
        invite: has_permission(space, room, flag::CREATE_INVITES),
        notifications: room.kind == crate::model::ROOM_TEXT,
        settings: has_permission(space, room, flag::MANAGE_CHANNELS),
    }
}

/// An emoji of the emoji picker's menu: what Copy puts on the clipboard, and the Space a custom one comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickerEmojiMenu {
    pub custom: bool,
    pub text: String,
    pub space: Option<String>,
}

/// pickerEmojiMenu: an emoji of the emoji picker, by what a pick of it gives (a Unicode emoji, or `<:id:>` for a custom
/// one) and the custom emoji that is, when it's one: what Copy puts on the clipboard, a Unicode emoji itself or a custom
/// one's `:name:`, as a reaction's Copy does, and the Space a custom one comes from.
pub fn picker_emoji_menu(code: &str, custom: Option<&CustomEmoji>) -> PickerEmojiMenu {
    match custom {
        Some(e) => PickerEmojiMenu { custom: true, text: format!(":{}:", e.name), space: Some(e.space_id.clone()) },
        None => PickerEmojiMenu { custom: false, text: code.to_string(), space: None },
    }
}

// ── The menu ─────────────────────────────────────────────────────────────────

/// What an item does.
pub type Run = Rc<dyn Fn(&mut AppView, &mut Window, &mut Context<AppView>)>;

/// MenuItem: its icon, its words, whether it's destructive, a checkbox's tick, and what it does. The menu closes as it's
/// picked, but for one that keeps it open (closeOnSelect false: a voice note's Playback speed, each press the next).
pub struct Item {
    pub icon: &'static str,
    pub label: String,
    pub danger: bool,
    pub checked: Option<bool>,
    pub keeps_open: bool,
    pub run: Run,
}

impl Item {
    pub fn new(icon: &'static str, label: String, run: impl Fn(&mut AppView, &mut Window, &mut Context<AppView>) + 'static) -> Self {
        Item { icon, label, danger: false, checked: None, keeps_open: false, run: Rc::new(run) }
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn checked(mut self, on: bool) -> Self {
        self.checked = Some(on);
        self
    }

    pub fn keeps_open(mut self) -> Self {
        self.keeps_open = true;
        self
    }

    /// An item that puts `text` on the clipboard.
    pub fn copy(icon: &'static str, label: String, text: String) -> Self {
        Item::new(icon, label, move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
    }
}

/// A menu's groups, a line between each, worked out at each draw.
pub type Items = Rc<dyn Fn(&mut AppView, &mut Window, &mut Context<AppView>) -> Vec<Vec<Item>>>;

/// The context menu open: where, and what it shows.
pub struct ContextMenu {
    pub at: Point<Pixels>,
    pub items: Items,
}

/// Which open menu items are drawn in: the context menu, or a member menu's own items after its person's.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    Context,
    Member,
}

/// ContextMenu's trigger: a right-click opens the menu `items` works out, at the pointer, and goes no further, so the
/// message's own menu under it doesn't open; one with nothing in it lets the right-click go on.
pub fn on_right_click(view: WeakEntity<AppView>, items: impl Fn(&mut AppView, &mut Window, &mut Context<AppView>) -> Vec<Vec<Item>> + 'static) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
    let items: Items = Rc::new(items);
    move |ev, window, cx| {
        let items = items.clone();
        let at = ev.position;
        let opened = view.update(cx, |this, cx| this.open_context_menu(at, items, window, cx)).unwrap_or(false);
        if opened {
            cx.stop_propagation();
        }
    }
}

/// The items of a menu, drawn: each group after a line, an item closing its menu as it's picked (unless it keeps it
/// open), then doing what it does.
pub fn draw_items(groups: Vec<Vec<Item>>, holder: Holder, key: &str, view: &WeakEntity<AppView>, cx: &App) -> Vec<AnyElement> {
    let mut out = vec![];
    for (g, group) in groups.into_iter().filter(|g| !g.is_empty()).enumerate() {
        if g > 0 {
            out.push(menu::menu_separator(cx));
        }
        for (i, item) in group.into_iter().enumerate() {
            let id = SharedString::from(format!("{key}-{g}-{i}"));
            let (view, run, keeps) = (view.clone(), item.run.clone(), item.keeps_open);
            let pick = move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                let _ = view.update(cx, |this, cx| {
                    if !keeps {
                        match holder {
                            Holder::Context => this.context_menu = None,
                            Holder::Member => this.member_menu = None,
                        }
                    }
                    run(this, window, cx);
                    cx.notify();
                });
            };
            out.push(match item.checked {
                Some(on) => menu::check_item(id, Some(item.icon), item.label, on, pick, cx),
                None => menu::menu_item(id, Some(item.icon), item.label, None, item.danger, false, pick, cx),
            });
        }
    }
    out
}

impl AppView {
    /// Opens a context menu at `at`, the other menus closing; whether it had anything to show.
    pub(crate) fn open_context_menu(&mut self, at: Point<Pixels>, items: Items, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if items(self, window, cx).iter().all(Vec::is_empty) {
            return false;
        }
        self.message_menu = None;
        self.member_menu = None;
        self.default_menu = None;
        self.sidebar_menu = None;
        self.context_menu = Some(ContextMenu { at, items });
        cx.notify();
        true
    }

    /// Whether a menu is open over what's drawn: a popover under it stays open while the menu's items are picked, as
    /// only the topmost layer takes a press outside it (bits-ui's dismissable layers).
    pub(crate) fn a_menu_is_open(&self) -> bool {
        self.context_menu.is_some() || self.member_menu.is_some() || self.default_menu.is_some() || self.sidebar_menu.is_some()
    }

    /// The open context menu, at the pointer: to its left where the right has no room for it. One whose items are all
    /// gone (what it was about went) closes.
    pub(crate) fn context_menu_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (at, items) = self.context_menu.as_ref().map(|m| (m.at, m.items.clone()))?;
        let groups = items(self, window, cx);
        if groups.iter().all(Vec::is_empty) {
            self.context_menu = None;
            return None;
        }
        let view = cx.entity().downgrade();
        let drawn = draw_items(groups, Holder::Context, "ctx", &view, cx);
        Some(
            menu::menu_panel(crate::ui::floating::Anchor::pointer(at), drawn, move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.context_menu = None;
                    cx.notify();
                });
            }, cx)
            .into_any_element(),
        )
    }
}

/// MessageReference's menu: a reply's quote, a forward's label or a command's line jumps to the message it names, as its
/// click does, and copies its link; one that names none (a deleted message's quote, a forward from a room out of the user's
/// sight) has none, and the message's own menu opens.
pub fn reference_menu(m: &GatewayMessage, space: &str, channel: &str, spaces: &[Space], view: &WeakEntity<AppView>) -> Option<impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static> {
    let link = reference_link(m, space, channel, spaces)?;
    Some(on_right_click(view.clone(), move |_, _, _| {
        let jump = link.clone();
        vec![vec![
            Item::new("message-square-share", crate::i18n::t("chat_jump_to_message"), move |this, _, cx| this.jump_to_link(&jump, cx)),
            Item::copy("link", crate::i18n::t("chat_copy_link"), message_link_url(&link)),
        ]]
    }))
}

// ── The box's bars ───────────────────────────────────────────────────────────

/// Whose draft a bar over a box is: a chat's box, by its key, or the thread's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoxOf {
    Chat(String),
    Thread,
}

impl AppView {
    /// The message a draft replies to and its @.
    fn reply_of(&mut self, of: &BoxOf) -> Option<&mut (String, bool)> {
        match of {
            BoxOf::Chat(key) => self.room_views.get_mut(key).and_then(|v| v.reply.as_mut()),
            BoxOf::Thread => self.thread.as_mut().and_then(|t| t.reply_to.as_mut()),
        }
    }

    /// The box takes the keyboard back, as the bar's buttons give it (onCloseAutoFocus).
    pub(crate) fn focus_box_of(&mut self, of: &BoxOf, window: &mut Window, cx: &mut Context<Self>) {
        let input = match of {
            BoxOf::Chat(key) => self.room_views.get(key).map(|v| v.input.clone()),
            BoxOf::Thread => self.thread.as_ref().map(|t| t.input.clone()),
        };
        if let Some(input) = input {
            window.focus(&gpui::Focusable::focus_handle(input.read(cx), cx));
        }
    }
}

/// The reply bar's menu (#445): Jump to message, the bar's @ as a checkbox while the reply may mention its author
/// (`mentions`: canMention), and Cancel reply; the box has the keyboard after each. It closes once the draft replies to
/// another message, or to none.
pub fn reply_menu(view: WeakEntity<AppView>, of: BoxOf, link: MessageLink, name: String, mentions: bool) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
    on_right_click(view, move |this, _, _| {
        let Some(mention) = this.reply_of(&of).filter(|r| r.0 == link.message).map(|r| r.1) else { return vec![] };
        let (of1, of2, jump) = (of.clone(), of.clone(), link.clone());
        let mut items = vec![Item::new("message-square-share", crate::i18n::t("chat_jump_to_message"), move |this, _, cx| this.jump_to_link(&jump, cx))];
        if mentions {
            items.push(
                Item::new("at-sign", crate::i18n::tv("chat_reply_mention_label", &[("name", name.clone().into())]), move |this, window, cx| {
                    if let Some(r) = this.reply_of(&of1) {
                        r.1 = !r.1;
                    }
                    this.focus_box_of(&of1, window, cx);
                })
                .checked(mention),
            );
        }
        let cancel = Item::new("x", crate::i18n::t("chat_reply_cancel"), move |this, window, cx| {
            match &of2 {
                BoxOf::Chat(key) => {
                    if let Some(v) = this.room_views.get_mut(key) {
                        v.reply = None;
                    }
                }
                BoxOf::Thread => {
                    if let Some(t) = this.thread.as_mut() {
                        t.reply_to = None;
                    }
                }
            }
            this.focus_box_of(&of2, window, cx);
        });
        vec![items, vec![cancel]]
    })
}

/// A draft's file's menu (#445): its spoiler toggle and Remove, as its buttons, the box having the keyboard after. It
/// closes once the file is gone.
pub fn draft_file_menu(view: WeakEntity<AppView>, key: String, index: usize) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
    on_right_click(view, move |this, _, _| {
        let Some(file) = this.room_views.get(&key).and_then(|v| v.files.get(index)) else { return vec![] };
        let spoiler = crate::chat::attachments::is_spoiler(&file.name);
        let name = crate::chat::attachments::display_name(&file.name);
        let of = if key.starts_with("thread:") { BoxOf::Thread } else { BoxOf::Chat(key.clone()) };
        let (k1, k2, of1, of2) = (key.clone(), key.clone(), of.clone(), of);
        vec![vec![
            Item::new(if spoiler { "eye-off" } else { "eye" }, crate::i18n::t(if spoiler { "chat_file_spoiler_remove" } else { "chat_file_spoiler_mark" }), move |this, window, cx| {
                this.toggle_draft_spoiler(&k1, index, cx);
                this.focus_box_of(&of1, window, cx);
            }),
            Item::new("x", crate::i18n::tv("chat_file_remove", &[("name", name.into())]), move |this, window, cx| {
                this.remove_draft_file(&k2, index, cx);
                this.focus_box_of(&of2, window, cx);
            }),
        ]]
    })
}

// ── A text's parts ───────────────────────────────────────────────────────────

/// Where a message's text is drawn, which its parts' menus go by (MessagePartItems' props): the list's Space (its
/// members, roles and moderation), the room whose box a member's Mention writes in (the chat's own list alone), and
/// the conversation the list is of (Share history).
#[derive(Clone, Debug, Default)]
pub struct PartsOf {
    pub space: Option<String>,
    pub mention_room: Option<String>,
    pub conversation: Option<String>,
}

/// MessagePartItems: what a right-click on a part of a message's text opens where messages are drawn (the chat, a
/// thread, the pins, the search's results): a member's mention, their member menu, its Profile beside the mention; a
/// room's, the room's menu while the user can view it; a custom emoji, Copy and the Space it comes from; a code block,
/// Copy code; a link, the default menu; one of Duvet's own links (its chip or button), Open and Copy link.
pub fn part_menu(view: WeakEntity<AppView>, of: PartsOf) -> crate::chat::markdown::OnClick {
    let link = crate::chat::default_menu::link_menu(view.clone());
    Rc::new(move |target, at, window, cx| {
        use crate::chat::markdown::Target;
        let opened = match target {
            Target::Link(_) => return link(target, at, window, cx),
            Target::User(user) => view.update(cx, |this, cx| this.open_mention_menu(user, at, &of, cx)).is_ok(),
            Target::Room(room) => view
                .update(cx, |this, cx| {
                    let st = crate::store::store(cx).read(cx).state.clone();
                    let Some((space, _)) = viewable_room(&st.spaces, room) else { return false };
                    this.open_sidebar_menu(crate::shell::sidebar_menus::MenuOf::Mention { space: space.id.clone(), room: room.clone() }, crate::ui::floating::Anchor::pointer(at), cx);
                    true
                })
                .unwrap_or(false),
            Target::Emoji(id) => {
                let id = id.clone();
                let items: Items = Rc::new(move |_, _, cx| {
                    let st = crate::store::store(cx).read(cx).state.clone();
                    let (text, space) = emoji_of(&id, &crate::chat::emoji_data::custom_emojis(&st), &crate::i18n::t("chat_emoji_unknown"));
                    let mut items = vec![Item::copy("copy", crate::i18n::t("shell_menu_copy"), text)];
                    if let Some(from) = space.and_then(|s| st.spaces.iter().find(|x| x.id == s).cloned()) {
                        items.push(Item::new("arrow-up-right", crate::i18n::tv("shell_menu_open_space", &[("name", from.name.clone().into())]), move |this, _, cx| this.open_place(&from.id, None, crate::shell::pane::OpenHow::Here, cx)));
                    }
                    vec![items]
                });
                view.update(cx, |this, cx| this.open_context_menu(at, items, window, cx)).unwrap_or(false)
            }
            Target::Code(code) => {
                let code = code.clone();
                let items: Items = Rc::new(move |_, _, _| vec![vec![Item::copy("copy", crate::i18n::t("chat_code_copy"), code.clone())]]);
                view.update(cx, |this, cx| this.open_context_menu(at, items, window, cx)).unwrap_or(false)
            }
            Target::Duvet(link) => {
                let link = link.clone();
                let items: Items = Rc::new(move |_, _, _| {
                    let open = link.clone();
                    vec![vec![
                        Item::new("external-link", crate::i18n::t("shell_menu_open"), move |this, _, cx| this.open_duvet_link(&open, cx)),
                        Item::copy("link", crate::i18n::t("shell_menu_copy_link"), crate::chat::duvet_links::duvet_link_url(&link)),
                    ]]
                });
                view.update(cx, |this, cx| this.open_context_menu(at, items, window, cx)).unwrap_or(false)
            }
        };
        if opened {
            cx.stop_propagation();
        }
    })
}

impl AppView {
    /// openPlaceRequest: a Space, or one of its rooms, as a click on it in the spaces column opens it, here, in a new tab
    /// or beside, from a menu elsewhere (a room's mention, a Space's pill, the Space an emoji or a sticker comes from). What
    /// would show under the pins and a thread closes them first (onOpenElsewhere).
    pub(crate) fn open_place(&mut self, space: &str, room: Option<&str>, how: crate::shell::pane::OpenHow, cx: &mut Context<Self>) {
        self.pins_panel = None;
        self.thread = None;
        match room {
            Some(room) => self.open_room(space, room, how, cx),
            None => self.open_space(space, how, cx),
        }
    }

    /// jumpToMessageRequest: the message a link names, its room or conversation opened first unless a pane shows it.
    pub(crate) fn jump_to_link(&mut self, link: &MessageLink, cx: &mut Context<Self>) {
        // What it opens would show under the pins and a thread: they close first (onOpenElsewhere).
        self.pins_panel = None;
        self.thread = None;
        let chat = link.conversation.clone().unwrap_or_else(|| link.room.clone());
        if !self.chats_on_screen().contains(&chat) {
            match &link.conversation {
                Some(conversation) => self.open_conversation(conversation, crate::shell::pane::OpenHow::Here, cx),
                None => self.open_room(&link.space, &link.room, crate::shell::pane::OpenHow::Here, cx),
            }
        }
        let message = link.message.clone();
        crate::store::store(cx).update(cx, |s, cx| s.jump_to(&chat, &message, cx));
        cx.notify();
    }

    /// openDuvetLink: what one of Duvet's own links names, from its chip or button in a message's text, or its menu's
    /// Open: a message jumps there, a bot's invite opens Add a bot to a Space, a Space's Space invite.
    pub(crate) fn open_duvet_link(&mut self, link: &crate::chat::duvet_links::DuvetLink, cx: &mut Context<Self>) {
        use crate::chat::duvet_links::DuvetLink;
        match link {
            DuvetLink::Message(m) => self.jump_to_link(m, cx),
            DuvetLink::Bot(bot) => self.open_bot_invite(bot, cx),
            DuvetLink::Invite(code) => self.open_space_invite(code, cx),
        }
    }

    /// A member's mention's menu (MessagePartItems' MemberMenu): who it names, as the list has them (by the name the
    /// app knows for anyone else); their Profile beside the mention, Mention in the chat's own box, Share history in its
    /// conversation, no Remove from group.
    pub(crate) fn open_mention_menu(&mut self, user: &str, at: Point<Pixels>, of: &PartsOf, cx: &mut Context<Self>) {
        let st = crate::store::store(cx).read(cx).state.clone();
        let space = of.space.as_ref().and_then(|id| st.space(id));
        let conversation = of.conversation.as_ref().and_then(|id| st.conversations.iter().find(|c| &c.id == id));
        let members = match (space, conversation) {
            (Some(sp), _) => crate::chat::members::space_members(sp, &st),
            (None, Some(c)) => crate::chat::members::conversation_members(c, &st),
            _ => vec![],
        };
        let known = members.iter().find(|m| m.user_id == user);
        let person = match known {
            Some(m) => crate::chat::member_menu::person_of(user, m.member_id.as_deref(), &m.name, m.bot, space),
            None => crate::chat::member_menu::person_of(user, None, &known_name(user, &st), false, space),
        };
        let mut state = crate::chat::member_menu::MemberMenuState::new(person, of.space.clone(), of.mention_room.clone(), gpui::point(at.x + gpui::px(12.), at.y - gpui::px(12.)), true);
        state.conversation = of.conversation.clone();
        state.remove_from_group = false;
        state.profile = known.is_some();
        self.open_member_menu(state, at, cx);
    }
}

/// The name the app knows someone by, outside the list's members (personAt's chip text): a Space's user, a
/// conversation's member, or the start of their ID.
fn known_name(user: &str, st: &crate::store::state::State) -> String {
    st.spaces
        .iter()
        .flat_map(|s| s.users.iter())
        .find(|u| u.id == user)
        .map(|u| u.name().to_string())
        .or_else(|| st.conversations.iter().flat_map(|c| c.members.iter()).find(|m| m.user_id == user).map(|m| m.user.alias.clone().unwrap_or_else(|| m.user.username.clone())))
        .unwrap_or_else(|| user.chars().take(8).collect())
}

/// A member menu's own items, after its person's (a voice tile's Focus and Watch stream): a line before them, and
/// hovering one closes the person's Roles or Move to… submenu, as hovering any other item does.
pub fn member_extra(groups: Vec<Vec<Item>>, view: &WeakEntity<AppView>, cx: &App) -> Vec<AnyElement> {
    let drawn = draw_items(groups, Holder::Member, "mm-own", view, cx);
    if drawn.is_empty() {
        return drawn;
    }
    let mut out = vec![menu::menu_separator(cx)];
    for (i, item) in drawn.into_iter().enumerate() {
        let view = view.clone();
        out.push(
            div()
                .id(SharedString::from(format!("mm-own-h-{i}")))
                .w_full()
                .on_hover(move |on, _, cx| {
                    if *on {
                        let _ = view.update(cx, |this, cx| {
                            if let Some((s, _)) = this.member_menu.as_mut().filter(|(s, _)| s.roles_open || s.move_open) {
                                s.roles_open = false;
                                s.move_open = false;
                                cx.notify();
                            }
                        });
                    }
                })
                .child(item)
                .into_any_element(),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::model::flags;

    const SPACE: &str = "0190a3b2-0000-7000-8000-000000000001";
    const ROOM: &str = "0190a3b2-0000-7000-8000-000000000002";
    const MESSAGE: &str = "0190a3b2-0000-7000-8000-000000000003";
    const USER: &str = "0190a3b2-0000-7000-8000-000000000004";
    const EMOJI: &str = "0190a3b2-0000-7000-8000-000000000005";
    const ATTACHMENT: &str = "0190a3b2-0000-7000-8000-000000000006";

    fn pin(names: Option<&str>) -> GatewayMessage {
        GatewayMessage { kind: kind::PIN_NOTICE, referenced_message: Some(ReferencedMessage { kind: Some(0), message_id: names.map(str::to_string), ..Default::default() }), ..Default::default() }
    }

    #[test]
    fn a_pin_notice_jumps_to_the_message_it_pinned_and_opens_the_pins() {
        assert_eq!(notice_menu(&pin(Some(MESSAGE)), false, Some(CallBack::Call)), Some(NoticeMenu { jump: true, pins: true, call: None, delete: false }));
        assert!(notice_menu(&pin(Some(MESSAGE)), true, None).unwrap().delete);
        // A pin notice that names no message has the pins all the same.
        assert_eq!(notice_menu(&pin(None), false, None), Some(NoticeMenu { jump: false, pins: true, call: None, delete: false }));
    }

    #[test]
    fn a_call_notice_calls_back_or_joins_as_the_call_historys_button_does() {
        let call = GatewayMessage { kind: kind::CALL, ..Default::default() };
        assert_eq!(notice_menu(&call, false, Some(CallBack::Join)), Some(NoticeMenu { jump: false, pins: false, call: Some(CallBack::Join), delete: false }));
        assert_eq!(notice_menu(&call, true, Some(CallBack::Call)).unwrap().call, Some(CallBack::Call));
    }

    #[test]
    fn no_menu_where_nothing_is_left() {
        // A call notice during a call, for one who may not delete it; a shared history's notice.
        assert_eq!(notice_menu(&GatewayMessage { kind: kind::CALL, ..Default::default() }, false, None), None);
        let share = GatewayMessage { kind: kind::HISTORY_SHARE, ..Default::default() };
        assert_eq!(notice_menu(&share, false, Some(CallBack::Call)), None);
        assert!(notice_menu(&share, true, None).unwrap().delete);
    }

    #[test]
    fn a_reply_mentions_nobody_on_ones_own_message_a_webhooks_or_a_notice() {
        let theirs = GatewayMessage { author_id: Some(USER.into()), ..Default::default() };
        assert!(can_mention(&theirs, Some("me")));
        assert!(!can_mention(&theirs, Some(USER)));
        assert!(!can_mention(&GatewayMessage { webhook_id: Some("w".into()), ..Default::default() }, Some("me")));
        assert!(!can_mention(&GatewayMessage { kind: kind::PIN_NOTICE, ..theirs }, Some("me")));
    }

    #[test]
    fn the_reply_bars_at_shows_only_where_the_reply_may_mention_its_author() {
        let theirs = GatewayMessage { author_id: Some(USER.into()), ..Default::default() };
        assert_eq!(reply_toggle(&theirs, Some("me"), true), Some(true));
        assert_eq!(reply_toggle(&theirs, Some("me"), false), Some(false));
        // One's own message, a webhook's and a notice have nobody to mention: the bar has no @ at all.
        assert_eq!(reply_toggle(&theirs, Some(USER), true), None);
        assert_eq!(reply_toggle(&GatewayMessage { webhook_id: Some("w".into()), ..theirs.clone() }, Some("me"), true), None);
        assert_eq!(reply_toggle(&GatewayMessage { kind: kind::CALL, ..theirs }, Some("me"), false), None);
    }

    #[test]
    fn the_reply_bar_says_yourself_on_a_reply_to_ones_own_message() {
        let theirs = GatewayMessage { author_id: Some(USER.into()), ..Default::default() };
        let other = reply_line(&theirs, Some("me"), "Ana");
        let own = reply_line(&theirs, Some(USER), "Ana");
        // Someone else's message names its author; one's own says yourself (chat_reply_to's own).
        assert!(other.contains("Ana"));
        assert!(!own.contains("Ana"));
        assert_ne!(own, other);
    }

    // #322: the reply bar reads, in a line, whom it replies to with the name in bold (chat_reply_to's b tag, which both
    // bars draw through rich_text), then the message's own text on one line, drawn as its quote draws it (desktop#819).
    #[test]
    fn the_reply_bar_names_whom_it_replies_to_in_bold_then_their_message_on_one_line() {
        let theirs = GatewayMessage { author_id: Some(USER.into()), content: Some("  Lunch\nat **one**?\r\n\n\tok  ".into()), ..Default::default() };
        let bold = |line: &str| -> Vec<String> {
            crate::i18n::rich(line)
                .into_iter()
                .filter_map(|p| match p {
                    crate::i18n::Piece::Tag(tag, s) if tag == "b" => Some(s),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(bold(&reply_line(&theirs, Some("me"), "Ana")), ["Ana"]);
        // One's own message: yourself, bold all the same.
        let own = bold(&reply_line(&theirs, Some(USER), "Ana"));
        assert!(own.len() == 1 && own[0] != "Ana");
        // Both bars, before their @ and ×: the reply icon, the line with its tag in the name's weight and ink, then the
        // text in the content's face.
        let view = include_str!("view.rs").replace("\r\n", "\n");
        let thread = include_str!("thread.rs").replace("\r\n", "\n");
        let chat_bar = &view[view.find("fn reply_bar(").unwrap()..view.find(".id(\"reply-mention\")").unwrap()];
        let thread_bar = &thread[thread.find("let line = crate::chat::context_menus::reply_line(").unwrap()..thread.find(".id(\"thr-mention\")").unwrap()];
        for bar in [chat_bar, thread_bar] {
            let icon = bar.find(".child(ui::lucide(\"reply\", 14., th.c.ink2))").unwrap();
            let line = bar.find("crate::settings::recipes::rich_text(").unwrap();
            let text = bar.find("faces::CONTENT).child(").unwrap();
            assert!(icon < line && line < text);
            assert!(bar[line..text].contains("FontWeight::SEMIBOLD, Some(th.c.ink))") && bar[line..text].contains(".flex_1().font_family("));
        }
        // The message's text through renderMarkdownLine (render_line) with the chat's names, which take no clicks of their
        // own there: its emojis, mentions, rooms and markdown drawn, where it was its raw text (desktop#819).
        assert!(view.contains("let reply_names = reply.is_some().then(|| md_names.read_only());"));
        assert!(view.contains("reply_bar(room_id, &line, row.content.as_deref().unwrap_or(\"\"), reply_names.as_ref()?, at, menu, &th, cx)"));
        assert!(chat_bar.contains(".child(crate::chat::markdown::render_line(content, names, 12.5, th.c.ink2, Tone::Page, th, 0))"));
        assert!(thread_bar.contains(".child(crate::chat::markdown::render_line(m.content.as_deref().unwrap_or(\"\"), &names.read_only(), 12.5, th.c.ink2, crate::chat::markdown::Tone::Page, &th, 0))"));
    }

    #[test]
    fn a_threads_message_is_replied_to_but_a_notice_an_ephemeral_one_and_one_being_sent() {
        let m = GatewayMessage { id: MESSAGE.into(), nonce: Some("n".into()), kind: kind::DEFAULT, ..Default::default() };
        assert!(replied_in_thread(&m));
        assert!(!replied_in_thread(&GatewayMessage { kind: kind::PIN_NOTICE, ..m.clone() }));
        assert!(!replied_in_thread(&GatewayMessage { flags: Some(flags::EPHEMERAL), ..m.clone() }));
        assert!(!replied_in_thread(&GatewayMessage { id: "n".into(), ..m }));
    }

    #[test]
    fn a_reaction_reacts_or_takes_the_users_back_as_its_click_does() {
        let r = MessageReaction { emoji_name: "👍".into(), users: vec![USER.into()], ..Default::default() };
        assert_eq!(reaction_menu(&r, Some(USER)).toggle, Toggle::Remove);
        assert_eq!(reaction_menu(&r, Some("someone else")).toggle, Toggle::React);
        assert_eq!(reaction_menu(&r, None).toggle, Toggle::React);
    }

    #[test]
    fn a_reaction_copies_a_unicode_emoji_itself_and_a_custom_ones_name() {
        let unicode = MessageReaction { emoji_name: "👍".into(), ..Default::default() };
        assert_eq!(reaction_menu(&unicode, Some(USER)), ReactionMenu { toggle: Toggle::React, custom: false, copy: "👍".into() });
        let custom = MessageReaction { emoji_name: "party".into(), emoji_id: Some(EMOJI.into()), ..Default::default() };
        assert_eq!(reaction_menu(&custom, Some(USER)), ReactionMenu { toggle: Toggle::React, custom: true, copy: ":party:".into() });
    }

    #[test]
    fn a_custom_emoji_copies_its_name_and_opens_the_users_space_it_comes_from() {
        let emojis = [CustomEmoji { id: EMOJI.into(), name: "party".into(), attachment_id: ATTACHMENT.into(), space_id: SPACE.into() }];
        assert_eq!(emoji_of(EMOJI, &emojis, "emoji"), (":party:".into(), Some(SPACE.into())));
        // One the user's Spaces don't have: named as the text names it, with no Space to open.
        assert_eq!(emoji_of(MESSAGE, &emojis, "emoji"), (":emoji:".into(), None));
    }

    #[test]
    fn a_sticker_is_named_with_its_space_when_its_one_of_the_users_spaces() {
        let stickers: BTreeMap<String, Vec<serde_json::Value>> = [(SPACE.to_string(), vec![serde_json::json!({ "name": "wave", "attachment_id": ATTACHMENT })])].into_iter().collect();
        assert_eq!(sticker_of(ATTACHMENT, &stickers), Some(("wave".into(), SPACE.into())));
        assert_eq!(sticker_of(MESSAGE, &stickers), None);
    }

    #[test]
    fn a_quote_and_a_commands_line_jump_to_the_message_they_name() {
        let r = ReferencedMessage { kind: Some(0), message_id: Some(MESSAGE.into()), room_id: Some(ROOM.into()), space_id: Some(SPACE.into()), created_at: Some("2026-11-01T10:00:00Z".into()), ..Default::default() };
        let reply = GatewayMessage { referenced_message: Some(r), ..Default::default() };
        assert_eq!(reference_link(&reply, SPACE, ROOM, &[]), Some(MessageLink { space: SPACE.into(), room: ROOM.into(), message: MESSAGE.into(), conversation: None }));
        let used = GatewayMessage { interaction_metadata: Some(serde_json::json!({ "id": "i", "type": 3, "interacted_message_id": MESSAGE })), ..Default::default() };
        assert_eq!(reference_link(&used, SPACE, ROOM, &[]), Some(MessageLink { space: SPACE.into(), room: ROOM.into(), message: MESSAGE.into(), conversation: None }));
        // A conversation's quote names the conversation.
        assert_eq!(reference_link(&reply, "", ROOM, &[]).and_then(|l| l.conversation), Some(ROOM.into()));
    }

    #[test]
    fn a_quotes_click_jumps_where_its_menu_does_and_a_stickers_shows_it_as_view() {
        let r = ReferencedMessage { kind: Some(0), message_id: Some(MESSAGE.into()), room_id: Some(ROOM.into()), space_id: Some(SPACE.into()), created_at: Some("2026-11-01T10:00:00Z".into()), ..Default::default() };
        let reply = GatewayMessage { referenced_message: Some(r.clone()), ..Default::default() };
        assert_eq!(quote_click(&reply, SPACE, ROOM, &[]), Some(MessageLink { space: SPACE.into(), room: ROOM.into(), message: MESSAGE.into(), conversation: None }));
        assert_eq!(quote_click(&reply, "", ROOM, &[]).and_then(|l| l.conversation), Some(ROOM.into()));
        // A deleted message's quote takes no click, and a command's line has a click of its own.
        let gone = GatewayMessage { referenced_message: Some(ReferencedMessage { created_at: None, ..r }), ..Default::default() };
        assert_eq!(quote_click(&gone, SPACE, ROOM, &[]), None);
        let used = GatewayMessage { interaction_metadata: Some(serde_json::json!({ "id": "i", "type": 3, "interacted_message_id": MESSAGE })), ..Default::default() };
        assert!(reference_link(&used, SPACE, ROOM, &[]).is_some());
        assert_eq!(quote_click(&used, SPACE, ROOM, &[]), None);
        // A Space's sticker's click shows its picture whole, as its menu's View does.
        let view = crate::chat::default_menu::Lead::View { src: format!("{}/attachments/{ATTACHMENT}", crate::common::host_url()), alt: String::new(), size: None };
        assert_eq!(crate::chat::attachments::sticker_view(ATTACHMENT), view);
    }

    #[test]
    fn nothing_to_jump_to_for_a_deleted_quote_or_a_commands_line_without_its_message() {
        let gone = ReferencedMessage { kind: Some(0), message_id: Some(MESSAGE.into()), room_id: Some(ROOM.into()), space_id: Some(SPACE.into()), ..Default::default() };
        assert_eq!(reference_link(&GatewayMessage { referenced_message: Some(gone), ..Default::default() }, SPACE, ROOM, &[]), None);
        let command = GatewayMessage { interaction_metadata: Some(serde_json::json!({ "id": "i", "type": 2, "name": "notes" })), ..Default::default() };
        assert_eq!(reference_link(&command, SPACE, ROOM, &[]), None);
        assert_eq!(reference_link(&GatewayMessage::default(), SPACE, ROOM, &[]), None);
    }

    // #375: Jump to message and Copy message link on a forward's label.
    #[test]
    fn a_forwards_label_jumps_to_its_original_in_its_own_room_while_the_user_can_view_it() {
        use crate::chat::model::ForwardOrigin;
        use crate::model::{GatewayMember, GatewayRole, GatewayRoom};
        let news = "0190a3b2-0000-7000-8000-0000000000b2";
        let there = |permissions: u32| Space {
            id: "another space".into(),
            member: Some(GatewayMember { user_id: "me".into(), ..Default::default() }),
            member_roles: [("me".to_string(), vec!["another space".to_string()])].into_iter().collect(),
            roles: vec![GatewayRole { id: "another space".into(), permissions: permissions as i64, ..Default::default() }],
            rooms: vec![GatewayRoom { id: news.into(), kind: crate::model::ROOM_TEXT, ..Default::default() }],
            ..Default::default()
        };
        let from = ForwardOrigin { message_id: MESSAGE.into(), room_id: news.into(), space_id: "another space".into(), author_id: Some(USER.into()) };
        let forward = GatewayMessage { forwarded_from: Some(from), ..Default::default() };
        let link = Some(MessageLink { space: "another space".into(), room: news.into(), message: MESSAGE.into(), conversation: None });
        let viewable = [there(crate::permissions::flag::VIEW_CHANNELS)];
        assert_eq!(reference_link(&forward, SPACE, ROOM, &viewable), link);
        assert_eq!(quote_click(&forward, SPACE, ROOM, &viewable), link);
        for spaces in [&[][..], &[there(0)]] {
            assert_eq!(reference_link(&forward, SPACE, ROOM, spaces), None);
            assert_eq!(quote_click(&forward, SPACE, ROOM, spaces), None);
        }
    }

    #[test]
    fn a_rooms_message_names_its_space_and_room_a_conversations_the_conversation() {
        assert_eq!(message_in(SPACE, ROOM, MESSAGE), MessageLink { space: SPACE.into(), room: ROOM.into(), message: MESSAGE.into(), conversation: None });
        assert_eq!(message_in("", ROOM, MESSAGE), MessageLink { space: String::new(), room: String::new(), message: MESSAGE.into(), conversation: Some(ROOM.into()) });
        assert_eq!(message_link_url(&message_in(SPACE, ROOM, MESSAGE)), format!("https://duvet.chat/channels/{SPACE}/{ROOM}/{MESSAGE}"));
        assert_eq!(message_link_url(&message_in("", ROOM, MESSAGE)), format!("https://duvet.chat/conversations/{ROOM}/{MESSAGE}"));
    }

    #[test]
    fn a_room_a_mention_names_is_found_while_the_user_can_view_it() {
        use crate::model::{GatewayMember, GatewayRole};
        let space = Space {
            id: SPACE.into(),
            owner_id: "owner".into(),
            member: Some(GatewayMember { id: "m".into(), space_id: SPACE.into(), user_id: USER.into(), ..Default::default() }),
            roles: vec![GatewayRole { id: SPACE.into(), permissions: crate::permissions::flag::VIEW_CHANNELS as i64, ..Default::default() }],
            member_roles: [(USER.to_string(), vec![SPACE.to_string()])].into_iter().collect(),
            rooms: vec![GatewayRoom { id: ROOM.into(), kind: 1, name: "general".into(), ..Default::default() }],
            ..Default::default()
        };
        let spaces = [space];
        assert_eq!(viewable_room(&spaces, ROOM).map(|(_, r)| r.name.as_str()), Some("general"));
        assert!(viewable_room(&spaces, MESSAGE).is_none());
        // Without View Channels, it's out of sight.
        let mut hidden = spaces[0].clone();
        hidden.roles[0].permissions = 0;
        assert!(viewable_room(&[hidden], ROOM).is_none());
    }

    #[test]
    fn a_tile_focuses_or_goes_back_to_the_grid() {
        let now = TileNow { staged: false, connected: true, incoming_video: true, watched: false };
        assert_eq!(tile_menu(TileOf::default(), now), (TileFocus::Focus, None));
        assert_eq!(tile_menu(TileOf::default(), TileNow { staged: true, ..now }).0, TileFocus::Grid);
    }

    #[test]
    fn someone_elses_screen_is_watched_or_stopped_from_the_voice_the_user_is_in() {
        let now = TileNow { staged: false, connected: true, incoming_video: true, watched: false };
        let screen = TileOf { screen: true, own: false };
        assert_eq!(tile_menu(screen, now).1, Some(TileStream::Watch));
        assert_eq!(tile_menu(screen, TileNow { watched: true, ..now }).1, Some(TileStream::Stop));
        assert_eq!(tile_menu(TileOf { screen: true, own: true }, now).1, None);
        assert_eq!(tile_menu(screen, TileNow { connected: false, ..now }).1, None);
        assert_eq!(tile_menu(screen, TileNow { incoming_video: false, ..now }).1, None);
    }

    fn tab(id: &str) -> Tab {
        Tab { channel_id: id.into(), ..Default::default() }
    }

    #[test]
    fn a_strip_tabs_menu_splits_with_the_panes_other_tabs_and_closes_those_around_it() {
        let tabs = [tab("a"), tab("b"), tab("c")];
        let menu = TabMenu { separate: false, split_with: vec![tab("a"), tab("c")], others: vec!["a".into(), "c".into()], left: vec!["a".into()], right: vec!["c".into()] };
        assert_eq!(tab_menu(&tabs, "b", false), menu);
        // In a split, Separate split view stands in Split with's place.
        let split = tab_menu(&tabs, "a", true);
        assert!(split.separate && split.split_with.is_empty());
        assert_eq!(split.right, ["b", "c"]);
        // What would close nothing is there, disabled: the first tab's left, the last's right, a lone tab's others; a
        // lone tab splits with no other tab.
        assert!(tab_menu(&tabs, "a", false).left.is_empty());
        assert!(tab_menu(&tabs, "c", false).right.is_empty());
        assert_eq!(tab_menu(&[tab("a")], "a", false), TabMenu::default());
    }

    const OTHER: &str = "0190a3b2-0000-7000-8000-000000000007";

    /// The user (USER) as a member of SPACE, whose @everyone (its ID is the Space's) gives `permissions`; `owner` owns it.
    fn space_of(owner: &str, permissions: u32, rooms: Vec<GatewayRoom>) -> Space {
        use crate::model::{GatewayMember, GatewayRole};
        Space {
            id: SPACE.into(),
            name: "Menus Club".into(),
            owner_id: owner.into(),
            member: Some(GatewayMember { id: "member".into(), space_id: SPACE.into(), user_id: USER.into(), ..Default::default() }),
            member_roles: [(USER.to_string(), vec![SPACE.to_string()])].into_iter().collect(),
            roles: vec![GatewayRole { id: SPACE.into(), space_id: SPACE.into(), name: "@everyone".into(), permissions: permissions as i64, ..Default::default() }],
            rooms,
            ..Default::default()
        }
    }

    #[test]
    fn a_spaces_menu_has_create_room_for_manage_channels_an_administrators_and_its_owners_included() {
        use crate::permissions::flag;
        assert!(!space_menu(Some(&space_of(OTHER, flag::VIEW_CHANNELS, vec![])), Some(USER)).create_room);
        assert!(space_menu(Some(&space_of(OTHER, flag::MANAGE_CHANNELS, vec![])), Some(USER)).create_room);
        assert!(space_menu(Some(&space_of(OTHER, flag::ADMINISTRATOR, vec![])), Some(USER)).create_room);
        assert!(space_menu(Some(&space_of(USER, 0, vec![])), Some(USER)).create_room);
        assert!(!space_menu(None, Some(USER)).create_room);
    }

    #[test]
    fn a_spaces_menu_has_leave_space_for_anyone_but_its_owner_who_can_only_delete_it() {
        assert!(space_menu(Some(&space_of(OTHER, 0, vec![])), Some(USER)).leave);
        assert!(!space_menu(Some(&space_of(USER, 0, vec![])), Some(USER)).leave);
    }

    fn room(kind: u8) -> GatewayRoom {
        GatewayRoom { id: ROOM.into(), space_id: Some(SPACE.into()), kind, name: "general".into(), ..Default::default() }
    }

    #[test]
    fn a_pane_titles_room_invites_people_for_create_invites_and_has_its_settings_for_manage_channels() {
        use crate::permissions::flag;
        let text = room(1);
        let viewer = flag::VIEW_CHANNELS;
        assert_eq!(room_menu(&space_of(OTHER, viewer, vec![text.clone()]), &text), RoomMenu { invite: false, notifications: true, settings: false });
        assert!(room_menu(&space_of(OTHER, viewer | flag::CREATE_INVITES, vec![text.clone()]), &text).invite);
        assert!(room_menu(&space_of(OTHER, viewer | flag::MANAGE_CHANNELS, vec![text.clone()]), &text).settings);
        assert_eq!(room_menu(&space_of(USER, 0, vec![text.clone()]), &text), RoomMenu { invite: true, notifications: true, settings: true });
    }

    #[test]
    fn a_pane_titles_room_follows_the_rooms_overwrites_one_that_takes_create_invites_away_leaves_no_invite_people() {
        use crate::permissions::flag;
        let text = room(1);
        let mut space = space_of(OTHER, flag::VIEW_CHANNELS | flag::CREATE_INVITES, vec![text.clone()]);
        space.room_overwrites = vec![crate::model::GatewayRoomOverwrite { id: "overwrite".into(), room_id: ROOM.into(), target_id: SPACE.into(), target_type: 0, deny_flags: flag::CREATE_INVITES as i64, ..Default::default() }];
        assert!(!room_menu(&space, &text).invite);
    }

    #[test]
    fn a_pane_titles_room_chooses_notifications_only_in_a_text_room_a_voice_room_holds_no_messages_to_notify_of() {
        let voice = room(2);
        assert!(!room_menu(&space_of(USER, 0, vec![voice.clone()]), &voice).notifications);
    }

    #[test]
    fn a_picker_emoji_copies_a_unicode_emoji_itself_and_a_custom_ones_name_with_the_space_it_comes_from() {
        assert_eq!(picker_emoji_menu("👍", None), PickerEmojiMenu { custom: false, text: "👍".into(), space: None });
        let party = CustomEmoji { id: EMOJI.into(), name: "party".into(), attachment_id: ATTACHMENT.into(), space_id: SPACE.into() };
        assert_eq!(picker_emoji_menu(&format!("<:{EMOJI}:>"), Some(&party)), PickerEmojiMenu { custom: true, text: ":party:".into(), space: Some(SPACE.into()) });
    }
}
