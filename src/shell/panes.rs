//! TitleStrip with TabBar (the focused pane's tabs, or the Friends tab) and TitleCorner (the title line's ends), PaneView
//! (splits side by side or one above the other, each pane with its bar), TabIcon and EmptyPane. The chats themselves are
//! phase 4: a room or a conversation shows its start until then.
use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    SharedString, StatefulInteractiveElement, StyleRefinement, Styled, Window, div, prelude::*, px, relative,
};

use crate::common::avatar_url;
use crate::i18n::{Piece, rich, t, tv};
use crate::shell::pane::{self, OpenHow, PaneLeaf, PaneNode, Tab, make_leaf, make_split, update_leaf};
use crate::shell::prefs::chip_count;
use crate::shell::sidebar::{group_mark, kbd, space_icon, word_width};
use crate::shell::AppView;
use crate::shell::keyboard;
use crate::shell::{ShellKey, shell_keys};
use crate::shell::region;
use crate::store::state::State;
use crate::store::store;
use crate::theme::{Mode, Theme, faces, radius, theme};
use crate::ui::{self, LitHover, Size, avatar::avatar, focus::FocusStop, menu, svg_image::svg_image};

const HELLO_ON_LIGHT: &str = include_str!("../../assets/brand/mascot/light/hello.svg");
const HELLO_ON_DARK: &str = include_str!("../../assets/brand/mascot/dark/hello.svg");

/// TabIcon: # for a text room, the speaker for a voice one, the other member's face for a DM, the group's mark for a
/// group; with `space`, a room's mark is its Space's icon.
pub(crate) fn icon_of(tab: &Tab, size: f32, with_space: bool, st: &State, th: &Theme) -> AnyElement {
    // While someone types there, the dots that say so, in the same place.
    let typers = crate::shell::typing::typers_at(st, &tab.channel_id, crate::common::now_ms());
    if !typers.is_empty() {
        let size = if tab.is_conversation() { size + 4. } else { size };
        return crate::shell::typing::typing_mark(&format!("tab-{}-{size}", tab.channel_id), &typers, size, th.c.ink2, th.c.danger);
    }
    if tab.is_conversation() {
        let conv = st.conversations.iter().find(|c| c.id == tab.channel_id);
        let other = conv.and_then(|c| pane::other_member(c, st.me()));
        return match (conv, other) {
            (Some(c), Some(o)) if c.kind != 2 => {
                let title = pane::tab_title(tab, &st.conversations, st.me());
                avatar(SharedString::from(format!("tab-{}-{size}", tab.channel_id)), avatar_url(o.user.avatar.as_deref()), &title, size + 4.)
            }
            _ => group_mark(size + 4., th),
        };
    }
    if with_space {
        if let Some(space) = st.space(&tab.space_id) {
            return space_icon(space.icon.as_deref().and_then(|i| avatar_url(Some(i))), &space.name, size + 4., th);
        }
    }
    if tab.channel_type == "voice" {
        ui::lucide("volume-2", size, th.c.alive_text).into_any_element()
    } else {
        ui::lucide("hash", size, th.c.ink2).into_any_element()
    }
}

/// The news of a tab (tabNews), without the quiet places' (the shown sets).
pub(crate) fn news_of(tab: &Tab, st: &State) -> (bool, u64) {
    let quiet = if tab.is_conversation() {
        crate::shell::conversation_quiet(&st.notification_levels, &tab.channel_id)
    } else {
        st.space(&tab.space_id).is_some_and(|s| crate::shell::room_quiet(&st.notification_levels, &s.id, s.default_notifications, &tab.channel_id))
    };
    if quiet {
        return (false, 0);
    }
    let mentions = st.mention_counts.get(&tab.channel_id).copied().unwrap_or(0);
    let unread = if tab.is_conversation() { st.unread_conversations.contains(&tab.channel_id) } else { st.unread_rooms.contains(&tab.channel_id) };
    (unread || mentions > 0, mentions)
}

/// Where a drag over the tab strip would land: the gap (`at`, by the tabs as drawn), or a tab whose middle it's on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StripOver {
    pub at: Option<usize>,
    pub join: Option<String>,
}

/// A strip tab's drag marks.
#[derive(Clone, Copy, Default)]
pub(crate) struct TabMarks {
    dragged: bool,
    join: bool,
    bar_before: bool,
}

fn tab_base(id: SharedString, th: &Theme) -> gpui::Stateful<Div> {
    div().id(id).relative().h(px(34.)).min_w(px(112.)).flex_shrink().flex().items_center().gap(px(4.)).rounded(px(10.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2)
}

/// A line inside a tab's edge (a ring-inset): the joined tab's 1.5 px, which stays a ring.
fn inset_ring(width: f32, color: gpui::Hsla) -> Div {
    div().absolute().inset_0().rounded(px(10.)).border(px(width)).border_color(color)
}

// Every tab is a thing of its own on the strip, 34 px tall: a faint fill within a hairline border at rest (its padding
// 0.5 px less, inside it), and the open one a raised card within a firmer line, a border 1 px outside its 34 px (36,
// pulled back by -m-px, its fill inside the border; its width 2 px more where it's set) (#800).
fn tab_active(d: gpui::Stateful<Div>, th: &Theme) -> gpui::Stateful<Div> {
    d.m(px(-1.))
        .h(px(36.))
        .min_w(px(114.))
        .rounded(px(11.))
        .border_1()
        .border_color(th.c.line)
        .child(ui::padding_fill(th.c.card, px(10.)))
        .text_color(th.c.ink)
        .shadow(th.shadow.raised.clone())
}

fn tab_idle(d: gpui::Stateful<Div>, th: &Theme) -> gpui::Stateful<Div> {
    d.bg(th.c.hover_soft).border(px(0.5)).border_color(th.c.line)
}

/// The tab something would join, dropped on it: the accent's tint and line, in place of its own look.
fn tab_join(d: gpui::Stateful<Div>, th: &Theme) -> gpui::Stateful<Div> {
    d.bg(th.c.accent_tint).text_color(th.c.ink).child(inset_ring(1.5, th.c.accent))
}

/// halfTitle: the chat a half of the joined tab shows, or New tab.
fn half_title(half: &pane::StripHalf, st: &State) -> String {
    half.tab.as_ref().map(|t| pane::tab_title(t, &st.conversations, st.me())).unwrap_or_else(|| t("shell_new_tab"))
}

/// pairTitles.join(" · "): the joined tab's tooltip, its halves' chats in the tree's order, whether the focused pane
/// has a chat or not.
fn pair_title(halves: &[pane::StripHalf], st: &State) -> String {
    halves.iter().map(|h| half_title(h, st)).collect::<Vec<_>>().join(" · ")
}

/// The tab of a focused pane with no chat open, after its own tabs.
#[derive(Debug, PartialEq)]
enum EmptyPaneTab {
    /// In a split, the joined tab, its empty half marked.
    Pair,
    /// A lone pane without tabs: New tab.
    New,
}

/// Which one the strip draws: none while the pane shows a chat (in a split the joined tab stands in for its tab), nor
/// while the Friends view shows, nor for a lone pane with tabs.
fn empty_pane_tab(leaf: Option<&PaneLeaf>, halves: &[pane::StripHalf], friends: bool) -> Option<EmptyPaneTab> {
    if friends || leaf.is_some_and(|l| l.active_channel_id.is_some()) {
        None
    } else if halves.len() > 1 {
        Some(EmptyPaneTab::Pair)
    } else if leaf.is_none_or(|l| l.tabs.is_empty()) {
        Some(EmptyPaneTab::New)
    } else {
        None
    }
}

impl AppView {
    /// TitleStrip: the tabs, New tab, then empty room that drags the window, and while the column lists them, New tab
    /// alone. While the tabs are hidden there's no strip (#834): the chat's own bar takes the line's place, with its
    /// corners (title_start, title_end).
    pub(super) fn title_strip(&mut self, cx: &mut Context<Self>) -> Div {
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        // TabBar's drag: what's over the strip, read only while a drag is on.
        let drag = crate::shell::room_drag::current(cx).filter(|d| d.tab.is_some());
        if drag.is_none() {
            self.strip_over = None;
        }
        let over = self.strip_over.clone();
        let leaf = pane::find_leaf(&self.root, &self.focused).cloned();
        let from = self.strip_drag_from(drag.as_ref(), leaf.as_ref());
        let sidebar_over = over.is_some() && from.is_none();
        let joining = over.as_ref().is_some_and(|o| o.join.is_some());
        self.strip_rects.borrow_mut().clear();
        let mut bar = div()
            .id("tab-strip")
            .h_full()
            .min_w_0()
            .flex_shrink()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(4.))
            .py(px(4.))
            .overflow_hidden()
            .when(sidebar_over && !joining, |d| d.bg(th.c.accent_tint).rounded(px(12.)))
            .on_drag_move(cx.listener(|this, ev: &gpui::DragMoveEvent<crate::shell::room_drag::ChatDrag>, _, cx| {
                let d = ev.drag(cx).clone();
                if d.tab.is_none() {
                    return;
                }
                if !ev.bounds.contains(&ev.event.position) {
                    if this.strip_over.is_some() {
                        this.strip_over = None;
                        cx.notify();
                    }
                    return;
                }
                // Read from where the strip's tabs are drawn: they stay where they are while one is dragged, so a place
                // read from them is a place among the strip's tabs. A tab of the strip moves, as a browser's does; with
                // Alt held its drop on a tab's middle joins the two, side by side, as its menu's Split with does.
                let rects = this.strip_rects.borrow().clone();
                let leaf = pane::find_leaf(&this.root, &this.focused).cloned();
                let own = this.strip_drag_from(Some(&d), leaf.as_ref()).map(|i| (i, d.room.as_str()));
                let (at, join) = pane::strip_target(&rects, f32::from(ev.event.position.x), own, ev.event.modifiers.alt);
                let next = StripOver { at, join };
                if this.strip_over.as_ref() != Some(&next) {
                    this.strip_over = Some(next);
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(|this, d: &crate::shell::room_drag::ChatDrag, _, cx| {
                let over = this.strip_over.take();
                this.drop_in_strip(d, over, cx);
            }));
        if self.show_friends {
            bar = bar.child(
                tab_active(tab_base("tab-friends".into(), &th), &th)
                    .w(px(146.))
                    .px(px(10.))
                    .child(div().size(px(18.)).flex_none().flex().items_center().justify_center().child(ui::lucide("users", 14., th.c.ink)))
                    .child(div().min_w_0().flex_1().truncate().child(t("shell_friends")))
                    .focus_stop(px(11.), None)
                    .ring_inside(px(1.)),
            );
        }
        let halves = pane::strip_halves(&self.root, &self.focused);
        let paired = halves.len() > 1 && !self.show_friends;
        let empty = empty_pane_tab(leaf.as_ref(), &halves, self.show_friends);
        let mut shown = 0;
        if let Some(leaf) = leaf {
            // previewTabs: the tabs where they are. One being dragged stays in its place, dimmed, and a mark shows the
            // gap it would go to: drawn in its new place while still held, it moved the tabs the pointer's place was
            // read from, and the strip flickered between two orders.
            shown = leaf.tabs.len();
            // The strip is one tab stop, as a tab list is: the open tab, else the first (the open one a split's, whose
            // halves are buttons, or none open), and none while Friends shows, whose own tab is the stop. Tab passes the
            // others by, and a press still gives them the focus.
            let no_stop = !self.show_friends && !leaf.tabs.iter().any(|t| Some(&t.channel_id) == leaf.active_channel_id.as_ref() && !paired);
            for (i, tab) in leaf.tabs.iter().enumerate() {
                let is_active = Some(&tab.channel_id) == leaf.active_channel_id.as_ref() && !self.show_friends;
                let marks = TabMarks {
                    dragged: from == Some(i),
                    join: over.as_ref().and_then(|o| o.join.as_deref()) == Some(tab.channel_id.as_str()),
                    // dropMark: the gap a drag would drop into, at the left of the tab after it.
                    bar_before: over.as_ref().and_then(|o| o.at) == Some(i) && (from.is_some() || sidebar_over),
                };
                // On macOS each tab shows the digit that opens it with ⌘ (#420).
                let keys = keyboard::tab_keys(i, shown, cfg!(target_os = "macos"));
                bar = bar.child(if is_active && paired {
                    self.paired_tab(tab, &halves, marks, keys, &st, &th, cx)
                } else {
                    self.strip_tab(tab, is_active, marks, keys, &st, &th, cx).tab_stop(is_active || (no_stop && i == 0)).into_any_element()
                });
            }
        }
        // A pane with no chat open: its tab says so, alone or as its half of a split. It has no Close, nor a menu, and
        // only its halves take a press.
        match empty {
            Some(EmptyPaneTab::Pair) => {
                let tip = pair_title(&halves, &st);
                let d = tab_active(tab_base("strip-empty-pair".into(), &th), &th).w(px(342.)).min_w(px(202.)).gap(px(0.)).px(px(4.)).tooltip(ui::tooltip::tip(tip, None));
                bar = bar.child(self.pair_halves(d, &halves, &st, &th, cx));
            }
            Some(EmptyPaneTab::New) => {
                bar = bar.child(
                    tab_active(tab_base("strip-new-tab".into(), &th), &th)
                        .w(px(146.))
                        .px(px(10.))
                        .child(div().size(px(18.)).flex_none().flex().items_center().justify_center().child(ui::lucide("search", 14., th.c.ink)))
                        .child(div().min_w_0().flex_1().truncate().child(t("shell_new_tab")))
                        .focus_stop(px(11.), None)
                        .ring_inside(px(1.)),
                );
            }
            None => {}
        }
        // The after-last-tab drop indicator, and what a room or a conversation dropped here does.
        if over.as_ref().and_then(|o| o.at) == Some(shown) && (from.is_some() || sidebar_over) {
            bar = bar.child(div().h_full().flex_none().flex().items_center().px(px(2.)).child(div().h(relative(5. / 6.)).w(px(2.)).rounded_full().bg(th.c.accent)));
        }
        if sidebar_over && !joining {
            bar = bar.child(div().flex_none().px(px(8.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.accent_text).whitespace_nowrap().child(t("shell_open_room")));
        }
        let new_tab = ui::icon_button("new-tab", "plus", Size::Md, false, false, cx.listener(|this, _, window, cx| this.open_switcher(OpenHow::Tab, window, cx)), cx).tooltip(ui::tooltip::tip(t("shell_new_tab"), Some(&shell_keys(ShellKey::NewTab)))).into_any_element();
        // Listed in the spaces column instead (#341, open_chats.rs), the open chats leave the strip New tab alone.
        let tabs = if self.layout.open_chats == "vertical" { vec![new_tab] } else { vec![bar.into_any_element(), new_tab] };
        // The sidebar hidden, the strip is the whole title line, and leads with the line's start: the button that shows
        // it again.
        let lead = (!self.nav_docked()).then(|| self.title_start(cx));
        div()
            .h(px(52.))
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .bg(th.c.bg)
            .text_color(th.c.ink)
            .when(lead.is_none(), |d| d.pl(px(10.)).border_l_1().border_color(th.c.line))
            .children(lead)
            .children(tabs)
            .child(div().h_full().flex_1())
            .child(title_end(&th, cx))
    }

    /// TitleCorner's start (#834): the title line's, at the window's top left. While the sidebar isn't docked, the
    /// button that shows it again; then, while the tabs are hidden, the one that shows them. It keeps its own room from
    /// the window's edge, so the bar that holds it drops its own: the strip while the sidebar isn't docked, and while
    /// the tabs are hidden the bar at the window's top left, a pane's or the Friends view's.
    pub(super) fn title_start(&self, cx: &mut Context<Self>) -> Div {
        let show_sidebar = (!self.nav_docked()).then(|| {
            ui::icon_button("show-sidebar", "panel-left", Size::Md, false, false, cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)), cx)
                .tooltip(ui::tooltip::tip(t("shell_show_sidebar"), Some(&shell_keys(ShellKey::ToggleSidebar))))
        });
        let show_tabs = (self.layout.open_chats == "hidden").then(|| {
            ui::icon_button("show-tabs", "panel-top", Size::Md, false, false, cx.listener(|this, _, _, cx| this.toggle_tabs(cx)), cx)
                .tooltip(ui::tooltip::tip(t("shell_show_tabs"), Some(&shell_keys(ShellKey::ToggleTabs))))
        });
        div().h_full().flex_none().flex().items_center().gap(px(6.)).pl(px(10.)).children(show_sidebar).children(show_tabs)
    }

    /// The page's width: the window's, less the sidebar's while it's docked.
    pub(super) fn page_width(&self, window: &Window) -> f32 {
        f32::from(window.viewport_size().width) - if self.nav_docked() { self.sidebar_prefs.width } else { 0. }
    }

    /// title_start's width while the tabs are hidden: its own room and Show tabs, with Show sidebar before it while the
    /// sidebar isn't docked.
    pub(super) fn title_start_width(&self) -> f32 {
        10. + 30. + if self.nav_docked() { 0. } else { 30. + 6. }
    }

    /// A tab of the strip: its mark, its name (bold while unread), its mentions or unread dot, then Close, which shows
    /// on the active tab, or on another while it's pointed at; on macOS the tab's ⌘ digit stands in Close's place
    /// until then, the active tab's too (closeSlot).
    fn strip_tab(&mut self, tab: &Tab, is_active: bool, marks: TabMarks, keys: Option<String>, st: &State, th: &Theme, cx: &mut Context<Self>) -> ui::focus::Stop<ui::Lit> {
        let (news, mentions) = news_of(tab, st);
        let unread = !is_active && news;
        let title = pane::tab_title(tab, &st.conversations, st.me());
        let typing = crate::shell::typing::typing_sentence(&crate::shell::typing::typers_at(&st, &tab.channel_id, crate::common::now_ms()));
        let tip = pane::tab_tooltip(tab, &title, &st.spaces, typing.as_deref());
        let id = tab.channel_id.clone();
        let close_id = tab.channel_id.clone();
        let middle_id = tab.channel_id.clone();
        let group = SharedString::from(format!("tab-{}", tab.channel_id));
        let mut d = tab_base(SharedString::from(format!("strip-{}", tab.channel_id)), th).group(group.clone()).cursor_pointer();
        // Each look's own width and padding round its line: the open tab's 2 px wider round its border outside the 200,
        // an idle one's 0.5 px less padding inside its half-pixel border (#800).
        let edge = if marks.join { 0. } else if is_active { 1. } else { 0.5 };
        d = if marks.join {
            tab_join(d, th).w(px(200.)).pr(px(4.)).pl(px(10.))
        } else if is_active {
            tab_active(d, th).w(px(202.)).pr(px(4.)).pl(px(10.))
        } else {
            tab_idle(d, th).w(px(200.)).pr(px(3.5)).pl(px(9.5))
        };
        d = self.with_marks(d, &tab.channel_id, marks, edge, th);
        // An idle tab lights its fill and its words under the pointer.
        let idle = !marks.join && !is_active;
        let (hover, hover_ink) = (th.c.hover, th.c.ink);
        let mark = if tab.is_conversation() {
            None
        } else if tab.channel_type == "voice" {
            Some(ui::lucide("volume-2", 14., th.c.alive_text).into_any_element())
        } else {
            Some(div().text_color(th.c.ink2).child("#").into_any_element())
        };
        let close_hover = th.c.hover_strong;
        let close = div()
            .id(SharedString::from(format!("close-{}", tab.channel_id)))
            .size(px(20.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            // Unseen, not hidden, so that Tab reaches it (closeOnHover's opacity-0), and shown while it has the focus.
            .when(!is_active || keys.is_some(), |d| d.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.)).focus(|s| s.opacity(1.)))
            .lit_hover(move |s| s.bg(close_hover))
            .tooltip(ui::tooltip::tip(t("shell_close_tab"), None))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.close_tabs(std::slice::from_ref(&close_id), cx);
            }))
            // Its ×, in the second ink, lights to the first under the pointer (closeButton's hover:text-duvet-ink).
            .child(ui::lit_lucide("x", 12., th.c.ink2, th.c.ink))
            .focus_stop(px(6.), None);
        // A tab drags along the strip, which moves it, to another pane, or to an edge of its own, which splits it
        // (TabBar's drag).
        let drag = crate::shell::room_drag::ChatDrag {
            space: tab.space_id.clone(),
            room: tab.channel_id.clone(),
            name: title.clone(),
            category: false,
            reorder: false,
            tab: Some(tab.clone()),
            source_leaf: Some(self.focused.clone()),
            listed: false,
        };
        d.lit_hover(move |s| if idle { s.bg(hover).text_color(hover_ink) } else { s })
            .tooltip(ui::tooltip::tip(tip, None))
            .on_drag(drag, |d, _, _, cx| {
                crate::shell::room_drag::started(d);
                cx.new(|_| crate::shell::room_drag::RoomDragView { name: d.name.clone().into(), category: false })
            })
            .on_click(cx.listener(move |this, _, _, cx| this.activate_tab(&id, cx)))
            .on_mouse_up(MouseButton::Middle, cx.listener(move |this, _, _, cx| this.close_tabs(std::slice::from_ref(&middle_id), cx)))
            .child(div().size(px(18.)).flex_none().flex().items_center().justify_center().child(icon_of(tab, 12., true, st, th)))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .when(unread, |d| d.text_color(th.c.ink).font_weight(FontWeight::SEMIBOLD))
                    .children(mark)
                    .child(div().truncate().child(title)),
            )
            .when(mentions > 0 && !is_active, |d| d.child(div().h(px(16.)).min_w(px(16.)).px(px(4.)).flex().flex_none().items_center().justify_center().rounded_full().bg(th.c.accent).text_color(th.c.on_accent).text_size(px(10.5)).font_weight(FontWeight::BOLD).child(chip_count(mentions))))
            .when(!(mentions > 0 && !is_active) && unread, |d| d.child(div().size(px(6.)).flex_none().rounded_full().bg(th.c.accent)))
            .child(close_slot(Some(close.into_any_element()), keys, group, th))
            .focus_stop(px(if is_active && !marks.join { 11. } else { 10. }), None)
            .ring_inside(px(edge))
            .menu(strip_tab_menu(cx.entity().downgrade(), tab.channel_id.clone()))
    }

    /// The joined tab: each pane of the split, side by side, the focused one lit; on macOS its ⌘ digit after them, until
    /// it's pointed at.
    fn paired_tab(&mut self, tab: &Tab, halves: &[pane::StripHalf], marks: TabMarks, keys: Option<String>, st: &State, th: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let group = SharedString::from(format!("tab-{}", tab.channel_id));
        let base = tab_base(SharedString::from(format!("strip-{}", tab.channel_id)), th).group(group.clone());
        let d = if marks.join { tab_join(base, th).w(px(340.)).min_w(px(200.)) } else { tab_active(base, th).w(px(342.)).min_w(px(202.)) }.gap(px(0.)).px(px(4.)).tooltip(ui::tooltip::tip(pair_title(halves, st), None)).on_mouse_down(MouseButton::Right, strip_tab_menu(cx.entity().downgrade(), tab.channel_id.clone()));
        let d = self.with_marks(d, &tab.channel_id, marks, if marks.join { 0. } else { 1. }, th);
        self.pair_halves(d, halves, st, th, cx).when_some(keys, |d, keys| d.child(close_slot(None, Some(keys), group, th).ml(px(2.)))).into_any_element()
    }

    /// pairHalves: a split's panes, side by side in one tab, the focused one lit; a press on one focuses its pane.
    fn pair_halves(&mut self, mut d: gpui::Stateful<Div>, halves: &[pane::StripHalf], st: &State, th: &Theme, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        for (i, half) in halves.iter().enumerate() {
            if i > 0 {
                d = d.child(div().mx(px(2.)).h(px(16.)).w(px(1.)).flex_none().bg(th.c.line));
            }
            let leaf_id = half.leaf_id.clone();
            let hover_ink = th.c.ink;
            let title = half_title(half, st);
            d = d.child(
                div()
                    .id(SharedString::from(format!("half-{}", half.leaf_id)))
                    .h(px(26.))
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .px(px(6.))
                    .rounded(radius::CHIP)
                    .cursor_pointer()
                    .when(half.focused, |d| d.bg(th.c.hover).text_color(th.c.ink))
                    .when(!half.focused, |d| d.text_color(th.c.ink2))
                    .lit_hover(move |s| if half.focused { s } else { s.text_color(hover_ink) })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_friends = false;
                        this.focus_pane(&leaf_id, cx);
                    }))
                    .child(
                        div().size(px(18.)).flex_none().flex().items_center().justify_center().child(match &half.tab {
                            Some(t) => icon_of(t, 12., true, st, th),
                            // The focused half's in its ink, as its words are.
                            None => ui::lit_lucide("search", 14., if half.focused { th.c.ink } else { th.c.ink2 }, hover_ink).into_any_element(),
                        }),
                    )
                    .child(div().min_w_0().truncate().child(title))
                    .focus_stop(radius::CHIP, None),
            );
        }
        d
    }

    /// The index in the focused pane of the tab being dragged, when it's one of the strip's (TabBar's dragSrcIndex).
    pub(super) fn strip_drag_from(&self, drag: Option<&crate::shell::room_drag::ChatDrag>, leaf: Option<&PaneLeaf>) -> Option<usize> {
        let drag = drag?;
        drag.tab.as_ref()?;
        if self.show_friends || drag.source_leaf.as_deref() != Some(self.focused.as_str()) {
            return None;
        }
        leaf?.tabs.iter().position(|t| t.channel_id == drag.room)
    }

    /// A tab's drag marks, and its place noted for the strip's drop: dragged it fades to 40%, and the gap a drop lands
    /// in its bar at the tab's left. A join's target has its own look (tab_join). `edge` is the width of the tab's
    /// border, inside which its absolute children are placed.
    fn with_marks(&self, d: gpui::Stateful<Div>, id: &str, marks: TabMarks, edge: f32, th: &Theme) -> gpui::Stateful<Div> {
        let rects = self.strip_rects.clone();
        let id = id.to_string();
        // Its border box, as the source reads a tab's place (getBoundingClientRect): left to itself, an absolute child
        // stands after the tab's left padding, inside its border.
        let place = gpui::canvas(move |b, _, _| rects.borrow_mut().push((id, f32::from(b.left()), f32::from(b.right()))), |_, _, _, _| {}).absolute().inset(px(-edge));
        d.child(place)
            .when(marks.dragged, |d| d.opacity(0.4))
            .when(marks.bar_before, |d| d.child(div().absolute().top(px(6.)).bottom(px(6.)).left(px(-3.)).w(px(2.)).rounded_full().bg(th.c.accent)))
    }

    /// handleBarDrop: a tab of the strip moves to the gap it's dropped at, or with Alt held splits with the one it's
    /// dropped on the middle of; a room or a conversation opens beside the one it's on the middle of, or as a tab at
    /// the gap (dropInStrip, splitTabs). The strip's own tab goes by where it is now: the tabs may have changed while
    /// it was held, and one closed meanwhile drops nowhere.
    fn drop_in_strip(&mut self, d: &crate::shell::room_drag::ChatDrag, over: Option<StripOver>, cx: &mut Context<Self>) {
        let Some(tab) = d.tab.clone() else { return };
        let Some(leaf) = pane::find_leaf(&self.root, &self.focused).cloned() else { return };
        let from = self.strip_drag_from(Some(d), Some(&leaf));
        let own = !self.show_friends && d.source_leaf.as_deref() == Some(self.focused.as_str());
        if own && from.is_none() {
            cx.notify();
            return;
        }
        let (at, join) = over.map(|o| (o.at, o.join)).unwrap_or((None, None));
        let Some(drop) = pane::strip_drop(&leaf.tabs, &tab, from, at, join.as_deref()) else {
            cx.notify();
            return;
        };
        let focused = self.focused.clone();
        match drop {
            pane::StripDrop::Split { keep, moved } => self.split_tabs(&keep, &moved, cx),
            pane::StripDrop::Reorder(tabs) => {
                let root = update_leaf(&self.root, &focused, &|l| PaneNode::Leaf(PaneLeaf { tabs: tabs.clone(), ..l.clone() }));
                self.set_panes(root, focused, cx);
            }
            pane::StripDrop::Join(tab) => self.open_tab(tab, OpenHow::Beside, cx),
            pane::StripDrop::Open { tab, at } => {
                self.show_friends = false;
                let root = update_leaf(&self.root, &focused, &|l| PaneNode::Leaf(pane::with_tab_at(l, &tab, at)));
                self.set_panes(root, focused, cx);
            }
        }
    }

    /// PaneView: a split's two sides with the gutter between them, or a leaf. `title`: the title line's corners the
    /// pane's bar holds while the tabs are hidden (#834), which a split hands its sides (pane::split_title).
    pub(super) fn pane_view(&mut self, node: &PaneNode, width: f32, title: Option<pane::PaneTitle<()>>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        match node {
            PaneNode::Split { direction, ratio, a, b, .. } => {
                let h = direction == "h";
                let (wa, wb) = if h { (width * *ratio, width * (1. - *ratio) - 1.) } else { (width, width) };
                let first = self.pane_view(a, wa, pane::split_title(title, direction, "a"), window, cx);
                let second = self.pane_view(b, wb, pane::split_title(title, direction, "b"), window, cx);
                let gutter = div().flex_none().relative().when(h, |d| d.w(px(1.)).h_full()).when(!h, |d| d.h(px(1.)).w_full()).bg(th.c.line);
                let side_a = div().min_w_0().min_h_0().flex().flex_col().overflow_hidden().when(h, |d| d.w(relative(*ratio)).h_full()).when(!h, |d| d.h(relative(*ratio)).w_full()).child(first);
                let side_b = div().min_w_0().min_h_0().flex_1().flex().flex_col().overflow_hidden().child(second);
                div().size_full().flex().when(h, |d| d.flex_row()).when(!h, |d| d.flex_col()).overflow_hidden().child(side_a).child(gutter).child(side_b).into_any_element()
            }
            PaneNode::Leaf(leaf) => self.leaf_view(leaf, width, title, window, cx),
        }
    }

    fn leaf_view(&mut self, leaf: &PaneLeaf, pane_width: f32, title: Option<pane::PaneTitle<()>>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let split = matches!(self.root, PaneNode::Split { .. });
        let focused = leaf.id == self.focused;
        let active = leaf.tabs.iter().find(|t| Some(&t.channel_id) == leaf.active_channel_id.as_ref()).cloned();
        let room = active.as_ref().filter(|t| !t.is_conversation()).and_then(|t| st.space(&t.space_id).and_then(|s| s.rooms.iter().find(|r| r.id == t.channel_id).cloned()));
        let leaf_id = leaf.id.clone();
        let title_block = active.as_ref().map(|tab| {
            // activeTabLine: a DM says so, a group counts its members, a room names its Space and what it's for.
            let line = match st.conversations.iter().find(|c| tab.is_conversation() && c.id == tab.channel_id) {
                Some(c) if c.kind != 2 => Some(t("shell_chat_kind_dm")),
                Some(c) => Some(tv("shell_group_members", &[("count", c.members.len().into())])),
                None => {
                    let parts: Vec<String> = [st.space(&tab.space_id).map(|s| s.name.clone()), pane::tab_description(Some(tab), &st.spaces)].into_iter().flatten().collect();
                    (!parts.is_empty()).then(|| parts.join(" · "))
                }
            };
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .items_center()
                .gap(px(10.))
                .when(split && !focused, |d| d.opacity(0.55))
                .child(div().size(px(28.)).flex_none().flex().items_center().justify_center().child(icon_of(tab, 24., true, &st, &th)))
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .font_family(faces::SERIF)
                                .text_size(px(16.5))
                                .line_height(relative(1.15))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.c.ink)
                                .when(room.as_ref().is_some_and(|r| r.kind == crate::model::ROOM_VOICE), |d| d.child(ui::lucide("volume-2", 15., th.c.ink2)))
                                .when(room.as_ref().is_some_and(|r| r.kind == crate::model::ROOM_TEXT), |d| d.child(ui::lucide("hash", 15., th.c.ink2)))
                                .child(div().truncate().child(pane::tab_title(tab, &st.conversations, st.me()))),
                        )
                        .children(line.map(|l| div().truncate().text_size(px(11.5)).line_height(relative(1.3)).text_color(th.c.ink2).child(l.lines().next().unwrap_or("").to_string()))),
                )
        });
        let more_leaf = leaf.id.clone();
        let close_leaf = leaf.id.clone();
        let menu_open = self.pane_menu.as_ref().filter(|(id, _)| id == &leaf.id).map(|(_, at)| *at);
        // A text room's members open in a column at the pane's right where it has room for one (#409).
        let text_space = room.as_ref().filter(|r| r.kind == crate::model::ROOM_TEXT).and_then(|_| active.as_ref().and_then(|t| st.space(&t.space_id).cloned()));
        let roomy = pane_width >= crate::chat::members::MEMBERS_COLUMN_MIN_PANE;
        let column_open = roomy && self.layout.members_column.rooms;
        let mut chat_actions = div().flex_none().flex().items_center().gap(px(2.));
        // A conversation's actions, as ConversationView hands them to the bar; a group's members column where it fits.
        let conv = active.as_ref().filter(|t| t.is_conversation()).and_then(|t| st.conversations.iter().find(|c| c.id == t.channel_id).cloned());
        let conv_column = conv.as_ref().is_some_and(|c| c.kind == 2) && roomy && self.layout.members_column.groups;
        if let Some(c) = conv.as_ref() {
            chat_actions = chat_actions.child(self.conversation_actions(c, &leaf.id, conv_column, pane_width, window, cx));
        }
        if let Some(space) = text_space.as_ref() {
            chat_actions = chat_actions
                .child({
                    let room_id = room.as_ref().map(|r| r.id.clone()).unwrap_or_default();
                    let open = self.pins_panel.as_ref().is_some_and(|p| p.room == room_id);
                    let entity = cx.entity().downgrade();
                    let place = crate::chat::pins::pins_button_place(&self.pins_buttons, &room_id);
                    ui::icon_button(SharedString::from(format!("pins-{}", leaf.id)), "pin", Size::Md, open, false, move |ev, _, cx| {
                        // From the keyboard, as a click at the button's middle.
                        let at = match ev {
                            ClickEvent::Keyboard(k) => k.bounds.center(),
                            _ => ev.position(),
                        };
                        let _ = entity.update(cx, |this, cx| this.open_pins(&room_id, gpui::point(at.x + px(15.), at.y + px(15.)), cx));
                    }, cx)
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .tooltip(ui::tooltip::tip(t("chat_pins_title"), None))
                    .child(place)
                })
                .child(self.search_field(&leaf.id, &space.id, pane_width < 768., window, cx))
                // Its members, right before the More menu, as a conversation's are (conversation_actions).
                .child(self.members_button(space, &room.as_ref().map(|r| r.id.clone()).unwrap_or_default(), roomy, cx));
        }
        // A voice room: "Connected" while the user is in its voice, then its members' button, which opens a popover.
        if let Some(r) = room.as_ref().filter(|r| r.kind == crate::model::ROOM_VOICE) {
            if crate::voice::snapshot().room.as_deref() == Some(r.id.as_str()) {
                chat_actions = chat_actions.child(div().px(px(8.)).py(px(2.)).rounded_full().bg(th.c.accent_tint).text_size(px(12.)).line_height(px(16.)).font_weight(gpui::FontWeight::MEDIUM).text_color(th.c.accent_text).child(t("shell_voice_connected")));
            }
            if let Some(space) = active.as_ref().and_then(|t| st.space(&t.space_id).cloned()) {
                chat_actions = chat_actions.child(self.members_button(&space, &r.id, false, cx));
            }
        }
        // The More button, where it's drawn: its menu opens under it, as a press comes down, or at Enter and Space on it.
        let more_at = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::default()));
        let (noted, keyed_at, keyed_leaf) = (more_at.clone(), more_at.clone(), more_leaf.clone());
        let mut actions = div().flex_none().flex().items_center().gap(px(2.)).child(chat_actions).child(
            ui::icon_button(SharedString::from(format!("more-{}", leaf.id)), "ellipsis", Size::Md, menu_open.is_some(), false, |_, _, _| {}, cx)
                .tooltip(ui::tooltip::tip(t("shell_more"), None))
                .relative()
                .child(gpui::canvas(move |b, _, _| noted.set(b), |_, _, _, _| {}).absolute().size_full())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.toggle_pane_menu(&more_leaf, more_at.get(), cx);
                    }),
                )
                .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                    if ev.is_keyboard() {
                        this.toggle_pane_menu(&keyed_leaf, keyed_at.get(), cx);
                    }
                })),
        );
        if split {
            actions = actions.child(ui::icon_button(SharedString::from(format!("close-pane-{}", leaf.id)), "x", Size::Md, false, false, |_, _, _| {}, cx).tooltip(ui::tooltip::tip(t("shell_pane_close"), None)).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.close_pane(&close_leaf, cx);
                },
            )));
        }
        if room.as_ref().is_some_and(|r| r.kind == crate::model::ROOM_VOICE) {
            actions = div().flex_none().flex().items_center().gap(px(2.)).child(actions);
        }
        // The title's right-click has the pane's More, then the room's own items, or a group's (#753); an empty pane's
        // title too, with the pane's alone.
        let title_block = title_block.map(|b| b.on_mouse_down(MouseButton::Right, title_menu(cx.entity().downgrade(), leaf.id.clone())));
        let spacer = active.is_none().then(|| div().h_full().flex_1().on_mouse_down(MouseButton::Right, title_menu(cx.entity().downgrade(), leaf.id.clone())));
        // While the tabs are hidden, a bar at the window's top is the title line (#834): it holds the line's corners it
        // has, each with its own room from the window's edge in place of the bar's.
        let start = title.and_then(|line| line.start).map(|()| self.title_start(cx));
        let end = title.and_then(|line| line.end).map(|()| title_end(&th, cx));
        let bar = div().h(px(52.)).min_w_0().flex_none().flex().items_center().gap(px(10.)).when(start.is_none(), |d| d.pl(px(12.))).when(end.is_none(), |d| d.pr(px(10.))).border_b_1().border_color(th.c.line).bg(th.c.bg).children(start).children(title_block).children(spacer).child(actions).children(end);
        // The pane's chat, and a text room's members column beside it: each a part of the window of its own, which GPUI
        // keeps between frames (region.rs).
        let text_room = room.as_ref().filter(|r| r.kind == crate::model::ROOM_TEXT).filter(|_| active.as_ref().is_some_and(|t| st.space(&t.space_id).is_some()));
        let chat = {
            let leaf_id = leaf.id.clone();
            move |this: &mut AppView, window: &mut Window, cx: &mut Context<AppView>| region::filled(this.leaf_content(&leaf_id, pane_width, window, cx))
        };
        let content: AnyElement = match (text_room, active.as_ref()) {
            (Some(r), Some(tab)) if column_open => {
                let (space_id, room_id, place) = (tab.space_id.clone(), r.id.clone(), format!("column:{}", leaf.id));
                let chat = self.region(format!("chat-{}", leaf.id), StyleRefinement::default().min_w_0().flex_1().h_full(), chat, cx);
                let members = self.region(
                    format!("members-{}", leaf.id),
                    StyleRefinement::default().w(px(crate::chat::members::MEMBERS_COLUMN)).h_full().flex_none(),
                    move |this, _, cx| match store(cx).read(cx).state.space(&space_id).cloned() {
                        Some(space) => this.members_column(&space, Some(room_id.clone()), &place, cx),
                        None => div().into_any_element(),
                    },
                    cx,
                );
                div().size_full().flex().child(chat).child(members).into_any_element()
            }
            _ => self.region(format!("chat-{}", leaf.id), StyleRefinement::default().flex_1().min_w_0().min_h_0(), chat, cx),
        };
        let drop_target = self.pane_drop_target(&leaf.id, content, cx);
        let group_items = match (menu_open, conv.as_ref()) {
            (Some(_), Some(c)) => self.group_menu_items(c, cx),
            _ => vec![],
        };
        let menu_items = menu_open.map(|at| {
            let (h_leaf, v_leaf, c_leaf) = (leaf.id.clone(), leaf.id.clone(), leaf.id.clone());
            let mut items = vec![
                menu::menu_item("split-h", Some("columns-2"), t("shell_split_horizontally"), None, false, false, cx.listener(move |this, _, _, cx| this.split_pane(&h_leaf, "h", cx)), cx),
                menu::menu_item("split-v", Some("rows-2"), t("shell_split_vertically"), None, false, false, cx.listener(move |this, _, _, cx| this.split_pane(&v_leaf, "v", cx)), cx),
            ];
            if split {
                items.push(menu::menu_separator(cx));
                items.push(menu::menu_item("close-pane", Some("x"), t("shell_pane_close"), None, false, false, cx.listener(move |this, _, _, cx| this.close_pane(&c_leaf, cx)), cx));
            }
            // A group's Rename and Leave, in a section of their own after the splits (#368).
            if !group_items.is_empty() {
                items.push(menu::menu_separator(cx));
                items.extend(group_items);
            }
            // PaneView's Menu: under the button, its end at the button's, 6 px down.
            menu::menu_panel(ui::floating::Anchor::new(at, ui::floating::Side::Bottom, ui::floating::Align::End, px(6.)), items, {
                let view = cx.entity().downgrade();
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.pane_menu = None;
                        cx.notify();
                    });
                }
            }, cx)
        });
        let _ = window;
        div()
            .id(SharedString::from(format!("pane-{}", leaf.id)))
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(th.c.bg)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if this.focused != leaf_id {
                        this.focus_pane(&leaf_id, cx);
                    }
                }),
            )
            .child(bar)
            .child(drop_target)
            .when(split && focused, |d| d.child(ui::ring(1., crate::theme::mix_alpha(th.c.accent, 0.4), px(0.)).top_0().left_0().right_0().bottom_0()))
            .children(menu_items)
            .into_any_element()
    }

    /// What a pane shows under its bar: its chat (a text room's members column is a part of its own, beside it), a
    /// conversation with its call, a voice room, or the empty pane. Drawn as a part of the window of its own.
    fn leaf_content(&mut self, leaf_id: &str, pane_width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let Some(leaf) = pane::find_leaf(&self.root, leaf_id).cloned() else { return div().into_any_element() };
        let focused = leaf.id == self.focused;
        let active = leaf.tabs.iter().find(|t| Some(&t.channel_id) == leaf.active_channel_id.as_ref()).cloned();
        let room = active.as_ref().filter(|t| !t.is_conversation()).and_then(|t| st.space(&t.space_id).and_then(|s| s.rooms.iter().find(|r| r.id == t.channel_id).cloned()));
        let roomy = pane_width >= crate::chat::members::MEMBERS_COLUMN_MIN_PANE;
        let conv = active.as_ref().filter(|t| t.is_conversation()).and_then(|t| st.conversations.iter().find(|c| c.id == t.channel_id).cloned());
        let conv_column = conv.as_ref().is_some_and(|c| c.kind == 2) && roomy && self.layout.members_column.groups;
        match (&active, &room) {
            (Some(tab), Some(r)) if r.kind == crate::model::ROOM_TEXT => match st.space(&tab.space_id).cloned() {
                Some(space) => {
                    let on_screen = focused && !self.show_friends;
                    self.room_chat(leaf_id, Some(space), &r.id, &r.name, on_screen, window, cx)
                }
                None => self.room_start(&r.name, None, &th),
            },
            (Some(tab), None) if tab.is_conversation() => match conv.as_ref() {
                // The call going on there, above the messages: its banner's Join, or the call itself (callStage).
                Some(c) => {
                    // isInCall: the call this client is connected to, here.
                    let in_call = st.active_call.as_ref().is_some_and(|a| a.conversation_id == c.id && a.state == crate::store::calls::CallState::Connected);
                    let stage = in_call.then(|| self.call_stage(c, window, cx));
                    let banner = self.call_banner(c, cx);
                    let on_screen = focused && !self.show_friends;
                    let body = self.conversation_body(leaf_id, c, conv_column, on_screen, window, cx);
                    div().flex_1().min_h_0().flex().flex_col().children(banner).children(stage).child(div().flex_1().min_h_0().child(body)).into_any_element()
                }
                None => div().flex_1().into_any_element(),
            },
            (Some(tab), Some(r)) if r.kind == crate::model::ROOM_VOICE => match st.space(&tab.space_id).cloned() {
                Some(space) => self.voice_room(&space, &r.id, &r.name, window, cx),
                None => div().flex_1().into_any_element(),
            },
            (Some(_), Some(_)) => div().flex_1().into_any_element(),
            _ => self.empty_pane(leaf_id, &st, &th, cx),
        }
    }

    /// ChatIntro of a room that has no messages yet (its list comes with the chats).
    fn room_start(&self, room: &str, space: Option<String>, th: &Theme) -> AnyElement {
        div()
            .flex_1()
            .flex()
            .flex_col()
            .justify_end()
            .px(px(16.))
            .pb(px(24.))
            .child(div().size(px(56.)).flex().items_center().justify_center().rounded(px(16.)).bg(th.c.card).shadow(th.shadow.raised.clone()).child(ui::lucide("hash", 28., th.c.ink2)))
            .child(div().mt(px(12.)).font_family(faces::SERIF_LG).text_size(px(28.)).line_height(relative(1.2)).text_color(th.c.ink).child(format!("#{room}")))
            .child(div().mt(px(4.)).text_size(px(14.)).line_height(px(20.)).text_color(th.c.ink2).child(match space {
                Some(s) => tv("shell_room_start_in_space", &[("room", room.into()), ("space", s.into())]),
                None => tv("shell_room_start", &[("room", room.into())]),
            }))
            .into_any_element()
    }

    /// EmptyPane: "Where to?", the switcher's keys, and the four latest chats, each opened here by a click, or as its row
    /// in the sidebar's chats opens it from its right-click (#753), from this pane.
    fn empty_pane(&mut self, leaf_id: &str, st: &State, th: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let keys = shell_keys(ShellKey::Switcher);
        let hint = tv("shell_empty_pane_hint", &[("keys", keys.clone().into())]);
        let mut line = div().flex().flex_wrap().items_center().justify_center().gap(px(6.)).text_size(px(13.)).text_color(th.c.ink2);
        for piece in rich(&hint) {
            line = match piece {
                Piece::Plain(s) => line.child(s),
                Piece::Tag(_, s) => line.child(kbd(&s, th)),
            };
        }
        let mut recent = div().mt(px(14.)).max_w(px(576.)).flex().flex_wrap().justify_center().gap(px(8.));
        for conv in st.conversations.iter().take(4) {
            let title = pane::conversation_title(conv, st.me());
            let other = pane::other_member(conv, st.me());
            let id = conv.id.clone();
            let face = match other {
                Some(o) => avatar(SharedString::from(format!("recent-{}", conv.id)), avatar_url(o.user.avatar.as_deref()), &title, 18.),
                None => group_mark(18., th),
            };
            recent = recent.child(
                div()
                    .id(SharedString::from(format!("recent-chat-{}", conv.id)))
                    .h(px(34.))
                    .max_w(px(224.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pl(px(8.))
                    .pr(px(12.))
                    .rounded(px(12.))
                    .bg(th.c.card)
                    .shadow(th.shadow.raised.clone())
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(th.c.ink)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.open_conversation(&id, OpenHow::Here, cx)))
                    .child(face)
                    .child(div().truncate().child(title))
                    // A button, the app's default ring round its rounded-xl; its ContextMenu's from the menu key too.
                    .focus_stop(px(12.), None)
                    .menu({
                        let (conversation, leaf) = (conv.id.clone(), leaf_id.to_string());
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_sidebar_menu(crate::shell::sidebar_menus::MenuOf::RecentChat { conversation: conversation.clone(), leaf: leaf.clone() }, ui::floating::Anchor::pointer(ev.position), cx);
                        })
                    }),
            );
        }
        let hello = if th.mode == Mode::Light { HELLO_ON_LIGHT } else { HELLO_ON_DARK };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .p(px(40.))
            .child(svg_image(hello).size(px(112.)))
            .child(div().mt(px(6.)).font_family(faces::SERIF_LG).text_size(px(24.)).line_height(relative(1.2)).text_color(th.c.ink).child(t("shell_empty_pane_title")))
            .child(line)
            .when(!st.conversations.is_empty(), |d| d.child(recent))
            .into_any_element()
    }

    /// splitTabs: two of the focused pane's tabs side by side, as a strip tab's Split with and a tab dropped with Alt on
    /// another's middle have them: the first stays, the second moves to a pane on its right.
    pub(crate) fn split_tabs(&mut self, keep: &str, moved: &str, cx: &mut Context<Self>) {
        let focused = self.focused.clone();
        let Some(moved_tab) = pane::find_leaf(&self.root, &focused).and_then(|l| l.tabs.iter().find(|t| t.channel_id == moved)).cloned() else { return };
        if keep == moved {
            return;
        }
        let Some((root, focus)) = pane::drop_in_pane(&self.root, &focused, &moved_tab, Some(&focused), Some(pane::Zone::Right)) else { return };
        let root = update_leaf(&root, &focused, &|l| PaneNode::Leaf(PaneLeaf { active_channel_id: Some(keep.to_string()), ..l.clone() }));
        self.set_panes(root, focus.unwrap_or(focused), cx);
    }

    /// separateSplit (Separate split view): the split's panes become tabs of the focused one (mergedLeaf).
    pub(crate) fn separate_split(&mut self, cx: &mut Context<Self>) {
        let merged = pane::merged_leaf(&self.root, &self.focused);
        let id = merged.id.clone();
        self.set_panes(PaneNode::Leaf(merged), id, cx);
    }

    /// splitH / splitV: the pane beside or below gets a new, empty pane, which takes the focus.
    pub(crate) fn split_pane(&mut self, leaf_id: &str, direction: &str, cx: &mut Context<Self>) {
        let fresh = make_leaf(vec![], None);
        let fresh_id = fresh.id.clone();
        let dir = direction.to_string();
        let root = update_leaf(&self.root, leaf_id, &|l| make_split(PaneNode::Leaf(l.clone()), PaneNode::Leaf(fresh.clone()), &dir, 0.5));
        self.pane_menu = None;
        self.set_panes(root, fresh_id, cx);
    }

    /// A pane's Close: the split it was in becomes its other side.
    pub(crate) fn close_pane(&mut self, leaf_id: &str, cx: &mut Context<Self>) {
        let root = pane::remove_leaf(&self.root, leaf_id).unwrap_or_else(|| PaneNode::Leaf(make_leaf(vec![], None)));
        let focused = if self.focused == leaf_id { pane::first_leaf(&root).id.clone() } else { self.focused.clone() };
        self.pane_menu = None;
        self.set_panes(root, focused, cx);
    }

    /// A pane's More: its menu under the button, drawn at `at`, or shut when it's open.
    fn toggle_pane_menu(&mut self, leaf_id: &str, at: gpui::Bounds<gpui::Pixels>, cx: &mut Context<Self>) {
        self.pane_menu = if self.pane_menu.as_ref().is_some_and(|(id, _)| id == leaf_id) { None } else { Some((leaf_id.to_string(), at)) };
        cx.notify();
    }
}

/// closeSlot (#420): a tab's trailing place, its Close button and over it, on macOS, the tab's ⌘ digit, which gives the
/// place back to Close while the tab is pointed at. The digit comes first, so Close, drawn over it, takes the clicks.
fn close_slot(close: Option<AnyElement>, keys: Option<String>, group: SharedString, th: &Theme) -> Div {
    let digit = keys.map(|keys| {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .whitespace_nowrap()
            .text_size(px(11.))
            .line_height(px(11.))
            .font_weight(FontWeight::NORMAL)
            .text_color(th.c.ink2)
            .group_hover(group, |s| s.invisible())
            .child(keys)
    });
    div().relative().size(px(20.)).flex_none().children(digit).children(close)
}

/// A strip tab's right-click, the joined tab of a split's too: the tab's menu, at the pointer (sidebar_menus.rs:
/// MenuOf::StripTab).
fn strip_tab_menu(view: gpui::WeakEntity<AppView>, channel: String) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
    move |ev, _, cx| {
        if view.update(cx, |this, cx| this.open_sidebar_menu(crate::shell::sidebar_menus::MenuOf::StripTab(channel.clone()), ui::floating::Anchor::pointer(ev.position), cx)).is_ok() {
            cx.stop_propagation();
        }
    }
}

/// A pane's title's right-click (#753): its menu, at the pointer (sidebar_menus.rs: MenuOf::PaneTitle).
fn title_menu(view: gpui::WeakEntity<AppView>, leaf: String) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
    move |ev, _, cx| {
        if view.update(cx, |this, cx| this.open_sidebar_menu(crate::shell::sidebar_menus::MenuOf::PaneTitle(leaf.clone()), ui::floating::Anchor::pointer(ev.position), cx)).is_ok() {
            cx.stop_propagation();
        }
    }
}

/// TitleCorner's end (#834): the title line's, at the window's top right: Restart to update, when there is one. It keeps
/// its own room from the window's edge, so the bar that holds it drops its own: the strip, and while the tabs are hidden
/// the bar at the window's top right, a pane's or the Friends view's.
pub(super) fn title_end(th: &Theme, cx: &mut Context<AppView>) -> Div {
    div().h_full().flex_none().flex().items_center().gap(px(6.)).pr(px(10.)).children(update_button(th, cx))
}

/// title_end's width: its own room, and Restart to update before it when there is one (update_button's padding, icon and
/// gap, and its words).
pub(super) fn title_end_width(window: &Window) -> f32 {
    10. + crate::updates::offer().map_or(0., |offer| 12. + 13. + 6. + word_width(&update_words(&offer.how), FontWeight::MEDIUM, window) + 12.)
}

/// What Restart to update says.
fn update_words(how: &crate::updates::How) -> String {
    match how {
        crate::updates::How::Download => t("shell_update_download"),
        crate::updates::How::Restart if crate::updates::restarting() => t("shell_update_restarting"),
        crate::updates::How::Restart => t("shell_update_restart"),
    }
}

/// A newer version downloaded and verified (updates.rs, UpdateOffer): the title line's end offers to restart into it,
/// or to download it where the app can't put it in place itself. Restarting… while the app closes.
fn update_button(th: &Theme, cx: &mut Context<AppView>) -> Option<AnyElement> {
    let offer = crate::updates::offer()?;
    let restarting = crate::updates::restarting();
    let version = offer.version.clone();
    let (icon, title) = match offer.how {
        crate::updates::How::Download => ("download", tv("shell_update_download_title", &[("version", version.into())])),
        crate::updates::How::Restart => ("rotate-cw", tv("shell_update_ready_title", &[("version", version.into())])),
    };
    Some(
        div()
            .id("update")
            .flex_none()
            .h(px(28.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded_full()
            .bg(th.c.accent)
            .text_color(th.c.on_accent)
            .shadow(th.shadow.raised.clone())
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .when(restarting, |d| d.opacity(0.6))
            .when(!restarting, |d| d.cursor_pointer().on_click(cx.listener(|_, _, _, cx| crate::updates::take(cx))))
            .tooltip(ui::tooltip::tip(title, None))
            .child(ui::lucide(icon, 13., th.c.on_accent))
            .child(update_words(&offer.how))
            // A button with the app's default ring, disabled while the app restarts.
            .focus_stop(px(14.), None)
            .skip(restarting)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{EmptyPaneTab, empty_pane_tab, pair_title};
    use crate::i18n::t;
    use crate::shell::pane::{PaneNode, Tab, find_leaf, make_leaf, make_split, strip_halves};
    use crate::store::state::State;

    fn tab(id: &str) -> Tab {
        Tab { channel_id: id.into(), channel_name: id.into(), channel_type: "text".into(), space_id: "s".into(), kind: None }
    }

    // TabBar.svelte ({#if !activeTabId && !friendsActive}): after the focused pane's tabs, a pane with no chat open has
    // a tab that says so: in a split, the joined tab, the pane's half marked and empty; alone and without tabs, New tab.
    // The strip drew neither, so a split's new pane, and a pane whose tabs were all closed, had no tab.
    #[test]
    fn a_focused_pane_without_a_chat_has_its_tab_after_its_own() {
        // A pane with two rooms, split by its More menu: the new pane, empty, has the focus.
        let rooms = make_leaf(vec![tab("a"), tab("b")], Some("a".into()));
        let fresh = make_leaf(vec![], None);
        let (left, right) = (rooms.id.clone(), fresh.id.clone());
        let split = make_split(PaneNode::Leaf(rooms), PaneNode::Leaf(fresh), "h", 0.5);
        let halves = strip_halves(&split, &right);
        assert_eq!(empty_pane_tab(find_leaf(&split, &right), &halves, false), Some(EmptyPaneTab::Pair));
        assert!(!halves[0].focused && halves[1].focused && halves[1].tab.is_none());
        // The left pane focused, the joined tab stands in its active tab's place, and nothing comes after.
        assert_eq!(empty_pane_tab(find_leaf(&split, &left), &strip_halves(&split, &left), false), None);
        // The Friends view has its own tab alone.
        assert_eq!(empty_pane_tab(find_leaf(&split, &right), &halves, true), None);
        // A lone pane whose tabs were all closed: New tab.
        let lone = PaneNode::Leaf(make_leaf(vec![], None));
        assert_eq!(empty_pane_tab(find_leaf(&lone, lone.id()), &strip_halves(&lone, lone.id()), false), Some(EmptyPaneTab::New));
        assert_eq!(empty_pane_tab(find_leaf(&lone, lone.id()), &[], true), None);
        // A lone pane with tabs, none of them open, has none (tabs.length === 0).
        let idle = PaneNode::Leaf(make_leaf(vec![tab("a")], None));
        assert_eq!(empty_pane_tab(find_leaf(&idle, idle.id()), &[], false), None);

        // Drawn after the pane's tabs, as the source's: the joined tab 340 wide, its halves' chats its tooltip; New tab 144
        // wide with the search icon in the ink, each 2 px more round its border outside it (#800); neither with a Close,
        // a menu or a press of its own. The focused empty half's icon takes the half's ink.
        let src = include_str!("panes.rs").replace("\r\n", "\n");
        let code = &src[..src.find("mod tests {").unwrap()];
        let strip = &code[code.find("fn title_strip(").unwrap()..code.find("fn strip_tab(").unwrap()];
        let (tabs, empty, after) = (strip.find("self.paired_tab(tab, &halves").unwrap(), strip.find("match empty {").unwrap(), strip.find("// The after-last-tab drop indicator").unwrap());
        assert!(tabs < empty && empty < after);
        let drawn = &strip[empty..after];
        assert!(drawn.contains(".w(px(342.)).min_w(px(202.)).gap(px(0.)).px(px(4.)).tooltip(ui::tooltip::tip(tip, None));"));
        assert!(drawn.contains("let tip = pair_title(&halves, &st);"));
        assert!(drawn.contains("bar = bar.child(self.pair_halves(d, &halves, &st, &th, cx));"));
        assert!(drawn.contains(".w(px(146.))\n                        .px(px(10.))"));
        assert!(drawn.contains("ui::lucide(\"search\", 14., th.c.ink)") && drawn.contains("t(\"shell_new_tab\")"));
        for handler in ["on_click", "on_mouse", "close"] {
            assert!(!drawn.contains(handler), "{handler}");
        }
        assert!(code.contains("ui::lit_lucide(\"search\", 14., if half.focused { th.c.ink } else { th.c.ink2 }, hover_ink)"));
    }

    // TabBar.svelte's joined tab (#300): its title is its halves' chats joined by « · », in the tree's order, the same
    // whether the focused pane shows a chat (paired_tab) or none (the empty pane's joined tab), and both draw it as
    // their tooltip.
    #[test]
    fn the_joined_tab_has_its_halves_chats_as_its_tooltip() {
        let left = make_leaf(vec![tab("general"), tab("news")], Some("news".into()));
        let right = make_leaf(vec![tab("random")], Some("random".into()));
        let fresh = make_leaf(vec![], None);
        let (left_id, fresh_id) = (left.id.clone(), fresh.id.clone());
        let split = make_split(make_split(PaneNode::Leaf(left), PaneNode::Leaf(right), "h", 0.5), PaneNode::Leaf(fresh), "v", 0.5);
        let st = State::default();
        let three = format!("news · random · {}", t("shell_new_tab"));
        assert_eq!(pair_title(&strip_halves(&split, &left_id), &st), three);
        assert_eq!(pair_title(&strip_halves(&split, &fresh_id), &st), three);
        let src = include_str!("panes.rs").replace("\r\n", "\n");
        let code = &src[..src.find("mod tests {").unwrap()];
        let paired = &code[code.find("fn paired_tab(").unwrap()..code.find("fn pair_halves(").unwrap()];
        assert!(paired.contains(".tooltip(ui::tooltip::tip(pair_title(halves, st), None))"));
        assert!(code.contains("let tip = pair_title(&halves, &st);"));
    }

    // TabBar's closeSlot (#420): on macOS a tab's ⌘ digit stands where its Close button is, the open tab's too, and gives
    // the place back to Close while the tab is pointed at; the joined tab shows its digit after its halves. Elsewhere the
    // slot is Close alone, shown on the open tab.
    #[test]
    fn macos_tabs_show_their_digit_where_close_is_until_pointed_at() {
        let src = include_str!("panes.rs").replace("\r\n", "\n");
        let code = &src[..src.find("mod tests {").unwrap()];
        let tab = &code[code.find("fn strip_tab(").unwrap()..code.find("fn paired_tab(").unwrap()];
        assert!(tab.contains(".when(!is_active || keys.is_some(), |d| d.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.)).focus(|s| s.opacity(1.)))"));
        assert!(tab.contains(".child(close_slot(Some(close.into_any_element()), keys, group, th))"));
        let slot = &code[code.find("fn close_slot(").unwrap()..code.find("fn strip_tab_menu(").unwrap()];
        assert!(slot.contains(".text_size(px(11.))") && slot.contains(".text_color(th.c.ink2)") && slot.contains(".group_hover(group, |s| s.invisible())"));
        assert!(slot.contains("div().relative().size(px(20.)).flex_none().children(digit).children(close)"));
        let paired = &code[code.find("fn paired_tab(").unwrap()..code.find("fn pair_halves(").unwrap()];
        assert!(paired.contains(".group(group.clone())"));
        assert!(paired.contains(".when_some(keys, |d, keys| d.child(close_slot(None, Some(keys), group, th).ml(px(2.))))"));
    }

    // #338's step 2 (#267): the strip is one tab stop, as a tab list is (TabBar's tabindex): the open tab, else the first
    // (the open one a split's, whose halves are buttons, or none open), and none while Friends shows, its own tab the
    // stop; Tab passes the others by, and a press still gives them the focus. A tab's Close is a stop of its own, unseen
    // until it's pointed at or focused, and its right-click is its menu, the menu key's too. The pane's More opens its
    // menu at Enter and Space as at a press.
    #[test]
    fn the_strip_is_one_tab_stop_and_its_close_buttons_are_stops() {
        let src = include_str!("panes.rs").replace("\r\n", "\n");
        let code = &src[..src.find("mod tests {").unwrap()];
        assert!(code.contains("let no_stop = !self.show_friends && !leaf.tabs.iter().any(|t| Some(&t.channel_id) == leaf.active_channel_id.as_ref() && !paired);"));
        assert!(code.contains("self.strip_tab(tab, is_active, marks, keys, &st, &th, cx).tab_stop(is_active || (no_stop && i == 0)).into_any_element()"));
        let tab = &code[code.find("fn strip_tab(").unwrap()..code.find("fn paired_tab(").unwrap()];
        assert!(tab.contains(".child(close_slot(Some(close.into_any_element()), keys, group, th))\n            .focus_stop(px(if is_active && !marks.join { 11. } else { 10. }), None)\n            .ring_inside(px(edge))\n            .menu(strip_tab_menu("));
        assert!(!tab.contains("MouseButton::Right"));
        assert!(code.contains("if ev.is_keyboard() {\n                        this.toggle_pane_menu(&keyed_leaf, keyed_at.get(), cx);"));
    }
}
