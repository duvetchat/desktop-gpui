//! MembersColumn, MembersPanel, MemberList and MembersButton, with lib/members.ts's memberGroups and memberFaces and
//! lib/name-colors.ts's nameColor: a Space's members at the pane's right (240 px), under their highest hoisted role
//! while online, the other online ones under Online, everyone offline under Offline, each by name; and the bar's faces
//! that open and close the column, which each kind of chat keeps in the layout prefs.
use gpui::{
    AnyElement, Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::*, px,
};

use crate::common::avatar_url;
use crate::i18n::{t, tv};
use crate::model::{GatewayRole, Space};
use crate::shell::AppView;
use crate::shell::sidebar::status_dot;
use crate::store::state::State;
use crate::theme::{Theme, radius, theme};
use crate::ui::{self, avatar::avatar};

/// MEMBERS_COLUMN_MIN_PANE: under it a pane's members open in a popover instead.
pub const MEMBERS_COLUMN_MIN_PANE: f32 = 700.;
/// MEMBER_FACES: the bar's faces before "+N".
pub const MEMBER_FACES: usize = 4;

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
            (t("people_presence_online"), members.iter().filter(|m| m.status == 1).cloned().collect::<Vec<_>>()),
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

fn overline(text: String, th: &Theme) -> Div {
    div().h(px(36.)).flex().items_end().px(px(16.)).pb(px(6.)).text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(text.to_uppercase())
}

impl AppView {
    /// The bar's faces over a Space's text room: the rooms' column's toggle where the pane has room for it, else the
    /// popover (MembersButton).
    pub(crate) fn members_button(&mut self, space: &Space, room: &str, roomy: bool, cx: &mut Context<Self>) -> AnyElement {
        let st = crate::store::store(cx).read(cx).state.clone();
        let members = space_members(space, &st);
        let column_open = roomy && self.layout.members_column.rooms;
        self.members_button_of(members, roomy.then_some(false), column_open, MembersOf::Space(space.id.clone()), t("people_members_title"), Some(room.to_string()), cx)
    }

    /// MembersButton over any chat's members: with a column (`Some(group)`) it toggles the rooms' column or the groups';
    /// without one (a DM, a narrow pane) it opens the member list in a popover under it, its right edge at the button's.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn members_button_of(&mut self, members: Vec<Member>, column: Option<bool>, column_open: bool, of: MembersOf, title: String, room: Option<String>, cx: &mut Context<Self>) -> AnyElement {
        let popover_open = column.is_none() && self.members_popover.as_ref().is_some_and(|p| p.of == of);
        let column_open = column_open || popover_open;
        let bounds = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::<gpui::Pixels>::default()));
        let th = theme(cx).clone();
        let mut ordered: Vec<&Member> = members.iter().filter(|m| m.status != 0).collect();
        ordered.extend(members.iter().filter(|m| m.status == 0));
        let faces: Vec<&Member> = ordered.iter().take(MEMBER_FACES).copied().collect();
        let more = members.len().saturating_sub(faces.len());
        let hover = th.c.hover;
        let mut stack = div().flex().items_center();
        for (i, m) in faces.iter().enumerate() {
            stack = stack.child(
                div()
                    .relative()
                    .when(i > 0, |d| d.ml(px(-6.)))
                    .when(m.status == 0, |d| d.opacity(0.6))
                    .child(avatar(SharedString::from(format!("bar-face-{}", m.user_id)), m.avatar.clone(), &m.name, 18.))
                    .child(ui::ring(2., if column_open { th.c.accent_tint } else { th.c.bg }, px(9.))),
            );
        }
        div()
            .id("members-button")
            .h(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(7.))
            .pr(px(9.))
            .rounded(radius::TILE)
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(th.c.ink2)
            .cursor_pointer()
            .when(column_open, |d| d.bg(th.c.accent_tint))
            .when(!column_open, |d| d.hover(move |s| s.bg(hover)))
            .tooltip(ui::tooltip::tip(match column {
                None => t("people_members_title"),
                Some(_) if column_open => t("people_members_hide"),
                Some(_) => t("people_members_show"),
            }, None))
            .relative()
            .child({
                let b = bounds.clone();
                gpui::canvas(move |at, _, _| b.set(at), |_, _, _, _| {}).absolute().size_full()
            })
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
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
            }))
            .child(if faces.is_empty() { ui::lucide("users", 16., th.c.ink2).into_any_element() } else { stack.into_any_element() })
            .when(more > 0, |d| d.child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(format!("+{more}"))))
            .into_any_element()
    }

    /// MembersColumn with its panel: the head (Members, how many online), then the list's groups.
    pub(crate) fn members_column(&mut self, space: &Space, room: Option<String>, cx: &mut Context<Self>) -> AnyElement {
        let space_id = space.id.clone();
        crate::store::store(cx).update(cx, |s, cx| s.load_space_members_once(&space_id, cx));
        let st = crate::store::store(cx).read(cx).state.clone();
        let members = space_members(space, &st);
        self.members_column_of(members, Some(space.id.clone()), room, cx)
    }

    pub(crate) fn members_column_of(&mut self, members: Vec<Member>, space: Option<String>, room: Option<String>, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let ground = th.c.bg;
        div()
            .w(px(240.))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .overflow_hidden()
            .border_l_1()
            .border_color(th.c.line)
            .child(self.members_panel(members, space, room, t("people_members_title"), ground, cx))
            .into_any_element()
    }

    /// MembersPanel: the head (its title, how many online), then MemberList's groups, on `ground` (the pane's colour,
    /// or the popover's), whose colour offline names and status rings take. A member's profile opens at its left.
    pub(crate) fn members_panel(&mut self, members: Vec<Member>, space: Option<String>, room: Option<String>, title: String, ground: gpui::Hsla, cx: &mut Context<Self>) -> gpui::Div {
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
        // Who's typing in the list's chat (typingNow): their avatar says it in place of their presence.
        let typers: Vec<crate::store::state::Typer> = room.as_ref().and_then(|r| st.typing.get(r)).map(|l| l.iter().filter(|t| now - t.at < crate::store::state::TYPING_TIMEOUT_MS).cloned().collect()).unwrap_or_default();
        let mut list = div().id("members-list").min_h_0().flex_1().overflow_y_scroll().pb(px(8.)).flex().flex_col();
        for (title, group) in member_groups_in(&members, in_space) {
            list = list.child(overline(tv("people_members_group", &[("group", title.into()), ("count", group.len().into())]), &th));
            for m in group {
                let offline = m.status == 0;
                let hover = th.c.hover;
                // getMemberColorStyle: an offline name is its colour mixed 60% into the list's ground, not an opacity.
                let color = name_color(&m).unwrap_or(th.c.ink);
                let ink = if offline { crate::theme::mix(color, ground, 0.6) } else { color };
                list = list.child(
                    div()
                        .id(SharedString::from(format!("member-{}", m.user_id)))
                        .mx(px(8.))
                        .h(px(40.))
                        .flex()
                        .items_center()
                        .gap(px(16.))
                        .px(px(8.))
                        .rounded(radius::ROW)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .when(open_profile.as_deref() == Some(m.user_id.as_str()), |d| d.bg(hover))
                        .on_mouse_down(gpui::MouseButton::Right, {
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
                            })
                        })
                        .relative()
                        .overflow_hidden()
                        // MemberBanner: the member's banner faintly behind the row, fading in from its middle to its
                        // right edge (the source's mask), the name's side on the row's own colour.
                        .children(m.banner.clone().map(|src| {
                            div()
                                .absolute()
                                .inset_0()
                                .child(crate::ui::picture::picture(src, 224., 40., gpui::ObjectFit::Cover).absolute().inset_0().w(px(224.)).h(px(40.)).opacity(if offline { 0.15 } else { 0.25 }))
                                .child(div().absolute().inset_0().bg(gpui::linear_gradient(90., gpui::linear_color_stop(ground, 0.4), gpui::linear_color_stop(crate::theme::mix_alpha(ground, 0.), 0.9))))
                        }))
                        .child({
                            let typing = typers.iter().find(|tp| tp.user_id == m.user_id);
                            div()
                                .relative()
                                .flex_none()
                                .when(offline, |d| d.opacity(0.6))
                                .child(avatar(SharedString::from(format!("col-av-{}", m.user_id)), m.avatar.clone(), &m.name, 30.))
                                .child(match typing {
                                    // The typing bubble: three dots, or a microphone while recording, ringed in the ground.
                                    Some(tp) => div()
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
                                        .when(tp.recording, |d| d.child(ui::lucide("mic", 8., th.c.danger)))
                                        .when(!tp.recording, |d| d.children((0..3).map(|_| div().size(px(2.)).rounded_full().bg(th.c.ink2))))
                                        .into_any_element(),
                                    None => status_dot(m.status, m.mobile, 10., 2., ground, &th).absolute().right(px(-2.)).bottom(px(-2.)).into_any_element(),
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
                                        .when(m.owner, |d| d.child(ui::lucide("crown", 13., th.c.crown).when(offline, |s| s.opacity(0.6)))),
                                )
                                // Clamped to one line, not a no-wrap ellipsis: GPUI 0.2.2 measures that before the row has a
                                // width, and clips it there instead.
                                // What they wrote of themselves, else what they're doing: one line, as the row's height
                                // holds it (desktop#694).
                                .children(match crate::chat::markdown::custom_status(m.status_text.as_deref(), m.status_emoji.as_deref(), &emoji_names, 11.5, th.c.ink2, &th, 0, true) {
                                    Some(status) => Some(div().w_full().h(px(16.)).overflow_hidden().line_height(px(16.)).child(status).into_any_element()),
                                    None => activity.map(|line| div().w_full().h(px(16.)).overflow_hidden().line_clamp(1).text_ellipsis().text_size(px(11.5)).line_height(px(16.)).text_color(th.c.ink2).child(line).into_any_element()),
                                })
                        }),
                );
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
        let (members, space) = match &of {
            MembersOf::Space(id) => match st.space(id) {
                Some(sp) => (space_members(sp, &st), Some(id.clone())),
                None => return None,
            },
            MembersOf::Conversation(id) => match st.conversations.iter().find(|c| &c.id == id) {
                Some(c) => (conversation_members(c, &st), None),
                None => return None,
            },
        };
        let vp = window.viewport_size();
        let w = (f32::from(vp.width) - 20.).min(340.);
        let h = (f32::from(vp.height) * 0.72).min(560.);
        let left = (f32::from(anchor.origin.x + anchor.size.width) - w).max(10.);
        let panel = self.members_panel(members, space, room, title, th.c.bg, cx);
        Some(
            div()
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
                .bg(th.c.bg)
                .child(div().absolute().inset_0().rounded(px(20.)).bg(th.c.glass))
                .shadow(th.shadow.float.clone())
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    // A member's menu over it takes the press first.
                    if this.a_menu_is_open() {
                        return;
                    }
                    this.members_popover = None;
                    cx.notify();
                }))
                .child(panel)
                .into_any_element(),
        )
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
