//! routes/app/+page.svelte: the app's shell. Until the first READY (and its lists) it shows "Connecting…"; then one
//! grid, whose top row is the window's title line, shared by the sidebar's header and the tab strip: the sidebar takes
//! the first column top to bottom, the chat the rest.
pub mod edge;
pub mod notices;
pub mod room_drag;
mod friends;
mod now;
mod open_chats;
pub mod pane;
mod panes;
pub mod new_chat;
pub(crate) mod create_chooser;
pub(crate) mod add_space;
pub mod invite;
pub(crate) mod invite_modals;
pub mod prompt;
pub mod sidebar_menus;
pub mod status_menu;
pub mod prefs;
pub mod sidebar;
pub(crate) mod switcher;
mod voice_note_bar;
mod call_card;
pub(crate) mod media_window;
pub(crate) mod typing;
pub(crate) mod voice_panel;
mod share_menu;
pub(crate) mod stream_window;
pub(crate) mod e2e_gate;
pub(crate) mod region;
pub(crate) mod keyboard;

use std::collections::{BTreeMap, HashMap};

use gpui::{
    Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    Styled, Window, div, prelude::*, px,
};

use crate::app::{Navigate, Route};

gpui::actions!(shell, [OpenSwitcher, NewTab, CloseTab, ClosePaneTab, NextTab, PreviousTab, ToggleSidebar, ToggleTabs, OpenCreate, OpenSettings, NextChat, PreviousChat, NextUnread, ToggleShortcuts]);

/// A digit's tab, with ⌘ on macOS or Ctrl elsewhere (tabOf): `index` 0 to 7 for 1 to 8, -1 for 9, the last.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = shell, no_json)]
pub struct OpenTab {
    pub index: i32,
}

/// The shell's keys (shellShortcut, and PaneView's Ctrl+W): the switcher, the sidebar, and the focused pane's tabs.
pub fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys(shell_bindings(cfg!(target_os = "macos")));
}

/// shellShortcut's keys on each system, as the source's desktop app takes them: ⌘K, ⌘T, ⌘W and ⌃⌘S on macOS; Ctrl K,
/// Ctrl T and Ctrl Shift S elsewhere. Ctrl W closes a tab on every system (PaneView's own key, which no dialog or menu
/// holds back, unlike ⌘W). ⌃Tab and ⌃⇧Tab step through the tabs on both. ⌘N or Ctrl N opens the Create chooser (#771),
/// ⌃⌘T or Ctrl Shift T shows or hides the tabs (#777), and ⌘, or Ctrl , opens Settings (isSettingsShortcut).
/// KeyboardLayer's shortcutCommand: ⌘ or Ctrl with 1 to 9 opens the focused pane's tabs, 9 the last; Alt with ↓ or ↑ its
/// next or previous one, and Alt Shift ↓ the next chat with unread messages, on every system; ⌘/ or Ctrl / shows or
/// hides the shortcuts.
fn shell_bindings(mac: bool) -> Vec<gpui::KeyBinding> {
    use gpui::KeyBinding;
    let (switcher, new_tab, sidebar, tabs, create, settings, shortcuts) = if mac {
        ("cmd-k", "cmd-t", "ctrl-cmd-s", "ctrl-cmd-t", "cmd-n", "cmd-,", "cmd-/")
    } else {
        ("ctrl-k", "ctrl-t", "ctrl-shift-s", "ctrl-shift-t", "ctrl-n", "ctrl-,", "ctrl-/")
    };
    let mut keys = vec![
        KeyBinding::new(switcher, OpenSwitcher, None),
        KeyBinding::new(new_tab, NewTab, None),
        KeyBinding::new("ctrl-w", ClosePaneTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
        KeyBinding::new(sidebar, ToggleSidebar, None),
        KeyBinding::new(tabs, ToggleTabs, None),
        KeyBinding::new(create, OpenCreate, None),
        KeyBinding::new(settings, OpenSettings, None),
        KeyBinding::new("alt-down", NextChat, None),
        KeyBinding::new("alt-up", PreviousChat, None),
        KeyBinding::new("alt-shift-down", NextUnread, None),
        KeyBinding::new(shortcuts, ToggleShortcuts, None),
    ];
    if mac {
        keys.push(KeyBinding::new("cmd-w", CloseTab, None));
    }
    let primary = if mac { "cmd" } else { "ctrl" };
    for digit in 1..=9 {
        keys.push(KeyBinding::new(&format!("{primary}-{digit}"), OpenTab { index: if digit == 9 { -1 } else { digit - 1 } }, None));
    }
    keys
}

/// A shell shortcut, as its tooltip or menu writes it (SHELL_KEYS).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShellKey {
    Switcher,
    NewTab,
    CloseTab,
    ToggleSidebar,
    ToggleTabs,
    Create,
}

/// keysFor(isMac, SHELL_KEYS.x): a shell shortcut as this system writes it.
pub(crate) fn shell_keys(key: ShellKey) -> String {
    shell_keys_on(cfg!(target_os = "macos"), key)
}

/// macOS's symbols, or Ctrl's keys in the app's language.
fn shell_keys_on(mac: bool, key: ShellKey) -> String {
    use ShellKey::*;
    if mac {
        return match key {
            Switcher => "⌘K",
            NewTab => "⌘T",
            CloseTab => "⌘W",
            ToggleSidebar => "⌃⌘S",
            ToggleTabs => "⌃⌘T",
            Create => "⌘N",
        }
        .to_string();
    }
    let ctrl = |key: &str| crate::i18n::tv("keys_ctrl_with", &[("key", key.into())]);
    match key {
        Switcher => ctrl("K"),
        NewTab => ctrl("T"),
        CloseTab => ctrl("W"),
        Create => ctrl("N"),
        ToggleSidebar => crate::i18n::tv("keys_ctrl_shift_with", &[("key", "S".into())]),
        ToggleTabs => crate::i18n::tv("keys_ctrl_shift_with", &[("key", "T".into())]),
    }
}
use crate::i18n::t;
use crate::store::{StoreEvent, store};
use crate::theme::{Mode, faces, theme};
use crate::ui::{self, Size, focus::FocusStop, text_input::TextInput};
use pane::{OpenHow, PaneLeaf, PaneNode, SpaceLanding, Tab};
use prefs::{Pins, SpaceTree, SidebarPrefs};

/// A right-click menu that several handlers open: a card's or a row's own, and its stops' `menu`, as the keyboard's
/// contextmenu goes up from a focused button to its card's or its row's ContextMenu in the source.
pub(crate) type SharedMenu = std::rc::Rc<dyn Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App)>;

/// `menu` as one more handler, for a right-click or a stop's `menu`.
pub(crate) fn menu_handler(menu: SharedMenu) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
    move |ev, window, cx| menu(ev, window, cx)
}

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
    /// frozenNews: the selected Space and whether it had news when it was selected, the group it stays in meanwhile.
    pub(crate) frozen_news: Option<(String, bool)>,
    /// The pane whose More menu is open, and its More button, which the menu opens under.
    pub(crate) pane_menu: Option<(String, gpui::Bounds<gpui::Pixels>)>,
    pub(crate) now_prefs: now::NowPrefs,
    /// Requests and invites being answered, so a second click doesn't send it again.
    pub(crate) answering: std::collections::HashSet<String>,
    pub(crate) switcher: Option<switcher::Switcher>,
    /// Each chat's message box, which every pane on the chat shares.
    pub(crate) room_views: HashMap<String, crate::chat::view::RoomView>,
    /// The chats the panes show, whose lists the store keeps whole (keep): handed to it as they change.
    held_lists: std::collections::HashSet<String>,
    /// Each pane's list of the chat it shows, by its pane, for the visit (#334): its scroll, its place, its "new messages"
    /// line (PaneView's channelUnreadAfter), apart from another pane's on the same chat.
    pub(crate) pane_lists: HashMap<String, crate::chat::view::PaneList>,
    /// Each pane's read state of the chats it shows: their «new messages» lines, what it acked, whether its list is at its
    /// bottom (chat/reads.rs).
    pub(crate) pane_reads: HashMap<String, crate::chat::reads::PaneReads>,
    /// Each list's rows fading up (#781), by the part of the window it's drawn in: a pane's chat.
    pub(crate) row_fades: HashMap<gpui::EntityId, crate::chat::view::RowFades>,
    /// Each list's keyboard focus (#316), by the part of the window it's drawn in, as its fades.
    pub(crate) list_focus: HashMap<gpui::EntityId, crate::chat::view::ListFocus>,
    /// The message row under the pointer (hoveredMessageId), whose hover bar shows, with the part of the window its list
    /// is drawn in: each pane's list its own (#334), as its fades (#336).
    pub(crate) hovered_message: Option<(gpui::EntityId, String)>,
    pub(crate) message_menu: Option<crate::chat::actions::MessageMenu>,
    /// The message edited in each chat, by its box's key (Chat's editingMessageId, one per chat view): an edit elsewhere
    /// leaves it be, and it ends as no pane shows its chat any more, unless the chat keeps it from its first save (#325,
    /// #326).
    pub(crate) editing: HashMap<String, crate::chat::actions::Editing>,
    pub(crate) confirm: Option<crate::chat::actions::Confirm>,
    /// sentNotices: when the user's typing notice last went to each chat.
    pub(crate) sent_notices: HashMap<String, std::time::Instant>,
    /// The voice notes being recorded, by their room.
    pub(crate) recordings: HashMap<String, crate::chat::recording::Recording>,
    /// A redraw a second on, while a profile shows activity times.
    pub(crate) activity_tick: bool,
    /// A redraw 30 s on, while a message list shows (its clock).
    pub(crate) list_clock: bool,
    /// The microphone picker open, from the call panel or the profile row's mute: where it opens, at the pointer or
    /// over the panel's chevron.
    pub(crate) mic_menu: Option<crate::ui::floating::Anchor>,
    /// The microphones as the last look found them, and whether one was made.
    pub(crate) mics: Vec<crate::audio::input::Microphone>,
    pub(crate) mics_loaded: bool,
    /// Deafen's right-click menu in the profile row (the output volume), open at the pointer.
    pub(crate) output_menu: Option<sidebar::OutputMenu>,
    /// The Spaces tree's room or category under the pointer, whose controls show in place of its marks. GPUI applies a
    /// hover's style after the layout, so a hover can't take the marks out: the row is drawn again without them.
    pub(crate) tree_hover: Option<String>,
    /// The Spaces tree's one tab stop (treeFocus): the row pressed or opened last, while it's drawn, else the first drawn.
    pub(crate) tree_focus: Option<String>,
    /// The tree's rows as last drawn, in order (`space:…`, `quiet`, `category:…`, `room:…`).
    pub(crate) tree_rows: Vec<String>,
    /// A call's stage folded to its bar alone.
    pub(crate) call_folded: bool,
    /// When the redraw for the next typing notice to end is due.
    pub(crate) typing_redraw_at: Option<u128>,
    /// The voice controls' pop-out, while they're out, and the main window's frame, which it first opens by.
    pub(crate) media_window: Option<media_window::Handle>,
    pub(crate) main_bounds: Option<gpui::Bounds<gpui::Pixels>>,
    /// Each voice room's and call's stage, and the video frames drawn (let go of as newer ones come).
    pub(crate) stages: HashMap<String, crate::chat::voice_tiles::StageState>,
    pub(crate) shown_frames: crate::chat::voice_tiles::ShownFrames,
    /// The camera options open over a voice room's bar, and the cameras as its last look found them.
    pub(crate) camera_menu: bool,
    /// The screen-share button's menu, while it's open.
    pub(crate) share_menu: Option<share_menu::ShareMenu>,
    /// The stream window, the eye's list and the watched streams' grace.
    pub(crate) streams: stream_window::StreamState,
    /// The stream full screen's focus, which takes the keys while a stream fills the window.
    pub(crate) streams_focus: Option<gpui::FocusHandle>,
    /// What the encryption gate keeps between frames.
    pub(crate) gate: e2e_gate::GateState,
    pub(crate) menu_cameras: Vec<crate::camera::Camera>,
    /// The components of each message waiting on a bot, and the spoilers a click revealed.
    pub(crate) component_waits: HashMap<String, crate::chat::embeds::Waits>,
    /// The select menu open (ComponentSelect), and what each preview's select chose (by message and component).
    pub(crate) component_select: Option<crate::chat::component_select::OpenSelect>,
    pub(crate) select_shown: HashMap<String, Vec<String>>,
    /// The modal a bot opened (InteractionModal), and whether its first field takes the focus at its next draw.
    pub(crate) interaction_modal: Option<crate::chat::interaction_modal::OpenedModal>,
    pub(crate) modal_focus_first: bool,
    /// DefaultContextMenu, open where a right-click on a link, a picture or a video asked.
    pub(crate) default_menu: Option<crate::chat::default_menu::DefaultMenu>,
    /// The right-click menu of what has actions of its own (#445): a message's part, a voice tile's, a popover's row.
    pub(crate) context_menu: Option<crate::chat::context_menus::ContextMenu>,
    /// Duvet's notices of the messages that notify (MentionNotices), and what decides them.
    pub(crate) notices: notices::Notices,
    /// The window is focused.
    pub(crate) window_active: bool,
    /// The row a dragged room is over, and where (ChannelsSidebar's dropTargetIdx and dropPosition).
    pub(crate) room_drag_over: Option<room_drag::DragOver>,
    /// The pane a dragged chat is over, and its zone there (PaneView's contentDragOver and splitZone).
    pub(crate) pane_drop: Option<(String, Option<pane::Zone>)>,
    /// A drag over the tab strip, and where its tabs were drawn last.
    pub(crate) strip_over: Option<panes::StripOver>,
    pub(crate) strip_rects: std::rc::Rc<std::cell::RefCell<Vec<(String, f32, f32)>>>,
    pub(crate) revealed: std::collections::HashSet<String>,
    /// The emoji, GIF or sticker picker that's open, and the + menu's room and its + button.
    pub(crate) picker: Option<crate::chat::picker::Picker>,
    pub(crate) plus_menu: Option<(String, gpui::Bounds<gpui::Pixels>)>,
    /// Why a room's box refused to send (a form over 32 MiB), under its draft's files.
    pub(crate) box_error: HashMap<String, String>,
    /// The pins list that's open, and the previews whose text shows whole (Show more).
    pub(crate) pins_panel: Option<crate::chat::pins::PinsPanel>,
    /// Each chat's pins button in its pane's bar, by the chat's ID, as it was last drawn: the list opens under it.
    pub(crate) pins_buttons: crate::chat::pins::PinsButtons,
    pub(crate) expanded_previews: std::collections::HashSet<String>,
    /// Each pane's search box and what it found, by the pane's leaf.
    pub(crate) searches: HashMap<String, crate::chat::search::SearchBox>,
    /// The message thread that's open.
    pub(crate) thread: Option<crate::chat::thread::ThreadView>,
    /// A conversation's call menu (Voice call, Video call) and the chevron it opened from.
    pub(crate) call_menu: Option<(String, gpui::Bounds<gpui::Pixels>)>,
    /// The picture shown whole, and the focus its keys take.
    pub(crate) preview: Option<crate::chat::image_preview::Preview>,
    pub(crate) preview_focus: gpui::FocusHandle,
    /// Who reacted to a message, while its dialog is open.
    pub(crate) reactors: Option<crate::chat::reactors::Reactors>,
    pub(crate) profile: Option<crate::chat::profile::ProfileOpen>,
    pub(crate) ban_ask: Option<crate::chat::moderation::BanAsk>,
    pub(crate) member_menu: Option<(crate::chat::member_menu::MemberMenuState, gpui::Point<gpui::Pixels>)>,
    pub(crate) flags_edit: Option<crate::chat::member_menu::FlagsEdit>,
    pub(crate) prompt: Option<crate::shell::prompt::Prompt>,
    pub(crate) status_menu: Option<crate::shell::status_menu::StatusMenuOpen>,
    /// A status chosen is on its way, from the status menu or the user's own right-click menu (StatusMenu's saving).
    pub(crate) status_saving: bool,
    /// CustomStatusDialog, while it's open (desktop#694).
    pub(crate) custom_status: Option<crate::shell::status_menu::CustomStatusAsk>,
    pub(crate) calls_popover: Option<crate::chat::calls::CallsPopover>,
    pub(crate) members_popover: Option<crate::chat::members::MembersPopover>,
    pub(crate) new_chat: Option<crate::shell::new_chat::NewChat>,
    /// ForwardDialog (#375): a message on its way to other chats.
    pub(crate) forwarding: Option<crate::chat::forward_dialog::Forwarding>,
    /// The Create chooser, open (#771).
    pub(crate) create_chooser: Option<create_chooser::CreateChooser>,
    /// Add a Space, open (AddSpaceModal), and Join a Space, which its Join half opens (JoinInviteModal).
    pub(crate) add_space: Option<add_space::AddSpace>,
    pub(crate) join_invite: Option<add_space::JoinInvite>,
    /// What one of Duvet's own links opens: Space invite (SpaceInviteModal) and Add a bot to a Space (BotInviteModal).
    pub(crate) space_invite: Option<invite_modals::SpaceInvite>,
    pub(crate) bot_invite: Option<invite_modals::BotInvite>,
    /// Each invite card's join, by its message and code (InviteEmbed's joining, joined and joinError).
    pub(crate) card_joins: std::collections::HashMap<String, crate::chat::duvet_cards::CardJoin>,
    /// The Add people sheet of a group, open.
    pub(crate) add_member: Option<crate::chat::conversation::AddMember>,
    /// A contact's security number, open (SafetyNumberDialog).
    pub(crate) safety: Option<crate::chat::conversation::SafetyAsk>,
    /// The share dialog (ShareHistoryDialog), and the offers being added or that failed to (SharedHistoryOffer).
    pub(crate) share_ask: Option<crate::chat::conversation::ShareAsk>,
    pub(crate) offers_adding: std::collections::HashSet<String>,
    pub(crate) offers_failed: std::collections::HashSet<String>,
    /// The boxes whose send the person already said yes to (askBeforeSend), for the send that follows.
    pub(crate) send_asked: std::collections::HashSet<String>,
    pub(crate) sidebar_menu: Option<crate::shell::sidebar_menus::SidebarMenu>,
    pub(crate) create_room: Option<crate::shell::sidebar_menus::CreateRoom>,
    pub(crate) invite: Option<crate::shell::invite::Invite>,
    /// The Space whose settings are open (ServerSettings), and the room whose are (ChannelSettings).
    /// A Space's settings, while open (ServerSettings).
    pub(crate) space_settings: Option<crate::space_settings::SpaceSettings>,
    pub(crate) room_settings: Option<crate::space_settings::room::RoomSettings>,
    /// The sidebar's History button, as it was last drawn: the call history opens under it.
    pub(crate) calls_trigger: std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
    /// The status menu's trigger, the profile row, as it was last drawn.
    pub(crate) status_trigger: std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
    pub(crate) toasts: Vec<crate::ui::toast::Toast>,
    pub(crate) next_toast: u64,
    /// Each Space's commands, kept 5 minutes (None while on their way), and the focus of a command without fields.
    pub(crate) space_commands: HashMap<String, (std::time::Instant, Option<crate::chat::commands::SpaceCommands>)>,
    pub(crate) command_focus: gpui::FocusHandle,
    /// The room whose box last took the focus as it came on screen.
    pub(crate) focused_room: Option<String>,
    /// The window's own focus, the page's body: where it falls when what had it goes.
    pub(crate) focus: gpui::FocusHandle,
    pub(crate) layout: edge::LayoutPrefs,
    /// Where Show tabs brings the open chats back to (shownChats): the mode they were hidden from, tabs at first.
    pub(crate) shown_chats: String,
    /// A drag of the sidebar's edge: where it started and the width then.
    resizing: Option<(f32, f32)>,
    pub(crate) chats_expanded: bool,
    pub(crate) settings: Option<crate::settings::Settings>,
    /// ImageCropModal, over Settings.
    pub(crate) crop: Option<crate::settings::image_crop::ImageCrop>,
    /// The notices open in Settings → Licenses.
    pub(crate) licenses_open: std::collections::HashSet<String>,
    /// The user's storage transfers, as STORAGE_TRANSFER_UPDATE and the API tell them.
    pub(crate) transfers: crate::settings::transfers::Transfers,
    /// The section Settings opens on: the one viewed last.
    pub(crate) settings_section: crate::settings::Section,
    last_room_by_space: HashMap<String, String>,
    pub(crate) friends_tab: FriendsTab,
    pub(crate) friend_query: Entity<TextInput>,
    pub(crate) add_id: Entity<TextInput>,
    pub(crate) add_state: friends::AddState,
    pub(crate) id_copied: bool,
    pub(crate) id_copy_round: u64,
    /// The link card whose Copy link was pressed last ("<message>:<card>"), which shows a check for 1.2 s (EmbedCard).
    pub(crate) link_copied: Option<String>,
    pub(crate) link_copy_round: u64,
    /// The field a dialog just opened with the keyboard in, focused as the app next draws (focus_when_drawn).
    pub(crate) focus_soon: Option<gpui::FocusHandle>,
    /// The parts of the window drawn as views of their own, which GPUI keeps between frames (region.rs).
    pub(crate) regions: region::Regions,
    /// Where each members list is scrolled to, by the list's place: the rows in view are the only ones drawn.
    pub(crate) member_scrolls: HashMap<String, gpui::ScrollHandle>,
    /// KeyboardLayer's state: the sheet of shortcuts, keyboard navigation's cursor and its jump marks.
    pub(crate) keyboard: keyboard::Keyboard,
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
        cx.subscribe_in(&s, window, |this, _, ev: &StoreEvent, window, cx| match ev {
            StoreEvent::SignedOut => cx.emit(Navigate(Route::SignIn)),
            // Only who started a transfer gets it: when it's created, starts, moves and ends.
            StoreEvent::Transfer(data) => {
                if let Ok(tr) = serde_json::from_value(data.clone()) {
                    this.transfer_set(tr, true, cx);
                }
            }
            StoreEvent::TeamUpdate(data) => {
                if let Ok(team) = serde_json::from_value(data.clone()) {
                    this.team_changed(team);
                    cx.notify();
                }
            }
            StoreEvent::Notify(n) => this.take_notify(n.clone(), window, cx),
            StoreEvent::NoticeGone(id) => {
                this.notices.drop_message(id);
                cx.notify();
            }
            StoreEvent::Toast(text) => this.toast(text.clone(), crate::ui::toast::Kind::Info, cx),
            _ => {}
        })
        .detach();
        // What waited for the first READY's lists (levelsComing).
        cx.observe_in(&s, window, |this, _, window, cx| this.notify_waiting(window, cx)).detach();
        // Whether the window is focused (pageVisible), which a notice waited for goes by, and which the chats on screen read
        // by: what comes while it's away is unseen, and its coming back draws them again, so one at its bottom is read then.
        cx.observe_window_activation(window, |this, window, cx| {
            this.window_active = window.is_window_active();
            if !this.window_active {
                this.window_went_away();
            }
            cx.notify();
        })
        .detach();
        // The focus a box or a field took goes back to the window as it goes (an edit closed, a dialog's field), as the
        // page's goes to its body, whose keys are the chats' (handleGlobalKeyDown): GPUI would leave it on nothing, where
        // no key reaches the app's view. A dialog or a menu that closed with it hands it back to what had it before it
        // opened, as FocusScope's onCloseAutoFocus does (#267).
        cx.on_focus_lost(window, |this, window, cx| {
            if !crate::ui::focus::lost(&this.focus, window, cx) {
                this.focus.focus(window);
            }
        })
        .detach();
        s.update(cx, |s, cx| s.connect(cx));
        let friend_query = cx.new(|cx| TextInput::new(cx, t("people_friends_search")));
        let add_id = cx.new(|cx| TextInput::new(cx, t("people_friends_user_id")));
        friends::watch_inputs(&friend_query, &add_id, window, cx);
        let first = PaneNode::Leaf(pane::make_leaf(vec![], None));
        let focused = first.id().to_string();
        let hearing = keyboard::hear_keys(window, cx);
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
            frozen_news: None,
            pane_menu: None,
            now_prefs: now::load_now_prefs(),
            answering: Default::default(),
            switcher: None,
            room_views: HashMap::new(),
            held_lists: Default::default(),
            pane_lists: HashMap::new(),
            pane_reads: HashMap::new(),
            row_fades: HashMap::new(),
            list_focus: HashMap::new(),
            hovered_message: None,
            message_menu: None,
            editing: HashMap::new(),
            confirm: None,
            sent_notices: HashMap::new(),
            recordings: HashMap::new(),
            activity_tick: false,
            list_clock: false,
            mic_menu: None,
            mics: vec![],
            mics_loaded: false,
            output_menu: None,
            tree_hover: None,
            tree_focus: None,
            tree_rows: vec![],
            call_folded: false,
            typing_redraw_at: None,
            media_window: None,
            main_bounds: None,
            stages: HashMap::new(),
            shown_frames: Default::default(),
            regions: Default::default(),
            member_scrolls: HashMap::new(),
            keyboard: keyboard::Keyboard::hearing(hearing),
            camera_menu: false,
            share_menu: None,
            streams: Default::default(),
            streams_focus: None,
            gate: Default::default(),
            menu_cameras: vec![],
            component_waits: HashMap::new(),
            component_select: None,
            select_shown: HashMap::new(),
            interaction_modal: None,
            modal_focus_first: false,
            default_menu: None,
            context_menu: None,
            notices: Default::default(),
            window_active: window.is_window_active(),
            room_drag_over: None,
            pane_drop: None,
            strip_over: None,
            strip_rects: Default::default(),
            revealed: std::collections::HashSet::new(),
            picker: None,
            plus_menu: None,
            box_error: HashMap::new(),
            pins_panel: None,
            pins_buttons: Default::default(),
            expanded_previews: std::collections::HashSet::new(),
            searches: HashMap::new(),
            thread: None,
            call_menu: None,
            preview: None,
            preview_focus: cx.focus_handle(),
            reactors: None,
            profile: None,
            ban_ask: None,
            member_menu: None,
            flags_edit: None,
            prompt: None,
            status_menu: None,
            status_saving: false,
            custom_status: None,
            calls_popover: None,
            members_popover: None,
            new_chat: None,
            forwarding: None,
            create_chooser: None,
            add_space: None,
            join_invite: None,
            space_invite: None,
            bot_invite: None,
            card_joins: Default::default(),
            add_member: None,
            safety: None,
            share_ask: None,
            offers_adding: Default::default(),
            offers_failed: Default::default(),
            send_asked: Default::default(),
            sidebar_menu: None,
            create_room: None,
            invite: None,
            space_settings: None,
            room_settings: None,
            calls_trigger: Default::default(),
            status_trigger: Default::default(),
            toasts: vec![],
            next_toast: 0,
            space_commands: HashMap::new(),
            command_focus: cx.focus_handle(),
            focused_room: None,
            focus: {
                let f = cx.focus_handle();
                f.focus(window);
                f
            },
            layout: edge::load_layout_prefs(),
            shown_chats: "tabs".into(),
            resizing: None,
            chats_expanded: false,
            settings: None,
            crop: None,
            licenses_open: Default::default(),
            transfers: Default::default(),
            settings_section: crate::settings::Section::Account,
            last_room_by_space: HashMap::new(),
            friends_tab: FriendsTab::Friends,
            friend_query,
            add_id,
            add_state: friends::AddState::default(),
            id_copied: false,
            id_copy_round: 0,
            link_copied: None,
            link_copy_round: 0,
            focus_soon: None,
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

    /// syncSidebarToLeaf: the sidebar follows the focused pane's room, which becomes the one its Space's click goes
    /// back to.
    fn sync_sidebar_to_leaf(&mut self) {
        if let Some((space, room)) = pane::leaf_room(&self.root, &self.focused) {
            self.sidebar_space = Some(space.clone());
            self.last_room_by_space.insert(space, room);
        }
    }

    /// handleFocusChange: a click on a pane, or on its half of the joined tab, focuses it, and the sidebar follows its
    /// room as after a change of the tree, saved as the source saves the Space it shows.
    pub(crate) fn focus_pane(&mut self, leaf_id: &str, cx: &mut Context<Self>) {
        self.focused = leaf_id.to_string();
        self.sync_sidebar_to_leaf();
        self.save_panes();
        cx.notify();
    }

    /// handlePaneUpdate: a new tree, saved, with the sidebar following the focused pane's room.
    pub(crate) fn set_panes(&mut self, root: PaneNode, focused: String, cx: &mut Context<Self>) {
        self.root = root;
        self.focused = focused;
        self.sync_sidebar_to_leaf();
        self.save_panes();
        // A box that's gone takes its recording with it (cancelRecording in its onDestroy).
        let shown: Vec<String> = pane::leaves_of(&self.root).iter().filter_map(|l| l.active_channel_id.clone()).collect();
        self.recordings.retain(|room, _| shown.contains(room));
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

    /// The field a dialog opens with the keyboard in (its sections' search field, its name field), as the source's sheets
    /// focus it as they open: the openers have no window, so the app focuses it as it next draws.
    pub(crate) fn focus_when_drawn(&mut self, input: &Entity<TextInput>, cx: &gpui::App) {
        self.focus_soon = Some(gpui::Focusable::focus_handle(input.read(cx), cx));
    }

    /// Whether a dialog or a menu is open, as the source's page finds them (`[role="dialog"], [role="alertdialog"],
    /// [role="menu"]`): its sheets, popovers and menus. A shortcut that opens a dialog of its own waits for them.
    pub(crate) fn dialog_or_menu_open(&self, cx: &gpui::App) -> bool {
        let menus = self.pane_menu.is_some()
            || self.message_menu.is_some()
            || self.mic_menu.is_some()
            || self.output_menu.is_some()
            || self.camera_menu
            || self.share_menu.is_some()
            || self.default_menu.is_some()
            || self.context_menu.is_some()
            || self.plus_menu.is_some()
            || self.call_menu.is_some()
            || self.member_menu.is_some()
            || self.status_menu.is_some()
            || self.sidebar_menu.is_some();
        menus || self.dialog_open(cx)
    }

    /// Whether a dialog is open (`[role="dialog"], [role="alertdialog"]`): a sheet, the encryption gate's and a stream's
    /// full screen among them, or a popover, a chat's search panel too, not a menu. The switcher's key waits for them
    /// alone (handleWindowKeydown).
    pub(crate) fn dialog_open(&self, cx: &gpui::App) -> bool {
        let popovers = self.picker.is_some() || self.pins_panel.is_some() || self.profile.is_some() || self.reactors.is_some() || self.calls_popover.is_some() || self.members_popover.is_some() || self.search_panel_open(cx);
        let dialogs = self.switcher.is_some()
            || self.confirm.is_some()
            || self.interaction_modal.is_some()
            || self.thread.is_some()
            || self.preview.is_some()
            || self.ban_ask.is_some()
            || self.flags_edit.is_some()
            || self.prompt.is_some()
            || self.custom_status.is_some()
            || self.new_chat.is_some()
            || self.forwarding.is_some()
            || self.create_chooser.is_some()
            || self.add_space.is_some()
            || self.join_invite.is_some()
            || self.space_invite.is_some()
            || self.bot_invite.is_some()
            || self.add_member.is_some()
            || self.safety.is_some()
            || self.share_ask.is_some()
            || self.create_room.is_some()
            || self.invite.is_some()
            || self.settings.is_some()
            || self.crop.is_some()
            || self.space_settings.is_some()
            || self.room_settings.is_some()
            || self.streams.full_screen.is_some();
        popovers || dialogs || self.gate_sheet_open()
    }

    /// The shell's keys wait for a dialog or a menu, as runShellShortcut leaves the key to them: true, and the key goes
    /// on, while one is open.
    fn shell_key_waits(&self, cx: &mut Context<Self>) -> bool {
        let waits = self.dialog_or_menu_open(cx);
        if waits {
            cx.propagate();
        }
        waits
    }

    /// The focused pane's active tab closes (PaneView's handleCtrlW), under the Friends view too: it only hides the panes,
    /// and the focused one still hears the key.
    fn close_active_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = pane::find_leaf(&self.root, &self.focused).and_then(|l| l.active_channel_id.clone()) {
            self.close_tabs(&[id], cx);
        }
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
        self.open_space(space_id, OpenHow::Here, cx);
    }

    /// handleGuildSelect: as open_space_here, its first text room opened as `how` says (a tab of it is gone to as it is).
    pub(crate) fn open_space(&mut self, space_id: &str, how: OpenHow, cx: &mut Context<Self>) {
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
            Some(SpaceLanding::Room(room)) => self.open_room(space_id, &room, how, cx),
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
        self.main_bounds = Some(window.bounds());
        if let Some(f) = self.focus_soon.take() {
            f.focus(window);
        }
        stream_window::next_frame();
        crate::capture::note_window(window);
        // The video frames no longer drawn let go of their textures.
        self.shown_frames.sweep();
        for frame in std::mem::take(&mut self.shown_frames.to_drop).into_iter().chain(crate::media::player::take_replaced()) {
            let _ = window.drop_image(frame);
        }
        // The parts the last frame placed, which GPUI shows as they drew last; then the pictures not drawn lately let
        // go of their frames past their budget, those parts' pictures counting as drawn.
        self.regions_drawn(window);
        crate::ui::picture::forget_unseen(window, cx);
        // The videos' players no longer on screen let go of their files past their budget; their pictures' textures
        // go with the next frame (media::player::take_replaced).
        let gone = crate::media::player::let_go(crate::ui::picture::unseen_shown(window));
        crate::ui::picture::forget_shown(&gone);
        // keep: each pane's chat, under the Friends view too; the store lets go of the other lists (#320, #326). Each
        // pane's own list of its chat lasts as long as it shows it (#334).
        // The chats the panes came to and left, before their lists' visits end with them (chat/reads.rs).
        self.reads_frame(cx);
        let leaves = pane::leaves_of(&self.root);
        crate::chat::view::keep_visits(&mut self.pane_lists, leaves.iter().map(|l| (l.id.as_str(), l.active_channel_id.as_deref())));
        let held: std::collections::HashSet<String> = leaves.into_iter().filter_map(|l| l.active_channel_id.clone()).collect();
        if held != self.held_lists {
            self.held_lists = held.clone();
            // The boxes of the chats the panes no longer show go too, but those holding a draft.
            self.let_go_of_boxes(&held, cx);
            cx.defer(move |cx| store(cx).update(cx, |s, cx| s.hold_lists(&held, cx)));
        }
        // The people in the user's voice room named, not «Unknown» (keepVoicePeopleKnown).
        self.keep_voice_people_known(cx);
        // Keyboard navigation: a field with the keys ends it, and the jump marks asked for gather from this frame.
        self.keyboard_frame(window, cx);
        // Each pane's room's Space loads its first page of members as the pane's bar shows its members button, under the
        // Friends view too: a direct conversation's start names the Spaces its two people share from them (#220).
        let shown: Vec<String> = {
            let st = &store(cx).read(cx).state;
            pane::spaces_shown(&self.root).into_iter().filter(|s| st.space(s).is_some()).collect()
        };
        if !shown.is_empty() {
            store(cx).update(cx, |s, cx| shown.iter().for_each(|space| s.load_space_members_once(space, cx)));
        }
        // The message a toast's click opens (takeClickedMessage), once the app is up.
        if store(cx).read(cx).state.friends_ready {
            let links = std::mem::take(&mut *crate::OPEN_LINKS.lock().unwrap_or_else(|e| e.into_inner()));
            for link in links {
                self.open_link(link, cx);
            }
        }
        // Voice's notices (a join that couldn't connect, a voice moved to another device), as toasts.
        for notice in crate::voice::take_notices().into_iter().chain(crate::e2e::app::take_notices()) {
            self.toast(notice, crate::ui::toast::Kind::Error, cx);
        }
        for notice in crate::e2e::app::take_device_notices() {
            self.toast_with(notice, crate::ui::toast::Kind::Info, std::time::Duration::from_secs(10), None, cx);
        }
        let (ready, has_user) = {
            let st = &store(cx).read(cx).state;
            self.keep_call_ringing(st);
            (st.friends_ready, st.current_user.is_some())
        };
        {
            let st = store(cx).read(cx).state.clone();
            self.keep_typing_marks(&st, cx);
        }
        if !(ready && has_user) {
            return self.connecting(cx).into_any_element();
        }
        let th = theme(cx).clone();
        let docked = self.nav_docked();
        // Losing Speak mutes the user as the call panel is drawn (voice_panel_of). The hidden sidebar draws none, and
        // the source's hidden column, still mounted, mutes them all the same (desktop#767): so does this.
        if !docked && !crate::shell::voice_panel::voice_can_speak(&store(cx).read(cx).state) {
            crate::voice::mute_without_speak();
        }
        let width = self.sidebar_prefs.width;
        // Hidden, the tabs take the title line with them (#834): no strip, and the chat's bar goes up into its place and
        // holds its corners (panes.rs: title_start, title_end), a pane's as split_title hands them out.
        let tabs_hidden = self.layout.open_chats == "hidden";
        let title_line = tabs_hidden.then_some(pane::PaneTitle { start: Some(()), end: Some(()) });
        let main = div()
            .min_w_0()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .bg(th.c.bg)
            .when(docked, |d| d.border_l_1().border_color(th.c.line))
            .overflow_hidden()
            .child(if self.show_friends {
                self.region("friends", region::filling(), |this, window, cx| this.friends_view(window, cx).into_any_element(), cx)
            } else {
                let width = self.page_width(window);
                self.pane_view(&self.root.clone(), width, title_line, window, cx)
            });
        // One main column, placed by whichever layout is on.
        let main = std::cell::Cell::new(Some(main));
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
            // The switcher's key opens it, and closes it while it's open; over another dialog it goes on, as that one
            // closes first, but not over a menu (handleWindowKeydown).
            .on_action(cx.listener(|this, _: &OpenSwitcher, window, cx| {
                if this.switcher.is_some() {
                    this.close_switcher(cx);
                } else if this.dialog_open(cx) {
                    cx.propagate();
                } else {
                    this.open_switcher(OpenHow::Here, window, cx);
                }
            }))
            // The other shell keys, not over a dialog or a menu: there the key stays theirs (the switcher's Ctrl N, its
            // next result).
            .on_action(cx.listener(|this, _: &NewTab, window, cx| {
                if this.shell_key_waits(cx) {
                    return;
                }
                this.open_switcher(OpenHow::Tab, window, cx);
            }))
            // ⌘W closes none under the Friends view (runShellShortcut's close-tab).
            .on_action(cx.listener(|this, _: &CloseTab, _, cx| {
                if this.shell_key_waits(cx) {
                    return;
                }
                if !this.show_friends {
                    this.close_active_tab(cx);
                }
            }))
            // PaneView's Ctrl W, over anything, and under the Friends view.
            .on_action(cx.listener(|this, _: &ClosePaneTab, _, cx| this.close_active_tab(cx)))
            .on_action(cx.listener(|this, _: &NextTab, _, cx| {
                if this.shell_key_waits(cx) {
                    return;
                }
                this.step_tab(1, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousTab, _, cx| {
                if this.shell_key_waits(cx) {
                    return;
                }
                this.step_tab(-1, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                if this.shell_key_waits(cx) {
                    return;
                }
                this.toggle_sidebar(cx);
            }))
            // The tabs shown or hidden (#777).
            .on_action(cx.listener(|this, _: &ToggleTabs, _, cx| {
                if this.shell_key_waits(cx) {
                    return;
                }
                this.toggle_tabs(cx);
            }))
            .on_action(cx.listener(|this, _: &OpenCreate, window, cx| {
                if this.shell_key_waits(cx) {
                    return;
                }
                this.open_create(true, window, cx);
            }))
            // Settings' own key, not while they're open or over another dialog (ProfileControls' openSettings). Over a
            // menu it waits too, as the other shell keys do, rather than open Settings under it.
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                if this.shell_key_waits(cx) {
                    return;
                }
                this.open_settings(cx);
            }))
            // A digit's tab, wherever the keyboard is, a message box too (KeyboardLayer hears the keys before the chats),
            // but over a dialog or a menu: run(shortcut, false), a chat it opens leaving the user writing in it.
            .on_action(cx.listener(|this, a: &OpenTab, window, cx| {
                if this.shell_key_waits(cx) {
                    return;
                }
                this.run_command(keyboard::Command::Tab(a.index), false, window, cx);
            }))
            // Alt ↓ and Alt ↑, the focused pane's next and previous tab going round, and Alt Shift ↓, the next chat with
            // unread messages (KeyboardLayer's "chat" and "unread"): as the digits, not over a dialog or a menu.
            .on_action(cx.listener(|this, _: &NextChat, window, cx| {
                if this.shell_key_waits(cx) {
                    return;
                }
                this.run_command(keyboard::Command::Chat(1), false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousChat, window, cx| {
                if this.shell_key_waits(cx) {
                    return;
                }
                this.run_command(keyboard::Command::Chat(-1), false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextUnread, window, cx| {
                if this.shell_key_waits(cx) {
                    return;
                }
                this.run_command(keyboard::Command::Unread, false, window, cx);
            }))
            // The shortcuts' sheet, shown or hidden; not over a dialog or a menu, as the other shortcuts.
            .on_action(cx.listener(|this, _: &ToggleShortcuts, window, cx| {
                if this.shell_key_waits(cx) {
                    return;
                }
                this.run_command(keyboard::Command::Help, false, window, cx);
            }))
            // The mute and deafen shortcuts, wherever the keyboard is in the window.
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                // Esc leaves a video's full screen.
                if ev.keystroke.key == "escape" && crate::media::element::full_screen().is_some() {
                    crate::media::element::leave_full_screen();
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if this.voice_key(ev, cx) {
                    cx.stop_propagation();
                }
            }))
            // Chat's keys that no chat took, the focus in none (chat::shortcuts).
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| this.window_chat_key(ev, window, cx)))
            .when(self.resizing.is_some(), |d| d.cursor(gpui::CursorStyle::ResizeLeftRight))
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                if let Some((x, w)) = this.resizing {
                    this.sidebar_prefs.width = prefs::clamp_sidebar(w + f32::from(ev.position.x) - x);
                    cx.notify();
                }
            }))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                if this.resizing.take().is_some() {
                    prefs::save_sidebar(&this.sidebar_prefs);
                    cx.notify();
                }
            }))
            .when(docked, |d| {
                let accent_tint = th.c.accent_tint;
                let dragging = self.resizing.is_some();
                d.child(
                    div()
                        .relative()
                        .w(px(width))
                        .h_full()
                        .flex_none()
                        .child(self.region(
                            "sidebar",
                            region::filling(),
                            |this, window, cx| {
                                // The playback bar, at the docked sidebar's foot (hidden, the sidebar has no profile row, and no bar).
                                let note_bar = this.voice_note_bar(cx);
                                this.sidebar(note_bar, window, cx).into_any_element()
                            },
                            cx,
                        ))
                        .child(
                        // The sidebar's right edge resizes it.
                        div()
                            .id("sidebar-resize")
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .right(px(-3.))
                            .w(px(6.))
                            .cursor(gpui::CursorStyle::ResizeLeftRight)
                            .when(dragging, |d| d.bg(accent_tint))
                            .hover(move |s| s.bg(accent_tint))
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                                this.resizing = Some((f32::from(ev.position.x), this.sidebar_prefs.width));
                                cx.notify();
                            }))
                            // A separator with tabindex 0: its focus turns it the accent (outline-none), and the arrows
                            // move it 16 px (keySidebarResize).
                            .focus_stop(px(0.), None)
                            .mark(div().absolute().inset_0().bg(th.c.accent))
                            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                                let by = match ev.keystroke.key.as_str() {
                                    "left" => -16.,
                                    "right" => 16.,
                                    _ => return,
                                };
                                cx.stop_propagation();
                                this.sidebar_prefs.width = prefs::clamp_sidebar(this.sidebar_prefs.width + by);
                                prefs::save_sidebar(&this.sidebar_prefs);
                                cx.notify();
                            })),
                    ),
                )
                .child(div().min_w_0().flex_1().h_full().flex().flex_col().when(!tabs_hidden, |d| d.child(self.title_strip(cx))).children(main.take()))
            })
            // Hidden, nothing of the sidebar is drawn: the strip, over the main column.
            .when(!docked, |d| d.flex_col().when(!tabs_hidden, |d| d.child(self.title_strip(cx))).children(main.take()))
            .children(self.switcher_view(window, cx))
            .children(self.message_menu_view(window, cx))
            .children(self.picker_view(window, cx))
            .children(self.pins_view(window, cx))
            .children(self.search_views(window, cx))
            .children(self.thread_view(window, cx))
            .children(self.profile_view(window, cx))
            .children(self.reactors_view(window, cx))
            .children(self.preview_view(window, cx))
            .children(self.plus_menu_view(cx))
            // Under the question a forward to a verified contact whose key changed asks.
            .children(self.forward_view(window, cx))
            .children(self.confirm_view(window, cx))
            .children(self.members_popover_view(window, cx))
            .children(self.calls_view(window, cx))
            .children(self.status_menu_view(window, cx))
            .children(self.custom_status_view(window, cx))
            .children(self.member_menu_view(window, cx))
            .children(self.interaction_modal_view(window, cx))
            .children(self.component_select_view(window, cx))
            .children(self.default_menu_view(cx))
            .children(self.context_menu_view(window, cx))
            .children(self.ban_view(window, cx))
            .children(self.new_chat_view(window, cx))
            .children(self.create_chooser_view(window, cx))
            .children(self.add_space_view(window, cx))
            .children(self.join_invite_view(window, cx))
            .children(self.space_invite_view(window, cx))
            .children(self.bot_invite_view(window, cx))
            .children(self.add_member_view(window, cx))
            .children(self.safety_view(window, cx))
            .children(self.share_history_view(window, cx))
            .children(self.create_room_view(window, cx))
            .children(self.invite_view(window, cx))
            .children(self.sidebar_menu_view(window, cx))
            .children(self.flags_view(window, cx))
            .children(self.prompt_view(window, cx))
            .children(self.settings_view(window, cx))
            .children(self.space_settings_view(window, cx))
            .children(self.room_settings_view(window, cx))
            .children(self.crop_view(window, cx))
            .children(self.stream_window_view(window, cx))
            .children(self.call_card_view(window, cx))
            .children(self.mention_notices_view(window, cx))
            .children(self.mic_menu_view(cx))
            .children(self.share_menu_view(cx))
            .children(self.eye_list_view(cx))
            .children(self.output_menu_view(window, cx))
            .children(self.e2e_gate_view(window, cx))
            .children(self.video_full_screen_view(window, cx))
            .children(self.stream_full_screen_view(window, cx))
            .children(crate::media::element::menu_view(cx))
            .children(self.help_sheet(window, cx))
            .children(self.marks_view(cx))
            .children(self.toasts_view(window, cx))
            .into_any_element()
    }
}

impl AppView {
    /// A video at full screen: the window's whole, black around it, its controls with Exit full screen.
    fn video_full_screen_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (key, url, muted) = crate::media::element::full_screen()?;
        let th = theme(cx).clone();
        let vp = window.viewport_size();
        let size = (f32::from(vp.width), f32::from(vp.height));
        let el = crate::media::element::video(crate::media::element::VideoSpec { key, url, poster: None, preload: true, muted, fit: gpui::ObjectFit::Contain, radius: px(0.), size }, true, &th, cx);
        Some(gpui::deferred(div().id("video-full-screen").occlude().absolute().inset_0().bg(gpui::black()).child(el)).with_priority(950).into_any_element())
    }

    /// Ctrl+Tab and Ctrl+Shift+Tab: the next or previous of the focused pane's tabs, going round.
    fn step_tab(&mut self, step: i32, cx: &mut Context<Self>) {
        let Some(leaf) = pane::find_leaf(&self.root, &self.focused) else { return };
        let ids: Vec<String> = leaf.tabs.iter().map(|t| t.channel_id.clone()).collect();
        if let Some(next) = pane::stepped_tab(&ids, self.active_channel().as_deref(), step) {
            self.activate_tab(&next, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A binding as written, the same on every system that runs the tests: GPUI writes ⌘ as super- on Linux.
    fn written(b: &gpui::KeyBinding) -> (String, &'static str) {
        let k = b.keystrokes()[0].inner();
        let m = k.modifiers;
        let keys = format!("{}{}{}{}{}", if m.control { "ctrl-" } else { "" }, if m.alt { "alt-" } else { "" }, if m.platform { "cmd-" } else { "" }, if m.shift { "shift-" } else { "" }, k.key);
        (keys, b.action().name())
    }

    #[test]
    fn macos_takes_the_shell_keys_with_cmd_and_ctrl_w_still_closes_a_tab() {
        let mac: Vec<_> = shell_bindings(true).iter().map(written).collect();
        let at = |keys: &str| mac.iter().find(|(k, _)| k == keys).map(|(_, a)| *a);
        assert_eq!(at("cmd-k"), Some("shell::OpenSwitcher"));
        assert_eq!(at("cmd-t"), Some("shell::NewTab"));
        assert_eq!(at("cmd-w"), Some("shell::CloseTab"));
        assert_eq!(at("ctrl-w"), Some("shell::ClosePaneTab"));
        assert_eq!(at("ctrl-cmd-s"), Some("shell::ToggleSidebar"));
        assert_eq!(at("ctrl-cmd-t"), Some("shell::ToggleTabs"));
        assert_eq!(at("ctrl-tab"), Some("shell::NextTab"));
        assert_eq!(at("ctrl-shift-tab"), Some("shell::PreviousTab"));
        assert_eq!(at("cmd-,"), Some("shell::OpenSettings"));
        // Ctrl K and Ctrl T are the text fields' on macOS, as Ctrl Shift S is nothing there.
        for keys in ["ctrl-k", "ctrl-t", "ctrl-shift-s", "ctrl-shift-t"] {
            assert_eq!(at(keys), None, "{keys}");
        }
        let elsewhere: Vec<_> = shell_bindings(false).iter().map(written).collect();
        let want = [("ctrl-k", "shell::OpenSwitcher"), ("ctrl-t", "shell::NewTab"), ("ctrl-w", "shell::ClosePaneTab"), ("ctrl-tab", "shell::NextTab"), ("ctrl-shift-tab", "shell::PreviousTab"), ("ctrl-shift-s", "shell::ToggleSidebar"), ("ctrl-shift-t", "shell::ToggleTabs"), ("ctrl-n", "shell::OpenCreate"), ("ctrl-,", "shell::OpenSettings"), ("alt-down", "shell::NextChat"), ("alt-up", "shell::PreviousChat"), ("alt-shift-down", "shell::NextUnread"), ("ctrl-/", "shell::ToggleShortcuts")];
        let digits = (1..=9).map(|d| (format!("ctrl-{d}"), "shell::OpenTab"));
        assert_eq!(elsewhere, want.iter().map(|(k, a)| (k.to_string(), *a)).chain(digits).collect::<Vec<_>>());
    }

    // KeyboardLayer's shortcutCommand (#311): ⌘ on macOS, Ctrl elsewhere, with 1 to 8 opens the focused pane's tab in
    // that place, and with 9 its last; the other system's modifier opens none. They work wherever the keys are, a
    // message box too, but over a dialog or a menu, whose keys they stay.
    #[test]
    fn cmd_or_ctrl_with_a_digit_opens_the_focused_panes_tab_but_not_over_a_dialog() {
        for (mac, primary, other) in [(true, "cmd", "ctrl"), (false, "ctrl", "cmd")] {
            let keys = shell_bindings(mac);
            for digit in 1..=9 {
                let at = |m: &str| keys.iter().find(|b| written(b).0 == format!("{m}-{digit}"));
                let b = at(primary).unwrap_or_else(|| panic!("{primary}-{digit}"));
                let open = b.action().as_any().downcast_ref::<OpenTab>().unwrap();
                assert_eq!(open.index, if digit == 9 { -1 } else { digit - 1 });
                assert!(b.predicate().is_none() && at(other).is_none(), "{other}-{digit}");
            }
        }
        let shell = include_str!("mod.rs").replace("\r\n", "\n");
        let code = &shell[..shell.find("#[cfg(test)]").unwrap()];
        assert!(code.contains("|this, a: &OpenTab, window, cx| {\n                if this.shell_key_waits(cx) {\n                    return;\n                }\n                this.run_command(keyboard::Command::Tab(a.index), false, window, cx);"));
        let keyboard = include_str!("keyboard.rs").replace("\r\n", "\n");
        assert!(keyboard.contains("if let Some(tab) = tab_at(&tabs, index).cloned() {\n                    self.opening(navigating);\n                    self.activate_tab(&tab, cx);"));
        // Each tab of the strip has its key on macOS, the joined tab too, from its place among the focused pane's.
        let panes = include_str!("panes.rs").replace("\r\n", "\n");
        assert!(panes.contains("let keys = keyboard::tab_keys(i, shown, cfg!(target_os = \"macos\"));"));
        assert!(panes.contains("self.paired_tab(tab, &halves, marks, keys, &st, &th, cx)") && panes.contains("self.strip_tab(tab, is_active, marks, keys, &st, &th, cx)"));
    }

    // KeyboardLayer's shortcutCommand (#312): Alt with ↓ or ↑ opens the focused pane's next or previous tab, going round
    // as Ctrl Tab does, and Alt Shift ↓ the next chat with unread messages, on every system; Alt Shift ↑ is nothing.
    // None of them over a dialog or a menu.
    #[test]
    fn alt_and_the_arrows_step_through_the_tabs_and_with_shift_open_the_next_unread_chat() {
        for mac in [true, false] {
            let on = |keys: &str| shell_bindings(mac).iter().map(written).find(|(k, _)| k == keys).map(|(_, a)| a);
            assert_eq!((on("alt-down"), on("alt-up"), on("alt-shift-down"), on("alt-shift-up")), (Some("shell::NextChat"), Some("shell::PreviousChat"), Some("shell::NextUnread"), None));
        }
        let shell = include_str!("mod.rs").replace("\r\n", "\n");
        let code = &shell[..shell.find("#[cfg(test)]").unwrap()];
        for (action, then) in [("NextChat", "Command::Chat(1)"), ("PreviousChat", "Command::Chat(-1)"), ("NextUnread", "Command::Unread")] {
            let then = format!("this.run_command(keyboard::{then}, false, window, cx);");
            let waits = format!("_: &{action}, window, cx| {{\n                if this.shell_key_waits(cx) {{\n                    return;\n                }}\n                {then}");
            assert!(code.contains(&waits), "{action}");
        }
        // The next unread one opens as its row does, a room here with its Space, a conversation in the pane that has it;
        // with none, a note says so for 2 s.
        let keyboard = include_str!("keyboard.rs").replace("\r\n", "\n");
        assert!(keyboard.contains("Some((id, None)) => self.open_conversation(&id, OpenHow::Here, cx),"));
        assert!(keyboard.contains("Some((id, Some(space))) => self.open_room(&space, &id, OpenHow::Here, cx),"));
        assert!(keyboard.contains("None => self.toast_with(t(\"shell_nothing_unread\"), Kind::Info, Duration::from_millis(2000), None, cx),"));
        assert!(keyboard.contains("let next = next_unread(&order, &unread, self.active_channel().as_deref()).map(|at| chats[at].clone());"));
        // The chat step goes round the focused pane's tabs as Ctrl Tab does.
        assert!(keyboard.contains("if let Some(next) = pane::stepped_tab(&tabs, self.active_channel().as_deref(), step) {"));
    }

    // KeyboardLayer's sheet (#313): ⌘/ on macOS or Ctrl / elsewhere shows or hides it, not over a dialog or a menu, as
    // the other shortcuts; with it shown, Esc closes it before the key goes anywhere else, the message box's own Esc
    // too. It's no dialog: the shortcuts still work under it. It's drawn over the chats (z-[350]), under the dialogs.
    #[test]
    fn cmd_or_ctrl_slash_shows_the_shortcuts_and_esc_closes_them_first() {
        let on = |mac: bool, keys: &str| shell_bindings(mac).iter().map(written).find(|(k, _)| k == keys).map(|(_, a)| a);
        assert_eq!((on(true, "cmd-/"), on(false, "ctrl-/"), on(true, "ctrl-/"), on(false, "cmd-/")), (Some("shell::ToggleShortcuts"), Some("shell::ToggleShortcuts"), None, None));
        let shell = include_str!("mod.rs").replace("\r\n", "\n");
        let code = &shell[..shell.find("#[cfg(test)]").unwrap()];
        assert!(code.contains("_: &ToggleShortcuts, window, cx| {\n                if this.shell_key_waits(cx) {\n                    return;\n                }\n                this.run_command(keyboard::Command::Help, false, window, cx);"));
        assert!(code.contains("let hearing = keyboard::hear_keys(window, cx);") && code.contains("keyboard: keyboard::Keyboard::hearing(hearing),"));
        assert!(code.contains(".children(self.help_sheet(window, cx))\n            .children(self.marks_view(cx))\n            .children(self.toasts_view(window, cx))"));
        let dialogs = &code[code.find("pub(crate) fn dialog_open(&self, cx: &gpui::App) -> bool {").unwrap()..];
        assert!(!dialogs[..dialogs.find("\n    }\n").unwrap()].contains("keyboard"));
        let keyboard = include_str!("keyboard.rs").replace("\r\n", "\n");
        assert!(keyboard.contains("if self.keyboard.help && ks.key == \"escape\" {\n            cx.stop_propagation();\n            self.toggle_help(cx);"));
        assert!(keyboard.contains("if window.window_handle() == main {\n            let _ = view.update(cx, |this, cx| this.layer_key(&ev.keystroke, &ev.context_stack, window, cx));"));
        assert!(keyboard.contains(".w(px(760.).min(vp.width - px(32.)))") && keyboard.contains("deferred(div().absolute().top(px(96.))"));
        assert!(keyboard.contains(".with_priority(350)") && keyboard.contains("mascot(Mood::Awake, 0.4, th.mode, px(64.))"));
        assert!(keyboard.contains("let wide = vp.width >= px(640.);"));
        assert!(keyboard.contains("t(if nav_on { \"keys_sheet_note_on\" } else { \"keys_sheet_note_off\" })"));
    }

    #[test]
    fn the_labels_say_the_keys_each_system_takes() {
        use ShellKey::*;
        assert_eq!([Switcher, NewTab, CloseTab, ToggleSidebar, ToggleTabs].map(|k| shell_keys_on(true, k)), ["⌘K", "⌘T", "⌘W", "⌃⌘S", "⌃⌘T"]);
        assert_eq!([Switcher, NewTab, CloseTab, ToggleSidebar, ToggleTabs].map(|k| shell_keys_on(false, k)), ["Ctrl K", "Ctrl T", "Ctrl W", "Ctrl Shift S", "Ctrl Shift T"]);
        // Every place that writes them asks this.
        let src = |s: &str| s.replace("\r\n", "\n");
        let panes = src(include_str!("panes.rs"));
        assert!(panes.contains("shell_keys(ShellKey::ToggleSidebar)") && panes.contains("shell_keys(ShellKey::NewTab)") && panes.contains("shell_keys(ShellKey::Switcher)"));
        assert!(src(include_str!("sidebar_menus.rs")).contains("crate::shell::shell_keys(crate::shell::ShellKey::CloseTab)"));
        assert!(src(include_str!("sidebar.rs")).contains("kbd(&crate::shell::shell_keys(crate::shell::ShellKey::Switcher), &th)"));
        assert!(!panes.contains("\"keys_ctrl_with\"") && !panes.contains("\"keys_ctrl_shift_with\""));
    }

    // runShellShortcut: the shell's keys (New tab, ⌘W, the tabs' steps, the sidebar's, the tabs', Create) wait for a
    // dialog or a menu, whose key it stays. The switcher's key waits for a dialog alone and closes its own
    // (handleWindowKeydown), and PaneView's Ctrl W closes the focused pane's tab over anything, so on macOS it's an
    // action of its own beside ⌘W.
    #[test]
    fn the_shell_keys_wait_for_a_dialog_or_a_menu_but_ctrl_w() {
        let on = |mac: bool, keys: &str| shell_bindings(mac).iter().map(written).find(|(k, _)| k == keys).map(|(_, a)| a);
        assert_eq!((on(true, "cmd-w"), on(true, "ctrl-w"), on(false, "ctrl-w")), (Some("shell::CloseTab"), Some("shell::ClosePaneTab"), Some("shell::ClosePaneTab")));
        assert!(shell_bindings(false).iter().all(|b| b.action().name() != "shell::CloseTab"));
        let shell = include_str!("mod.rs").replace("\r\n", "\n");
        let handler = |action: &str| {
            let at = shell.find(&format!("_: &{action}, ")).unwrap_or_else(|| panic!("{action}"));
            shell[at..].split_once("}))").unwrap().0.to_string()
        };
        for action in ["NewTab", "CloseTab", "NextTab", "PreviousTab", "ToggleSidebar", "ToggleTabs", "OpenCreate", "OpenSettings"] {
            assert!(handler(action).contains("| {\n                if this.shell_key_waits(cx) {\n                    return;\n                }\n"), "{action}");
        }
        assert!(shell.contains("fn shell_key_waits(&self, cx: &mut Context<Self>) -> bool {\n        let waits = self.dialog_or_menu_open(cx);\n        if waits {\n            cx.propagate();"));
        assert!(shell.contains("_: &ClosePaneTab, _, cx| this.close_active_tab(cx)))"));
        assert!(handler("OpenSwitcher").contains("if this.switcher.is_some() {\n                    this.close_switcher(cx);\n                } else if this.dialog_open(cx) {\n                    cx.propagate();\n                } else {\n                    this.open_switcher(OpenHow::Here, window, cx);"));
        // A menu isn't a dialog: the switcher's key opens it over one, as the source's does.
        let dialogs = &shell[shell.find("pub(crate) fn dialog_open(&self, cx: &gpui::App) -> bool {").unwrap()..];
        let dialogs = &dialogs[..dialogs.find("\n    }\n").unwrap()];
        assert!(!dialogs.contains("_menu") && dialogs.contains("self.picker.is_some()") && dialogs.contains("self.switcher.is_some()"));
        assert!(shell.contains("        menus || self.dialog_open(cx)\n    }"));
    }

    // PaneView's Ctrl W closes the focused pane's active tab under the Friends view too, which only hides the panes, so
    // its handleCtrlW still hears the key; the shell's ⌘W closes none there (runShellShortcut's close-tab).
    #[test]
    fn ctrl_w_closes_the_focused_panes_tab_under_the_friends_view_too() {
        let shell = include_str!("mod.rs").replace("\r\n", "\n");
        let code = &shell[..shell.find("#[cfg(test)]").unwrap()];
        let close = &code[code.find("fn close_active_tab(&mut self, cx: &mut Context<Self>) {").unwrap()..];
        let close = &close[..close.find("\n    }\n").unwrap()];
        assert!(close.contains("if let Some(id) = pane::find_leaf(&self.root, &self.focused).and_then(|l| l.active_channel_id.clone()) {"));
        assert!(!close.contains("active_channel()") && !close.contains("show_friends"));
        assert!(code.contains("_: &ClosePaneTab, _, cx| this.close_active_tab(cx)))"));
        assert!(code.contains("_: &CloseTab, _, cx| {\n                if this.shell_key_waits(cx) {\n                    return;\n                }\n                if !this.show_friends {\n                    this.close_active_tab(cx);\n                }\n            }))"));
    }

    // desktop#771: ⌘N on macOS and Ctrl N elsewhere open the Create chooser, whose button in the sidebar's title line
    // says them; macOS's Ctrl N stays the text fields' and the switcher's (its next result), and over a dialog or a menu
    // the key goes on to it.
    #[test]
    fn cmd_n_or_ctrl_n_opens_the_create_chooser_but_not_over_a_dialog() {
        let on = |mac: bool, keys: &str| shell_bindings(mac).iter().map(written).find(|(k, _)| k == keys).map(|(_, a)| a);
        assert_eq!(on(true, "cmd-n"), Some("shell::OpenCreate"));
        assert_eq!(on(true, "ctrl-n"), None);
        assert_eq!(on(false, "ctrl-n"), Some("shell::OpenCreate"));
        assert_eq!(shell_keys_on(true, ShellKey::Create), "⌘N");
        assert_eq!(shell_keys_on(false, ShellKey::Create), "Ctrl N");
        let src = |s: &str| s.replace("\r\n", "\n");
        let shell = src(include_str!("mod.rs"));
        assert!(shell.contains(
            "_: &OpenCreate, window, cx| {\n                if this.shell_key_waits(cx) {\n                    return;\n                }\n                this.open_create(true, window, cx);"
        ));
        assert!(shell.contains("let dialogs = self.switcher.is_some()\n            || self.confirm.is_some()"));
        let sidebar = src(include_str!("sidebar.rs"));
        assert!(sidebar.contains("ui::icon_button(\"create\", \"square-pen\"") && sidebar.contains("Some(&crate::shell::shell_keys(crate::shell::ShellKey::Create))"));
        // The New group button over the search field went (the switch's picked option: sidebar.rs's tests, #791).
        assert!(!sidebar.contains("\"new-chat\"") && !sidebar.contains("shell_new_chat"));
    }

    // desktop#777: the tabs hide whole. While they're hidden the title line has neither them nor New tab, but Show tabs
    // (since #834 in the line's start, which the chat's bar holds: title_start); a tab's menu ends with Hide tabs,
    // Settings → Appearance offers Hidden, and ⌃⌘T or Ctrl Shift T shows or hides them, not over a dialog or a menu,
    // while ⌘T and Ctrl T stay New tab. The words are in every language.
    #[test]
    fn the_tabs_hide_from_their_menu_settings_or_their_keys_and_show_tabs_brings_them_back() {
        let on = |mac: bool, keys: &str| shell_bindings(mac).iter().map(written).find(|(k, _)| k == keys).map(|(_, a)| a);
        assert_eq!(on(true, "ctrl-cmd-t"), Some("shell::ToggleTabs"));
        assert_eq!(on(false, "ctrl-shift-t"), Some("shell::ToggleTabs"));
        assert_eq!((on(true, "cmd-t"), on(false, "ctrl-t")), (Some("shell::NewTab"), Some("shell::NewTab")));
        assert_eq!(on(true, "ctrl-shift-t"), None);
        assert_eq!([true, false].map(|mac| shell_keys_on(mac, ShellKey::ToggleTabs)), ["⌃⌘T", "Ctrl Shift T"]);
        let src = |s: &str| s.replace("\r\n", "\n");
        let shell = src(include_str!("mod.rs"));
        assert!(shell.contains("_: &ToggleTabs, _, cx| {\n                if this.shell_key_waits(cx) {\n                    return;\n                }\n                this.toggle_tabs(cx);"));
        let panes = src(include_str!("panes.rs"));
        let strip = &panes[panes.find("pub(super) fn title_strip(").unwrap()..panes.find("pub(super) fn title_start(").unwrap()];
        let start = &panes[panes.find("pub(super) fn title_start(").unwrap()..panes.find("fn strip_tab(").unwrap()];
        let show_tabs = &start[start.find("let show_tabs = (self.layout.open_chats == \"hidden\").then(|| {").unwrap()..];
        assert!(show_tabs.contains("ui::icon_button(\"show-tabs\", \"panel-top\"") && show_tabs.contains("shell_keys(ShellKey::ToggleTabs)"));
        assert!(!start.contains("\"new-tab\"") && !strip.contains("\"show-tabs\""));
        assert!(strip.contains("vec![bar.into_any_element(), new_tab]") && strip.contains("ui::icon_button(\"new-tab\""));
        assert!(strip.contains(".children(tabs)") && !strip.contains(".child(bar)"));
        let menus = src(include_str!("sidebar_menus.rs"));
        let tab = &menus[menus.find("MenuOf::StripTab(channel) => {").unwrap()..menus.find("MenuOf::Me => {").unwrap()];
        let last = &tab[tab.rfind("items.push(").unwrap()..];
        assert!(last.starts_with("items.push(item(\"hide-tabs\", \"\", t(\"shell_hide_tabs\"), Some(hide_keys.as_str()),"));
        assert!(tab.find("\"close-all\"").unwrap() < tab.find("\"hide-tabs\"").unwrap());
        let settings = src(include_str!("../settings/app_media.rs"));
        assert!(settings.contains("const MODES: [&str; 3] = [\"tabs\", \"vertical\", \"hidden\"];"));
        assert!(settings.contains("\"settings_open_chats_hidden\"].iter()") && settings.contains("this.set_open_chats(MODES[i], cx)"));
        let words = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/messages");
        let mut files = 0;
        for file in std::fs::read_dir(words).unwrap() {
            let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
            for key in ["shell_hide_tabs", "shell_show_tabs", "settings_open_chats_hidden"] {
                assert!(text.contains(&format!("\"{key}\"")), "{key}");
            }
            files += 1;
        }
        assert!(files >= 18);
    }

    // desktop#834: hidden, the tabs take the title line with them. There's no strip: the chat's bar goes up into its
    // place and holds its corners, each with its own room from the window's edge in place of the bar's. The line's start
    // (Show sidebar while the sidebar isn't docked, then Show tabs) leads the bar at the window's top left, and its end
    // (Restart to update) ends the one at its top right: side by side, the first pane has the start and the second the
    // end; one above the other, the top pane has both (pane::split_title). The Friends view's bar holds both. The
    // source's line is also the window's title bar (its drag room, its buttons), which the port's window takes from the
    // system.
    #[test]
    fn hidden_the_tabs_take_the_title_line_with_them_and_the_chats_bar_holds_its_corners() {
        let src = |s: &str| s.replace("\r\n", "\n");
        let shell = src(include_str!("mod.rs"));
        let code = &shell[..shell.find("#[cfg(test)]").unwrap()];
        assert!(code.contains("let tabs_hidden = self.layout.open_chats == \"hidden\";"));
        assert!(code.contains("let title_line = tabs_hidden.then_some(pane::PaneTitle { start: Some(()), end: Some(()) });"));
        assert!(code.contains("self.pane_view(&self.root.clone(), width, title_line, window, cx)"));
        // The strip, in either layout, only while the tabs show.
        assert_eq!(code.matches("self.title_strip(cx)").count(), 2);
        assert_eq!(code.matches(".when(!tabs_hidden, |d| d.child(self.title_strip(cx)))").count(), 2);

        let panes = src(include_str!("panes.rs"));
        let code = &panes[..panes.find("mod tests {").unwrap()];
        // The start: 10 px from the window's left, Show sidebar while the sidebar isn't docked before Show tabs while the
        // tabs are hidden. The end: 10 px from its right, with Restart to update.
        let start = &code[code.find("pub(super) fn title_start(").unwrap()..code.find("fn strip_tab(").unwrap()];
        assert!(start.find("let show_sidebar = (!self.nav_docked()).then(|| {").unwrap() < start.find("let show_tabs = (self.layout.open_chats == \"hidden\").then(|| {").unwrap());
        assert!(start.contains(".pl(px(10.)).children(show_sidebar).children(show_tabs)"));
        assert!(code.contains("pub(super) fn title_end(th: &Theme, cx: &mut Context<AppView>) -> Div {\n    div().h_full().flex_none().flex().items_center().gap(px(6.)).pr(px(10.)).children(update_button(th, cx))"));
        // The strip leads with the start while the sidebar isn't docked, and ends with the end, in place of its own room.
        let strip = &code[code.find("pub(super) fn title_strip(").unwrap()..code.find("pub(super) fn title_start(").unwrap()];
        assert!(strip.contains("let lead = (!self.nav_docked()).then(|| self.title_start(cx));"));
        assert!(strip.contains(".when(lead.is_none(), |d| d.pl(px(10.)).border_l_1().border_color(th.c.line))\n            .children(lead)"));
        assert!(strip.contains(".child(title_end(&th, cx))") && !strip.contains(".pr(px(10.))"));
        // A split hands each side its share; a pane's bar draws the corners it's given, and drops its own room there.
        assert!(code.contains("let first = self.pane_view(a, wa, pane::split_title(title, direction, \"a\"), window, cx);"));
        assert!(code.contains("let second = self.pane_view(b, wb, pane::split_title(title, direction, \"b\"), window, cx);"));
        assert!(code.contains("PaneNode::Leaf(leaf) => self.leaf_view(leaf, width, title, window, cx),"));
        assert!(code.contains("let start = title.and_then(|line| line.start).map(|()| self.title_start(cx));"));
        assert!(code.contains("let end = title.and_then(|line| line.end).map(|()| title_end(&th, cx));"));
        assert!(code.contains(".when(start.is_none(), |d| d.pl(px(12.))).when(end.is_none(), |d| d.pr(px(10.)))"));
        assert!(code.contains(".children(start).children(title_block).children(spacer).child(actions).children(end);"));

        let friends = src(include_str!("friends.rs"));
        assert!(friends.contains("let hidden = self.layout.open_chats == \"hidden\";"));
        assert!(friends.contains("let start = hidden.then(|| self.title_start(cx));"));
        assert!(friends.contains("let end = hidden.then(|| crate::shell::panes::title_end(&th, cx));"));
        assert!(friends.contains(".when(!hidden, |d| d.pl(px(12.)).pr(px(10.)))\n            .border_b_1()\n            .border_color(th.c.line)\n            .children(start)"));
        assert!(friends.contains(".child(add_button)\n            .children(end);"));
    }

    // TabBar's closeButton (#282): its ×, in the second ink, lights to the first under the pointer with the strong fill
    // (hover:bg-duvet-hover-strong hover:text-duvet-ink), by the button's own Lit inside the tab's.
    #[test]
    fn a_tabs_close_button_lights_its_x_under_the_pointer() {
        let panes = include_str!("panes.rs").replace("\r\n", "\n");
        let tab = &panes[panes.find("fn strip_tab(").unwrap()..panes.find("fn paired_tab(").unwrap()];
        let close = &tab[tab.find("let close = div()").unwrap()..tab.find("let drag = ").unwrap()];
        assert!(close.contains(".lit_hover(move |s| s.bg(close_hover))"));
        assert!(close.contains(".child(ui::lit_lucide(\"x\", 12., th.c.ink2, th.c.ink))\n            .focus_stop(px(6.), None);"));
        assert!(!close.contains("ui::lucide("), "the × keeps the second ink under the pointer");
    }
}
