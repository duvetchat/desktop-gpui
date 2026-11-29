//! routes/app/+page.svelte: the app's shell. Until the first READY (and its lists) it shows "Connecting…"; then one
//! grid, whose top row is the window's title line, shared by the sidebar's header and the tab strip: the sidebar takes
//! the first column top to bottom, the chat the rest.
mod friends;
mod now;
pub mod pane;
mod panes;
pub mod prefs;
mod sidebar;
mod switcher;

use std::collections::{BTreeMap, HashMap};

use gpui::{
    Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

use crate::app::{Navigate, Route};

gpui::actions!(shell, [OpenSwitcher, NewTab, CloseTab, NextTab, PreviousTab, ToggleSidebar]);

/// The shell's keys (shellShortcut, and PaneView's Ctrl+W): the switcher, the sidebar, and the focused pane's tabs.
pub fn bind_keys(cx: &mut gpui::App) {
    use gpui::KeyBinding;
    cx.bind_keys([
        KeyBinding::new("ctrl-k", OpenSwitcher, None),
        KeyBinding::new("ctrl-t", NewTab, None),
        KeyBinding::new("ctrl-w", CloseTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
        KeyBinding::new("ctrl-shift-s", ToggleSidebar, None),
    ]);
}
use crate::i18n::t;
use crate::store::{StoreEvent, store};
use crate::theme::{Mode, faces, theme};
use crate::ui::{self, Size, text_input::TextInput};
use pane::{OpenHow, PaneLeaf, PaneNode, SpaceLanding, Tab};
use prefs::{Pins, SpaceTree, SidebarPrefs};

const LOGO_ON_LIGHT: &str = include_str!("../../assets/brand/logo/app-icon-rounded.svg");
const LOGO_ON_DARK: &str = include_str!("../../assets/brand/logo/app-icon-colored.svg");

/// The sidebar's logo: the rounded one on light, the coloured one on dark.
pub fn logo_svg(mode: Mode) -> String {
    if mode == Mode::Light { LOGO_ON_LIGHT } else { LOGO_ON_DARK }.to_string()
}

/// roomLevel (lib/notification-levels.ts): a room's own level, else its Space's, else the Space's default (missing:
/// only mentions). A room is quiet at nothing (quietPlaces): its unread mark and mentions don't show.
pub fn room_level(levels: &BTreeMap<String, u8>, space_id: &str, default_notifications: Option<u8>, room_id: &str) -> u8 {
    levels.get(room_id).or_else(|| levels.get(space_id)).copied().unwrap_or(default_notifications.unwrap_or(1))
}

pub fn room_quiet(levels: &BTreeMap<String, u8>, space_id: &str, default_notifications: Option<u8>, room_id: &str) -> bool {
    room_level(levels, space_id, default_notifications, room_id) == 2
}

/// conversationLevel: a conversation's own level, else every message. Quiet at nothing.
pub fn conversation_quiet(levels: &BTreeMap<String, u8>, conversation_id: &str) -> bool {
    levels.get(conversation_id).copied().unwrap_or(0) == 2
}

/// `duvet.openRooms.v1`: the pane tree and the Space the sidebar showed, saved as they change.
pub const OPEN_ROOMS_KEY: &str = "duvet.openRooms.v1";

/// The Friends view's lists (FriendsView's `Tab`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FriendsTab {
    Friends,
    Pending,
    Sent,
    Add,
}

pub struct AppView {
    pub(crate) sidebar_prefs: SidebarPrefs,
    pub(crate) space_tree: SpaceTree,
    tree_user: Option<String>,
    pub(crate) pins: Pins,
    /// The Friends view hides the panes (showFriendsView).
    pub(crate) show_friends: bool,
    pub(crate) root: PaneNode,
    pub(crate) focused: String,
    /// The tree saved is read once the Spaces and the lists are in (hasRestoredRooms).
    restored: bool,
    /// The sidebar's Space (sidebarSpaceId).
    pub(crate) sidebar_space: Option<String>,
    /// The pane whose More menu is open, and where it was pressed.
    pub(crate) pane_menu: Option<(String, gpui::Point<gpui::Pixels>)>,
    pub(crate) now_prefs: now::NowPrefs,
    /// Requests and invites being answered, so a second click doesn't send it again.
    pub(crate) answering: std::collections::HashSet<String>,
    pub(crate) switcher: Option<switcher::Switcher>,
    focus: gpui::FocusHandle,
    pub(crate) nav_docked: bool,
    pub(crate) chats_expanded: bool,
    pub(crate) settings_open: bool,
    last_room_by_space: HashMap<String, String>,
    pub(crate) friends_tab: FriendsTab,
    pub(crate) friend_query: Entity<TextInput>,
    pub(crate) add_id: Entity<TextInput>,
    pub(crate) add_state: friends::AddState,
    pub(crate) id_copied: bool,
    pub(crate) id_copy_round: u64,
}

impl EventEmitter<Navigate> for AppView {}

impl AppView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let s = store(cx);
        cx.observe(&s, |this, s, cx| {
            this.load_tree(s.read(cx).state.me().map(str::to_string));
            this.restore_or_prune(cx);
            cx.notify();
        })
        .detach();
        cx.subscribe_in(&s, window, |_, _, ev: &StoreEvent, _, cx| {
            if let StoreEvent::SignedOut = ev {
                cx.emit(Navigate(Route::SignIn));
            }
        })
        .detach();
        s.update(cx, |s, cx| s.connect(cx));
        let friend_query = cx.new(|cx| TextInput::new(cx, t("people_friends_search")));
        let add_id = cx.new(|cx| TextInput::new(cx, t("people_friends_user_id")));
        friends::watch_inputs(&friend_query, &add_id, window, cx);
        let first = PaneNode::Leaf(pane::make_leaf(vec![], None));
        let focused = first.id().to_string();
        AppView {
            sidebar_prefs: prefs::parse_sidebar(crate::storage::Storage::shared().get(prefs::SIDEBAR_PREFS_KEY).as_deref()),
            space_tree: SpaceTree::default(),
            tree_user: None,
            pins: prefs::load_pins(),
            show_friends: true,
            root: first,
            focused,
            restored: false,
            sidebar_space: None,
            pane_menu: None,
            now_prefs: now::load_now_prefs(),
            answering: Default::default(),
            switcher: None,
            focus: {
                let f = cx.focus_handle();
                f.focus(window);
                f
            },
            nav_docked: true,
            chats_expanded: false,
            settings_open: false,
            last_room_by_space: HashMap::new(),
            friends_tab: FriendsTab::Friends,
            friend_query,
            add_id,
            add_state: friends::AddState::default(),
            id_copied: false,
            id_copy_round: 0,
        }
    }

    /// The Spaces unfolded are the user's: read once their ID is known, again for another user.
    fn load_tree(&mut self, me: Option<String>) {
        if me.is_some() && me != self.tree_user {
            if let Some(user) = &me {
                self.space_tree = prefs::load_space_tree(user).0;
            }
            self.tree_user = me;
        }
    }

    pub(crate) fn save_tree(&mut self, _cx: &mut Context<Self>) {
        if let Some(user) = &self.tree_user {
            prefs::save_space_tree(user, &self.space_tree);
        }
    }

    /// The Space of the room the focused pane shows (sidebarGuild's).
    pub(crate) fn selected_space_id(&self) -> Option<String> {
        if self.show_friends {
            return None;
        }
        self.active_tab().filter(|t| !t.is_conversation()).map(|t| t.space_id.clone())
    }

    /// The focused pane's active tab.
    pub(crate) fn active_tab(&self) -> Option<&Tab> {
        let leaf = pane::find_leaf(&self.root, &self.focused)?;
        leaf.tabs.iter().find(|t| Some(&t.channel_id) == leaf.active_channel_id.as_ref())
    }

    /// sidebarActiveChannelId: the focused pane's chat, none while the Friends view shows.
    pub(crate) fn active_channel(&self) -> Option<String> {
        if self.show_friends {
            return None;
        }
        pane::find_leaf(&self.root, &self.focused).and_then(|l| l.active_channel_id.clone())
    }

    /// The tree saved, read once all Spaces and the lists are in; afterwards, the tabs of rooms and conversations
    /// that went close (tabStaysOpen).
    fn restore_or_prune(&mut self, cx: &mut Context<Self>) {
        let st = &store(cx).read(cx).state;
        if !(st.all_spaces_ready && st.friends_ready) {
            return;
        }
        if !self.restored {
            self.restored = true;
            let saved = crate::storage::Storage::shared().get(OPEN_ROOMS_KEY).and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok());
            if let Some(saved) = saved {
                let tree = saved.get("pane").cloned().and_then(|p| serde_json::from_value::<PaneNode>(p).ok());
                match tree {
                    Some(tree) => {
                        if let Some(kept) = pane::filter_pane_tree(&tree, &|t| pane::tab_stays_open(t, &st.spaces, &st.conversations)) {
                            self.focused = pane::first_leaf(&kept).id.clone();
                            self.root = kept;
                        }
                        if let Some(space) = saved.get("activeSpaceId").and_then(|v| v.as_str()) {
                            if st.space(space).is_some() {
                                self.sidebar_space = Some(space.to_string());
                            }
                        }
                    }
                    None => crate::storage::Storage::shared().remove(OPEN_ROOMS_KEY),
                }
            }
            return;
        }
        let keep = |t: &Tab| pane::tab_stays_open(t, &st.spaces, &st.conversations);
        if pane::leaves_of(&self.root).iter().any(|l| l.tabs.iter().any(|t| !keep(t))) {
            let kept = pane::filter_pane_tree(&self.root, &keep).unwrap_or_else(|| PaneNode::Leaf(pane::make_leaf(vec![], None)));
            if pane::find_leaf(&kept, &self.focused).is_none() {
                self.focused = pane::first_leaf(&kept).id.clone();
            }
            self.root = kept;
            self.save_panes();
        }
    }

    pub(crate) fn save_panes(&self) {
        if !self.restored {
            return;
        }
        let v = serde_json::json!({ "pane": self.root, "activeSpaceId": self.sidebar_space });
        crate::storage::Storage::shared().set(OPEN_ROOMS_KEY, &v.to_string());
    }

    /// handlePaneUpdate: a new tree, saved, with the sidebar following the focused pane's room.
    pub(crate) fn set_panes(&mut self, root: PaneNode, focused: String, cx: &mut Context<Self>) {
        self.root = root;
        self.focused = focused;
        if let Some(t) = self.active_tab().filter(|t| !t.is_conversation()).cloned() {
            self.sidebar_space = Some(t.space_id.clone());
            self.last_room_by_space.insert(t.space_id, t.channel_id);
        }
        self.save_panes();
        cx.notify();
    }

    /// openTab: a chat in the focused pane (never a duplicate), leaving the Friends view.
    pub(crate) fn open_tab(&mut self, tab: Tab, how: OpenHow, cx: &mut Context<Self>) {
        let from_friends = self.show_friends;
        self.show_friends = false;
        let (root, focused) = pane::open_tab_in(&self.root, &self.focused, &tab, how, from_friends);
        self.set_panes(root, focused, cx);
    }

    /// openConversationTab: in the pane that has it open already, else the focused one.
    pub(crate) fn open_conversation(&mut self, conversation_id: &str, how: OpenHow, cx: &mut Context<Self>) {
        let st = &store(cx).read(cx).state;
        let Some(conv) = st.conversations.iter().find(|c| c.id == conversation_id) else { return };
        let tab = pane::conversation_tab(conv, st.me());
        let (focused, how) = pane::conversation_target(&self.root, &self.focused, conversation_id, how);
        self.focused = focused;
        self.open_tab(tab, how, cx);
    }

    /// handleFriendsSelect: the Friends button always opens the friends list.
    pub(crate) fn show_friends_view(&mut self, cx: &mut Context<Self>) {
        self.show_friends = true;
        cx.notify();
    }

    /// activateTab: one of the focused pane's tabs, shown.
    pub(crate) fn activate_tab(&mut self, channel_id: &str, cx: &mut Context<Self>) {
        self.show_friends = false;
        let id = channel_id.to_string();
        let root = pane::update_leaf(&self.root, &self.focused, &|l| PaneNode::Leaf(PaneLeaf { active_channel_id: Some(id.clone()), ..l.clone() }));
        let focused = self.focused.clone();
        self.set_panes(root, focused, cx);
    }

    /// closeTabs: a pane of a split that loses its last tab goes, a lone one stays empty.
    pub(crate) fn close_tabs(&mut self, ids: &[String], cx: &mut Context<Self>) {
        let Some(leaf) = pane::find_leaf(&self.root, &self.focused).cloned() else { return };
        let (tabs, active) = pane::close_tabs_in(&leaf, ids);
        if tabs.is_empty() && matches!(self.root, PaneNode::Split { .. }) {
            let root = pane::remove_leaf(&self.root, &leaf.id).unwrap_or_else(|| PaneNode::Leaf(pane::make_leaf(vec![], None)));
            let focused = pane::first_leaf(&root).id.clone();
            self.set_panes(root, focused, cx);
            return;
        }
        let root = pane::update_leaf(&self.root, &leaf.id, &|l| PaneNode::Leaf(PaneLeaf { tabs: tabs.clone(), active_channel_id: active.clone(), id: l.id.clone() }));
        let focused = self.focused.clone();
        self.set_panes(root, focused, cx);
    }

    pub(crate) fn toggle_space(&mut self, id: &str, cx: &mut Context<Self>) {
        let open = self.space_tree.is_space_open(id);
        self.space_tree.set_space_open(id, !open);
        self.save_tree(cx);
        cx.notify();
    }

    /// handleGuildSelect with spaceLanding: the Space's room shown last, else its first text room; a Space with no text
    /// room only unfolds.
    pub(crate) fn open_space_here(&mut self, space_id: &str, cx: &mut Context<Self>) {
        let st = &store(cx).read(cx).state;
        let Some(space) = st.space(space_id) else { return };
        let first = sidebar::first_text_room(space);
        let landing = pane::space_landing(&self.root, &self.focused, space_id, self.last_room_by_space.get(space_id).map(String::as_str), first.as_deref());
        self.space_tree.set_space_open(space_id, true);
        self.save_tree(cx);
        self.sidebar_space = Some(space_id.to_string());
        self.show_friends = false;
        match landing {
            Some(SpaceLanding::Tab { leaf_id, channel_id }) => {
                self.focused = leaf_id;
                self.activate_tab(&channel_id, cx);
            }
            Some(SpaceLanding::Room(room)) => self.open_room(space_id, &room, OpenHow::Here, cx),
            None => cx.notify(),
        }
    }

    /// onSidebarSelect: a room of any Space, in the focused pane; a voice room only for someone who can join it.
    pub(crate) fn open_room(&mut self, space_id: &str, room_id: &str, how: OpenHow, cx: &mut Context<Self>) {
        let st = &store(cx).read(cx).state;
        let Some(space) = st.space(space_id) else { return };
        let Some(room) = space.rooms.iter().find(|r| r.id == room_id) else { return };
        if room.kind == crate::model::ROOM_CATEGORY {
            return;
        }
        if room.kind == crate::model::ROOM_VOICE && !crate::permissions::has_permission(space, room, crate::permissions::flag::JOIN_VOICE) {
            return;
        }
        let kind = if room.kind == crate::model::ROOM_VOICE { "voice" } else { "text" };
        let tab = Tab { channel_id: room.id.clone(), channel_name: room.name.clone(), channel_type: kind.into(), space_id: space_id.to_string(), kind: None };
        self.open_tab(tab, how, cx);
    }

    fn connecting(&self, cx: &mut Context<Self>) -> gpui::Div {
        let th = theme(cx);
        div().size_full().bg(th.c.bg).font_family(faces::SANS).line_height(gpui::relative(1.5)).flex().items_center().justify_center().child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(16.))
                .child(ui::spinner("connecting", 32., crate::theme::mix_alpha(th.c.ink2, 0.25), th.c.ink2))
                .child(div().text_color(th.c.ink2).text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(t("public_app_connecting"))),
        )
    }

}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (ready, has_user) = {
            let st = &store(cx).read(cx).state;
            (st.friends_ready, st.current_user.is_some())
        };
        if !(ready && has_user) {
            return self.connecting(cx).into_any_element();
        }
        let th = theme(cx).clone();
        let width = if self.nav_docked { self.sidebar_prefs.width } else { 0. };
        let main = div()
            .min_w_0()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .bg(th.c.bg)
            .border_l_1()
            .border_color(th.c.line)
            .overflow_hidden()
            .child(if self.show_friends { self.friends_view(window, cx).into_any_element() } else { self.pane_view(&self.root.clone(), window, cx) });
        div()
            .size_full()
            .flex()
            .bg(th.c.bg)
            .text_color(th.c.ink)
            .font_family(faces::SANS)
            // The page's line height (Tailwind's preflight); text-xs, -sm, -base and -lg set their own.
            .line_height(gpui::relative(1.5))
            .overflow_hidden()
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &OpenSwitcher, window, cx| this.open_switcher(OpenHow::Here, window, cx)))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.open_switcher(OpenHow::Tab, window, cx)))
            .on_action(cx.listener(|this, _: &CloseTab, _, cx| {
                if let Some(id) = this.active_channel() {
                    this.close_tabs(&[id], cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NextTab, _, cx| this.step_tab(1, cx)))
            .on_action(cx.listener(|this, _: &PreviousTab, _, cx| this.step_tab(-1, cx)))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                this.nav_docked = !this.nav_docked;
                cx.notify();
            }))
            .when(self.nav_docked, |d| d.child(div().w(px(width)).h_full().flex_none().relative().child(self.sidebar(cx))))
            .child(div().min_w_0().flex_1().h_full().flex().flex_col().child(self.title_strip(cx)).child(main))
            .children(self.switcher_view(window, cx))
            .into_any_element()
    }
}

impl AppView {
    /// Ctrl+Tab and Ctrl+Shift+Tab: the next or previous of the focused pane's tabs, going round.
    fn step_tab(&mut self, step: i32, cx: &mut Context<Self>) {
        let Some(leaf) = pane::find_leaf(&self.root, &self.focused) else { return };
        let ids: Vec<String> = leaf.tabs.iter().map(|t| t.channel_id.clone()).collect();
        if let Some(next) = pane::stepped_tab(&ids, self.active_channel().as_deref(), step) {
            self.activate_tab(&next, cx);
        }
    }
}
