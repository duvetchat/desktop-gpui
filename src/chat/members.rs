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
                name: m.alias.clone().or_else(|| u.alias.clone()).unwrap_or_else(|| u.username.clone()),
                username: u.username.clone(),
                banner: avatar_url(u.banner.as_deref()),
                avatar: avatar_url(u.avatar.as_deref()),
                status: st.member_status(&u.id, &space.id, u.is_bot),
                mobile: st.mobile_only(&u.id),
                roles,
                owner: u.id == space.owner_id,
                bot: u.is_bot,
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
    /// The bar's faces: the column's toggle, pressed while it's open (MembersButton).
    pub(crate) fn members_button(&mut self, space: &Space, column_open: bool, cx: &mut Context<Self>) -> AnyElement {
        let st = crate::store::store(cx).read(cx).state.clone();
        let members = space_members(space, &st);
        self.members_button_of(members, column_open, false, cx)
    }

    /// MembersButton over any chat's members: a room's toggles the rooms' column, a group's the groups'.
    pub(crate) fn members_button_of(&mut self, members: Vec<Member>, column_open: bool, group: bool, cx: &mut Context<Self>) -> AnyElement {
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
            .tooltip(ui::tooltip::tip(if column_open { t("people_members_hide") } else { t("people_members_show") }, None))
            .on_click(cx.listener(move |this, _, _, cx| {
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
    pub(crate) fn members_column(&mut self, space: &Space, cx: &mut Context<Self>) -> AnyElement {
        let space_id = space.id.clone();
        crate::store::store(cx).update(cx, |s, cx| s.load_space_members_once(&space_id, cx));
        let st = crate::store::store(cx).read(cx).state.clone();
        let members = space_members(space, &st);
        self.members_column_of(members, Some(space.id.clone()), cx)
    }

    pub(crate) fn members_column_of(&mut self, members: Vec<Member>, space: Option<String>, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let in_space = space.is_some();
        // The row whose profile is open stays lit, as its trigger's open state.
        let open_profile = self.profile.as_ref().filter(|p| !p.right).map(|p| p.user.clone());
        // The column's box, for the profile that opens at its left.
        let bounds = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::<gpui::Pixels>::default()));
        let online = members.iter().filter(|m| m.status != 0).count();
        let mut list = div().id("members-list").min_h_0().flex_1().overflow_y_scroll().pb(px(8.)).flex().flex_col();
        for (title, group) in member_groups_in(&members, in_space) {
            list = list.child(overline(tv("people_members_group", &[("group", title.into()), ("count", group.len().into())]), &th));
            for m in group {
                let offline = m.status == 0;
                let hover = th.c.hover;
                // getMemberColorStyle: an offline name is its colour mixed 60% into the list's ground, not an opacity.
                let color = name_color(&m).unwrap_or(th.c.ink);
                let ink = if offline { crate::theme::mix(color, th.c.bg, 0.6) } else { color };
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
                        .on_click({
                            let (b, user, space) = (bounds.clone(), m.user_id.clone(), space.clone());
                            cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                                let at = ev.position();
                                this.open_profile(&user, space.clone(), gpui::point(b.get().origin.x + px(9.), at.y - px(20.)), false, cx);
                            })
                        })
                        .child(
                            div()
                                .relative()
                                .flex_none()
                                .when(offline, |d| d.opacity(0.6))
                                .child(avatar(SharedString::from(format!("col-av-{}", m.user_id)), m.avatar.clone(), &m.name, 30.))
                                .child(status_dot(m.status, m.mobile, 10., 2., th.c.bg, &th).absolute().right(px(-2.)).bottom(px(-2.))),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .text_size(px(13.5))
                                .line_height(px(20.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ink)
                                .child(div().truncate().child(m.name.clone()))
                                .when(m.bot, |d| {
                                    d.child(div().px(px(4.)).rounded(px(5.)).bg(th.c.secondary_fill).text_size(px(9.5)).line_height(px(14.)).font_weight(FontWeight::BOLD).text_color(th.c.ink2).child(t("people_tag_bot")))
                                })
                                .when(m.owner, |d| d.child(ui::lucide("crown", 13., th.c.crown).when(offline, |s| s.opacity(0.6)))),
                        ),
                );
            }
        }
        div()
            .w(px(240.))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .overflow_hidden()
            .border_l_1()
            .border_color(th.c.line)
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
                    .child(div().min_w_0().truncate().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).child(t("people_members_title")))
                    .child(div().flex_none().text_size(px(12.)).text_color(th.c.ink2).child(tv("people_members_online", &[("count", online.into())]))),
            )
            .child(list)
            .into_any_element()
    }
}

/// A conversation's members as the lists draw them (gatewaySpaceToMembers for a conversation): their presence as the
/// gateway gave it, no roles, the owner crowned in a group.
pub fn conversation_members(conv: &crate::model::Conversation, st: &State) -> Vec<Member> {
    conv.members
        .iter()
        .map(|m| Member {
            user_id: m.user_id.clone(),
            name: m.user.alias.clone().unwrap_or_else(|| m.user.username.clone()),
            username: m.user.username.clone(),
            banner: avatar_url(m.user.banner.as_deref()),
            avatar: avatar_url(m.user.avatar.as_deref()),
            status: if st.statuses.contains_key(&m.user_id) { st.status_of(&m.user_id) } else { m.status_id.unwrap_or(0) },
            mobile: st.mobile_only(&m.user_id),
            roles: vec![],
            owner: conv.kind == 2 && m.user_id == conv.owner_id,
            bot: m.user.is_bot.unwrap_or(false),
        })
        .collect()
}
