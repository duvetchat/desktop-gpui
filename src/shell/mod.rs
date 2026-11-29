//! routes/app/+page.svelte: the app's shell. Until the first READY (and its lists) it shows "Connecting…"; then one
//! grid, whose top row is the window's title line, shared by the sidebar's header and the tab strip: the sidebar takes
//! the first column top to bottom, the chat the rest.
mod friends;
pub mod prefs;
mod sidebar;

use std::collections::{BTreeMap, HashMap};

use gpui::{
    Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

use crate::app::{Navigate, Route};
use crate::i18n::t;
use crate::store::{StoreEvent, store};
use crate::theme::{Mode, faces, theme};
use crate::ui::{self, Size, text_input::TextInput};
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

/// What the main column shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Friends,
    Room(String, String),
    Conversation(String),
}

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
    pub(crate) place: Place,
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
        AppView {
            sidebar_prefs: prefs::parse_sidebar(crate::storage::Storage::shared().get(prefs::SIDEBAR_PREFS_KEY).as_deref()),
            space_tree: SpaceTree::default(),
            tree_user: None,
            pins: prefs::load_pins(),
            place: Place::Friends,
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

    /// The Space the sidebar shows unfolded as the one in view: the focused room's.
    pub(crate) fn selected_space_id(&self) -> Option<String> {
        match &self.place {
            Place::Room(space, _) => Some(space.clone()),
            _ => None,
        }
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
        let landing = self
            .last_room_by_space
            .get(space_id)
            .filter(|r| space.rooms.iter().any(|x| &x.id == *r))
            .cloned()
            .or_else(|| sidebar::first_text_room(space));
        self.space_tree.set_space_open(space_id, true);
        self.save_tree(cx);
        match landing {
            Some(room) => self.open_room(space_id, &room, cx),
            None => cx.notify(),
        }
    }

    pub(crate) fn open_room(&mut self, space_id: &str, room_id: &str, cx: &mut Context<Self>) {
        self.last_room_by_space.insert(space_id.to_string(), room_id.to_string());
        self.place = Place::Room(space_id.to_string(), room_id.to_string());
        cx.notify();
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

    /// TitleStrip: the tabs (here the Friends tab), New tab, then empty room that drags the window.
    fn title_strip(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let th = theme(cx).clone();
        let friends_tab = div()
            .id("tab-friends")
            .w(px(144.))
            .min_w(px(112.))
            .h(px(34.))
            .flex()
            .items_center()
            .gap(px(4.))
            .pl(px(10.))
            .pr(px(10.))
            .rounded(px(10.))
            .bg(th.c.card)
            .relative()
            .shadow(th.shadow.raised.clone())
            .child(ui::ring(0.5, th.c.line, px(10.)))
            .text_color(th.c.ink)
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.place = Place::Friends;
                cx.notify();
            }))
            .child(div().size(px(18.)).flex_none().flex().items_center().justify_center().child(ui::lucide("users", 14., th.c.ink)))
            .child(div().min_w_0().flex_1().truncate().child(t("shell_friends")));
        let tabs = div().h_full().min_w_0().flex().items_center().gap(px(4.)).px(px(2.)).py(px(4.)).when(self.place == Place::Friends, |d| d.child(friends_tab));
        div()
            .h(px(52.))
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(10.))
            .pr(px(10.))
            .bg(th.c.bg)
            .text_color(th.c.ink)
            .border_l_1()
            .border_color(th.c.line)
            .when(!self.nav_docked, |d| {
                d.child(ui::icon_button(
                    "show-sidebar",
                    "panel-left",
                    Size::Md,
                    false,
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.nav_docked = true;
                        cx.notify();
                    }),
                    cx,
                ))
            })
            .child(tabs)
            .child(ui::icon_button("new-tab", "plus", Size::Md, false, false, |_, _, _| {}, cx))
            .child(div().h_full().flex_1())
    }

    /// A pane whose port comes with the chats (PaneView, ConversationView).
    fn pane(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let title = match &self.place {
            Place::Room(space, room) => st.space(space).and_then(|s| s.rooms.iter().find(|r| &r.id == room)).map(|r| format!("# {}", r.name)).unwrap_or_default(),
            Place::Conversation(id) => st.conversations.iter().find(|c| &c.id == id).map(|c| sidebar::conversation_title(c, st.me())).unwrap_or_default(),
            Place::Friends => String::new(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().h(px(52.)).flex_none().flex().items_center().px(px(14.)).border_b_1().border_color(th.c.line).font_family(faces::SANS).text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().flex_1())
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
            .child(match self.place {
                Place::Friends => self.friends_view(window, cx).into_any_element(),
                _ => self.pane(cx).into_any_element(),
            });
        div()
            .size_full()
            .flex()
            .bg(th.c.bg)
            .text_color(th.c.ink)
            .font_family(faces::SANS)
            // The page's line height (Tailwind's preflight); text-xs, -sm, -base and -lg set their own.
            .line_height(gpui::relative(1.5))
            .overflow_hidden()
            .when(self.nav_docked, |d| d.child(div().w(px(width)).h_full().flex_none().relative().child(self.sidebar(cx))))
            .child(div().min_w_0().flex_1().h_full().flex().flex_col().child(self.title_strip(cx)).child(main))
            .into_any_element()
    }
}
