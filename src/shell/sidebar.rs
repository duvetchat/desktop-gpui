//! SpaceNav.svelte: the sidebar. Its share of the title line (the logo, the All · Chats · Spaces switch, Hide sidebar);
//! New group, and the search field that opens the quick switcher; Chats (Friends, Call history, then the chats);
//! Spaces, each a tree of its rooms under its row (pinned ones first, then those with news, then the quiet ones under
//! their own row); and at its foot the playback bar, the call panel and the profile row.
use gpui::{
    AnyElement, ClickEvent, Context, MouseButton, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Transformation, div, prelude::*, px, relative, svg,
};

use crate::assets::icon;
use crate::common::avatar_url;
use crate::i18n::{t, tv};
use crate::model::{Conversation, GatewayRoom, ROOM_CATEGORY, ROOM_TEXT, ROOM_VOICE, Space};
use crate::permissions::{flag, has_permission, shown_rooms};
use crate::shell::prefs::{Filter, LATEST_CHATS, SpaceRow, chip_count, group_spaces, keep_selected_news, monogram, space_list_rows};
use crate::shell::AppView;
use crate::shell::pane::{OpenHow, open_how};
use crate::store::state::State;
use crate::theme::{Theme, faces, radius, theme};
use crate::ui::{self, LitHover, Size, avatar::avatar, focus::FocusStop, svg_image::svg_icon};

/// A count badge (countBadgeClass): 18 px round, bold figures.
pub fn chip(text: String, bg: gpui::Hsla, ink: gpui::Hsla) -> Div {
    div().h(px(18.)).min_w(px(18.)).px(px(6.)).flex().flex_none().items_center().justify_center().rounded_full().bg(bg).text_color(ink).text_size(px(10.5)).font_weight(FontWeight::BOLD).child(text)
}

pub fn chevron(open: bool, th: &Theme) -> impl IntoElement {
    chevron_in(open, th.c.ink2)
}

/// The chevron in `color`: a lit heading's.
pub fn chevron_in(open: bool, color: gpui::Hsla) -> impl IntoElement {
    svg().path(icon("chevron-down")).size(px(12.)).flex_none().text_color(color).with_transformation(Transformation::rotate(gpui::radians(if open { 0. } else { -std::f32::consts::FRAC_PI_2 })))
}

/// SpaceIcon: the picture, or the name's first letter in the serif on the secondary fill; a rounded square.
pub fn space_icon(src: Option<String>, name: &str, size: f32, th: &Theme) -> AnyElement {
    let mut d = div()
        .relative()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded(px((size * 0.27).round()))
        .bg(th.c.secondary_fill)
        .text_color(th.c.ink)
        .font_family(faces::SERIF)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px((size * 0.46).round()))
        .line_height(relative(1.));
    // The monogram shows while the picture loads or when it fails, never under it: under a parent's opacity GPUI dims
    // each layer on its own, and what's beneath shows through.
    match src {
        Some(src) => {
            let (loading, failed) = (monogram(name), monogram(name));
            d = d.child(
                crate::ui::picture::picture(src, size, size, gpui::ObjectFit::Cover)
                    .size(px(size))
                    .with_loading(move || div().size_full().flex().items_center().justify_center().child(loading.clone()).into_any_element())
                    .with_fallback(move || div().size_full().flex().items_center().justify_center().child(failed.clone()).into_any_element()),
            );
        }
        None => d = d.child(monogram(name)),
    }
    d.into_any_element()
}

/// Avatar (ui/Avatar.svelte): the picture with the presence dot every avatar of its size has (PRESENCE_DOTS, #773) at
/// its lower right, ringed in `ring_color` and drawn by status_dot, as every status dot is, offline's hollow ring too.
/// Every presence stands its ring and 1 px more past the avatar's corner (3 px, as every avatar drawn here has a 2 px
/// ring), so its colour reaches 1 px past the avatar's edge.
pub fn with_presence(inner: AnyElement, size: f32, status: Option<u8>, mobile_only: bool, ring_color: gpui::Hsla, th: &Theme) -> AnyElement {
    let mut d = div().relative().size(px(size)).flex_none().child(inner);
    if let Some(st) = status {
        let ring = presence_dot(Dot::Avatar(size)).1;
        let presence = status_dot(st, mobile_only, Dot::Avatar(size), ring_color, th);
        d = d.child(presence.absolute().right(px(-1. - ring)).bottom(px(-1. - ring)));
    }
    d.into_any_element()
}

/// Where a status dot stands, which gives it its size (StatusDot's `avatar` and `alone`): on an avatar of its size, or
/// alone, with no ring, beside a status's name in a line (a DM's header) or in the status menu, or as a choice in a
/// profile's status pill (desktop#844).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dot {
    Avatar(f32),
    Line,
    Menu,
    Pick,
}

/// PRESENCE_DOTS (ui/recipes.ts): a presence dot's size by the size of the avatar it sits on, for every avatar the app
/// draws one on (#773): the avatar, the dot's width with its ring, and the ring, inside that width in the colour of
/// what's behind the avatar. Every dot on an avatar (with_presence, status_dot) takes its size from here, so avatars of
/// one size have the same dot wherever they are.
pub const PRESENCE_DOTS: [(f32, f32, f32); 7] = [
    // The Now section's online friends: 12 px, 8 of them colour.
    (26., 12., 2.),
    // The chats list, as the members list beside it: 14 px, 10 of colour.
    (32., 14., 2.),
    // The members list: 14 px, 10 of colour.
    (35., 14., 2.),
    // The profile row: 16 px, 12 of colour.
    (36., 16., 2.),
    // The Friends page: 13 px, 9 of colour.
    (40., 13., 2.),
    // A profile's card in Settings: 27 px, its ring 4 as the ring round that avatar, 19 of colour.
    (80., 27., 4.),
    // A profile's popover (desktop#844): 34 px, its ring 4, 26 of colour, the frames'.
    (100., 34., 4.),
];

/// A status dot's width, its ring included, and its ring: an avatar's from PRESENCE_DOTS; alone (PRESENCE_DOTS_ALONE),
/// with no ring, 8 px in a line, 14 px in the status menu, the members list's dot's width, and 27 px in a profile's
/// status pill, the frames'.
pub fn presence_dot(dot: Dot) -> (f32, f32) {
    match dot {
        Dot::Line => (8., 0.),
        Dot::Menu => (14., 0.),
        Dot::Pick => (27., 0.),
        // shortcut: an avatar size the table lacks gets the chats list's dot; give it its row when an avatar of a new
        // size gets a presence.
        Dot::Avatar(avatar) => PRESENCE_DOTS.iter().find(|&&(size, ..)| size == avatar).map_or((12., 2.), |&(_, width, ring)| (width, ring)),
    }
}

/// Offline's dot is hollow (PRESENCE_HOLLOW, PRESENCE_HOLLOW_ALONE, #773): a line of the second ink inside the dot's own
/// ring, round a hole of what's behind it, a quarter of the dot's colour across, rounded.
pub fn hollow_line(dot: Dot) -> f32 {
    let (width, ring) = presence_dot(dot);
    ((width - 2. * ring) / 4.).round()
}

/// StatusDot.svelte: the status as a dot, or, for someone only on their phone, the phone (2:3, its screen in the
/// status's colour). On an avatar (`Dot::Avatar`, its size) it has the size and the ring every avatar of that size
/// gives it (PRESENCE_DOTS), the ring inside its width in `ring` (what's behind it); alone, beside a status's name, it
/// has no ring, and the size of where it stands (PRESENCE_DOTS_ALONE). The phone is as wide as the dot, in the same
/// ring. Do not disturb puts a bar across the dot, or across the phone's screen, in `ring`, so shape still tells it from
/// online, away is a moon (moon, desktop#775), and offline is hollow (hollow_line): a line of the second ink round a hole
/// of `ring`. A status is online (1), do not disturb (2), away (3), or else offline, as an invisible user's own choice
/// (4) shows too (userStatusToString).
pub fn status_dot(status: u8, mobile_only: bool, dot: Dot, ring: gpui::Hsla, th: &Theme) -> Div {
    let fill = match status {
        1 => th.c.alive,
        2 => th.c.danger,
        3 => th.c.warn,
        _ => th.c.ink2,
    };
    let offline = !matches!(status, 1..=3);
    let (width, border) = presence_dot(dot);
    if mobile_only {
        return div().w(px(width)).h(px(width * 1.5)).rounded(px(width * 0.3)).border(px(border)).border_color(ring).bg(ring).child(
            div().size_full().rounded(px(width * 0.25)).bg(fill).px(relative(0.18)).pt(relative(0.2)).pb(relative(0.45)).child(
                div().size_full().rounded(px(1.)).bg(ring).flex().items_center().justify_center().when(status == 2, |d| d.child(div().h(px(2.)).w(relative(0.625)).bg(fill))),
            ),
        );
    }
    let colour = div().size_full().rounded_full();
    let colour = if offline {
        // Hollow: a line of the second ink, inside the ring, round a hole of what's behind the dot.
        colour.border(px(hollow_line(dot))).border_color(th.c.ink2).bg(ring)
    } else if status == 3 {
        // Away's moon: the status's colour less a circle of what's behind the dot, a path, as GPUI clips only to boxes.
        colour.child(gpui::canvas(|_, _, _| {}, move |at, _, window, _| {
            if let Some(path) = moon(at) {
                window.paint_path(path, fill);
            }
        }).size_full())
    } else {
        colour.bg(fill).flex().items_center().justify_center().when(status == 2, |d| d.child(div().h(px(2.)).w(relative(0.52)).flex_none().rounded(px(1.)).bg(ring)))
    };
    // The ring as padding round the colour, so none of the colour shows round the ring's edge (bg-clip-padding).
    div().size(px(width)).flex_none().rounded_full().p(px(border)).when(border > 0., |d| d.bg(ring)).child(colour)
}

/// Away's moon in a dot's box `at` (desktop#775): the dot's circle less the same circle moved right by 44% of its width,
/// as the status pill's frame cuts it. From where the two circles cross above, round the dot's left the long way to
/// where they cross below, and back up the other circle's left.
fn moon(at: gpui::Bounds<gpui::Pixels>) -> Option<gpui::Path<gpui::Pixels>> {
    let r = f32::from(at.size.width).min(f32::from(at.size.height)) / 2.;
    let (x, y) = (f32::from(at.origin.x) + r, f32::from(at.origin.y) + r);
    let (tip_x, tip_y) = moon_tips(r);
    let (above, below) = (gpui::point(px(x + tip_x), px(y - tip_y)), gpui::point(px(x + tip_x), px(y + tip_y)));
    let radii = gpui::point(px(r), px(r));
    let mut path = gpui::PathBuilder::fill();
    path.move_to(above);
    path.arc_to(radii, px(0.), true, false, below);
    path.arc_to(radii, px(0.), false, true, above);
    path.close();
    path.build().ok()
}

/// Where Away's two circles of radius `r` cross, from the dot's centre: halfway along the cut (44% of the dot's width)
/// to the right, and above and below by what's left of the radius.
fn moon_tips(r: f32) -> (f32, f32) {
    let x = 0.44 * r;
    (x, (r * r - x * x).sqrt())
}

pub(super) fn section_head(title: String, th: &Theme) -> Div {
    div().h(px(30.)).flex().items_end().px(px(10.)).pb(px(2.)).text_color(th.c.ink2).text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).child(title)
}

/// spaceNews: mentions, whether a text room is unread, how many are in its voice rooms. A quiet room's marks don't
/// count (the shown sets of lib/notification-marks.ts).
pub struct News {
    pub mentions: u64,
    pub unread: bool,
    pub in_voice: usize,
}

pub fn space_news(space: &Space, st: &State, quiet: &dyn Fn(&str) -> bool) -> News {
    let mut n = News { mentions: 0, unread: false, in_voice: 0 };
    for r in shown_rooms(space) {
        if r.kind == ROOM_TEXT {
            if quiet(&r.id) {
                continue;
            }
            let m = st.mention_counts.get(&r.id).copied().unwrap_or(0);
            n.mentions += m;
            if st.unread_rooms.contains(&r.id) || m > 0 {
                n.unread = true;
            }
        } else if r.kind == ROOM_VOICE {
            n.in_voice += space.voice_states.iter().filter(|v| v.room_id == r.id).count();
        }
    }
    n
}

/// firstTextRoom (lib/nav.ts): a Space's first text room in its column's order (roomColumn: the top level by position,
/// then each category's rooms), which opening the Space lands on.
pub fn first_text_room(space: &Space) -> Option<String> {
    let rooms = shown_rooms(space);
    let mut top: Vec<&GatewayRoom> = rooms.iter().filter(|r| r.kind != ROOM_CATEGORY && r.parent_id.is_none()).copied().collect();
    top.sort_by_key(|r| r.position);
    let mut cats: Vec<&GatewayRoom> = rooms.iter().filter(|r| r.kind == ROOM_CATEGORY).copied().collect();
    cats.sort_by_key(|r| r.position);
    let mut order = top;
    for c in cats {
        let mut inside: Vec<&GatewayRoom> = rooms.iter().filter(|r| r.kind != ROOM_CATEGORY && r.parent_id.as_deref() == Some(c.id.as_str())).copied().collect();
        inside.sort_by_key(|r| r.position);
        order.extend(inside);
    }
    order.into_iter().find(|r| r.kind == ROOM_TEXT).map(|r| r.id.clone())
}

/// The width the title line leaves the switch's picked option's word, in a sidebar `width` wide: the line less its 8 px
/// of padding and its two 1 px gaps, the logo's corner (18 px of margin and the 22 px logo), Create and Hide sidebar
/// (30 px each) and the 4 px gaps beside the switch, and in the switch its 2 px of padding and gaps, the other two
/// options (30 px each) and the picked one's padding, icon and gap (8 + 15 + 6 + 10). The room that drags the window
/// gives up all of its width first, and nothing else in the line changes with the sidebar's width, so this is the room
/// the layout gives the word: 63 px at the default 288, as the source measures it (#791).
pub fn switch_words_room(width: f32) -> f32 {
    let line = 8. + (18. + 22.) + 2. * 1.;
    let beside = 30. + 4. + 4. + 30.;
    let switch = 2. * 2. + 2. * 2. + 2. * 30. + (8. + 15. + 6. + 10.);
    width - line - beside - switch
}

/// wordsFit (recipes.ts): whether words `words` wide keep all of their width in a box `room` wide. Under a thousandth is
/// rounding, not a cut.
pub fn words_fit(words: f32, room: f32) -> bool {
    words - room < 0.001
}

/// The width of a button's words in 12.5 px Inter of this weight (the switch's are semibold, Restart to update's medium),
/// as the text system lays them out.
pub(super) fn word_width(word: &str, weight: FontWeight, window: &gpui::Window) -> f32 {
    let font = gpui::Font { weight, ..gpui::font(faces::SANS) };
    let run = gpui::TextRun { len: word.len(), font, color: gpui::black(), background_color: None, underline: None, strikethrough: None };
    f32::from(window.text_system().shape_line(SharedString::from(word.to_string()), px(12.5), &[run], None).width)
}

/// Kbd: a key, small, on the key fill. Its edge is a 1 px bottom border, and 1 px of padding over the text keeps the
/// text centred in the 18 px (#800).
pub fn kbd(text: &str, th: &Theme) -> Div {
    div().h(px(18.)).flex_none().flex().items_center().px(px(5.)).pt(px(1.)).rounded(px(5.)).border_b_1().border_color(th.c.line).bg(th.c.kbd).text_color(th.c.ink2).text_size(px(10.5)).font_weight(FontWeight::MEDIUM).child(text.to_string())
}

/// GroupMark: a group's mark, the users-round icon on the secondary fill, round.
pub fn group_mark(size: f32, th: &Theme) -> AnyElement {
    div().size(px(size)).flex_none().flex().items_center().justify_center().rounded_full().bg(th.c.secondary_fill).child(ui::lucide("users-round", (size * 0.5).round(), th.c.accent_text)).into_any_element()
}

/// conversationTitle (lib/pane.ts): a group's name, else the other member's alias or username.
pub fn conversation_title(conv: &Conversation, me: Option<&str>) -> String {
    if conv.kind == 2 {
        return conv.name.clone().unwrap_or_else(|| t("shell_chat_group_untitled"));
    }
    let other = conv.members.iter().find(|m| Some(m.user_id.as_str()) != me);
    other
        .and_then(|o| o.user.alias.clone().or_else(|| Some(o.user.username.clone()).filter(|u| !u.is_empty())))
        .unwrap_or_else(|| t("shell_chat_dm_untitled"))
}

impl AppView {
    pub(super) fn sidebar(&mut self, note_bar: Option<AnyElement>, window: &gpui::Window, cx: &mut Context<Self>) -> Div {
        let th = theme(cx).clone();
        let st = crate::store::store(cx).read(cx).state.clone();
        let filter = self.sidebar_prefs.filter;
        let ink = th.c.ink;
        let header = div()
            .h(px(52.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(1.))
            .pr(px(8.))
            .child(div().ml(px(18.)).flex_none().child(svg_icon(&crate::shell::logo_svg(th.mode), 22.).size(px(22.))))
            .child(div().h_full().flex_1())
            // Create (#771), the All · Chats · Spaces switch, then Hide sidebar. Their room can shrink, and the
            // switch's picked option shows its word only where the line leaves room for all of it (#791).
            .child(
                div()
                    .min_w_0()
                    .flex_shrink()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    // A chooser of what to make (create_chooser.rs), in place of the New group button that took a row of
                    // its own over the search field.
                    .child(
                        ui::icon_button("create", "square-pen", Size::Md, false, false, cx.listener(|this, _, window, cx| this.open_create(false, window, cx)), cx)
                            .tooltip(ui::tooltip::tip(t("shell_create"), Some(&crate::shell::shell_keys(crate::shell::ShellKey::Create)))),
                    )
                    .child(self.filter_switch(&st, window, cx))
                    .child(ui::icon_button("hide-sidebar", "panel-left", Size::Md, false, false, cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)), cx)),
            );
        // The search field, which opens the quick switcher, right under the title line: Create took the New group button
        // that stood over it to the title line (#771). Its hairline is a border inside its box, its fill within it and its
        // padding 0.5 px less (#800).
        let search = div().flex_none().flex().flex_col().gap(px(8.)).px(px(10.)).pb(px(8.)).child(
            div()
                .id("switcher")
                .h(px(32.))
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .pl(px(9.5))
                .pr(px(5.5))
                .rounded(px(10.))
                .border(px(0.5))
                .border_color(th.c.sb_edge)
                .relative()
                .child(ui::padding_fill(th.c.sb_field, px(9.5)))
                .text_color(th.c.ink2)
                .text_size(px(13.))
                .cursor_pointer()
                .lit_hover(move |s| s.text_color(ink))
                .on_click(cx.listener(|this, _, window, cx| this.open_switcher(OpenHow::Here, window, cx)))
                .child(ui::lit_lucide("search", 15., th.c.ink2, ink))
                .child(div().min_w_0().flex_1().truncate().child(t("shell_search_or_jump")))
                .child(kbd(&crate::shell::shell_keys(crate::shell::ShellKey::Switcher), &th))
                .focus_stop(px(10.), None)
                .ring_inside(px(0.5)),
        );
        let mut rows = div().flex().flex_col().gap(px(8.)).px(px(8.)).pb(px(12.));
        // With the open chats set to a vertical list, the focused pane's lead the rows, whatever the filter (#341).
        rows = rows.children(self.open_chats_section(&st, cx));
        for part in rows_of(filter) {
            rows = rows.child(match part {
                Rows::Chats => self.chats_section(&st, filter, cx).into_any_element(),
                Rows::Spaces => self.spaces_section(&st, cx).into_any_element(),
            });
        }
        // The foot: the playback bar, the call panel while in voice, and the profile row, the last, level with the message
        // box across the column's edge: the same room under each (under the field, the strip that says who's typing,
        // #769), and the same 48 px. The line over it is its top border, pulled 1 px up over the rows (-mt-px) so the
        // block keeps its room (#800).
        let foot = div()
            .mt(px(-1.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(px(10.))
            .pt(px(8.))
            .pb(px(crate::chat::view::TYPING_STRIP))
            .border_t_1()
            .border_color(th.c.sb_edge)
            .children(note_bar)
            .children(self.voice_panel(&st, cx))
            .child(self.profile_row(&st, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .min_w_0()
            .bg(th.c.sb_bg)
            .text_color(th.c.ink)
            .font_family(faces::SANS)
            .child(header)
            .child(search)
            .child(div().id("sidebar-rows").min_h_0().flex_1().overflow_y_scroll().child(rows))
            .children(self.now_section(&st, cx))
            .child(foot)
    }

    fn chats_section(&mut self, st: &State, filter: Filter, cx: &mut Context<Self>) -> Div {
        let th = theme(cx).clone();
        let friends_active = self.show_friends;
        let requests = st.pending.len() as u64;
        let mut sec = div().flex().flex_col();
        if filter == Filter::All {
            sec = sec.child(section_head(t("shell_chats"), &th));
        }
        let hover = th.c.sb_hover;
        sec = sec.child(
            div()
                .id("friends-row")
                .relative()
                .child(crate::shell::keyboard::jump_spot(|this, _, cx| this.show_friends_view(cx)))
                .h(px(44.))
                .w_full()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(10.))
                .pl(px(8.))
                .pr(px(10.))
                .rounded(px(10.))
                .text_size(px(13.5))
                .font_weight(if requests > 0 { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                .cursor_pointer()
                .when(friends_active, |d| d.bg(th.c.accent_tint))
                .when(!friends_active, |d| d.hover(move |s| s.bg(hover)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.show_friends_view(cx);
                }))
                .child(div().size(px(32.)).flex_none().flex().items_center().justify_center().rounded_full().bg(th.c.secondary_fill).child(ui::lucide("users", 16., th.c.accent_text)))
                .child(div().min_w_0().flex_1().truncate().child(t("shell_friends")))
                .when(requests > 0, |d| d.child(chip(chip_count(requests), th.c.secondary_fill, th.c.ink)))
                .focus_stop(px(10.), None)
                .ring_inside(px(0.))
                // Friends' menu (FriendsMenuItems, #753).
                .menu(crate::shell::friends::friends_menu(cx.entity().downgrade())),
        );
        sec = sec.child(self.call_history_row(cx));
        sec.child(self.dm_list(st, filter == Filter::All, cx))
    }

    /// Call history: the user's calls, in a panel beside the column (side right, align start). A row under Friends, where
    /// the title line had its icon; the Spaces filter leaves it out with the rest of the Chats (rows_of).
    fn call_history_row(&mut self, cx: &mut Context<Self>) -> ui::focus::Stop<gpui::Stateful<Div>> {
        let th = theme(cx).clone();
        let hover = th.c.sb_hover;
        let calls_open = self.calls_popover.is_some();
        let b = self.calls_trigger.clone();
        div()
            .id("call-history-row")
            .relative()
            .child(crate::shell::keyboard::jump_spot(|this, _, cx| this.toggle_calls(cx)))
            .h(px(44.))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .pl(px(8.))
            .pr(px(10.))
            .rounded(px(10.))
            .text_size(px(13.5))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .when(calls_open, |d| d.bg(hover))
            .when(!calls_open, |d| d.hover(move |s| s.bg(hover)))
            // The row's own box from its corner, which the panel opens 8 px beside (sideOffset): left to itself, the
            // canvas would stand after the row's 8 px of padding.
            .child(gpui::canvas(move |at, _, _| b.set(at), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
            .on_click(cx.listener(|this, _, _, cx| this.toggle_calls(cx)))
            .child(div().size(px(32.)).flex_none().flex().items_center().justify_center().rounded(radius::TILE).bg(th.c.secondary_fill).child(ui::lucide("history", 16., th.c.accent_text)))
            .child(div().min_w_0().flex_1().truncate().child(t("shell_call_history")))
            .focus_stop(px(10.), None)
            .ring_inside(px(0.))
    }

    /// DMSidebar: the chats, the pinned first, then the others, the latest first; under All, the six latest.
    fn dm_list(&mut self, st: &State, folded: bool, cx: &mut Context<Self>) -> Div {
        let th = theme(cx).clone();
        let me = st.me().map(str::to_string);
        let pins = self.pins.chats.clone();
        let mut convs: Vec<&Conversation> = st.conversations.iter().collect();
        convs.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        let mut pinned: Vec<&Conversation> = convs.iter().filter(|c| pins.contains(&c.id)).copied().collect();
        pinned.sort_by_key(|c| pins.iter().position(|p| p == &c.id));
        let rest: Vec<&Conversation> = convs.iter().filter(|c| !pins.contains(&c.id)).copied().collect();
        let ordered: Vec<&Conversation> = pinned.into_iter().chain(rest).collect();
        let keep = |i: usize, c: &Conversation| i < LATEST_CHATS || pins.contains(&c.id);
        let more = ordered.iter().enumerate().filter(|(i, c)| !keep(*i, c)).count();
        let mut list = div().flex().flex_col();
        for (i, conv) in ordered.iter().enumerate() {
            if folded && !self.chats_expanded && !keep(i, conv) {
                continue;
            }
            let other = if conv.kind == 1 { conv.members.iter().find(|m| Some(m.user_id.as_str()) != me.as_deref()) } else { None };
            let title = conversation_title(conv, me.as_deref());
            let quiet = crate::shell::conversation_quiet(&st.notification_levels, &conv.id);
            let unread = !quiet && st.unread_conversations.contains(&conv.id);
            let mentions = if quiet { 0 } else { st.mention_counts.get(&conv.id).copied().unwrap_or(0) };
            let active = self.active_channel().as_deref() == Some(conv.id.as_str());
            let status = other.map(|o| st.status_of(&o.user_id));
            let mobile = other.map(|o| st.mobile_only(&o.user_id)).unwrap_or(false);
            let face: AnyElement = match other {
                Some(o) => avatar(SharedString::from(format!("dm-{}", conv.id)), avatar_url(o.user.avatar.as_deref()), &title, 32.),
                None => group_mark(32., &th),
            };
            let id = conv.id.clone();
            let hover = th.c.sb_hover;
            let emoji_names = crate::chat::emoji_data::emoji_names(st);
            let subtitle = if conv.kind == 2 { tv("shell_group_members", &[("count", conv.members.len().into())]) } else { t("shell_chat_kind_dm") };
            // DMSidebar: a conversation drags into a pane, to open there.
            let drag = crate::shell::room_drag::ChatDrag {
                space: String::new(),
                room: conv.id.clone(),
                name: title.clone(),
                category: false,
                reorder: false,
                tab: Some(crate::shell::pane::conversation_tab(conv, me.as_deref())),
                source_leaf: None,
                listed: false,
            };
            list = list.child(
                div()
                    .id(SharedString::from(format!("conv-{}", conv.id)))
                    .relative()
                    .child(crate::shell::keyboard::jump_spot({
                        let id = conv.id.clone();
                        move |this, _, cx| this.open_conversation(&id, OpenHow::Here, cx)
                    }))
                    .on_drag(drag, |d, _, _, cx| {
                        crate::shell::room_drag::started(d);
                        cx.new(|_| crate::shell::room_drag::RoomDragView { name: d.name.clone().into(), category: false })
                    })
                    .h(px(50.))
                    .w_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .pl(px(8.))
                    .pr(px(10.))
                    .rounded(px(12.))
                    .cursor_pointer()
                    .when(active, |d| d.bg(th.c.accent_tint))
                    .when(!active, |d| d.hover(move |s| s.bg(hover)))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        let m = ev.modifiers();
                        this.open_conversation(&id, open_how(false, if cfg!(target_os = "macos") { m.platform } else { m.control }, m.alt), cx);
                    }))
                    .child(with_presence(face, 32., status, mobile, th.c.sb_ring, &th))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                // The name, then a DM's other person's custom status's emoji at its size (#845): a group
                                // names no one.
                                div()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(div().truncate().text_size(px(13.5)).line_height(relative(1.25)).text_color(th.c.ink).font_weight(if unread { FontWeight::BOLD } else { FontWeight::MEDIUM }).child(title))
                                    .children(other.and_then(|o| crate::chat::markdown::status_emoji_after_name(SharedString::from(format!("conv-se-{}", conv.id)), o.user.status_text.as_deref(), o.user.status_emoji.as_deref(), &emoji_names, 13.5))),
                            )
                            // In the call this client is connected to there: "In a call", with its phone.
                            .child(if st.active_call.as_ref().is_some_and(|c| c.state == crate::store::calls::CallState::Connected && c.conversation_id == conv.id) {
                                div().min_w_0().flex().items_center().gap(px(4.)).text_size(px(12.5)).line_height(relative(1.3)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.alive_text).child(ui::lucide("phone-call", 12., th.c.alive_text).flex_none()).child(div().truncate().child(t("shell_in_a_call")))
                            } else if let Some(sentence) = crate::shell::typing::typing_sentence(&crate::shell::typing::typers_at(st, &conv.id, crate::common::now_ms())) {
                                // Who's typing there, in the chosen ink.
                                div().truncate().text_size(px(12.5)).line_height(relative(1.3)).font_weight(FontWeight::MEDIUM).text_color(th.c.chosen_ink).child(sentence)
                            } else if let Some(status) = other.and_then(|o| crate::chat::markdown::custom_status(o.user.status_text.as_deref(), None, &emoji_names, 12.5, if unread { th.c.ink } else { th.c.ink2 }, &th, 0, true)) {
                                // A DM's other person's custom status, in place of saying it's a direct message (desktop#694):
                                // its text, as its emoji is after their name (#845); an emoji alone leaves it to saying so.
                                div().w_full().h(px(16.)).overflow_hidden().line_height(px(16.)).child(status)
                            } else {
                                div().truncate().text_size(px(12.5)).line_height(relative(1.3)).text_color(if unread { th.c.ink } else { th.c.ink2 }).child(subtitle)
                            }),
                    )
                    .when(mentions > 0, |d| d.child(chip(chip_count(mentions), th.c.accent, th.c.on_accent)))
                    .when(mentions == 0 && unread, |d| d.child(div().size(px(8.)).flex_none().rounded_full().bg(th.c.accent)))
                    .focus_stop(px(12.), None)
                    .ring_inside(px(0.))
                    .menu({
                        let id = conv.id.clone();
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_sidebar_menu(crate::shell::sidebar_menus::MenuOf::Conversation(id.clone()), ui::floating::Anchor::pointer(ev.position), cx);
                        })
                    }),
            );
        }
        if st.conversations.is_empty() {
            list = list.child(div().px(px(10.)).py(px(8.)).text_color(th.c.ink2).text_size(px(13.)).child(t("shell_chats_empty")));
        }
        if folded && more > 0 {
            let expanded = self.chats_expanded;
            list = list.child(
                div()
                    .id("more-chats")
                    .relative()
                    .child(crate::shell::keyboard::jump_spot(|this, _, cx| {
                        this.chats_expanded = !this.chats_expanded;
                        cx.notify();
                    }))
                    .h(px(28.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pl(px(17.))
                    .pr(px(10.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(th.c.ink2)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.chats_expanded = !this.chats_expanded;
                        cx.notify();
                    }))
                    .child(ui::lucide(if expanded { "chevron-up" } else { "chevron-down" }, 13., th.c.ink2))
                    .child(if expanded { t("shell_show_fewer") } else { tv("shell_more_chats", &[("count", more.into())]) })
                    .focus_stop(px(8.), None)
                    .ring_inside(px(0.)),
            );
        }
        list
    }

    fn spaces_section(&mut self, st: &State, cx: &mut Context<Self>) -> Div {
        let th = theme(cx).clone();
        let ids: Vec<String> = st.spaces.iter().map(|s| s.id.clone()).collect();
        // A Space's news are its text rooms', unread or mentioned (spaceNews's `unread`): its voice rooms' people aren't.
        let news_now = |id: &str| -> Option<bool> {
            st.space(id).map(|sp| {
                let quiet = |room: &str| crate::shell::room_quiet(&st.notification_levels, &sp.id, sp.default_notifications, room);
                space_news(sp, st, &quiet).unread
            })
        };
        // The selected Space is the sidebar's (sidebarGuild: its Space, else the first).
        let selected = self.sidebar_space.clone().filter(|id| st.space(id).is_some()).or_else(|| st.spaces.first().map(|s| s.id.clone()));
        self.frozen_news = keep_selected_news(self.frozen_news.take(), selected.as_deref(), news_now);
        let frozen = self.frozen_news.clone();
        let groups = group_spaces(&ids, &self.pins.spaces, |id| match &frozen {
            Some((kept, news)) if kept == id => *news,
            _ => news_now(id).unwrap_or(false),
        });
        let open_space = self.selected_space_id();
        let rows = space_list_rows(&groups, self.space_tree.quiet_open, open_space.as_deref());
        let mut list = div().flex().flex_col();
        self.tree_rows.clear();
        for row in rows {
            match row {
                SpaceRow::Space(id) => {
                    if let Some(sp) = st.space(&id) {
                        list = list.child(self.space_row(sp, st, cx));
                    }
                }
                SpaceRow::Quiet(n) => {
                    let open = self.space_tree.quiet_open;
                    let ink = th.c.ink;
                    let stop = self.tree_stop("quiet".into());
                    list = list.child(
                        div()
                            .id("quiet-spaces")
                            .relative()
                            .child(crate::shell::keyboard::jump_spot(move |this, _, cx| {
                                this.space_tree.quiet_open = !open;
                                this.save_tree(cx);
                                cx.notify();
                            }))
                            .h(px(36.))
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .px(px(10.))
                            .rounded(px(10.))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.c.ink2)
                            .cursor_pointer()
                            .lit_hover(move |s| s.text_color(ink))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tree_focus = Some("quiet".into());
                                this.space_tree.quiet_open = !open;
                                this.save_tree(cx);
                                cx.notify();
                            }))
                            .child(div().truncate().child(tv("shell_quiet_spaces", &[("count", n.into())])))
                            .child(ui::lit_part(chevron(open, &th), chevron_in(open, ink)))
                            .focus_stop(px(10.), None)
                            .ring_inside(px(0.))
                            .tab_stop(stop),
                    );
                }
            }
        }
        if st.spaces.is_empty() {
            let hover = th.c.sb_hover;
            list = list.child(
                div()
                    .id("join-space")
                    .h(px(44.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(8.))
                    .rounded(px(10.))
                    .text_size(px(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(th.c.ink2)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(cx.listener(|this, _, window, cx| this.open_add_space(window, cx)))
                    .child(div().size(px(32.)).flex().items_center().justify_center().rounded(radius::TILE).border_1().border_dashed().border_color(th.c.line).child(ui::lucide("plus", 16., th.c.ink2)))
                    .child(t("shell_join_or_create_space"))
                    .focus_stop(px(10.), None)
                    .ring_inside(px(0.)),
            );
        }
        // The tree's stop on a row that's gone (folded away, left): the first row drawn takes it, from the next frame.
        let focus = tree_focus_on(self.tree_focus.as_deref(), &self.tree_rows);
        if focus != self.tree_focus {
            self.tree_focus = focus;
            let view = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = view.update(cx, |_, cx| cx.notify());
            });
        }
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(30.))
                    .flex()
                    .items_end()
                    .justify_between()
                    .pr(px(4.))
                    .pb(px(2.))
                    .pl(px(10.))
                    .child(div().text_color(th.c.ink2).text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).child(t("shell_spaces")))
                    // Collapse all, at rest as the Spaces' arrows are, each of which stands under it: its middle 44 px
                    // from the end. Then Join or create, which opens Add a Space (add_space.rs).
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(1.))
                            .mb(px(-4.))
                            .child(ui::icon_button("collapse-all", "chevrons-down-up", Size::Sm, false, false, cx.listener(|this, _, _, cx| this.collapse_everything(cx)), cx).tooltip(ui::tooltip::tip(t("shell_collapse_all"), None)))
                            .child(
                                ui::icon_button("join-or-create", "plus", Size::Sm, false, false, cx.listener(|this, _, window, cx| this.open_add_space(window, cx)), cx)
                                    .tooltip(ui::tooltip::tip(t("shell_join_or_create_space"), None)),
                            ),
                    ),
            )
            .child(list)
    }

    fn space_row(&mut self, sp: &Space, st: &State, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let quiet = |room: &str| crate::shell::room_quiet(&st.notification_levels, &sp.id, sp.default_notifications, room);
        let news = space_news(sp, st, &quiet);
        let open = self.space_tree.is_space_open(&sp.id);
        let pinned = self.pins.spaces.contains(&sp.id);
        let id = sp.id.clone();
        let hover = th.c.sb_hover;
        let group = SharedString::from(format!("space-row-{}", sp.id));
        let menu_open = matches!(self.sidebar_menu.as_ref().map(|m| &m.of), Some(crate::shell::sidebar_menus::MenuOf::Space(s)) if *s == sp.id);
        let (rid, mid) = (sp.id.clone(), sp.id.clone());
        // The … button, where it's drawn: its menu opens under it.
        let button = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::default()));
        let noted = button.clone();
        let key = format!("space:{}", sp.id);
        let stop = self.tree_stop(key.clone());
        let row = div()
            .id(SharedString::from(format!("space-{}", sp.id)))
            .group(group.clone())
            .relative()
            .child(crate::shell::keyboard::jump_spot({
                let id = sp.id.clone();
                move |this, _, cx| this.toggle_space(&id, cx)
            }))
            .h(px(36.))
            .w_full()
            .flex()
            .items_center()
            .gap(px(7.))
            .pl(px(6.))
            // The arrow's middle 44 px from the end, under Collapse all: 38 and its 12 px.
            .pr(px(38.))
            .rounded(px(10.))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            // The row itself is the fold's button; a double click also takes the user to the Space (openSpaceHere).
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                this.tree_focus = Some(key.clone());
                this.toggle_space(&id, cx);
                if ev.click_count() >= 2 {
                    this.open_space_here(&id, cx);
                }
            }))
            .child(space_icon(sp.icon.as_deref().and_then(|i| avatar_url(Some(i))), &sp.name, 22., &th))
            .child(div().min_w_0().flex_1().truncate().text_size(px(13.5)).line_height(relative(1.2)).font_weight(if news.unread { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM }).text_color(th.c.ink).child(sp.name.clone()))
            .when(pinned, |d| d.child(ui::lucide("pin", 11., th.c.ink2)))
            .when(news.in_voice > 0, |d| d.child(div().flex().flex_none().items_center().gap(px(4.)).text_size(px(11.5)).text_color(th.c.ink2).child(div().size(px(7.)).rounded_full().bg(th.c.alive)).child(news.in_voice.to_string())))
            // Folded, the Space says what its rooms have: open, the rooms say it themselves.
            .when(news.mentions > 0 && !open, |d| d.child(chip(chip_count(news.mentions), th.c.accent, th.c.on_accent)))
            .when(news.mentions == 0 && news.unread && !open, |d| d.child(div().size(px(7.)).flex_none().rounded_full().bg(th.c.ink)))
            .child(chevron(open, &th))
            .child(
                // Always shown, as the arrow is: at the row's end, 4 px in, under the Spaces' head's Join or create.
                div()
                    .absolute()
                    .right(px(4.))
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .child(
                        ui::icon_button(SharedString::from(format!("space-menu-{}", sp.id)), "ellipsis", Size::Sm, menu_open, false, cx.listener(move |this, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            // SpaceNav's Menu: under the button, its start at the button's, 6 px down.
                            let under = ui::floating::Anchor::new(button.get(), ui::floating::Side::Bottom, ui::floating::Align::Start, px(6.));
                            this.open_sidebar_menu(crate::shell::sidebar_menus::MenuOf::Space(mid.clone()), under, cx);
                        }), cx)
                        .relative()
                        .child(gpui::canvas(move |b, _, _| noted.set(b), |_, _, _, _| {}).absolute().size_full())
                        .tooltip(ui::tooltip::tip(t("shell_space_menu"), None)),
                    ),
            )
            .focus_stop(px(10.), None)
            .ring_inside(px(0.))
            .tab_stop(stop)
            // A Space's menu, the same from a right click on its row and from its … button.
            .menu(cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.open_sidebar_menu(crate::shell::sidebar_menus::MenuOf::Space(rid.clone()), ui::floating::Anchor::pointer(ev.position), cx);
            }));
        let mut col = div().flex().flex_col().child(row);
        if open {
            col = col.child(self.room_tree(sp, st, cx));
        }
        col.into_any_element()
    }

    /// ChannelsSidebar: the Space's rooms in the column's order (roomColumn), the top level then each category's.
    fn room_tree(&mut self, sp: &Space, st: &State, cx: &mut Context<Self>) -> Div {
        let th = theme(cx).clone();
        let rooms = shown_rooms(sp);
        let is_cat = |id: &str| rooms.iter().any(|c| c.id == id && c.kind == ROOM_CATEGORY);
        let mut top: Vec<&GatewayRoom> = rooms.iter().filter(|r| r.kind != ROOM_CATEGORY && r.parent_id.as_deref().map(|p| !is_cat(p)).unwrap_or(true)).copied().collect();
        top.sort_by_key(|r| r.position);
        let mut cats: Vec<&GatewayRoom> = rooms.iter().filter(|r| r.kind == ROOM_CATEGORY).copied().collect();
        cats.sort_by_key(|r| r.position);
        let mut tree = div().flex().flex_col().ml(px(9.)).mb(px(4.)).pb(px(4.)).pl(px(3.)).border_l_1().border_color(th.c.sb_edge);
        if rooms.is_empty() {
            tree = tree.child(div().px(px(12.)).py(px(6.)).text_color(th.c.ink2).text_size(px(13.)).child(t("shell_rooms_empty")));
        }
        // The rows as the drag and drop counts them (sidebarItems).
        let drag_rows = std::rc::Rc::new(crate::shell::room_drag::items(&rooms.iter().map(|r| (*r).clone()).collect::<Vec<_>>(), |id| self.space_tree.is_category_open(id)));
        let index_of = |id: &str| drag_rows.iter().position(|i| i.id == id).unwrap_or(usize::MAX);
        let can_move = |r: &GatewayRoom| has_permission(sp, r, flag::MANAGE_CHANNELS);
        for r in top {
            let row = self.room_row(sp, r, st, cx);
            let row = self.drag_row(row, &sp.id, r, index_of(&r.id), can_move(r), drag_rows.clone(), cx);
            tree = tree.child(row);
        }
        for c in cats {
            let open = self.space_tree.is_category_open(&c.id);
            let mut inside: Vec<&GatewayRoom> = rooms.iter().filter(|r| r.parent_id.as_deref() == Some(c.id.as_str()) && r.kind != ROOM_CATEGORY).copied().collect();
            inside.sort_by_key(|r| r.position);
            let mentions: u64 = inside.iter().filter(|r| r.kind == ROOM_TEXT).map(|r| st.mention_counts.get(&r.id).copied().unwrap_or(0)).sum();
            let unread = inside.iter().any(|r| r.kind == ROOM_TEXT && (st.unread_rooms.contains(&r.id) || st.mention_counts.get(&r.id).copied().unwrap_or(0) > 0));
            let cid = c.id.clone();
            let ink = th.c.ink;
            let manage = can_move(c);
            let hovered = manage && self.tree_hover.as_deref() == Some(c.id.as_str());
            let key = format!("category:{}", c.id);
            let stop = self.tree_stop(key.clone());
            let header = div()
                    .id(SharedString::from(format!("cat-{}", c.id)))
                    .h(px(36.))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .pl(px(12.))
                    .pr(px(8.))
                    .when(hovered, |d| d.pr(px(64.)))
                    .rounded(px(6.))
                    .text_color(th.c.ink2)
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .lit_hover(move |s| s.text_color(ink))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tree_focus = Some(key.clone());
                        let now = this.space_tree.is_category_open(&cid);
                        this.space_tree.set_category_open(&cid, !now);
                        this.save_tree(cx);
                        cx.notify();
                    }))
                    .child(ui::lit_part(chevron(open, &th), chevron_in(open, ink)))
                    .child(div().min_w_0().flex_1().truncate().child(c.name.to_uppercase()))
                    .when(mentions > 0 && !open && !hovered, |d| d.child(chip(chip_count(mentions), th.c.accent, th.c.on_accent)))
                    .when(mentions == 0 && unread && !open && !hovered, |d| d.child(div().ml(px(4.)).size(px(6.)).rounded_full().bg(th.c.ink)))
                    .focus_stop(px(6.), None)
                    .ring_inside(px(0.))
                    .tab_stop(stop)
                    .menu({
                        let (s, r) = (sp.id.clone(), c.id.clone());
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_sidebar_menu(crate::shell::sidebar_menus::MenuOf::Room { space: s.clone(), room: r.clone() }, ui::floating::Anchor::pointer(ev.position), cx);
                        })
                    });
            // For who may manage the category, under the pointer: its edit, as a room's settings, and a new room in it,
            // the create room dialog with the category already picked.
            let header = div()
                .id(SharedString::from(format!("cat-head-{}", c.id)))
                .relative()
                .when(manage, |d| d.on_hover(self.tree_hover_listener(&c.id, cx)))
                .child(header)
                .when(hovered, |d| {
                    let (s1, r1, s2, r2) = (sp.id.clone(), c.id.clone(), sp.id.clone(), c.id.clone());
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .right_0()
                            .mr(px(4.))
                            .flex()
                            .items_center()
                            .gap(px(1.))
                            .child(row_action(SharedString::from(format!("cat-edit-{}", c.id)), "pencil", 13., t("shell_category_edit"), cx).on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.open_room_settings(&s1, &r1, cx);
                            })))
                            .child(row_action(SharedString::from(format!("cat-new-room-{}", c.id)), "plus", 14., t("shell_room_create"), cx).on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.open_create_room(&s2, Some(r2.clone()), cx);
                            }))),
                    )
                })
                .into_any_element();
            let header = self.drag_row(header, &sp.id, c, index_of(&c.id), can_move(c), drag_rows.clone(), cx);
            tree = tree.child(header);
            if open {
                for r in inside {
                    let row = self.room_row(sp, r, st, cx);
                    let row = self.drag_row(row, &sp.id, r, index_of(&r.id), can_move(r), drag_rows.clone(), cx);
                    tree = tree.child(row);
                }
            }
        }
        let end = self.drag_end_strip(&sp.id, drag_rows.len(), cx);
        tree.child(end)
    }

    fn room_row(&mut self, sp: &Space, r: &GatewayRoom, st: &State, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let mentions = st.mention_counts.get(&r.id).copied().unwrap_or(0);
        let unread = r.kind == ROOM_TEXT && (st.unread_rooms.contains(&r.id) || mentions > 0);
        let active = self.active_channel().as_deref() == Some(r.id.as_str());
        let can_join = r.kind != ROOM_VOICE || has_permission(sp, r, flag::JOIN_VOICE);
        let voice: Vec<_> = sp.voice_states.iter().filter(|v| v.room_id == r.id).collect();
        // The voice room the user is in reads as live.
        let connected = r.kind == ROOM_VOICE && crate::voice::snapshot().room.as_deref() == Some(r.id.as_str());
        let (ink, lit_ink, weight) = room_name_look(active, unread, connected, &th);
        let (space_id, room_id) = (sp.id.clone(), r.id.clone());
        let hover = th.c.sb_hover;
        let mark = if r.kind == ROOM_VOICE { "volume-2" } else { "hash" };
        // Who may manage the room has its settings under the pointer at the row's end, in place of its marks.
        let manage = has_permission(sp, r, flag::MANAGE_CHANNELS);
        let hovered = manage && self.tree_hover.as_deref() == Some(r.id.as_str());
        let lit_voice = r.kind == ROOM_VOICE && !voice.is_empty();
        let mark_ink = if lit_voice { th.c.alive_text } else { ink };
        // The mark lights with the name, but a voice room's with people in it, which keeps its green.
        let mark_lit = if lit_voice || active { mark_ink } else { lit_ink };
        let key = format!("room:{}", r.id);
        let stop = self.tree_stop(key.clone());
        let mut row = div()
            .id(SharedString::from(format!("room-{}", r.id)))
            .relative()
            .child(crate::shell::keyboard::jump_spot({
                let (space, room) = (sp.id.clone(), r.id.clone());
                move |this, _, cx| {
                    if can_join {
                        this.open_room(&space, &room, OpenHow::Here, cx);
                    }
                }
            }))
            .h(px(36.))
            .w_full()
            .flex()
            .items_center()
            .gap(px(7.))
            .pl(px(12.))
            .pr(px(8.))
            .when(hovered, |d| d.pr(px(32.)))
            .rounded(radius::TILE)
            .text_size(px(13.5))
            .font_weight(weight)
            .text_color(ink)
            .when(active, |d| d.bg(th.c.accent_tint))
            .lit_hover(move |s| if active { s } else { s.bg(hover).text_color(lit_ink) })
            .when(!can_join, |d| d.opacity(0.5))
            .when(can_join, |d| d.cursor_pointer())
            .child(
                div()
                    .relative()
                    .flex_none()
                    .when(!(unread || active || connected || lit_voice), |d| d.opacity(0.75))
                    .child({
                        let typers = crate::shell::typing::typers_at(st, &r.id, crate::common::now_ms());
                        if typers.is_empty() {
                            ui::lit_lucide(mark, 15., mark_ink, mark_lit).into_any_element()
                        } else {
                            let key = format!("row-{}", r.id);
                            let typing = |ink| crate::shell::typing::typing_mark(&key, &typers, 16., ink, th.c.danger);
                            ui::lit_part(typing(mark_ink), typing(mark_lit)).into_any_element()
                        }
                    })
                    .when(!can_join, |d| d.child(div().absolute().right(px(-8.)).bottom(px(-4.)).rounded_full().bg(th.c.sb_ring).child(ui::lucide("lock", 14., th.c.danger)))),
            )
            .child(div().min_w_0().flex_1().truncate().child(r.name.clone()));
        if hovered {
            // The settings' button stands where the marks were.
        } else if r.kind == ROOM_TEXT && mentions > 0 {
            row = row.child(chip(chip_count(mentions), th.c.accent, th.c.on_accent).ml(px(4.)));
        } else if unread && !active && r.kind == ROOM_TEXT {
            row = row.child(div().ml(px(4.)).size(px(6.)).flex_none().rounded_full().bg(th.c.ink));
        } else if !voice.is_empty() {
            row = row.child(div().ml(px(4.)).flex_none().text_size(px(11.5)).font_weight(FontWeight::NORMAL).text_color(th.c.ink2).child(tv("shell_in_voice", &[("count", voice.len().into())])));
        }
        if can_join {
            row = row.on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                this.tree_focus = Some(key.clone());
                let m = ev.modifiers();
                this.open_room(&space_id, &room_id, open_how(false, if cfg!(target_os = "macos") { m.platform } else { m.control }, m.alt), cx)
            }));
        }
        let row = row.focus_stop(radius::TILE, None).ring_inside(px(0.)).tab_stop(stop).menu({
            let (s, r) = (sp.id.clone(), r.id.clone());
            cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.open_sidebar_menu(crate::shell::sidebar_menus::MenuOf::Room { space: s.clone(), room: r.clone() }, ui::floating::Anchor::pointer(ev.position), cx);
            })
        });
        let head = div().id(SharedString::from(format!("room-head-{}", r.id))).relative().when(manage, |d| d.on_hover(self.tree_hover_listener(&r.id, cx))).child(row).when(hovered, |d| {
            let (s, rm) = (sp.id.clone(), r.id.clone());
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(px(4.))
                    .flex()
                    .items_center()
                    .child(row_action(SharedString::from(format!("room-settings-{}", r.id)), "settings", 14., t("shell_room_settings"), cx).on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.open_room_settings(&s, &rm, cx);
                    }))),
            )
        });
        let mut col = div().flex().flex_col().child(head);
        if !voice.is_empty() {
            let mut people = div().flex().flex_col().pb(px(2.)).pl(px(30.));
            for v in voice {
                let user = sp.users.iter().find(|u| u.id == v.user_id);
                let name = user.map(|u| u.name().to_string()).unwrap_or_else(|| t("shell_unknown_person"));
                let src = user.and_then(|u| avatar_url(u.avatar.as_deref()));
                // Their member menu on a right-click (MemberMenu, without a chat to mention them in), whose Profile
                // opens beside the row.
                let (sid, uid, uname, bot) = (sp.id.clone(), v.user_id.clone(), name.clone(), user.is_some_and(|u| u.is_bot));
                people = people.child(
                    div()
                        .id(SharedString::from(format!("voice-person-{}-{}", r.id, v.user_id)))
                        .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let at = ev.position;
                            let st = crate::store::store(cx).read(cx).state.clone();
                            let space = st.space(&sid);
                            let member_id = space.and_then(|s| s.members.iter().find(|m| m.user_id == uid)).map(|m| m.id.clone());
                            let person = crate::chat::member_menu::person_of(&uid, member_id.as_deref(), &uname, bot, space);
                            let state = crate::chat::member_menu::MemberMenuState::new(person, Some(sid.clone()), None, gpui::point(at.x + px(20.), at.y - px(20.)), true);
                            this.open_member_menu(state, at, cx);
                        }))
                        .h(px(26.))
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .px(px(6.))
                        .rounded(px(8.))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.c.ink2)
                        .child(avatar(SharedString::from(format!("voice-{}-{}", r.id, v.user_id)), src, &name, 20.))
                        .child(div().min_w_0().flex_1().truncate().child(name))
                        // What they're doing: LIVE while sharing their screen, their camera, muted and deafened in the
                        // danger's colour.
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .when(v.screen_sharing, |d| {
                                    d.child(div().px(px(5.)).py(px(3.)).rounded(px(5.)).bg(th.c.call_red).text_size(px(9.)).line_height(px(9.)).font_weight(FontWeight::BOLD).text_color(th.c.on_call_red).child(t("shell_voice_live").to_uppercase()))
                                })
                                .when(v.camera, |d| d.child(ui::lucide("video", 12., th.c.ink2)))
                                // A moderator's mute or deafen has a mark of its own (ServerVoiceMark).
                                .when(v.server_muted, |d| d.child(crate::chat::voice_tiles::server_voice_mark(true, 9., &th)))
                                .when(v.muted && !v.server_muted, |d| d.child(ui::lucide("mic-off", 12., th.c.danger)))
                                .when(v.server_deafened, |d| d.child(crate::chat::voice_tiles::server_voice_mark(false, 9., &th)))
                                .when(v.deafened && !v.server_deafened, |d| d.child(ui::lucide("headphones", 12., th.c.danger))),
                        ),
                );
            }
            col = col.child(people);
        }
        col.into_any_element()
    }

    /// Keeps tree_hover: the row the pointer came to, until it leaves that row.
    fn tree_hover_listener(&self, id: &str, cx: &mut Context<Self>) -> impl Fn(&bool, &mut gpui::Window, &mut gpui::App) + 'static {
        let id = id.to_string();
        cx.listener(move |this, hovered: &bool, _, cx| {
            if *hovered {
                this.tree_hover = Some(id.clone());
            } else if this.tree_hover.as_deref() == Some(id.as_str()) {
                this.tree_hover = None;
            }
            cx.notify();
        })
    }

    /// A row of the Spaces tree, noted in the order it's drawn: whether it's the tree's one tab stop (treeFocus). The
    /// other rows take the focus on a press, as tabindex -1 does.
    fn tree_stop(&mut self, key: String) -> bool {
        let stop = self.tree_focus.as_ref() == Some(&key);
        self.tree_rows.push(key);
        stop
    }

    /// collapseEverything: the active room's Space alone open, every category folded but the active room's.
    fn collapse_everything(&mut self, cx: &mut Context<Self>) {
        let st = crate::store::store(cx).read(cx).state.clone();
        let space = self.selected_space_id();
        let channel = self.active_channel();
        let active_category = space.as_deref().and_then(|s| st.space(s)).and_then(|sp| sp.rooms.iter().find(|r| Some(&r.id) == channel.as_ref())).and_then(|r| r.parent_id.clone());
        let categories = st.spaces.iter().flat_map(|sp| sp.rooms.iter().filter(|r| r.kind == ROOM_CATEGORY).map(|r| r.id.clone())).collect();
        self.space_tree.collapse_all(space.as_deref(), active_category.as_deref(), categories);
        self.save_tree(cx);
        cx.notify();
    }

    fn profile_row(&mut self, st: &State, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let Some(me) = st.current_user.clone() else { return div().into_any_element() };
        // The status they chose, its dot (invisible's the offline ring) and its name (desktop#775).
        let choice = crate::shell::status_menu::chosen_status(me.status);
        let label = crate::shell::status_menu::status_label(choice);
        let face = avatar("me-avatar", avatar_url(me.avatar.as_deref()), me.name(), 36.);
        let hover = th.c.sb_hover;
        let emoji_names = crate::chat::emoji_data::emoji_names(st);
        div()
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.))
            .child(
                div()
                    .id("status-menu")
                    // 48 px, as the message box's field it stands beside.
                    .h(px(48.))
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(6.))
                    .rounded(px(12.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .relative()
                    .child({
                        let b = self.status_trigger.clone();
                        gpui::canvas(move |at, _, _| b.set(at), |_, _, _, _| {}).absolute().size_full()
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        let trigger = this.status_trigger.clone();
                        this.toggle_status_menu(&trigger, cx);
                    }))
                    // Speaking, the face gets the live ring.
                    .child(div().relative().rounded_full().child(with_presence(face, 36., Some(choice), st.mobile_only(&me.id), th.c.sb_ring, &th)).when(crate::voice::snapshot().room.is_some() && crate::voice::speaking(&me.id), |d| d.child(ui::ring(2., th.c.alive, px(18.)))))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            // Their name, then their custom status's emoji at its size (#845).
                            .child(
                                div()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(div().truncate().text_size(px(14.5)).line_height(relative(1.25)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(me.name().to_string()))
                                    .children(crate::chat::markdown::status_emoji_after_name("me-se", me.status_text.as_deref(), me.status_emoji.as_deref(), &emoji_names, 14.5)),
                            )
                            // The custom status's words, else the status they chose (desktop#694): its emoji is after their name
                            // (#845), so a status that is an emoji alone leaves the line. Do not disturb doesn't take the
                            // words' place: the avatar's dot says it, as it says Online (#774).
                            .child(
                                match crate::chat::markdown::custom_status(me.status_text.as_deref(), None, &emoji_names, 12., th.c.ink2, &th, 0, true) {
                                    Some(status) => div().w_full().h(px(16.)).overflow_hidden().line_height(px(16.)).child(status),
                                    None => div().truncate().text_size(px(12.)).line_height(relative(1.3)).text_color(th.c.ink2).child(label),
                                },
                            ),
                    )
                    .child(ui::lucide("chevrons-up-down", 14., th.c.ink2))
                    .focus_stop(px(12.), None)
                    // The user's own menu (StatusMenu's right-click, #753).
                    .menu(cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_sidebar_menu(crate::shell::sidebar_menus::MenuOf::Me, ui::floating::Anchor::pointer(ev.position), cx);
                    })),
            )
            .child(self.profile_controls(cx))
            .into_any_element()
    }

    /// ProfileControls: mute and deafen, each one press, and Settings, each 32 px. What else they set is on a
    /// right-click of each: mute's has the microphone to use (the call panel's menu, mic_menu_view), deafen's how loud
    /// the others play (output_menu_view). They were one voice button with a panel (#746), a click more for every mute
    /// (#772).
    fn profile_controls(&mut self, cx: &mut Context<Self>) -> Div {
        let th = theme(cx).clone();
        let st = crate::store::store(cx).read(cx).state.clone();
        let snap = crate::voice::snapshot();
        // A moderator's mute or deafen shows the button held, can't be taken off, and is in its name.
        let can_speak = crate::shell::voice_panel::voice_can_speak(&st) && !snap.server_muted;
        let (muted, deafened) = (snap.muted || snap.server_muted, snap.deafened || snap.server_deafened);
        let mic_label = if snap.server_muted { t("call_server_muted") } else if muted { t("shell_unmute") } else { t("shell_mute") };
        let mic_tip = if snap.server_muted || can_speak { mic_label } else { t("shell_cant_speak") };
        let deafen_label = if snap.server_deafened { t("call_server_deafened") } else if deafened { t("shell_undeafen") } else { t("shell_deafen") };
        // The microphone: a press mutes; a right-click, or the menu key while it has the focus, picks the device. Both
        // buttons are stops whatever they can do, as MediaButton's disabled stays focusable and keeps its menu (#267).
        let mute = quiet_square("mute", if muted { "mic-off" } else { "mic" }, muted, !can_speak, mic_tip, &th)
            .on_click(move |_, _, _| {
                if can_speak {
                    crate::voice::toggle_mute();
                }
            })
            .focus_stop(radius::TILE, None)
            .menu(cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.open_mic_menu(ui::floating::Anchor::pointer(e.position), cx);
            }));
        // Deafen: a press silences everyone; a right-click, or the menu key, sets how loud they play.
        let held = snap.server_deafened;
        let deafen = quiet_square("deafen", if deafened { "headphone-off" } else { "headphones" }, deafened, held, deafen_label, &th)
            .on_click(move |_, _, _| {
                if !held {
                    crate::voice::toggle_deafen();
                }
            })
            .focus_stop(radius::TILE, None)
            .menu(cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                // The bar takes the focus as the menu opens (focusVolume), so the keyboard reaches it.
                let focus = cx.focus_handle();
                this.focus_soon = Some(focus.clone());
                this.output_menu = Some(OutputMenu { at: e.position, focus, back: window.focused(cx), keyboard: false });
                cx.notify();
            }));
        let settings = quiet_square("settings", "settings", false, false, t("shell_settings"), &th)
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_settings(cx);
            }))
            .focus_stop(radius::TILE, None);
        div().flex_none().flex().items_center().gap(px(2.)).child(mute).child(deafen).child(settings)
    }

    /// Closes deafen's menu, the focus going back where it was as it opened.
    fn close_output_menu(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if let Some(back) = self.output_menu.take().and_then(|m| m.back) {
            back.focus(window);
        }
        cx.notify();
    }

    /// Deafen's right-click menu, at the pointer: how loud the others play, a bar over the voice and shared sound under
    /// its name and its percent (`px-2 pt-1 pb-1.5`, the bar the menu's width). The bar has the focus: the range
    /// input's keys move it, and Esc closes the menu.
    pub(crate) fn output_menu_view(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.output_menu.as_ref()?;
        let (at, focus, keyboard) = (menu.at, menu.focus.clone(), menu.keyboard);
        let th = theme(cx).clone();
        let value = crate::voice::output_volume();
        let view = cx.entity().downgrade();
        let on_change: std::rc::Rc<dyn Fn(f32, &mut gpui::Window, &mut gpui::App)> = std::rc::Rc::new(move |v, _, cx| {
            crate::voice::set_output_volume(v / 100.);
            let _ = view.update(cx, |_, cx| cx.notify());
        });
        let volume = div()
            .track_focus(&focus)
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| {
                let key = ev.keystroke.key.as_str();
                if key == "escape" {
                    this.close_output_menu(window, cx);
                } else if let Some(v) = ui::slider::key_value(key, (crate::voice::output_volume() * 100.).round(), 0., 100., 1.) {
                    crate::voice::set_output_volume(v / 100.);
                    if let Some(m) = this.output_menu.as_mut() {
                        m.keyboard = true;
                    }
                    cx.notify();
                } else {
                    return;
                }
                cx.stop_propagation();
            }))
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(8.))
            .pt(px(4.))
            .pb(px(6.))
            .child(div().flex().items_center().justify_between().gap(px(8.)).child(ui::overline(t("shell_output_volume"), cx)).child(div().text_size(px(11.)).text_color(th.c.ink2).child(crate::i18n::format_percent(((value * 100.).round()) as f64))))
            // The range input is 4 px tall, its thumb past it; the menu's 224 px less its padding and the bar's.
            .child(
                div()
                    .relative()
                    .h(px(4.))
                    .flex()
                    .items_center()
                    .child(ui::slider::slider_wide("output-volume", (value * 100.).round(), 0., 100., 196., on_change, window, cx))
                    // Once a key moved it, the focus's outline, as the input's focus-visible: the accent's 2 px, 2 px out.
                    .when(keyboard, |d| d.child(div().absolute().top(px(-4.)).left(px(-4.)).right(px(-4.)).bottom(px(-4.)).rounded(px(6.)).border(px(2.)).border_color(th.c.accent))),
            );
        let view = cx.entity().downgrade();
        Some(
            ui::menu::menu_panel(ui::floating::Anchor::pointer(at), vec![volume.into_any_element()], move |window, cx| {
                let _ = view.update(cx, |this, cx| this.close_output_menu(window, cx));
            }, cx)
            .into_any_element(),
        )
    }

    /// SidebarFilterSwitch: the All · Chats · Spaces switch in the sidebar's half of the title line. The line has little
    /// room, so only the picked option shows its words beside its icon; the others are their icon (30 px), named by
    /// their tooltip, and carry a dot while something on their side, which isn't listed, is unread. The picked option's
    /// words show whole or not at all (#791): wherever the line leaves them less room than they take, at any width of
    /// the sidebar and in any language, the picked option is its icon alone too, as wide as the others. Measured each
    /// time it's drawn, so its words come back once they fit.
    fn filter_switch(&mut self, st: &State, window: &gpui::Window, cx: &mut Context<Self>) -> Div {
        let th = theme(cx).clone();
        let options = [
            (Filter::All, "shell_filter_all", "shell_filter_all_title", "layers"),
            (Filter::Chats, "shell_chats", "shell_filter_chats_title", "message-circle"),
            (Filter::Spaces, "shell_spaces", "shell_filter_spaces_title", "layout-grid"),
        ];
        let picked = self.sidebar_prefs.filter;
        let room = switch_words_room(self.sidebar_prefs.width);
        let (unread_chats, unread_rooms) = unread_sides(st);
        // Its arrows, Home and End move the focus and the pick among its options (RadioGroup's keys).
        let (stops, view, values) = (ui::focus::Stops::default(), cx.entity().downgrade(), options.map(|o| o.0));
        let mut track = div().min_w_0().flex_shrink().flex().items_center().gap(px(2.)).p(px(2.)).rounded(px(10.)).bg(th.c.seg_track).on_key_down(ui::focus::radio_keys(&stops, false, move |i, _, cx| {
            let _ = view.update(cx, |this, cx| {
                this.sidebar_prefs.filter = values[i];
                crate::shell::prefs::save_sidebar(&this.sidebar_prefs);
                cx.notify();
            });
        }));
        for (i, (value, label, title, glyph)) in options.into_iter().enumerate() {
            let chosen = value == picked;
            // The picked option's words, while the line has room for all of them.
            let words = Some(t(label)).filter(|w| chosen && words_fit(word_width(w, FontWeight::SEMIBOLD, window), room));
            let ink = if chosen { th.c.ink } else { th.c.ink2 };
            let hover_ink = th.c.ink;
            let dot = filter_dot(value, picked, unread_chats, unread_rooms);
            let accent = th.c.accent;
            track = track.child(
                div()
                    .id(SharedString::from(format!("filter-{label}")))
                    .relative()
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .rounded(px(8.))
                    .text_size(px(12.5))
                    .line_height(relative(1.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink)
                    .cursor_pointer()
                    .tooltip(ui::tooltip::tip(t(title), None))
                    .when(chosen, |d| d.bg(th.c.seg_thumb).shadow(th.shadow.control.clone()))
                    .when(words.is_some(), |d| d.min_w_0().gap(px(6.)).pl(px(8.)).pr(px(10.)))
                    .when(words.is_none(), |d| d.w(px(30.)).flex_none().justify_center())
                    .lit_hover(move |s| if chosen { s } else { s.text_color(hover_ink) })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.sidebar_prefs.filter = value;
                        crate::shell::prefs::save_sidebar(&this.sidebar_prefs);
                        cx.notify();
                    }))
                    .child(ui::lit_lucide(glyph, 15., ink, hover_ink))
                    .when_some(words, |d, words| d.child(div().min_w_0().truncate().child(words)))
                    .when(dot, |d| d.child(div().absolute().top(px(4.)).right(px(4.)).size(px(5.)).rounded_full().bg(accent)))
                    .focus_stop(px(8.), None)
                    .ring_inside(px(0.))
                    // A radio group (RadioGroup): its picked option is its one stop, the others take the focus on a press.
                    .tab_stop(chosen)
                    .listed(&stops, i),
            );
        }
        track
    }
}

/// A room's or a category's control under the pointer (iconButtonClass("sm"), 26 px): the pointer's alone, as the
/// row's menu holds the same for the keys.
fn row_action(id: SharedString, glyph: &'static str, size: f32, tip: String, cx: &gpui::App) -> ui::Lit {
    let th = theme(cx);
    let (hover, hover_ink) = (th.c.sb_hover, th.c.ink);
    div()
        .id(id)
        .size(px(26.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .text_color(th.c.ink2)
        .cursor_pointer()
        .lit_hover(move |s| s.bg(hover).text_color(hover_ink))
        .tooltip(ui::tooltip::tip(tip, None))
        .child(ui::lit_lucide(glyph, size, th.c.ink2, hover_ink))
}

/// The Spaces tree's tab stop once its rows are drawn (`rows`, in their order): the row it was on while that one's
/// drawn, else the first, as treeFocus falls back to the first visible row.
fn tree_focus_on(focus: Option<&str>, rows: &[String]) -> Option<String> {
    match focus {
        Some(row) if rows.iter().any(|r| r == row) => Some(row.to_string()),
        _ => rows.first().cloned(),
    }
}

/// A room row's name: its colour, its colour under the pointer, and its weight. The voice room the user is in
/// (`connected`) reads as live, in the alive green and semibold, ahead of the unread, active and plain rows; the pointer
/// lights only a plain row's name, so it stays green, and as the active row it takes the ink, which wins over the green
/// in the source's stylesheet.
fn room_name_look(active: bool, unread: bool, connected: bool, th: &Theme) -> (gpui::Hsla, gpui::Hsla, FontWeight) {
    let ink = if active { th.c.ink } else if connected { th.c.alive_text } else if unread { th.c.ink } else { th.c.ink2 };
    let weight = if connected || unread { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM };
    (ink, if connected { ink } else { th.c.ink }, weight)
}

/// What the sidebar lists under its filter, in order (SpaceNav's sections).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rows {
    /// Chats: Friends, then Call history, then the chats.
    Chats,
    Spaces,
}

/// The sidebar's rows under each filter. Call history is a row of the Chats, under Friends, so the Spaces filter leaves
/// it out with them.
fn rows_of(filter: Filter) -> &'static [Rows] {
    match filter {
        Filter::All => &[Rows::Chats, Rows::Spaces],
        Filter::Chats => &[Rows::Chats],
        Filter::Spaces => &[Rows::Spaces],
    }
}

/// SpaceNav's unreadChats and unreadRooms, what the switch's dots go by: a chat unread that isn't quiet, or a friend
/// request; a Space's news, its quiet rooms' aside, and none of a Space at nothing (sumSpaces leaves it out).
fn unread_sides(st: &State) -> (bool, bool) {
    let levels = &st.notification_levels;
    let chats = !st.pending.is_empty() || st.unread_conversations.iter().any(|c| !crate::shell::conversation_quiet(levels, c));
    let rooms = st.spaces.iter().filter(|sp| levels.get(&sp.id).copied().unwrap_or(sp.default_notifications.unwrap_or(1)) != 2).any(|sp| {
        let quiet = |room: &str| crate::shell::room_quiet(levels, &sp.id, sp.default_notifications, room);
        space_news(sp, st, &quiet).unread
    });
    (chats, rooms)
}

/// The dot on an option whose side isn't listed while something there is unread: Chats under Spaces, Spaces under
/// Chats.
fn filter_dot(option: Filter, picked: Filter, unread_chats: bool, unread_rooms: bool) -> bool {
    match (option, picked) {
        (Filter::Chats, Filter::Spaces) => unread_chats,
        (Filter::Spaces, Filter::Chats) => unread_rooms,
        _ => false,
    }
}

/// Deafen's menu, open: where the right-click was; the focus its bar takes as it opens and what had the focus before,
/// which has it back as it closes; and whether a key moved the bar, which then shows the focus's outline.
pub(crate) struct OutputMenu {
    at: gpui::Point<gpui::Pixels>,
    focus: gpui::FocusHandle,
    back: Option<gpui::FocusHandle>,
    keyboard: bool,
}

/// MediaButton, tone quiet, shape square, 32 px (`rounded-tile! size-8!`): no fill until hovered; held, the red's tint
/// under its red glyph, deeper under the pointer (`ui::held_red`, desktop#807); disabled, faded, and nothing under the
/// pointer, as a moderator's hold or a room without Speak leaves it.
fn quiet_square(id: &'static str, glyph: &'static str, pressed: bool, disabled: bool, tip: String, th: &Theme) -> gpui::Stateful<Div> {
    let (bg, ink, hover) = if pressed {
        let (fill, red, deeper) = ui::held_red(false, &th.c);
        (Some(fill), red, deeper)
    } else {
        (None, th.c.ink2, th.c.sb_hover)
    };
    div()
        .id(id)
        .relative()
        .size(px(32.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::TILE)
        .when_some(bg, |d, bg| d.bg(bg))
        .when(disabled, |d| d.opacity(0.45).cursor_not_allowed())
        .when(!disabled, |d| d.cursor_pointer())
        .when(!disabled, |d| d.hover(move |s| s.bg(hover)))
        .tooltip(ui::tooltip::tip(tip, None))
        .child(svg().path(icon(glyph)).size(px(16.)).text_color(ink))
}

#[cfg(test)]
mod tests {
    use super::{Filter, Rows, filter_dot, rows_of, switch_words_room, tree_focus_on, unread_sides, words_fit};

    // SpaceNav's unreadChats and unreadRooms: the switch's dots went by every unread chat and room, a quiet one's and a
    // silenced Space's too, and not by a friend request.
    #[test]
    fn the_switch_dots_go_by_what_the_sidebar_shows_unread() {
        use crate::model::{FriendRequest, GatewayRole, GatewayRoom, Space};
        use crate::store::state::State;
        let view = crate::permissions::flag::VIEW_CHANNELS as i64;
        let space = |id: &str, room: &str| Space {
            id: id.into(),
            roles: vec![GatewayRole { id: id.into(), permissions: view, ..Default::default() }],
            rooms: vec![GatewayRoom { id: room.into(), kind: crate::model::ROOM_TEXT, ..Default::default() }],
            ..Default::default()
        };
        let mut st = State::default();
        st.spaces = vec![space("s", "r"), space("t", "u")];
        assert_eq!(unread_sides(&st), (false, false));
        st.unread_rooms.insert("r".into());
        st.unread_conversations.insert("c".into());
        assert_eq!(unread_sides(&st), (true, true));
        // A quiet chat, a quiet room and a Space at nothing light nothing.
        st.notification_levels.insert("c".into(), 2);
        st.notification_levels.insert("r".into(), 2);
        assert_eq!(unread_sides(&st), (false, false));
        st.notification_levels.remove("r");
        st.notification_levels.insert("s".into(), 2);
        assert_eq!(unread_sides(&st), (false, false));
        st.notification_levels.insert("r".into(), 0);
        assert_eq!(unread_sides(&st).1, false);
        // A room's mention lights its side; a friend request lights the chats'.
        st.mention_counts.insert("u".into(), 1);
        st.pending.push(FriendRequest::default());
        assert_eq!(unread_sides(&st), (true, true));
    }

    // SpaceNav.test.ts: Call history is a row of the Chats, under Friends, so the Spaces filter leaves it out with them.
    #[test]
    fn call_history_has_its_row_under_friends_which_the_spaces_filter_leaves_out() {
        assert_eq!(rows_of(Filter::All), [Rows::Chats, Rows::Spaces]);
        assert_eq!(rows_of(Filter::Chats), [Rows::Chats]);
        assert_eq!(rows_of(Filter::Spaces), [Rows::Spaces]);
    }

    // #338's step 2 (#267): the column's rows and buttons are tab stops, each row's right-click its menu for the menu
    // key too. The Spaces tree is one stop, as a tree is (treeFocus): the row pressed or opened last while it's drawn,
    // else the first drawn, the others taking the focus on a press alone (tabindex -1). The All · Chats · Spaces switch,
    // a radio group, is one stop too: its picked option. The foot's three buttons are stops, mute's and deafen's
    // right-click their menu for the menu key too (step 5).
    #[test]
    fn the_spaces_tree_is_one_tab_stop_among_the_columns_stops() {
        let rows = ["space:a", "category:c", "room:r", "quiet", "space:b"].map(String::from);
        assert_eq!(tree_focus_on(Some("room:r"), &rows).as_deref(), Some("room:r"));
        assert_eq!(tree_focus_on(Some("room:gone"), &rows).as_deref(), Some("space:a"), "a row folded away or left");
        assert_eq!(tree_focus_on(None, &rows).as_deref(), Some("space:a"));
        assert_eq!(tree_focus_on(Some("space:a"), &[]), None);
        let src = include_str!("sidebar.rs").replace("\r\n", "\n");
        let code = &src[..src.find("mod tests {").unwrap()];
        assert!(code.contains("self.tree_rows.clear();\n        for row in rows {"));
        for (what, count) in [(".tab_stop(stop)", 4), ("self.tree_stop(", 4), ("this.tree_focus = Some(", 4), (".menu(", 8), (".focus_stop(", 15)] {
            assert_eq!(code.matches(what).count(), count, "{what}");
        }
        let controls = &code[code.find("fn profile_controls(").unwrap()..code.find("pub(crate) fn output_menu_view(").unwrap()];
        assert_eq!(controls.matches(".focus_stop(").count(), 3, "mute, deafen and Settings");
        let switch = &code[code.find("fn filter_switch(").unwrap()..code.find("/// A room's or a category's control").unwrap()];
        assert!(switch.contains(".ring_inside(px(0.))\n                    // A radio group (RadioGroup): its picked option is its one stop, the others take the focus on a press.\n                    .tab_stop(chosen)\n                    .listed(&stops, i),"));
        assert!(switch.contains(".on_key_down(ui::focus::radio_keys(&stops, false, move |i, _, cx| {"));
    }

    // recipes.test.ts (#791): at the sidebar's default 288 px the title line leaves the switch's picked option 63 px of
    // words: English's Spaces take 44, Russian's Пространства 88.
    #[test]
    fn words_fit_a_box_as_wide_as_they_are_and_not_one_a_layout_unit_narrower() {
        assert!(words_fit(44., 63.));
        assert!(!words_fit(88., 63.));
        assert!(words_fit(44.484375, 44.484375));
        // A 128th of a pixel: one layout unit on a screen at 200%.
        assert!(!words_fit(44.484375, 44.484375 - 1. / 128.));
        // Sizes rounded apart.
        assert!(words_fit(44.48439, 44.484375));
    }

    // SpaceNav.test.ts (#791): the picked option's words show whole or its icon alone, as wide as the others, by one
    // rule at every width. The room the line leaves them is the sidebar's width less the line's other parts, which don't
    // change with it: the source's measured 63 px at the default 288, 7 at the narrowest, and at 340 room for Russian's
    // Пространства.
    #[test]
    fn the_switch_shows_its_picked_options_words_whole_or_its_icon_alone() {
        use crate::shell::prefs::{SIDEBAR_DEFAULT, SIDEBAR_MIN};
        assert_eq!(switch_words_room(SIDEBAR_DEFAULT), 63.);
        assert_eq!(switch_words_room(SIDEBAR_MIN), 7.);
        assert_eq!(switch_words_room(340.), 115.);
        // The parts it counts are the line's own.
        let code = include_str!("sidebar.rs").replace("\r\n", "\n");
        let header = &code[code.find("let header = div()").unwrap()..code.find("// The search field, which opens").unwrap()];
        for part in [".gap(px(1.))", ".pr(px(8.))", ".ml(px(18.))", "22.).size(px(22.))", ".gap(px(4.))", "\"create\", \"square-pen\", Size::Md", "\"hide-sidebar\", \"panel-left\", Size::Md"] {
            assert!(header.contains(part), "{part}");
        }
        let switch = &code[code.find("fn filter_switch(").unwrap()..code.find("/// A room's or a category's control").unwrap()];
        for part in [".gap(px(2.)).p(px(2.))", ".when(words.is_some(), |d| d.min_w_0().gap(px(6.)).pl(px(8.)).pr(px(10.)))", ".when(words.is_none(), |d| d.w(px(30.)).flex_none().justify_center())", "ui::lit_lucide(glyph, 15., ink, hover_ink)"] {
            assert!(switch.contains(part), "{part}");
        }
        // The picked option's words, measured in their face each time it's drawn, against that room.
        assert!(switch.contains("let words = Some(t(label)).filter(|w| chosen && words_fit(word_width(w, FontWeight::SEMIBOLD, window), room));"));
        assert!(switch.contains(".when_some(words, |d, words| d.child(div().min_w_0().truncate().child(words)))"));
        let measure = &code[code.find("pub(super) fn word_width(").unwrap()..code.find("/// Kbd: a key").unwrap()];
        assert!(measure.contains("let font = gpui::Font { weight, ..gpui::font(faces::SANS) };") && measure.contains("px(12.5)") && switch.contains(".text_size(px(12.5))"));
        // One rule at every width: no width of the sidebar's besides.
        assert!(!code.contains(&["NARROW", "SWITCH"].join("_")));
    }

    // The dot marks the side that isn't listed while something there is unread; a listed side shows its own news.
    #[test]
    fn the_filter_dots_the_side_that_isnt_listed() {
        assert!(filter_dot(Filter::Chats, Filter::Spaces, true, false));
        assert!(!filter_dot(Filter::Chats, Filter::Spaces, false, true));
        assert!(filter_dot(Filter::Spaces, Filter::Chats, false, true));
        assert!(!filter_dot(Filter::Spaces, Filter::Chats, true, false));
        for picked in [Filter::All, Filter::Chats, Filter::Spaces] {
            assert!(!filter_dot(Filter::All, picked, true, true));
            assert!(!filter_dot(picked, picked, true, true));
        }
        assert!(!filter_dot(Filter::Chats, Filter::All, true, true));
    }

    // desktop#772: the foot's controls are mute, deafen and Settings, three buttons of their own, each one press, as
    // before the one voice button and its panel (#746): mute's right-click picks the microphone, at the pointer, and
    // deafen's sets how loud the others play. The voice button's words are gone from every language.
    #[test]
    fn mute_deafen_and_settings_are_three_buttons_each_with_its_own_menu() {
        let sidebar = include_str!("sidebar.rs").replace("\r\n", "\n");
        let code = &sidebar[..sidebar.find("mod tests {").unwrap()];
        let controls = &code[code.find("fn profile_controls(").unwrap()..code.find("pub(crate) fn output_menu_view(").unwrap()];
        assert!(controls.contains("div().flex_none().flex().items_center().gap(px(2.)).child(mute).child(deafen).child(settings)"));
        assert!(controls.contains("quiet_square(\"mute\", if muted { \"mic-off\" } else { \"mic\" }, muted, !can_speak, mic_tip, &th)"));
        assert!(controls.contains("quiet_square(\"deafen\", if deafened { \"headphone-off\" } else { \"headphones\" }, deafened, held, deafen_label, &th)"));
        assert!(controls.contains("this.open_mic_menu(ui::floating::Anchor::pointer(e.position), cx);"));
        assert!(controls.contains("this.output_menu = Some(OutputMenu { at: e.position, focus, back: window.focused(cx), keyboard: false });"));
        let menu = &code[code.find("pub(crate) fn output_menu_view(").unwrap()..];
        assert!(menu.contains("ui::slider::slider_wide(\"output-volume\""));
        assert!(!code.contains(&["voice", "_menu"].concat()) && !code.contains(&["\"head", "set\""].concat()));
        let app = include_str!("mod.rs").replace("\r\n", "\n");
        assert!(app.contains(".children(self.output_menu_view(window, cx))"));
        assert!(!app.contains(&["voice", "_menu"].concat()));
        let words = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/messages");
        let mut files = 0;
        for file in std::fs::read_dir(words).unwrap() {
            let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
            assert!(!text.contains("\"shell_voice_button\""));
            files += 1;
        }
        assert!(files >= 18);
        assert_eq!(crate::i18n::t("shell_voice_button"), "shell_voice_button");
    }

    // desktop#772: deafen's bar takes the focus as its menu opens (focusVolume), so the keyboard reaches it: a range
    // input's keys move it, after which it shows the focus's outline, and Esc closes the menu as a press outside does,
    // the focus going back where it was.
    #[test]
    fn deafens_bar_takes_the_focus_as_its_menu_opens_and_its_keys_move_it() {
        let sidebar = include_str!("sidebar.rs").replace("\r\n", "\n");
        let code = &sidebar[..sidebar.find("mod tests {").unwrap()];
        let controls = &code[code.find("fn profile_controls(").unwrap()..code.find("fn close_output_menu(").unwrap()];
        assert!(controls.contains("this.focus_soon = Some(focus.clone());\n                this.output_menu = Some(OutputMenu { at: e.position, focus, back: window.focused(cx), keyboard: false });"));
        let close = &code[code.find("fn close_output_menu(").unwrap()..code.find("pub(crate) fn output_menu_view(").unwrap()];
        assert!(close.contains("if let Some(back) = self.output_menu.take().and_then(|m| m.back) {\n            back.focus(window);\n        }"));
        let menu = &code[code.find("pub(crate) fn output_menu_view(").unwrap()..code.find("fn filter_switch(").unwrap()];
        assert!(menu.contains(".track_focus(&focus)\n            .on_key_down("));
        assert!(menu.contains("if key == \"escape\" {\n                    this.close_output_menu(window, cx);"));
        assert!(menu.contains("ui::slider::key_value(key, (crate::voice::output_volume() * 100.).round(), 0., 100., 1.)"));
        assert!(menu.contains("crate::voice::set_output_volume(v / 100.);\n                    if let Some(m) = this.output_menu.as_mut() {\n                        m.keyboard = true;"));
        assert!(menu.contains(".when(keyboard, |d| d.child(div().absolute().top(px(-4.)).left(px(-4.)).right(px(-4.)).bottom(px(-4.)).rounded(px(6.)).border(px(2.)).border_color(th.c.accent)))"));
        assert!(menu.contains("view.update(cx, |this, cx| this.close_output_menu(window, cx))"));
        assert_eq!(crate::ui::slider::key_value("pagedown", 100., 0., 100., 1.), Some(90.));
    }

    // #267 (step 5): mute and deafen are stops, as the source's MediaButtons are, while they can't act too (MediaButton's
    // disabled stays focusable and keeps its menu, the hold being in its name and tooltip). Their right-click is their
    // stop's menu, which the menu key and Shift+F10 open while one has the focus, at its bottom left (`menu_press`):
    // mute's microphones, as a menu the keys opened on its first item, and deafen's bar, which takes the focus as its
    // menu opens. As either closes, the focus goes back to the button.
    #[test]
    fn mute_and_deafen_are_stops_whose_menus_open_from_the_menu_key() {
        let sidebar = include_str!("sidebar.rs").replace("\r\n", "\n");
        let code = &sidebar[..sidebar.find("mod tests {").unwrap()];
        let controls = &code[code.find("fn profile_controls(").unwrap()..code.find("fn close_output_menu(").unwrap()];
        assert!(controls.contains("crate::voice::toggle_mute();\n                }\n            })\n            .focus_stop(radius::TILE, None)\n            .menu(cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {\n                cx.stop_propagation();\n                this.open_mic_menu("));
        assert!(controls.contains("crate::voice::toggle_deafen();\n                }\n            })\n            .focus_stop(radius::TILE, None)\n            .menu(cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {"));
        assert!(!controls.contains("MouseButton::Right") && !controls.contains(".skip("));
        assert!(controls.contains("back: window.focused(cx)"));
        let press = crate::ui::focus::menu_press(&gpui::Keystroke::parse("shift-f10").unwrap(), gpui::Bounds::new(gpui::point(gpui::px(160.), gpui::px(840.)), gpui::size(gpui::px(32.), gpui::px(32.))), gpui::size(gpui::px(1440.), gpui::px(900.)));
        assert_eq!(press.map(|p| (p.button, p.position)), Some((gpui::MouseButton::Right, gpui::point(gpui::px(160.), gpui::px(872.)))));
    }

    // desktop#773: a profile's avatar rings its dot in the card's colour, the pop ring's, as the frame round the avatar
    // is, in the popover (100 px since desktop#844) as in Settings' preview (80 px), as the source's MemberProfilePopover
    // and MemberProfileCard give it `text-duvet-pop-ring` (the page's colour before, #387).
    #[test]
    fn a_profiles_dot_is_ringed_in_the_cards_colour() {
        let profile = include_str!("../chat/profile.rs").replace("\r\n", "\n");
        let preview = include_str!("../settings/account.rs").replace("\r\n", "\n");
        assert!(profile.contains(".bg(th.c.pop_ring)\n                .child(avatar("));
        assert!(preview.contains(".p(px(4.))\n            .bg(th.c.pop_ring)"));
        assert!(profile.contains("Dot::Avatar(100.), th.c.pop_ring, &th);"));
        assert!(profile.contains("dot.absolute().right(px(9.)).bottom(px(-2.))") && profile.contains(".right(px(9.))\n                .bottom(px(-2.))"));
        assert!(preview.contains("Dot::Avatar(80.), th.c.pop_ring, &th).absolute().right(px(4.)).bottom(px(4.))"));
        assert!(!profile.contains("Dot::Avatar(100.), th.c.bg") && !preview.contains("Dot::Avatar(80.), th.c.bg"));
    }

    // desktop#773: offline is hollow wherever a dot is drawn (StatusDot): inside the dot's ring, a line of the second ink
    // a quarter of the dot's colour across, rounded (PRESENCE_HOLLOW, PRESENCE_HOLLOW_ALONE), round a hole of the ring's
    // colour, what's behind it. The members list draws no dot for an offline member, as its Offline heading says it
    // (PersonButton's offlineDot), while a typing one keeps the bubble; the Friends page keeps its offline dots.
    #[test]
    fn an_offline_dot_is_hollow_and_the_members_list_leaves_it_out() {
        use super::{Dot, hollow_line};
        assert_eq!([26., 32., 35., 36., 40., 80., 100.].map(|a| hollow_line(Dot::Avatar(a))), [2., 3., 3., 3., 2., 5., 7.]);
        assert_eq!([Dot::Line, Dot::Menu, Dot::Pick].map(hollow_line), [2., 4., 7.]);
        let code = |s: &str| {
            let s = s.replace("\r\n", "\n");
            s[..s.find("mod tests {").unwrap_or(s.len())].to_string()
        };
        let sidebar = code(include_str!("sidebar.rs"));
        let dot = &sidebar[sidebar.find("pub fn status_dot(").unwrap()..sidebar.find("pub(super) fn section_head(").unwrap()];
        // Offline is anything but online, do not disturb and away, as an invisible user's own choice shows too
        // (userStatusToString, desktop#775).
        assert!(dot.contains("let offline = !matches!(status, 1..=3);"));
        assert!(dot.contains("let colour = if offline {"));
        assert!(dot.contains("colour.border(px(hollow_line(dot))).border_color(th.c.ink2).bg(ring)"));
        // The phone comes first, as the source's {#if mobileOnly}: offline never reaches it, as offline has no platform.
        assert!(dot.find("if mobile_only {").unwrap() < dot.find("if offline {").unwrap());
        // with_presence draws offline through status_dot too, with no hollow of its own.
        let presence = &sidebar[sidebar.find("pub fn with_presence(").unwrap()..sidebar.find("pub enum Dot {").unwrap()];
        assert!(presence.contains("let presence = status_dot(st, mobile_only, Dot::Avatar(size), ring_color, th);"));
        assert!(!presence.contains("st == 0"));
        let members = code(include_str!("../chat/members.rs"));
        assert!(members.contains("Some(tp) => Some(div()"));
        assert!(members.contains("None if offline => None,\n                                    None => Some(status_dot(m.status, m.mobile, Dot::Avatar(MEMBER_AVATAR), ground, &th)"));
        assert!(members.contains("let offline = m.status == 0;"));
        let friends = code(include_str!("friends.rs"));
        assert!(friends.contains("children(status.map(|st| status_dot(st, mobile, Dot::Avatar(40.), th.c.bg, th)"));
    }

    // desktop#775: away is a moon in the warning colour: the dot's circle less the same circle, of what's behind it, moved
    // right by 44% of its width, as the status pill's frame draws it, on an avatar (inside its ring) and alone; the
    // phone's screen takes the colour. Online and do not disturb keep their dots.
    #[test]
    fn away_is_a_moon_cut_by_whats_behind_it() {
        use super::moon_tips;
        // Where the circles cross, from the dot's centre: the menu's 14 px dot, and the pill's 27 px one.
        let (x, y) = moon_tips(7.);
        assert!((x - 3.08).abs() < 1e-4 && (y - 6.2859).abs() < 1e-3, "{x} {y}");
        let (x, y) = moon_tips(13.5);
        assert!((x - 5.94).abs() < 1e-4 && (x * x + y * y - 13.5 * 13.5).abs() < 1e-3, "{x} {y}");
        let src = include_str!("sidebar.rs").replace("\r\n", "\n");
        let code = &src[..src.find("mod tests {").unwrap()];
        let dot = &code[code.find("pub fn status_dot(").unwrap()..code.find("pub(super) fn section_head(").unwrap()];
        assert!(dot.contains("3 => th.c.warn,"));
        assert!(dot.contains("} else if status == 3 {"));
        assert!(dot.contains("if let Some(path) = moon(at) {\n                window.paint_path(path, fill);"));
        // The dot's left the long way round, then back up the other circle's left, which bulges into it.
        assert!(dot.contains("path.move_to(above);\n    path.arc_to(radii, px(0.), true, false, below);\n    path.arc_to(radii, px(0.), false, true, above);"));
        // After the offline ring and before the other dots, which draw their colour whole.
        assert!(dot.find("if offline {").unwrap() < dot.find("} else if status == 3 {").unwrap());
        assert!(dot.find("} else if status == 3 {").unwrap() < dot.find("colour.bg(fill)").unwrap());
    }

    // desktop#773: a presence dot's width, its ring included, and its ring, by the avatar it sits on (PRESENCE_DOTS):
    // the profile row's 36 px avatar has a 16 px dot, and the members list's 35 px one and the chats list's 32 px one a
    // 14 px dot, all ringed 2 px; the rest keep the sizes they had (12 px in the Now section, 13 on the Friends page, 27
    // on Settings' profile card, and the frames' 34 on a profile's popover, desktop#844). With no avatar under it, it has
    // no ring (PRESENCE_DOTS_ALONE): 8 px in a DM's header, 14 in the status menu and 27 in a profile's status pill.
    #[test]
    fn a_presence_dots_size_and_ring_by_its_avatar_and_alone() {
        use super::{Dot, PRESENCE_DOTS, presence_dot};
        let sizes: [f32; 7] = [26., 32., 35., 36., 40., 80., 100.];
        assert_eq!(PRESENCE_DOTS.map(|(avatar, ..)| avatar), sizes);
        assert_eq!(sizes.map(|a| presence_dot(Dot::Avatar(a))), [(12., 2.), (14., 2.), (14., 2.), (16., 2.), (13., 2.), (27., 4.), (34., 4.)]);
        assert_eq!([Dot::Line, Dot::Menu, Dot::Pick].map(presence_dot), [(8., 0.), (14., 0.), (27., 0.)]);
        assert_eq!(crate::chat::members::MEMBER_AVATAR, 35.);
        // Every dot takes its size from the table: one on an avatar by that avatar's size, which the table has, and the
        // DM header's and the status menu's as dots alone. Each place a dot is drawn is here, so a new one joins it.
        // Each file is read up to its tests, which name what they look for.
        let src = |s: &str| {
            let s = s.replace("\r\n", "\n");
            s[..s.find("mod tests {").unwrap_or(s.len())].to_string()
        };
        let places = [
            (src(include_str!("friends.rs")), "status_dot(st, mobile, Dot::Avatar(40.), th.c.bg, th)"),
            (src(include_str!("../chat/members.rs")), "status_dot(m.status, m.mobile, Dot::Avatar(MEMBER_AVATAR), ground, &th)"),
            (src(include_str!("../chat/profile.rs")), "status_dot(p.status, p.mobile, crate::shell::sidebar::Dot::Avatar(100.), th.c.pop_ring, &th)"),
            (src(include_str!("../chat/profile.rs")), "status_dot(status, false, crate::shell::sidebar::Dot::Pick, th.c.pill, &th)"),
            (src(include_str!("../settings/account.rs")), "crate::shell::sidebar::Dot::Avatar(80.), th.c.pop_ring, &th).absolute().right(px(4.)).bottom(px(4.))"),
            (src(include_str!("../chat/conversation.rs")), "status_dot(1, *mobile_only, crate::shell::sidebar::Dot::Line, th.c.bg, th)"),
            (src(include_str!("status_menu.rs")), "status_dot(status, false, crate::shell::sidebar::Dot::Menu, th.c.pop_ring, th)"),
            (src(include_str!("now.rs")), "26.), 26., Some(*status), *mobile, th.c.sb_ring, &th)"),
            (src(include_str!("sidebar.rs")), "with_presence(face, 32., status, mobile, th.c.sb_ring, &th)"),
            (src(include_str!("sidebar.rs")), "with_presence(face, 36., Some(choice), st.mobile_only(&me.id), th.c.sb_ring, &th)"),
            (src(include_str!("sidebar.rs")), "status_dot(st, mobile_only, Dot::Avatar(size), ring_color, th)"),
        ];
        for (text, call) in &places {
            assert!(text.contains(call), "{call}");
        }
        let mut files = vec![];
        crate::ui::menu::tests::sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let mut calls = 0;
        for (_, text) in &files {
            let code = text.split("mod tests {").next().unwrap_or_default();
            for name in ["status_dot(", "with_presence("] {
                calls += code.match_indices(name).filter(|(at, _)| !code[..*at].ends_with("fn ")).count();
            }
        }
        assert_eq!(calls, places.len());
        // Every presence, offline's hollow ring too, stands its ring and 1 px past the avatar's corner; the status menu's
        // dot is centred on its status's two lines, in both of its menus.
        let sidebar = src(include_str!("sidebar.rs"));
        assert!(sidebar.contains("d = d.child(presence.absolute().right(px(-1. - ring)).bottom(px(-1. - ring)));"));
        let menu = src(include_str!("status_menu.rs"));
        assert!(menu.contains(".min_h(px(32.))\n        .flex()\n        .items_center()"));
        assert!(menu.contains(".child(div().w(px(18.)).flex_none().flex().justify_center().child(crate::shell::sidebar::status_dot("));
        assert!(src(include_str!("sidebar_menus.rs")).contains("items.push(crate::shell::status_menu::status_choice("));
    }

    // desktop#845: a custom status's emoji follows a person's name: in a DM's row of the chats list, at its 13.5 px (a
    // group names no one), in the user's own row and on the Friends page; the lines under them keep the status's text
    // alone.
    #[test]
    fn a_status_emoji_follows_each_name() {
        let src = include_str!("sidebar.rs").replace("\r\n", "\n");
        let row = &src[src.find("fn dm_list(").unwrap()..src.find("if st.conversations.is_empty() {").unwrap()];
        assert!(row.contains("let other = if conv.kind == 1 {"));
        let at = |s: &str| row.find(s).unwrap();
        let (name, emoji, line) = (at(".child(title))"), at("status_emoji_after_name("), at("custom_status(o.user.status_text.as_deref(), None,"));
        assert!(name < emoji && emoji < line);
        assert!(row.contains("o.user.status_emoji.as_deref(), &emoji_names, 13.5))),"));
        // And the user's own row at the sidebar's foot, at its 14.5 px: its line keeps the words, else the status chosen.
        let own = &src[src.find("fn profile_row(").unwrap()..src.find("fn profile_controls(").unwrap()];
        let at = |s: &str| own.find(s).unwrap();
        let (name, emoji, line) = (at(".child(me.name().to_string()))"), at("status_emoji_after_name(\"me-se\""), at("custom_status(me.status_text.as_deref(), None, &emoji_names, 12.,"));
        assert!(name < emoji && emoji < line);
        assert!(own.contains("me.status_emoji.as_deref(), &emoji_names, 14.5)),"));
        // And the Friends page's rows, the friends' and both lists of requests', dimmed with an offline friend.
        let friends = include_str!("friends.rs").replace("\r\n", "\n");
        let person = &friends[friends.find("fn person(").unwrap()..friends.find("fn empty(").unwrap()];
        let at = |s: &str| person.find(s).unwrap();
        assert!(at(".child(name))") < at("status_emoji_after_name(") && at("status_emoji_after_name(") < at("user.username)"));
        assert!(person.contains("emojis, 14.).map(|e| e.when(status.is_some_and(|s| !matches!(s, 1..=3)), |e| e.opacity(0.6)))"));
        assert_eq!(friends.matches("&emoji_names, &th))").count(), 3);
    }

    // desktop#774: the profile row's line is the custom status the user set, in Do not disturb as when online, the
    // avatar's dot saying which; without one, it's the status they chose. Its label says Do not disturb before it.
    #[test]
    fn the_profile_row_shows_the_custom_status_in_do_not_disturb_too() {
        let row = include_str!("sidebar.rs").replace("\r\n", "\n");
        assert!(row.contains("Online (#774).\n                            .child(\n                                match crate::chat::markdown::custom_status(me.status_text.as_deref()"));
        assert!(!row.contains(&["(choice != 2)", ".then(|| crate::chat::markdown::custom_status"].concat()));
        let label = |status: &str| crate::i18n::tv("status_menu_label_custom", &[("name", "Ana".into()), ("custom", "🌴 Away".into()), ("status", status.into())]);
        assert_eq!(label("dnd"), "Ana, Do not disturb, 🌴 Away");
        assert_eq!(label("online"), "Ana, 🌴 Away");
        // desktop#775: away and invisible are said before it too, as the row shows them only by the avatar's dot.
        assert_eq!(label("idle"), "Ana, Away, 🌴 Away");
        assert_eq!(label("invisible"), "Ana, Invisible, 🌴 Away");
        // Without a custom status, the row's line is the status's own name, invisible's too.
        assert!(row.contains("let choice = crate::shell::status_menu::chosen_status(me.status);\n        let label = crate::shell::status_menu::status_label(choice);"));
    }

    // ChannelsSidebar.svelte: the voice room the user is in reads as live, its name in the alive green and semibold,
    // ahead of the unread, active and plain rows; the pointer lights only a plain row's name, so it stays green, and as
    // the active row it has the ink, semibold. The row read nothing of the user's voice, and drew it as any other.
    #[test]
    fn the_voice_room_the_user_is_in_reads_as_live() {
        use super::room_name_look;
        use gpui::FontWeight;
        let th = crate::theme::Theme::new(crate::theme::Mode::Dark);
        let c = &th.c;
        // (active, unread, connected): the name's colour, its colour under the pointer, its weight.
        assert_eq!(room_name_look(false, false, false, &th), (c.ink2, c.ink, FontWeight::MEDIUM));
        assert_eq!(room_name_look(false, true, false, &th), (c.ink, c.ink, FontWeight::SEMIBOLD));
        assert_eq!(room_name_look(true, false, false, &th), (c.ink, c.ink, FontWeight::MEDIUM));
        assert_eq!(room_name_look(true, true, false, &th), (c.ink, c.ink, FontWeight::SEMIBOLD));
        assert_eq!(room_name_look(false, false, true, &th), (c.alive_text, c.alive_text, FontWeight::SEMIBOLD));
        assert_eq!(room_name_look(true, false, true, &th), (c.ink, c.ink, FontWeight::SEMIBOLD));
        // The row goes by the voice room the user is in, and its mark, at full strength then, by its name's colours.
        let src = include_str!("sidebar.rs").replace("\r\n", "\n");
        let row = &src[src.find("fn room_row(").unwrap()..src.find("fn tree_hover_listener(").unwrap()];
        assert!(row.contains("let connected = r.kind == ROOM_VOICE && crate::voice::snapshot().room.as_deref() == Some(r.id.as_str());"));
        assert!(row.contains("let (ink, lit_ink, weight) = room_name_look(active, unread, connected, &th);"));
        assert!(row.contains(".font_weight(weight)\n            .text_color(ink)"));
        assert!(row.contains(".lit_hover(move |s| if active { s } else { s.bg(hover).text_color(lit_ink) })"));
        assert!(row.contains("let mark_ink = if lit_voice { th.c.alive_text } else { ink };"));
        assert!(row.contains("let mark_lit = if lit_voice || active { mark_ink } else { lit_ink };"));
        assert!(row.contains(".when(!(unread || active || connected || lit_voice), |d| d.opacity(0.75))"));
    }
}
