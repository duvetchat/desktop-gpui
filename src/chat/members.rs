//! MembersColumn, MembersPanel, MemberList and MembersButton, with lib/members.ts's memberGroups and
//! lib/name-colors.ts's nameColor: a Space's members at the pane's right (260 px), under their highest hoisted role
//! while online, the other online ones under Online, everyone offline under Offline, each by name, a row 44 px with a
//! 35 px avatar and a 1 px gap below it; and the bar's button, the members' icon, that opens and closes the column,
//! which each kind of chat keeps in the layout prefs.
use gpui::{
    AnyElement, Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::*, px,
};

use crate::common::avatar_url;
use crate::i18n::{t, tv};
use crate::model::{GatewayRole, Space};
use crate::shell::AppView;
use crate::shell::sidebar::{Dot, status_dot};
use crate::store::state::State;
use crate::theme::{Theme, radius, theme};
use crate::ui::{self, avatar::avatar, focus::FocusStop};

/// MEMBERS_COLUMN_MIN_PANE: under it a pane's members open in a popover instead.
pub const MEMBERS_COLUMN_MIN_PANE: f32 = 700.;
/// MembersColumn's width (its w-65).
pub const MEMBERS_COLUMN: f32 = 260.;
/// MEMBER_ROW_GAP: the gap below each row of a members list (MemberList's pb-px), so that one row, and the banner behind
/// it, reads apart from the next (#770): a whole px, as half of one draws unevenly from one display's scale to another's.
pub const MEMBER_ROW_GAP: f32 = 1.;
/// A members list's row (MEMBER_ROW_TRIGGER's h-11), within its 8 px margins.
const MEMBER_ROW_HEIGHT: f32 = 44.;
/// MEMBER_ROW: a members list's row with the gap below it, the stride its rows in view and its spacers are counted by.
pub const MEMBER_ROW: f32 = MEMBER_ROW_HEIGHT + MEMBER_ROW_GAP;
/// GROUP_HEADING: a group's heading in a members list (its h-9).
pub const GROUP_HEADING: f32 = 36.;
const ROW_MARGIN: f32 = 8.;
/// PersonButton's avatar in a members list (its `sm` size).
pub const MEMBER_AVATAR: f32 = 35.;
/// MemberBanner behind a row of the column: the row's width.
const BANNER_W: f32 = MEMBERS_COLUMN - 2. * ROW_MARGIN;

#[derive(Clone)]
pub struct Member {
    pub user_id: String,
    /// Their member ID in the Space (None in a conversation), which a role and a kick go by.
    pub member_id: Option<String>,
    pub name: String,
    /// The account's own name (raw_username), and its banner.
    pub username: String,
    pub banner: Option<String>,
    pub avatar: Option<String>,
    pub status: u8,
    pub mobile: bool,
    pub roles: Vec<GatewayRole>,
    pub owner: bool,
    pub bot: bool,
    /// Their custom status (customStatusOf), each None when they have none.
    pub status_text: Option<String>,
    pub status_emoji: Option<String>,
}

/// gatewaySpaceToMembers: the Space's members as the lists draw them.
pub fn space_members(space: &Space, st: &State) -> Vec<Member> {
    space
        .members
        .iter()
        .filter_map(|m| {
            let u = space.users.iter().find(|u| u.id == m.user_id)?;
            let role_ids = space.member_roles.get(&m.user_id).cloned().unwrap_or_default();
            let roles = space.roles.iter().filter(|r| role_ids.contains(&r.id) && r.id != space.id).cloned().collect();
            Some(Member {
                user_id: u.id.clone(),
                member_id: Some(m.id.clone()),
                name: m.alias.clone().or_else(|| u.alias.clone()).unwrap_or_else(|| u.username.clone()),
                username: u.username.clone(),
                banner: avatar_url(u.banner.as_deref()),
                avatar: avatar_url(u.avatar.as_deref()),
                status: st.member_status(&u.id, &space.id, u.is_bot),
                mobile: st.mobile_only(&u.id),
                roles,
                owner: u.id == space.owner_id,
                bot: u.is_bot,
                status_text: u.status_text.clone(),
                status_emoji: u.status_emoji.clone(),
            })
        })
        .collect()
}

/// memberGroups: in a Space, the online members under their highest hoisted role, the rest online under Online, then
/// everyone offline; each group by name, an empty one left out.
pub fn member_groups(members: &[Member]) -> Vec<(String, Vec<Member>)> {
    member_groups_in(members, true)
}

/// memberGroups for a Space (roles) or a conversation (Online, Do not disturb, then Offline).
pub fn member_groups_in(members: &[Member], in_space: bool) -> Vec<(String, Vec<Member>)> {
    if !in_space {
        let groups = vec![
            // Online holds the away too, as only do not disturb has a group of its own (desktop#775).
            (t("people_presence_online"), members.iter().filter(|m| m.status == 1 || m.status == 3).cloned().collect::<Vec<_>>()),
            (t("people_presence_dnd"), members.iter().filter(|m| m.status == 2).cloned().collect()),
            (t("people_presence_offline"), members.iter().filter(|m| m.status == 0).cloned().collect()),
        ];
        return groups
            .into_iter()
            .filter(|(_, l)| !l.is_empty())
            .map(|(title, mut l)| {
                l.sort_by_key(|m| m.name.to_lowercase());
                (title, l)
            })
            .collect();
    }
    let online: Vec<&Member> = members.iter().filter(|m| m.status != 0).collect();
    let mut by_role: Vec<(GatewayRole, Vec<Member>)> = vec![];
    let mut rest = vec![];
    for m in online {
        let top = m.roles.iter().filter(|r| r.hoisted).max_by_key(|r| r.position);
        match top {
            Some(role) => match by_role.iter_mut().find(|(r, _)| r.id == role.id) {
                Some((_, list)) => list.push(m.clone()),
                None => by_role.push((role.clone(), vec![m.clone()])),
            },
            None => rest.push(m.clone()),
        }
    }
    by_role.sort_by(|a, b| b.0.position.cmp(&a.0.position));
    let mut groups: Vec<(String, Vec<Member>)> = by_role.into_iter().map(|(r, l)| (r.name, l)).collect();
    groups.push((t("people_presence_online"), rest));
    groups.push((t("people_presence_offline"), members.iter().filter(|m| m.status == 0).cloned().collect()));
    groups
        .into_iter()
        .filter(|(_, l)| !l.is_empty())
        .map(|(title, mut l)| {
            l.sort_by_key(|m| m.name.to_lowercase());
            (title, l)
        })
        .collect()
}

/// nameColor: the highest coloured role's colour (a gradient's first stop: GPUI text takes one colour).
pub fn name_color(m: &Member) -> Option<Hsla> {
    let top = m.roles.iter().filter(|r| r.color_from.is_some()).max_by_key(|r| r.position)?;
    top.color_from.map(|c| gpui::rgb(c as u32).into())
}

/// shownRows: the rows of each group a view of the members list shows, from `top` to `bottom` px of the list, with
/// `overscan` rows more on each side: [start, end) for each group, in the list's order, whose sizes are `sizes` (#327).
/// Its rows are `row` px tall, each group's under a GROUP_HEADING heading.
pub fn shown_rows(sizes: &[usize], top: f32, bottom: f32, overscan: usize, row: f32) -> Vec<(usize, usize)> {
    let mut at = 0.;
    sizes
        .iter()
        .map(|&n| {
            let rows = at + GROUP_HEADING;
            at = rows + n as f32 * row;
            // Math.max(0, …) of a count that can be negative, then Math.min(n, …).
            let place = |rows_in: f32, extra: f32| (rows_in + extra).max(0.).min(n as f32) as usize;
            let start = place(((top - rows) / row).floor(), -(overscan as f32));
            let end = place(((bottom - rows) / row).ceil(), overscan as f32);
            (start, end.max(start))
        })
        .collect()
}

fn overline(text: String, th: &Theme) -> Div {
    div().h(px(GROUP_HEADING)).flex_none().flex().items_end().px(px(16.)).pb(px(6.)).text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(text.to_uppercase())
}

impl AppView {
    /// The bar's members button over a Space's room: the rooms' column's toggle where the pane has room for it, else the
    /// popover (MembersButton).
    pub(crate) fn members_button(&mut self, space: &Space, room: &str, roomy: bool, cx: &mut Context<Self>) -> AnyElement {
        let column_open = roomy && self.layout.members_column.rooms;
        self.members_button_of(roomy.then_some(false), column_open, MembersOf::Space(space.id.clone()), t("people_members_title"), Some(room.to_string()), cx)
    }

    /// MembersButton over any chat's members: the members' icon alone, an icon button the size and look of the pins'
    /// beside it (#776). It had the word too, which made it too big a button for what it does, and a few of the members'
    /// faces before that, which read as people to press rather than as the list's button. With a column (`Some(group)`)
    /// it toggles the rooms' column or the groups', its tooltip saying what a press does; without one (a DM, a narrow
    /// pane) it opens the member list in a popover under it, its right edge at the button's, its tooltip its name: the
    /// members and how many are online. It is the last of a chat's actions, right before the pane's More.
    pub(crate) fn members_button_of(&mut self, column: Option<bool>, column_open: bool, of: MembersOf, title: String, room: Option<String>, cx: &mut Context<Self>) -> AnyElement {
        let popover_open = column.is_none() && self.members_popover.as_ref().is_some_and(|p| p.of == of);
        let column_open = column_open || popover_open;
        let bounds = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::<gpui::Pixels>::default()));
        let (b, tip_of) = (bounds.clone(), of.clone());
        let on_click = cx.listener(move |this, _, _, cx| {
            let Some(group) = column else {
                this.members_popover = if this.members_popover.as_ref().is_some_and(|p| p.of == of) {
                    None
                } else {
                    Some(MembersPopover { of: of.clone(), room: room.clone(), title: title.clone(), anchor: bounds.get() })
                };
                cx.notify();
                return;
            };
            if group {
                this.layout.members_column.groups = !this.layout.members_column.groups;
                crate::shell::edge::save_layout_prefs(&this.layout);
                cx.notify();
                return;
            }
            this.layout.members_column.rooms = !this.layout.members_column.rooms;
            crate::shell::edge::save_layout_prefs(&this.layout);
            cx.notify();
        });
        // Pressed while the column or the popover is open.
        ui::icon_button("members-button", "users", ui::Size::Md, column_open, false, on_click, cx)
            .relative()
            // The button's own box, which the popover's right edge goes by.
            .child(gpui::canvas(move |at, _, _| b.set(at), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .tooltip(move |window, cx| {
                let text = match column {
                    None => {
                        let st = crate::store::store(cx).read(cx).state.clone();
                        tv("people_members_label", &[("online", members_of(&tip_of, &st).map_or(0, |m| m.iter().filter(|m| m.status != 0).count()).into())])
                    }
                    Some(_) if column_open => t("people_members_hide"),
                    Some(_) => t("people_members_show"),
                };
                ui::tooltip::tip(text, None)(window, cx)
            })
            .into_any_element()
    }

    /// MembersColumn with its panel: the head (Members, how many online), then the list's groups.
    pub(crate) fn members_column(&mut self, space: &Space, room: Option<String>, place: &str, cx: &mut Context<Self>) -> AnyElement {
        let space_id = space.id.clone();
        crate::store::store(cx).update(cx, |s, cx| s.load_space_members_once(&space_id, cx));
        let st = crate::store::store(cx).read(cx).state.clone();
        let members = space_members(space, &st);
        self.members_column_of(members, Some(space.id.clone()), room, place, cx)
    }

    /// `place` names the list, whose scroll is kept under it (`members_panel`).
    pub(crate) fn members_column_of(&mut self, members: Vec<Member>, space: Option<String>, room: Option<String>, place: &str, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let ground = th.c.bg;
        div()
            .w(px(MEMBERS_COLUMN))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .overflow_hidden()
            .border_l_1()
            .border_color(th.c.line)
            .child(self.members_panel(members, space, room, place, t("people_members_title"), ground, cx))
            .into_any_element()
    }

    /// MembersPanel: the head (its title, how many online), then MemberList's groups, on `ground` (the pane's colour,
    /// or the popover's), whose colour offline names and status rings take. A member's profile opens at its left.
    /// Only the rows in view are drawn, with some more on each side, between spacers that keep the list's height
    /// (MemberList's shownRows, #327): `place` names the list, whose scroll says which rows those are.
    pub(crate) fn members_panel(&mut self, members: Vec<Member>, space: Option<String>, room: Option<String>, place: &str, title: String, ground: gpui::Hsla, cx: &mut Context<Self>) -> gpui::Div {
        let th = theme(cx).clone();
        let in_space = space.is_some();
        // The row whose profile is open stays lit, as its trigger's open state.
        let open_profile = self.profile.as_ref().filter(|p| !p.right).map(|p| p.user.clone());
        // The column's box, for the profile that opens at its left.
        let bounds = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::<gpui::Pixels>::default()));
        let online = members.iter().filter(|m| m.status != 0).count();
        let st = crate::store::store(cx).read(cx).state.clone();
        let now = crate::common::now_ms();
        let emoji_names = crate::chat::emoji_data::emoji_names(&st);
        // Who's typing in the list's chat, whose avatar says it in place of their presence: the others as its tabs and rows
        // show them (typingNow), and the user on their own row, the one place their own typing shows (ownTyping).
        let mut typers = room.as_ref().map(|r| crate::shell::typing::typers_at(&st, r, now)).unwrap_or_default();
        let own = room.as_ref().and_then(|r| crate::store::store(cx).read(cx).own_typing.recording(r, now));
        if let (Some(me), Some(recording)) = (st.me(), own) {
            typers.push(crate::store::state::Typer { user_id: me.to_string(), name: String::new(), recording, at: now });
        }
        let groups = member_groups_in(&members, in_space);
        // The part of the list in view: from where it's scrolled to (within what it holds now, as GPUI keeps the scroll
        // only once this is drawn), as far down as the window is tall. The list's own height is measured as it's laid
        // out, a frame late: a window made taller in one step would show blank rows under the last ones drawn.
        let scroll = self.member_scrolls.entry(place.to_string()).or_default().clone();
        let content: f32 = groups.iter().map(|(_, g)| GROUP_HEADING + g.len() as f32 * MEMBER_ROW).sum();
        let top = (-f32::from(scroll.offset().y)).clamp(0., (content - f32::from(scroll.bounds().size.height)).max(0.));
        let bottom = top + self.main_bounds.map(|b| f32::from(b.size.height)).unwrap_or(1200.);
        let windows = shown_rows(&groups.iter().map(|(_, g)| g.len()).collect::<Vec<_>>(), top, bottom, 10, MEMBER_ROW);
        // A profile whose row left the view closes with it, as the source's does.
        if let Some(open) = open_profile.as_ref().filter(|_| self.profile.as_ref().is_some_and(|p| !p.right && !p.below)) {
            let in_list = groups.iter().any(|(_, g)| g.iter().any(|m| &m.user_id == open));
            let shown = groups.iter().zip(&windows).any(|((_, g), &(start, end))| g[start..end].iter().any(|m| &m.user_id == open));
            if in_list && !shown {
                let (open, view) = (open.clone(), cx.entity().downgrade());
                cx.defer(move |cx| {
                    let _ = view.update(cx, |this, cx| {
                        if this.profile.as_ref().is_some_and(|p| p.user == open) {
                            this.profile = None;
                            cx.notify();
                        }
                    });
                });
            }
        }
        // The rows sit one under another at their own height (flex_none): the list scrolls, it doesn't squeeze them.
        let mut list = div().id("members-list").track_scroll(&scroll).min_h_0().flex_1().overflow_y_scroll().pb(px(8.)).flex().flex_col();
        for ((title, group), (start, end)) in groups.into_iter().zip(windows) {
            let count = group.len();
            list = list.child(overline(tv("people_members_group", &[("group", title.into()), ("count", count.into())]), &th));
            if start > 0 {
                list = list.child(div().flex_none().h(px(start as f32 * MEMBER_ROW)));
            }
            for m in group.into_iter().skip(start).take(end - start) {
                let offline = m.status == 0;
                let hover = th.c.hover;
                // getMemberColorStyle: an offline name is its colour mixed 60% into the list's ground, not an opacity.
                let color = name_color(&m).unwrap_or(th.c.ink);
                let ink = if offline { crate::theme::mix(color, ground, 0.6) } else { color };
                list = list.child(
                    div()
                        .id(SharedString::from(format!("member-{}", m.user_id)))
                        .mx(px(ROW_MARGIN))
                        .flex_none()
                        .h(px(MEMBER_ROW_HEIGHT))
                        .mb(px(MEMBER_ROW_GAP))
                        .flex()
                        .items_center()
                        .gap(px(16.))
                        .px(px(8.))
                        .rounded(radius::ROW)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .when(open_profile.as_deref() == Some(m.user_id.as_str()), |d| d.bg(hover))
                        // MEMBER_ROW_TRIGGER: the profile's Popover.Trigger, a button, so a tab stop with the global
                        // ring; its right-click menu opens from the menu key too.
                        .focus_stop(radius::ROW, None)
                        .menu({
                            let (b, m, space, room) = (bounds.clone(), m.clone(), space.clone(), room.clone());
                            cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                let st = crate::store::store(cx).read(cx).state.clone();
                                let sp = space.as_ref().and_then(|id| st.space(id));
                                let person = crate::chat::member_menu::person_of(&m.user_id, m.member_id.as_deref(), &m.name, m.bot, sp);
                                let state = crate::chat::member_menu::MemberMenuState::new(person, space.clone(), room.clone(), gpui::point(b.get().origin.x + px(9.), ev.position.y - px(20.)), false);
                                this.open_member_menu(state, ev.position, cx);
                            })
                        })
                        .on_click({
                            let (b, user, space) = (bounds.clone(), m.user_id.clone(), space.clone());
                            cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                                let at = ev.position();
                                this.open_profile(&user, space.clone(), gpui::point(b.get().origin.x + px(9.), at.y - px(20.)), false, cx);
                                // The row is its trigger, which the focus goes back to as it closes.
                                if let Some(p) = this.profile.as_mut() {
                                    p.anchored = false;
                                }
                            })
                        })
                        .relative()
                        // MemberBanner: the member's banner faintly behind the row, fading in from its middle to its
                        // right edge (the source's mask), the name's side on the row's own colour. It clips itself:
                        // the row's own clip would hide the ring the row's focus draws round it.
                        .children(m.banner.clone().map(|src| {
                            div()
                                .absolute()
                                .inset_0()
                                .overflow_hidden()
                                .rounded(radius::ROW)
                                .child(crate::ui::picture::picture(src, BANNER_W, MEMBER_ROW_HEIGHT, gpui::ObjectFit::Cover).absolute().inset_0().w(px(BANNER_W)).h(px(MEMBER_ROW_HEIGHT)).opacity(if offline { 0.15 } else { 0.25 }))
                                .child(div().absolute().inset_0().bg(gpui::linear_gradient(90., gpui::linear_color_stop(ground, 0.4), gpui::linear_color_stop(crate::theme::mix_alpha(ground, 0.), 0.9))))
                        }))
                        .child({
                            let typing = typers.iter().find(|tp| tp.user_id == m.user_id);
                            div()
                                .relative()
                                .flex_none()
                                .when(offline, |d| d.opacity(0.6))
                                .child(avatar(SharedString::from(format!("col-av-{}", m.user_id)), m.avatar.clone(), &m.name, MEMBER_AVATAR))
                                .children(match typing {
                                    // The typing bubble: three dots, or a microphone while recording, ringed in the ground.
                                    Some(tp) => Some(div()
                                        .absolute()
                                        .right(px(-2.))
                                        .bottom(px(-2.))
                                        .w(px(16.))
                                        .h(px(12.))
                                        .rounded_full()
                                        .border_2()
                                        .border_color(ground)
                                        .bg(th.c.secondary_fill)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(2.))
                                        .when(tp.recording, |d| d.child(crate::shell::typing::recording_mic("bubble", 8., th.c.danger)))
                                        .when(!tp.recording, |d| d.children(crate::shell::typing::typing_dots("bubble", 2., 2., th.c.ink2)))
                                        .into_any_element()),
                                    // An offline member has no dot, as the Offline heading says it (PersonButton's
                                    // offlineDot, desktop#773).
                                    None if offline => None,
                                    None => Some(status_dot(m.status, m.mobile, Dot::Avatar(MEMBER_AVATAR), ground, &th).absolute().right(px(-2.)).bottom(px(-2.)).into_any_element()),
                                })
                        })
                        .child({
                            // The line under the name: the member's first activity shown.
                            let activity = crate::activity::shown_activities(st.activities.get(&m.user_id), now as f64).into_iter().next().map(|a| {
                                if crate::activity::is_spotify(&a) {
                                    t("people_activity_spotify")
                                } else {
                                    let name = a["name"].as_str().unwrap_or("").to_string();
                                    match a["state"].as_str().filter(|s| !s.is_empty()) {
                                        Some(state) => format!("{name} — {state}"),
                                        None => name,
                                    }
                                }
                            });
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .text_size(px(13.5))
                                        .line_height(px(20.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(ink)
                                        .child(div().truncate().child(m.name.clone()))
                                        .when(m.bot, |d| {
                                            d.child(div().px(px(4.)).rounded(px(5.)).bg(th.c.secondary_fill).text_size(px(9.5)).line_height(px(14.)).font_weight(FontWeight::BOLD).text_color(th.c.ink2).when(offline, |d| d.opacity(0.6)).child(t("people_tag_bot")))
                                        })
                                        .when(m.owner, |d| d.child(ui::lucide("crown", 13., th.c.crown).when(offline, |s| s.opacity(0.6))))
                                        // Their custom status's emoji after their name and tags, dimmed with them (#845).
                                        .children(crate::chat::markdown::status_emoji_after_name(SharedString::from(format!("mem-se-{}", m.user_id)), m.status_text.as_deref(), m.status_emoji.as_deref(), &emoji_names, 13.5).map(|e| e.when(offline, |e| e.opacity(0.6)))),
                                )
                                // Clamped to one line, not a no-wrap ellipsis: GPUI 0.2.2 measures that before the row has a
                                // width, and clips it there instead.
                                // What they wrote of themselves, else what they're doing: one line, as the row's height
                                // holds it (desktop#694). Their status's emoji is after their name (#845), so the line has
                                // its text alone, and a status that is an emoji alone leaves it to what they're doing.
                                .children(match crate::chat::markdown::custom_status(m.status_text.as_deref(), None, &emoji_names, 11.5, th.c.ink2, &th, 0, true) {
                                    Some(status) => Some(div().w_full().h(px(16.)).overflow_hidden().line_height(px(16.)).child(status).into_any_element()),
                                    None => activity.map(|line| div().w_full().h(px(16.)).overflow_hidden().line_clamp(1).text_ellipsis().text_size(px(11.5)).line_height(px(16.)).text_color(th.c.ink2).child(line).into_any_element()),
                                })
                        }),
                );
            }
            if end < count {
                list = list.child(div().flex_none().h(px((count - end) as f32 * MEMBER_ROW)));
            }
        }
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .text_color(th.c.ink)
            .relative()
            .child({
                let b = bounds.clone();
                gpui::canvas(move |at, _, _| b.set(at), |_, _, _, _| {}).absolute().size_full()
            })
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .px(px(16.))
                    .pt(px(14.))
                    .pb(px(4.))
                    .child(div().min_w_0().truncate().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().flex_none().text_size(px(12.)).text_color(th.c.ink2).child(tv("people_members_online", &[("count", online.into())]))),
            )
            .child(list)
    }
}

/// Whose members a popover lists.
#[derive(Clone, Debug, PartialEq)]
pub enum MembersOf {
    Space(String),
    Conversation(String),
}

/// The members a popover lists, and its button counts the online ones of: a Space's or a conversation's, none once it's
/// gone.
pub fn members_of(of: &MembersOf, st: &State) -> Option<Vec<Member>> {
    match of {
        MembersOf::Space(id) => st.space(id).map(|sp| space_members(sp, st)),
        MembersOf::Conversation(id) => st.conversations.iter().find(|c| &c.id == id).map(|c| conversation_members(c, st)),
    }
}

/// MembersButton's popover, open: whose members, the text room Mention writes in, its heading, and the button.
pub struct MembersPopover {
    pub of: MembersOf,
    pub room: Option<String>,
    pub title: String,
    pub anchor: gpui::Bounds<gpui::Pixels>,
}

impl AppView {
    /// The members popover: under its button (side bottom, align end, 8 px away), min(340, the window less 20) wide, up
    /// to min(560 px, 72% of the window) tall.
    pub(crate) fn members_popover_view(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.members_popover.as_ref()?;
        let (of, room, title, anchor) = (p.of.clone(), p.room.clone(), p.title.clone(), p.anchor);
        let th = theme(cx).clone();
        let st = crate::store::store(cx).read(cx).state.clone();
        let members = members_of(&of, &st)?;
        let space = match &of {
            MembersOf::Space(id) => Some(id.clone()),
            MembersOf::Conversation(_) => None,
        };
        let vp = window.viewport_size();
        let w = (f32::from(vp.width) - 20.).min(340.);
        let h = (f32::from(vp.height) * 0.72).min(560.);
        let left = (f32::from(anchor.origin.x + anchor.size.width) - w).max(10.);
        // MemberList's surface="popover": its status rings, offline names and banners' fade take the pop ring, the
        // card's colour (#808).
        let panel = self.members_panel(members, space, room, "popover", title, th.c.pop_ring, cx);
        let popover = div()
            .id("members-popover")
            .absolute()
            .left(px(left))
            .top(anchor.origin.y + anchor.size.height + px(8.))
            .w(px(w))
            .max_h(px(h))
            .h(px(h))
            .occlude()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(20.))
            // FLOATING_CARD (#808), its edge a border inside its box, as the source's popover has it since #800,
            // whose list keeps its own padding.
            .bg(th.c.card)
            .shadow(th.shadow.float.clone())
            .border_1()
            .border_color(th.c.line)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                // A member's menu over it takes the press first.
                if this.a_menu_is_open() {
                    return;
                }
                this.members_popover = None;
                cx.notify();
            }))
            // Esc closes it, as a Popover's does.
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.members_popover = None;
                    cx.notify();
                }
            }))
            .child(panel);
        // float-in and fade-in, and float-out once it's closed (#400). Its Popover keeps the focus (#267).
        Some(crate::motion::surface(crate::motion::Surface::Float, "members-popover-shown", crate::ui::focus::scope(popover, crate::ui::focus::Opens::First)))
    }
}

/// A conversation's members as the lists draw them (gatewaySpaceToMembers for a conversation): their presence as the
/// gateway gave it, no roles, the owner crowned in a group.
pub fn conversation_members(conv: &crate::model::Conversation, st: &State) -> Vec<Member> {
    conv.members
        .iter()
        .map(|m| Member {
            user_id: m.user_id.clone(),
            member_id: None,
            name: m.user.alias.clone().unwrap_or_else(|| m.user.username.clone()),
            username: m.user.username.clone(),
            banner: avatar_url(m.user.banner.as_deref()),
            avatar: avatar_url(m.user.avatar.as_deref()),
            status: if st.statuses.contains_key(&m.user_id) { st.status_of(&m.user_id) } else { m.status_id.unwrap_or(0) },
            mobile: st.mobile_only(&m.user_id),
            roles: vec![],
            owner: conv.kind == 2 && m.user_id == conv.owner_id,
            bot: m.user.is_bot.unwrap_or(false),
            status_text: m.user.status_text.clone(),
            status_emoji: m.user.status_emoji.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // desktop#770: members' rows touched, and two banners one after the other read as one block. A row is 44 px, with a
    // 1 px gap below it, outside the banner; the rows in view and the spacers go by the stride, row and gap, or the rows
    // below the top spacer would move a px each time one left the view.
    #[test]
    fn a_row_is_44_px_with_a_1_px_gap_below_it_and_the_list_counts_both() {
        assert_eq!((MEMBER_ROW_HEIGHT, MEMBER_ROW_GAP, MEMBER_ROW), (44., 1., 45.));
        let src = include_str!("members.rs").replace("\r\n", "\n");
        // The code, without these tests, which name what they look for.
        let code = &src[..src.find("mod tests {").unwrap()];
        assert!(code.contains(".h(px(MEMBER_ROW_HEIGHT))\n                        .mb(px(MEMBER_ROW_GAP))"));
        // The banner is the row's height, the gap outside it.
        assert!(code.contains("picture(src, BANNER_W, MEMBER_ROW_HEIGHT, gpui::ObjectFit::Cover)"));
        // A group of 10 rows under its heading is 10 strides tall.
        assert_eq!(shown_rows(&[10], 0., GROUP_HEADING + 10. * MEMBER_ROW, 0, MEMBER_ROW), vec![(0, 10)]);
    }

    // lib/members.test.ts's shownRows cases.
    #[test]
    fn the_rows_in_view_and_the_overscan_on_each_side_for_one_group() {
        assert_eq!(shown_rows(&[1000], 0., 600., 10, MEMBER_ROW), vec![(0, ((600. - GROUP_HEADING) / MEMBER_ROW).ceil() as usize + 10)]);
        let top = GROUP_HEADING + 500. * MEMBER_ROW;
        assert_eq!(shown_rows(&[1000], top, top + 400., 10, MEMBER_ROW), vec![(490, 500 + (400. / MEMBER_ROW).ceil() as usize + 10)]);
        // The end of the list.
        assert_eq!(shown_rows(&[1000], GROUP_HEADING + 995. * MEMBER_ROW, GROUP_HEADING + 1000. * MEMBER_ROW, 10, MEMBER_ROW), vec![(985, 1000)]);
    }

    #[test]
    fn each_group_by_its_own_place_a_group_out_of_view_showing_none() {
        let second = GROUP_HEADING + 100. * MEMBER_ROW;
        let shown = shown_rows(&[100, 100], second + GROUP_HEADING + 50. * MEMBER_ROW, second + GROUP_HEADING + 60. * MEMBER_ROW, 5, MEMBER_ROW);
        assert_eq!(shown, vec![(100, 100), (45, 65)]);
        // A view above the second group shows none of it.
        assert_eq!(shown_rows(&[100, 100], 0., 400., 5, MEMBER_ROW)[1], (0, 0));
    }

    #[test]
    fn rows_of_another_height() {
        assert_eq!(shown_rows(&[1000], 0., 600., 10, 40.), vec![(0, ((600. - GROUP_HEADING) / 40.).ceil() as usize + 10)]);
        let top = GROUP_HEADING + 500. * 40.;
        assert_eq!(shown_rows(&[1000], top, top + 400., 10, 40.), vec![(490, 500 + 10 + 10)]);
    }

    #[test]
    fn an_empty_group_and_a_view_of_nothing() {
        assert_eq!(shown_rows(&[0, 3], 0., 1000., 10, MEMBER_ROW), vec![(0, 0), (0, 3)]);
        assert_eq!(shown_rows(&[], 0., 1000., 10, MEMBER_ROW), vec![]);
    }

    // desktop#776: the bar's members button is the members' icon alone, an icon button as the pins' beside it, pressed
    // while its column or its popover is open. With a column its tooltip says what a press does; with the popover it is
    // its name, the members and how many are online.
    #[test]
    fn the_members_button_is_the_icon_alone_as_the_pins_button() {
        let src = |s: &str| s.replace("\r\n", "\n");
        let button = src(include_str!("members.rs"));
        assert!(button.contains("ui::icon_button(\"members-button\", \"users\", ui::Size::Md, column_open, false, on_click, cx)"));
        assert!(!button.contains(&[".child(t(\"people_members_title\"))", "\n            .into_any_element()"].concat()));
        assert!(src(include_str!("conversation.rs")).contains("ui::icon_button(SharedString::from(format!(\"pins-{leaf}\")), \"pin\", ui::Size::Md, pins_open, false,"));
        assert!(button.contains("None => {\n                        let st = crate::store::store(cx).read(cx).state.clone();\n                        tv(\"people_members_label\""));
        assert_eq!(tv("people_members_label", &[("online", 2usize.into())]), "Members, 2 online");
        assert_eq!([t("people_members_show"), t("people_members_hide")], ["Show members", "Hide members"]);
    }

    // desktop#845: a member's custom status's emoji goes after their name, the BOT tag and the crown, dimmed with them
    // offline, and the line under the name keeps the status's text alone, an emoji alone leaving it to what they do.
    #[test]
    fn a_members_status_emoji_follows_their_name_and_tags() {
        let src = include_str!("members.rs").replace("\r\n", "\n");
        let row = &src[src.find(".child(div().truncate().child(m.name.clone()))").unwrap()..src.find("if end < count {").unwrap()];
        let at = |s: &str| row.find(s).unwrap();
        let (bot, crown, emoji, line) = (at("people_tag_bot"), at("\"crown\""), at("status_emoji_after_name("), at("custom_status(m.status_text.as_deref(), None,"));
        assert!(bot < crown && crown < emoji && emoji < line);
        assert!(row.contains("&emoji_names, 13.5).map(|e| e.when(offline, |e| e.opacity(0.6)))"));
    }

    // desktop#775: away is online. In a conversation, which has no roles, the away are under Online with the online,
    // do not disturb has its group and offline is last; in a Space they're online with the rest.
    #[test]
    fn away_members_are_online() {
        let member = |name: &str, status: u8| Member { user_id: name.into(), member_id: None, name: name.into(), username: name.into(), banner: None, avatar: None, status, mobile: false, roles: vec![], owner: false, bot: false, status_text: None, status_emoji: None };
        let members = [member("ana", 1), member("bob", 3), member("dave", 2), member("eve", 0)];
        let names = |groups: Vec<(String, Vec<Member>)>| groups.into_iter().map(|(title, list)| (title, list.into_iter().map(|m| m.name).collect::<Vec<_>>())).collect::<Vec<_>>();
        let (online, dnd, offline) = (t("people_presence_online"), t("people_presence_dnd"), t("people_presence_offline"));
        assert_eq!(names(member_groups_in(&members, false)), [(online.clone(), vec!["ana".to_string(), "bob".into()]), (dnd, vec!["dave".into()]), (offline.clone(), vec!["eve".into()])]);
        assert_eq!(names(member_groups_in(&members, true)), [(online, vec!["ana".to_string(), "bob".into(), "dave".into()]), (offline, vec!["eve".into()])]);
    }
}
