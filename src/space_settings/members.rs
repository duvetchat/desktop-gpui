//! A Space's Members (SpaceMembers.svelte and SpaceMemberDetails.svelte, #380): its members, found by name, alias,
//! username or ID and by role, sorted by name or by when they joined, only the rows in view mounted; each opens their
//! details: when they joined, their roles as switches within what the user may give, and Kick and Ban. The Space's
//! pages load one after another while the section shows, up to LISTED_MEMBERS_MAX of its users.
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{
    AnyElement, AppContext, Bounds, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Pixels, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder, px,
};

use crate::chat::members::GROUP_HEADING;
use crate::i18n::{t, tv};
use crate::store::store;
use crate::model::{GatewayRole, Space};
use crate::permissions;
use crate::settings::recipes;
use crate::shell::AppView;
use crate::store::member_pages::LISTED_MEMBERS_MAX;
use crate::theme::{faces, radius, theme};
use crate::ui::{self, LitHover, Size, Variant, focus::FocusStop, text_input::{InputEvent, TextInput}, toast::Kind};

/// MANAGED_MEMBER_ROW: a row's height; the heading's above them is the members list's (GROUP_HEADING).
pub const MANAGED_MEMBER_ROW: f32 = 40.;
/// NO_ROLE: the filter's choice of those who hold no role but @everyone.
pub const NO_ROLE: &str = "none";
/// How much of a user ID a search must hold to find them by it.
const ID_SEARCH_MIN: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct ManagedMember {
    pub id: String,
    /// Their member ID, which a role and a kick go by; none for the gateway's own row for the user until their page.
    pub member_id: Option<String>,
    pub name: String,
    pub username: String,
    pub avatar: Option<String>,
    pub is_bot: bool,
    pub is_owner: bool,
    /// The roles they hold, @everyone aside, the highest first.
    pub roles: Vec<GatewayRole>,
    pub joined_at: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Name,
    Newest,
    Oldest,
}

/// managedMembers: those whose user the app holds, as the members list has them.
pub fn managed_members(space: &Space) -> Vec<ManagedMember> {
    let users: HashMap<&str, _> = space.users.iter().map(|u| (u.id.as_str(), u)).collect();
    let roles: HashMap<&str, &GatewayRole> = space.roles.iter().map(|r| (r.id.as_str(), r)).collect();
    space
        .members
        .iter()
        .filter_map(|m| {
            let user = users.get(m.user_id.as_str())?;
            let loaded = m.id != m.user_id;
            let mut held: Vec<GatewayRole> = space.member_roles.get(&user.id).map(|ids| ids.iter().filter_map(|id| roles.get(id.as_str()).copied()).filter(|r| r.id != space.id).cloned().collect()).unwrap_or_default();
            held.sort_by(|a, b| b.position.cmp(&a.position));
            Some(ManagedMember {
                id: user.id.clone(),
                member_id: loaded.then(|| m.id.clone()),
                name: m.alias.clone().or_else(|| user.alias.clone()).unwrap_or_else(|| user.username.clone()),
                username: user.username.clone(),
                avatar: user.avatar.clone(),
                is_bot: user.is_bot,
                is_owner: user.id == space.owner_id,
                roles: held,
                joined_at: (loaded && !m.created_at.is_empty()).then(|| m.created_at.clone()),
            })
        })
        .collect()
}

fn by_name(a: &ManagedMember, b: &ManagedMember) -> std::cmp::Ordering {
    // Intl.Collator with sensitivity "base": case and accents aside.
    let fold = |s: &str| unicode_normalization::UnicodeNormalization::nfd(s).filter(|c| !unicode_normalization::char::is_combining_mark(*c)).collect::<String>().to_lowercase();
    fold(&a.name).cmp(&fold(&b.name)).then_with(|| fold(&a.username).cmp(&fold(&b.username))).then_with(|| a.id.cmp(&b.id))
}

/// findMembers: by name, alias or username (an @ before it aside), or by user ID (whole, or from 8 characters); holding
/// the role picked; by name or by when they joined, those whose date isn't known last.
pub fn find_members(members: &[ManagedMember], query: &str, role: &str, sort: Sort) -> Vec<ManagedMember> {
    let wanted = query.trim().trim_start_matches('@').to_lowercase();
    let by_id = |id: &str| id == wanted || (wanted.chars().count() >= ID_SEARCH_MIN && id.contains(&wanted));
    let mut found: Vec<ManagedMember> = members
        .iter()
        .filter(|m| wanted.is_empty() || m.name.to_lowercase().contains(&wanted) || m.username.to_lowercase().contains(&wanted) || by_id(&m.id.to_lowercase()))
        .filter(|m| role.is_empty() || if role == NO_ROLE { m.roles.is_empty() } else { m.roles.iter().any(|r| r.id == role) })
        .cloned()
        .collect();
    match sort {
        Sort::Name => found.sort_by(by_name),
        Sort::Newest | Sort::Oldest => found.sort_by(|a, b| {
            let (x, y) = (a.joined_at.as_deref().and_then(crate::i18n::parse_rfc3339), b.joined_at.as_deref().and_then(crate::i18n::parse_rfc3339));
            match (x, y) {
                (Some(x), Some(y)) => (if sort == Sort::Newest { y.cmp(&x) } else { x.cmp(&y) }).then_with(|| by_name(a, b)),
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, None) => by_name(a, b),
            }
        }),
    }
    found
}

/// shownRows for the section's one group: [start, end) of its `n` rows of `row` px, from `top` to `bottom` px of the
/// list, with `overscan` more on each side (the members list's, as the source's section uses lib/members.ts's).
pub fn shown_rows(n: usize, top: f32, bottom: f32, overscan: usize, row: f32) -> (usize, usize) {
    crate::chat::members::shown_rows(&[n], top, bottom, overscan, row)[0]
}

/// joinedOn: the day they joined, or none where it isn't known.
pub fn joined_on(joined: Option<&str>) -> Option<String> {
    let secs = crate::i18n::parse_rfc3339(joined?)?;
    Some(crate::i18n::format_date_medium(crate::i18n::local_date(secs)))
}

pub struct MembersForm {
    pub query: Entity<TextInput>,
    pub role: String,
    pub sort: Sort,
    pub picked: Option<String>,
    pub role_field: Rc<Cell<Bounds<Pixels>>>,
    pub sort_field: Rc<Cell<Bounds<Pixels>>>,
    /// Which select's list is open: the role filter's or the sort's.
    pub open: Option<bool>,
    /// The list's and the page's boxes, which the rows in view are read from.
    pub list: Rc<Cell<Bounds<Pixels>>>,
    /// What a role's switch was turned to, shown until the Space has it or the API refuses it.
    pub wanted: HashMap<String, bool>,
    pub changing: HashSet<String>,
}

impl MembersForm {
    pub fn new(cx: &mut Context<AppView>) -> Self {
        let query = cx.new(|cx| TextInput::new(cx, t("space_members_search_placeholder")));
        cx.subscribe(&query, |_, _, _: &InputEvent, cx| cx.notify()).detach();
        MembersForm { query, role: String::new(), sort: Sort::Name, picked: None, role_field: Default::default(), sort_field: Default::default(), open: None, list: Default::default(), wanted: HashMap::new(), changing: HashSet::new() }
    }
}

fn sort_label(s: Sort) -> String {
    t(match s {
        Sort::Name => "space_members_sort_name",
        Sort::Newest => "space_members_sort_newest",
        Sort::Oldest => "space_members_sort_oldest",
    })
}

impl AppView {
    fn members_form(&mut self) -> Option<&mut MembersForm> {
        self.space_settings.as_mut().map(|s| &mut s.members)
    }

    /// The bot's tag after a name (space_members_bot).
    fn bot_tag(cx: &gpui::App) -> AnyElement {
        let th = theme(cx);
        div().flex_none().rounded(px(5.)).px(px(4.)).bg(th.c.secondary_fill).text_size(px(9.5)).line_height(px(14.)).font_weight(FontWeight::BOLD).text_color(th.c.ink2).child(t("space_members_bot")).into_any_element()
    }

    fn set_managed_role(&mut self, space: &Space, member: &ManagedMember, role: &GatewayRole, on: bool, cx: &mut Context<Self>) {
        let Some(member_id) = member.member_id.clone() else { return };
        let Some(f) = self.members_form() else { return };
        if f.changing.contains(&role.id) {
            return;
        }
        f.wanted.insert(role.id.clone(), on);
        f.changing.insert(role.id.clone());
        let path = format!("/api/spaces/{}/members/{member_id}/roles/{}", space.id, role.id);
        let (rid, name, rname) = (role.id.clone(), member.name.clone(), role.name.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::request(if on { "PUT" } else { "DELETE" }, &path, None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(f) = this.members_form() {
                    f.changing.remove(&rid);
                }
                if let Err(e) = res {
                    if let Some(f) = this.members_form() {
                        f.wanted.remove(&rid);
                    }
                    let key = if on { "space_member_role_give_failed" } else { "space_member_role_take_failed" };
                    this.toast(crate::api::api_error(&e, &tv(key, &[("name", name.into()), ("role", rname.into())])), Kind::Error, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn members_section(&mut self, space: &Space, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        // The Space's pages, one after another, while the section shows.
        let (sid, held) = (space.id.clone(), space.users.len());
        cx.defer(move |cx| crate::store::store(cx).update(cx, |s, cx| s.load_every_member(&sid, held, LISTED_MEMBERS_MAX, cx)));

        let members = managed_members(space);
        let Some(f) = self.space_settings.as_ref().map(|s| &s.members) else { return vec![] };
        // One who left, or was kicked or banned, goes back to the list.
        if let Some(id) = f.picked.clone() {
            match members.iter().find(|m| m.id == id) {
                Some(m) => return self.member_details(space, m.clone(), cx),
                None => {
                    if let Some(f) = self.members_form() {
                        f.picked = None;
                    }
                }
            }
        }
        let Some(f) = self.space_settings.as_ref().map(|s| &s.members) else { return vec![] };
        let mut roles: Vec<GatewayRole> = space.roles.iter().filter(|r| r.id != space.id).cloned().collect();
        roles.sort_by(|a, b| b.position.cmp(&a.position));
        // A role deleted meanwhile filters nothing.
        let role = if f.role.is_empty() || f.role == NO_ROLE || roles.iter().any(|r| r.id == f.role) { f.role.clone() } else { String::new() };
        let shown = find_members(&members, f.query.read(cx).text(), &role, f.sort);
        let count = if shown.len() == members.len() { tv("space_members_count", &[("count", members.len().into())]) } else { tv("space_members_count_found", &[("shown", shown.len().into()), ("total", members.len().into())]) };
        let role_label = match role.as_str() {
            "" => t("space_members_role_all"),
            NO_ROLE => t("space_members_role_none"),
            id => roles.iter().find(|r| r.id == id).map(|r| r.name.clone()).unwrap_or_default(),
        };

        // The search, the role filter and the sort.
        let tools = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(div().min_w(px(192.)).flex_1().child(ui::field(&f.query, false, false, None, window, cx)))
            .child(ui::select::select_field("members-role", role_label, f.role_field.clone(), false, cx.listener(|this, _, _, cx| {
                if let Some(f) = this.members_form() {
                    f.open = if f.open == Some(true) { None } else { Some(true) };
                }
                cx.notify();
            }), cx).min_w(px(140.)))
            .child(ui::select::select_field("members-sort", sort_label(f.sort), f.sort_field.clone(), false, cx.listener(|this, _, _, cx| {
                if let Some(f) = this.members_form() {
                    f.open = if f.open == Some(false) { None } else { Some(false) };
                }
                cx.notify();
            }), cx).min_w(px(140.)));

        // The rows in view: the list's box against the window's, as the page scrolls.
        let list_cell = f.list.clone();
        let lb = list_cell.get();
        let vp = window.viewport_size();
        let top = -f32::from(lb.origin.y);
        let bottom = top + f32::from(vp.height);
        let (start, end) = if lb.size.height == px(0.) { (0, shown.len().min(30)) } else { shown_rows(shown.len(), top, bottom, 10, MANAGED_MEMBER_ROW) };
        let hover = th.c.hover_soft;
        let mut list = div()
            .id("members-list")
            .relative()
            .child(canvas(move |b, _, _| list_cell.set(b), |_, _, _, _| {}).absolute().size_full())
            // A wheel over the list mounts the rows it brings into view.
            .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
            .child(
                div()
                    .h(px(GROUP_HEADING))
                    .flex()
                    .items_end()
                    .gap(px(12.))
                    .px(px(14.))
                    .pb(px(6.))
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(th.c.ink2)
                    .child(div().min_w_0().flex_1().truncate().child(count.to_uppercase()))
                    .child(div().flex_none().child(t("space_member_joined").to_uppercase())),
            );
        if start > 0 {
            list = list.child(div().h(px(start as f32 * MANAGED_MEMBER_ROW)));
        }
        for m in &shown[start..end] {
            let roles_line = if m.roles.is_empty() { format!("@{}", m.username) } else { format!("@{} · {}", m.username, crate::i18n::format_unit_list(&m.roles.iter().map(|r| r.name.clone()).collect::<Vec<_>>())) };
            let (pick, menu) = (m.id.clone(), m.clone());
            let sp = space.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("managed-{}", m.id)))
                    .h(px(MANAGED_MEMBER_ROW))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(14.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(f) = this.members_form() {
                            f.picked = Some(pick.clone());
                            f.wanted.clear();
                        }
                        cx.notify();
                    }))
                    .child(ui::avatar::avatar(SharedString::from(format!("managed-av-{}", m.id)), crate::common::avatar_url(m.avatar.as_deref()), &m.username, 28.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(4.))
                                    .text_size(px(13.))
                                    .line_height(px(18.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.c.ink)
                                    .child(div().truncate().child(m.name.clone()))
                                    .when(m.is_bot, |d| d.child(Self::bot_tag(cx)))
                                    .when(m.is_owner, |d| d.child(ui::lucide("crown", 13., th.c.crown))),
                            )
                            .child(div().truncate().text_size(px(11.5)).line_height(px(16.)).text_color(th.c.ink2).child(roles_line)),
                    )
                    .child(div().flex_none().text_size(px(11.5)).text_color(th.c.ink2).child(joined_on(m.joined_at.as_deref()).unwrap_or_default()))
                    // A row is a button, its ring square; the card's right-click (the menu key's on a row) is its member's menu.
                    .focus_stop(px(0.), None)
                    .menu(cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                        let person = crate::chat::member_menu::person_of(&menu.id, menu.member_id.as_deref(), &menu.name, menu.is_bot, Some(&sp));
                        let mut state = crate::chat::member_menu::MemberMenuState::new(person, Some(sp.id.clone()), None, ev.position, true);
                        // Its Profile is their details here, as the row's click.
                        let id = menu.id.clone();
                        state.on_profile = Some(Rc::new(move |this: &mut AppView, cx: &mut Context<AppView>| {
                            if let Some(f) = this.members_form() {
                                f.picked = Some(id.clone());
                                f.wanted.clear();
                            }
                            cx.notify();
                        }));
                        this.open_member_menu(state, ev.position, cx);
                    })),
            );
        }
        if end < shown.len() {
            list = list.child(div().h(px((shown.len() - end) as f32 * MANAGED_MEMBER_ROW)));
        }
        if shown.is_empty() {
            list = list.child(div().px(px(14.)).py(px(24.)).text_center().text_size(px(13.)).text_color(th.c.ink2).child(t("space_members_no_match")));
        }
        let mut out = div().flex().flex_col().gap(px(12.)).child(tools).child(recipes::card(cx).child(list));
        // MemberPagesStatus: a page on its way, or one that failed with Try again.
        let st = crate::store::store(cx).read(cx);
        if st.members_loading(&space.id) {
            out = out.child(div().flex().justify_center().py(px(12.)).child(ui::button_spinner(th.c.ink2)));
        } else if st.members_failed(&space.id) {
            let sid = space.id.clone();
            out = out.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .px(px(16.))
                    .py(px(12.))
                    .child(div().text_size(px(13.)).text_color(th.c.ink2).child(t("people_members_load_failed")))
                    .child(ui::button("members-retry", t("dialog_try_again"), Variant::Secondary, Size::Sm, false, cx).on_click(move |_, _, cx| {
                        crate::store::store(cx).update(cx, |s, cx| s.load_more_members(&sid, std::time::Duration::ZERO, cx));
                    })),
            );
        }
        // The pages stopped at their limit with members left: the list says so.
        if st.more_members(&space.id) && space.users.len() >= LISTED_MEMBERS_MAX {
            out = out.child(recipes::note(tv("space_members_capped", &[("count", LISTED_MEMBERS_MAX.into())]), cx));
        }
        vec![out.into_any_element()]
    }

    /// SpaceMemberDetails: back to the list, who they are, when they joined and their ID, their roles, Kick and Ban.
    fn member_details(&mut self, space: &Space, member: ManagedMember, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let manages = permissions::has_space_permission(space, permissions::flag::MANAGE_ROLES);
        let me = crate::store::store(cx).read(cx).state.me().map(str::to_string).unwrap_or_default();
        let owns = me == space.owner_id;
        let mut roles: Vec<GatewayRole> = space.roles.iter().filter(|r| r.id != space.id).cloned().collect();
        roles.sort_by(|a, b| b.position.cmp(&a.position));
        let holds: HashSet<String> = member.roles.iter().map(|r| r.id.clone()).collect();
        // A switch shows what it was turned to until the Space has it.
        if let Some(f) = self.members_form() {
            let changing = f.changing.clone();
            f.wanted.retain(|id, on| changing.contains(id) || holds.contains(id) != *on);
        }
        let Some(f) = self.space_settings.as_ref().map(|s| &s.members) else { return vec![] };
        let (wanted, changing) = (f.wanted.clone(), f.changing.clone());
        let back = div().flex().child(
            div()
                .id("member-back")
                .flex()
                .items_center()
                .gap(px(4.))
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.c.accent_text)
                .cursor_pointer()
                .lit_hover(|s| s.underline())
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(f) = this.members_form() {
                        f.picked = None;
                    }
                    cx.notify();
                }))
                .child(ui::lucide("chevron-left", 15., th.c.accent_text))
                .child(t("space_member_back"))
                .focus_stop(px(0.), None),
        );
        let who = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(6.))
            .child(ui::avatar::avatar(SharedString::from(format!("detail-av-{}", member.id)), crate::common::avatar_url(member.avatar.as_deref()), &member.username, 48.))
            .child(
                div()
                    .min_w_0()
                    .child(div().flex().min_w_0().items_center().gap(px(6.)).text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(div().truncate().child(member.name.clone())).when(member.is_bot, |d| d.child(Self::bot_tag(cx))).when(member.is_owner, |d| d.child(ui::lucide("crown", 14., th.c.crown))))
                    .child(div().truncate().text_size(px(12.)).text_color(th.c.ink2).child(format!("@{}", member.username))),
            );
        let joined = member.joined_at.as_deref().and_then(crate::i18n::parse_rfc3339).map(crate::i18n::format_date_long_time).unwrap_or_else(|| t("space_member_joined_unknown"));
        let facts = recipes::group(
            None,
            None,
            false,
            vec![
                recipes::row(None, t("space_member_joined"), None, false, vec![div().text_size(px(13.)).text_color(th.c.ink2).child(joined).into_any_element()], cx),
                recipes::row(None, t("space_member_user_id"), None, false, vec![div().font_family(faces::MONO).text_size(px(12.)).text_color(th.c.ink2).child(member.id.clone()).into_any_element()], cx),
            ],
            cx,
        );
        let note = if member.member_id.is_none() {
            Some(t("space_member_roles_waiting"))
        } else if manages && !owns && roles.iter().any(|r| !permissions::can_manage_role_at(space, r.position)) {
            Some(t("space_member_roles_below"))
        } else {
            None
        };
        let mut role_rows: Vec<AnyElement> = vec![];
        for role in &roles {
            let may = manages && member.member_id.is_some() && permissions::can_manage_role_at(space, role.position);
            let busy = changing.contains(&role.id);
            let on = wanted.get(&role.id).copied().unwrap_or_else(|| holds.contains(&role.id));
            let mut toggle = ui::toggle(SharedString::from(format!("member-role-{}", role.id)), on, !may || busy, cx);
            if may && !busy {
                let (sp, m, r) = (space.clone(), member.clone(), role.clone());
                toggle = toggle.on_click(cx.listener(move |this, _, _, cx| this.set_managed_role(&sp, &m, &r, !on, cx)));
            }
            let dot = super::roles::color_strip(role.color_from.map(|c| c as u32), role.color_via.map(|c| c as u32), role.color_to.map(|c| c as u32), 10., px(5.), th.c.ink2).w(px(10.));
            role_rows.push(
                div()
                    .min_h(px(50.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(8.))
                    .child(dot.flex_none())
                    .child(div().min_w_0().flex_1().truncate().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(role.name.clone()))
                    .child(toggle)
                    .into_any_element(),
            );
        }
        if roles.is_empty() {
            role_rows.push(div().px(px(14.)).py(px(12.)).text_size(px(13.)).text_color(th.c.ink2).child(t("space_member_no_roles")).into_any_element());
        }
        let roles_group = recipes::group(Some(t("space_member_roles")), note, false, role_rows, cx);
        let mut out = div().flex().flex_col().gap(px(20.)).child(back).child(who).child(facts).child(roles_group);
        // Transfer ownership, for the Space's owner, to someone else who is a person; Kick and Ban, when the API would
        // let the user act on them.
        let me = store(cx).read(cx).state.current_user.as_ref().map(|u| u.id.clone());
        let person = crate::chat::member_menu::MenuPerson { id: member.id.clone(), member_id: member.member_id.clone(), name: member.name.clone(), is_bot: member.is_bot, flags: None };
        let transfers = crate::chat::member_menu::can_transfer_space(me.as_deref(), space, &person);
        let moderation = crate::chat::moderation::moderation_of(space, &member.id, member.member_id.as_deref(), &member.name);
        if transfers || moderation.is_some() {
            let mut row = div().flex().flex_wrap().gap(px(8.));
            if transfers {
                let (space_id, space_name, user, name) = (space.id.clone(), space.name.clone(), member.id.clone(), member.name.clone());
                row = row.child(
                    ui::button("member-transfer", t("space_transfer"), Variant::Secondary, Size::Sm, false, cx)
                        .flex_row_reverse()
                        .child(ui::lucide("crown", 14., th.c.ink))
                        .on_click(cx.listener(move |this, _, _, cx| this.transfer_space(space_id.clone(), space_name.clone(), user.clone(), name.clone(), cx))),
                );
            }
            if let Some(m) = moderation {
                row = self.moderation_buttons(row, m, cx);
            }
            out = out.child(row);
        }
        vec![out.into_any_element()]
    }

    /// Kick and Ban in a member's details, after Transfer ownership.
    fn moderation_buttons(&mut self, mut row: gpui::Div, (target, kick, ban): (crate::chat::moderation::ModerationTarget, bool, bool), cx: &mut Context<Self>) -> gpui::Div {
        let th = theme(cx).clone();
        {
            let danger = th.c.danger;
            let action = |id: &'static str, icon: &'static str, label: String| {
                div()
                    .id(id)
                    .h(px(28.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(radius::TILE)
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(danger)
                    .bg(crate::theme::mix_alpha(danger, 0.1))
                    .cursor_pointer()
                    .hover(move |s| s.bg(crate::theme::mix_alpha(danger, 0.2)))
                    .child(ui::lucide(icon, 14., danger))
                    .child(label)
            };
            if kick {
                let t2 = target.clone();
                row = row.child(action("member-kick", "user-minus", t("space_member_kick")).on_click(cx.listener(move |this, _, _, cx| this.kick_from_space(t2.clone(), cx))).focus_stop(radius::TILE, None));
            }
            if ban {
                let t2 = target.clone();
                row = row.child(action("member-ban", "ban", t("space_member_ban")).on_click(cx.listener(move |this, _, window, cx| this.ask_ban(t2.clone(), window, cx))).focus_stop(radius::TILE, None));
            }
        }
        row
    }

    /// The role filter's and the sort's lists, under their fields.
    pub(crate) fn members_menus(&mut self, space: &Space, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.space_settings.as_ref().map(|s| &s.members)?;
        let which = f.open?;
        let th = theme(cx).clone();
        let option = |id: String, label: String, picked: bool, act: Rc<dyn Fn(&mut MembersForm)>, cx: &mut Context<Self>| {
            let tint = th.c.accent_tint;
            let row = div()
                .id(SharedString::from(id))
                .min_h(px(32.))
                .w_full()
                .flex()
                .items_center()
                .gap(px(10.))
                .py(px(6.))
                .px(px(10.))
                .rounded(radius::TILE)
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.c.ink)
                .cursor_pointer()
                .child(div().min_w_0().flex_1().truncate().child(label.clone()))
                .when(picked, |d| d.child(ui::lucide("check", 15., th.c.accent_text)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(f) = this.members_form() {
                        act(f);
                        f.open = None;
                    }
                    cx.notify();
                }));
            // A select's option, which its list opens on while it's the chosen one.
            ui::menu::entry(row, label, tint).chosen(picked).into_any_element()
        };
        let mut options = vec![];
        let field = if which {
            let mut roles: Vec<GatewayRole> = space.roles.iter().filter(|r| r.id != space.id).cloned().collect();
            roles.sort_by(|a, b| b.position.cmp(&a.position));
            let current = f.role.clone();
            options.push(option("mrole-all".into(), t("space_members_role_all"), current.is_empty(), Rc::new(|f| f.role.clear()), cx));
            for r in roles {
                let id = r.id.clone();
                options.push(option(format!("mrole-{}", r.id), r.name.clone(), current == r.id, Rc::new(move |f| f.role = id.clone()), cx));
            }
            options.push(option("mrole-none".into(), t("space_members_role_none"), current == NO_ROLE, Rc::new(|f| f.role = NO_ROLE.into()), cx));
            f.role_field.get()
        } else {
            let current = f.sort;
            for s in [Sort::Name, Sort::Newest, Sort::Oldest] {
                options.push(option(format!("msort-{s:?}"), sort_label(s), current == s, Rc::new(move |f| f.sort = s), cx));
            }
            f.sort_field.get()
        };
        let view = cx.entity().downgrade();
        Some(ui::select::select_menu(field, options, None, None, move |_, cx| {
            let _ = view.update(cx, |this, cx| {
                if let Some(f) = this.members_form() {
                    f.open = None;
                }
                cx.notify();
            });
        }, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(id: &str, name: &str, joined: Option<&str>, roles: Vec<&str>) -> ManagedMember {
        ManagedMember {
            id: id.into(),
            member_id: Some(format!("m-{id}")),
            name: name.into(),
            username: name.to_lowercase(),
            avatar: None,
            is_bot: false,
            is_owner: false,
            roles: roles.into_iter().map(|r| GatewayRole { id: r.into(), name: r.into(), ..Default::default() }).collect(),
            joined_at: joined.map(str::to_string),
        }
    }

    #[test]
    fn members_are_found_by_name_and_role() {
        let list = vec![member("01a2", "Bob", Some("2026-11-02T00:00:00Z"), vec!["mods"]), member("01a1", "alice", Some("2026-11-01T00:00:00Z"), vec![]), member("01a3", "Émile", None, vec![])];
        let names = |v: Vec<ManagedMember>| v.into_iter().map(|m| m.name).collect::<Vec<_>>();
        // By name, case and accents aside.
        assert_eq!(names(find_members(&list, "", "", Sort::Name)), ["alice", "Bob", "Émile"]);
        assert_eq!(names(find_members(&list, "@bo", "", Sort::Name)), ["Bob"]);
        assert_eq!(names(find_members(&list, "", "mods", Sort::Name)), ["Bob"]);
        assert_eq!(names(find_members(&list, "", NO_ROLE, Sort::Name)), ["alice", "Émile"]);
        // When they joined, the unknown last.
        assert_eq!(names(find_members(&list, "", "", Sort::Newest)), ["Bob", "alice", "Émile"]);
        assert_eq!(names(find_members(&list, "", "", Sort::Oldest)), ["alice", "Bob", "Émile"]);
        // An ID short of 8 characters finds only itself.
        assert_eq!(names(find_members(&list, "01a", "", Sort::Name)), Vec::<String>::new());
        assert_eq!(names(find_members(&list, "01a2", "", Sort::Name)), ["Bob"]);
    }

    #[test]
    fn rows_in_view() {
        // 1000 rows, the view at 4000 to 4800 px of the list: 10 more on each side.
        assert_eq!(shown_rows(1000, 4000., 4800., 10, 40.), (89, 130));
        assert_eq!(shown_rows(5, 0., 800., 10, 40.), (0, 5));
    }
}
