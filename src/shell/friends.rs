//! FriendsView.svelte: the bar (the title with how many friends are online, the lists as a segmented control, the
//! search everywhere, Add friend), then the list picked: friends (online first, then offline), the requests waiting,
//! those sent, or the form that sends one.
use gpui::{
    AnyElement, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px, relative,
};

use crate::api::{self, friends as friends_api};
use crate::auth::mascot::mascot;
use crate::auth_form::Mood;
use crate::common::avatar_url;
use crate::i18n::{Piece, rich, t, tv};
use crate::model::GatewayUser;
use crate::shell::sidebar::{Dot, status_dot};
use crate::shell::{AppView, FriendsTab, SharedMenu, menu_handler};
use crate::store::state::State;
use crate::store::store;
use crate::theme::{Theme, faces, radius, theme};
use crate::ui::{self, LitHover, Size, Variant, avatar::avatar, focus::FocusStop, text_input::{InputEvent, TextInput}};

/// The width of Add friend's two cards, or the page's when that's less. Never the page's with this as its most: GPUI's
/// layout measures such a box at the page's whole width first, and when its height is the same at both it keeps what it
/// laid out inside for that width, past the card's edge (#506).
const CARD_WIDTH: gpui::Pixels = px(512.);

/// The room the bar's parts share on a page `page` wide, the source's `@container/pane` (#514): less the sidebar's 1 px
/// line, and the bar's own padding or, while the bar is the window's title line, its `corners` and 12 px beside each.
/// Under 768 px the search is its icon, under 672 Add friend is its own, and under 512 the title's words go; past that
/// the lists scroll.
fn bar_room(page: f32, docked: bool, corners: Option<f32>) -> f32 {
    page - if docked { 1. } else { 0. } - corners.map_or(12. + 10., |corners| corners + 12. + 12.)
}

#[derive(Default)]
pub struct AddState {
    pub loading: bool,
    pub missing_id: bool,
    pub error: Option<String>,
    pub sent: bool,
}

pub fn watch_inputs(query: &Entity<TextInput>, add: &Entity<TextInput>, window: &mut Window, cx: &mut Context<AppView>) {
    cx.subscribe_in(query, window, |_, _, _: &InputEvent, _, cx| cx.notify()).detach();
    cx.subscribe_in(add, window, |this, _, ev: &InputEvent, _, cx| match ev {
        InputEvent::Submitted => this.send_request(cx),
        InputEvent::Changed => cx.notify(),
        _ => {}
    })
    .detach();
}

/// The inset shadow of the sunk wells (--duvet-shadow-press), drawn as a darker top edge GPUI's outer shadows can't.
fn sunk_well(th: &Theme) -> Div {
    div().bg(th.c.sunk).border_t_1().border_color(crate::theme::mix_alpha(gpui::black(), if th.mode == crate::theme::Mode::Light { 0.08 } else { 0.35 }))
}

/// cardIconButtonClass: 36 px on a raised card, its glyph the danger's on hover for a removal.
fn card_icon_button(id: impl Into<gpui::ElementId>, glyph: &'static str, danger: bool, th: &Theme) -> ui::focus::Stop<ui::Lit> {
    let hover_ink = if danger { th.c.danger } else { th.c.ink };
    div()
        .id(id)
        .size(px(36.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::ROW)
        .bg(th.c.card)
        .shadow(th.shadow.raised.clone())
        .text_color(th.c.ink2)
        .cursor_pointer()
        .lit_hover(move |s| s.text_color(hover_ink))
        .child(ui::lit_lucide(glyph, 16., th.c.ink2, hover_ink))
        .focus_stop(radius::ROW, None)
}

/// The `person` snippet: the 40 px avatar with its status dot, the name and their custom status's emoji (#845), then
/// @username (or what they're doing). `gap` is the row's: PersonButton's 16 px in the friends list, the card's 12 px for
/// a request.
#[allow(clippy::too_many_arguments)]
fn person(id: &str, user: &GatewayUser, status: Option<u8>, mobile: bool, subtitle: Option<AnyElement>, gap: f32, emojis: &std::collections::HashMap<String, String>, th: &Theme) -> Div {
    let name = user.alias.clone().unwrap_or_else(|| user.username.clone());
    let face = avatar(SharedString::from(format!("friend-{id}")), avatar_url(user.avatar.as_deref()), &name, 40.);
    div()
        .min_w_0()
        .flex_1()
        .flex()
        .items_center()
        .gap(px(gap))
        .child(div().relative().flex_none().child(face).children(status.map(|st| status_dot(st, mobile, Dot::Avatar(40.), th.c.bg, th).absolute().right(px(-2.)).bottom(px(-2.)))))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .line_height(relative(1.25))
                .child(
                    // Their custom status's emoji after their name, dimmed with an offline friend as PersonButton's (#845).
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(div().truncate().text_size(px(14.)).line_height(px(20.)).font_weight(FontWeight::BOLD).text_color(th.c.ink).child(name))
                        .children(crate::chat::markdown::status_emoji_after_name(SharedString::from(format!("friend-se-{id}")), user.status_text.as_deref(), user.status_emoji.as_deref(), emojis, 14.).map(|e| e.when(status.is_some_and(|s| !matches!(s, 1..=3)), |e| e.opacity(0.6)))),
                )
                .child(subtitle.unwrap_or_else(|| div().truncate().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(format!("@{}", user.username)).into_any_element())),
        )
}

fn empty(id: &'static str, mood: Mood, title: String, line: String, action: Option<(String, ui::focus::Stop<gpui::Stateful<Div>>)>, th: &Theme) -> Div {
    let _ = id;
    let mut d = div()
        .flex()
        .flex_col()
        .items_center()
        .px(px(24.))
        .py(px(64.))
        .child(mascot(mood, 0., th.mode, px(96.)))
        .child(div().mt(px(16.)).text_size(px(16.)).line_height(px(24.)).font_weight(FontWeight::BOLD).text_color(th.c.ink).child(title))
        .child(div().mt(px(4.)).max_w(px(320.)).text_size(px(14.)).line_height(px(20.)).text_color(th.c.ink2).text_center().child(line));
    if let Some((_, button)) = action {
        d = d.child(button.mt(px(20.)));
    }
    d
}

fn accent_button(id: &'static str, glyph: &'static str, label: String, th: &Theme) -> ui::focus::Stop<gpui::Stateful<Div>> {
    div()
        .id(id)
        .h(px(36.))
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(16.))
        .rounded(px(12.))
        .bg(th.c.accent)
        .text_color(th.c.on_accent)
        .shadow(th.shadow.raised.clone())
        .text_size(px(14.)).line_height(px(20.))
        .font_weight(FontWeight::BOLD)
        .cursor_pointer()
        .hover(|s| s.opacity(0.94))
        .child(ui::lucide(glyph, 16., th.c.on_accent))
        .child(label)
        .focus_stop(px(12.), None)
}

/// Where a person's profile opens below them (side bottom, align start): from the pointer, as a click left it, or, from
/// the keyboard, 10 px under the trigger's left edge (sideOffset 10).
fn profile_at(ev: &gpui::ClickEvent) -> gpui::Point<gpui::Pixels> {
    match ev {
        gpui::ClickEvent::Keyboard(k) => gpui::point(k.bounds.left(), k.bounds.bottom() + px(10.)),
        _ => {
            let at = ev.position();
            gpui::point(at.x - px(40.), at.y + px(24.))
        }
    }
}

/// FriendsMenuItems: Friends' menu, on its row in the spaces column (#753): Open, as its click does, the Friends page's
/// own Add friend, and New group, the new chat dialog, which the sidebar's Create chooser opens as its Group (#771).
pub(crate) fn friends_menu(view: gpui::WeakEntity<AppView>) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
    crate::chat::context_menus::on_right_click(view, |_, _, _| {
        use crate::chat::context_menus::Item;
        vec![vec![
            Item::new("users", t("shell_menu_open"), |this, _, cx| this.show_friends_view(cx)),
            Item::new("user-plus", t("people_friends_add"), |this, _, cx| this.open_add_friend(cx)),
            Item::new("square-pen", t("shell_new_chat"), |this, _, cx| this.open_new_chat(crate::shell::new_chat::NewChatKind::Group, cx)),
        ]]
    })
}

impl AppView {
    /// handleAddFriend: the Friends page, at the bar's own Add friend.
    pub(crate) fn open_add_friend(&mut self, cx: &mut Context<Self>) {
        self.show_friends_view(cx);
        self.friends_tab = FriendsTab::Add;
        cx.notify();
    }

    pub(super) fn friends_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let me = st.me().map(str::to_string);
        let online = st.friends.iter().filter(|f| st.status_of(&f.other(me.as_deref()).id) != 0).count();
        let tabs = [
            (FriendsTab::Friends, t("people_friends_tab_all"), st.friends.len(), false),
            (FriendsTab::Pending, t("people_friends_tab_pending"), st.pending.len(), true),
            (FriendsTab::Sent, t("people_friends_tab_sent"), st.sent.len(), false),
        ];
        // While the tabs are hidden, the bar is the window's title line, with both its corners (#834), as a pane's.
        let hidden = self.layout.open_chats == "hidden";
        let corners = hidden.then(|| self.title_start_width() + crate::shell::panes::title_end_width(window));
        let room = bar_room(self.page_width(window), self.nav_docked(), corners);
        let mut seg = div().id("friends-tabs").min_w_0().overflow_x_scroll().flex().items_center().p(px(3.)).rounded(radius::CONTROL).bg(th.c.seg_track);
        for (tab, label, count, alert) in tabs {
            let chosen = self.friends_tab == tab;
            let hover_ink = th.c.ink;
            seg = seg.child(
                div()
                    .id(SharedString::from(format!("friends-tab-{label}")))
                    .h(px(28.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(12.))
                    .rounded(px(8.))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .when(chosen, |d| d.bg(th.c.seg_thumb).text_color(th.c.ink).shadow(th.shadow.control.clone()))
                    .when(!chosen, |d| d.text_color(th.c.ink2))
                    .lit_hover(move |s| if chosen { s } else { s.text_color(hover_ink) })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.friends_tab = tab;
                        cx.notify();
                    }))
                    .child(label)
                    .when(count > 0, |d| {
                        let (bg, ink) = if alert { (th.c.accent, th.c.on_accent) } else { (th.c.secondary_fill, th.c.ink2) };
                        d.child(div().h(px(16.)).min_w(px(16.)).px(px(4.)).flex().items_center().justify_center().rounded_full().bg(bg).text_color(ink).text_size(px(10.5)).font_weight(FontWeight::BOLD).child(crate::i18n::format("{n, number}", &[("n", count.into())], None)))
                    })
                    .focus_stop(px(8.), None)
                    .ring_inside(px(0.)),
            );
        }
        let adding = self.friends_tab == FriendsTab::Add;
        let add_button = {
            let icon_only = room < 672.;
            let words = if icon_only { String::new() } else { t("people_friends_add") };
            let b = ui::button("add-friend", words, if adding { Variant::Secondary } else { Variant::Primary }, Size::Md, false, cx);
            let ink = if adding { th.c.accent_text } else { th.c.on_accent };
            let b = b.child(ui::lucide("user-plus", 16., ink)).flex_row_reverse().tooltip(ui::tooltip::tip(t("people_friends_add"), None));
            b.when(icon_only, |b| b.w(px(34.)).px(px(0.)).gap(px(0.))).on_click(cx.listener(|this, _, _, cx| {
                this.friends_tab = FriendsTab::Add;
                cx.notify();
            }))
        };
        // MessageSearch in its everywhere mode: every Space's messages (lib/search.ts's searchEverywhere).
        let search_everywhere = self.search_field("friends-everywhere", crate::chat::search::EVERYWHERE, room < 768., window, cx);
        let start = hidden.then(|| self.title_start(cx));
        let end = hidden.then(|| crate::shell::panes::title_end(&th, cx));
        let bar = div()
            .h(px(52.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .when(!hidden, |d| d.pl(px(12.)).pr(px(10.)))
            .border_b_1()
            .border_color(th.c.line)
            .children(start)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().size(px(28.)).flex_none().flex().items_center().justify_center().rounded_full().bg(th.c.secondary_fill).child(ui::lucide("users", 16., th.c.accent_text)))
                    .when(room >= 512., |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .child(div().text_size(px(16.5)).line_height(relative(1.15)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(t("people_friends_title")))
                                .child(div().text_size(px(11.5)).line_height(relative(1.3)).text_color(th.c.ink2).child(tv("people_friends_online", &[("count", online.into())]))),
                        )
                    }),
            )
            .child(seg)
            .child(div().flex_1())
            .child(search_everywhere)
            .child(add_button)
            .children(end);
        let body = match self.friends_tab {
            FriendsTab::Friends => self.friends_list(&st, window, cx),
            FriendsTab::Pending => self.pending_list(&st, cx),
            FriendsTab::Sent => self.sent_list(&st, cx),
            FriendsTab::Add => self.add_form(&st, window, cx),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(th.c.bg)
            .text_color(th.c.ink)
            .font_family(faces::SANS)
            .child(bar)
            .child(div().id("friends-scroll").flex_1().min_h_0().overflow_y_scroll().child(div().mx_auto().w_full().max_w(px(768.)).px(px(16.)).py(px(16.)).child(body)))
    }

    fn friends_list(&mut self, st: &State, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let th = theme(cx).clone();
        let me = st.me().map(str::to_string);
        let emoji_names = crate::chat::emoji_data::emoji_names(st);
        if st.friends.is_empty() {
            let action = accent_button("friends-empty-add", "user-plus", t("people_friends_empty_action"), &th).on_click(cx.listener(|this, _, _, cx| {
                this.friends_tab = FriendsTab::Add;
                cx.notify();
            }));
            return empty("friends-empty", Mood::Awake, t("people_friends_empty_title"), t("people_friends_empty_line"), Some((String::new(), action)), &th);
        }
        let q = self.friend_query.read(cx).text().trim().to_lowercase();
        let focused = self.friend_query.read(cx).is_focused(window);
        let search = sunk_well(&th)
            .mb(px(16.))
            .h(px(40.))
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(12.))
            .rounded(px(12.))
            .text_size(px(14.)).line_height(px(20.))
            .text_color(th.c.ink)
            .relative()
            .when(focused, |d| d.child(ui::ring(2., th.c.accent, px(12.))))
            .child(ui::lucide("search", 16., th.c.ink2))
            .child(div().min_w_0().flex_1().child(self.friend_query.clone()));
        let mut rows: Vec<(GatewayUser, String, u8, bool)> = st
            .friends
            .iter()
            .map(|f| {
                let u = f.other(me.as_deref());
                let status = st.status_of(&u.id);
                let mobile = st.mobile_only(&u.id);
                (u, f.id.clone(), status, mobile)
            })
            .filter(|(u, _, _, _)| q.is_empty() || u.alias.clone().unwrap_or_else(|| u.username.clone()).to_lowercase().contains(&q) || u.username.to_lowercase().contains(&q))
            .collect();
        rows.sort_by_key(|(u, _, _, _)| u.alias.clone().unwrap_or_else(|| u.username.clone()).to_lowercase());
        let groups = [
            (t("people_presence_online"), rows.iter().filter(|r| r.2 != 0).cloned().collect::<Vec<_>>()),
            (t("people_presence_offline"), rows.iter().filter(|r| r.2 == 0).cloned().collect::<Vec<_>>()),
        ];
        let mut list = div().flex().flex_col().child(search);
        if groups.iter().all(|g| g.1.is_empty()) {
            return list.child(div().px(px(8.)).py(px(32.)).text_center().text_size(px(14.)).line_height(px(20.)).text_color(th.c.ink2).child(tv("people_friends_no_match", &[("query", self.friend_query.read(cx).text().to_string().into())])));
        }
        for (title, members) in groups {
            if members.is_empty() {
                continue;
            }
            let heading = tv("people_friends_group_heading", &[("group", title.into()), ("count", members.len().into())]);
            let text: String = rich(&heading).into_iter().map(|p| match p {
                Piece::Plain(s) => s,
                Piece::Tag(_, s) => s,
            }).collect();
            // Its mt-2 collapses into the search's mb-4 and the list's mb-3 before it (block flow).
            list = list.child(div().mx(px(8.)).mb(px(4.)).text_size(px(13.)).font_weight(FontWeight::BOLD).text_color(th.c.ink2).child(text));
            let mut ul = div().mb(px(12.)).flex().flex_col().gap(px(1.));
            for (u, fid, status, mobile) in members {
                let card_hover = crate::theme::mix_alpha(th.c.card, 0.7);
                let user_id = u.id.clone();
                let name = u.alias.clone().unwrap_or_else(|| u.username.clone());
                let mut row = div()
                    .id(SharedString::from(format!("friend-row-{fid}")))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(8.))
                    .py(px(12.))
                    .rounded(radius::ROW)
                    .overflow_hidden()
                    .hover(move |s| s.bg(card_hover));
                if let Some(banner) = u.banner.as_deref().and_then(|b| avatar_url(Some(b))) {
                    row = row.child(
                        div().absolute().top(px(6.)).bottom(px(6.)).right(px(6.)).left(px(24.)).rounded(px(8.)).overflow_hidden().opacity(if status == 0 { 0.25 } else { 0.4 }).child(crate::ui::picture::picture(banner, 700., 64., gpui::ObjectFit::Cover).size_full()),
                    );
                }
                let activity = crate::activity::shown_now(st.activities.get(&u.id)).first().map(crate::activity::activity_line);
                let subtitle = activity.map(|(kind, text)| {
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .text_size(px(12.)).line_height(px(16.))
                        .text_color(th.c.ink2)
                        .child(ui::lucide(if kind { "music" } else { "gamepad-2" }, 12., th.c.ink2))
                        .child(div().truncate().child(text))
                        .into_any_element()
                });
                let (dm_user, profile_user) = (user_id.clone(), user_id.clone());
                // Its menu (#445): the friend's member menu, which holds the row's Message and Remove, their Profile below
                // them as their name's click opens it.
                let menu: SharedMenu = {
                    let (user, name, bot) = (user_id.clone(), name.clone(), u.is_bot);
                    std::rc::Rc::new(cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        let at = ev.position;
                        let person = crate::chat::member_menu::person_of(&user, None, &name, bot, None);
                        let mut state = crate::chat::member_menu::MemberMenuState::new(person, None, None, at, false);
                        let profile_user = user.clone();
                        state.on_profile = Some(std::rc::Rc::new(move |this: &mut AppView, cx: &mut Context<AppView>| this.open_profile_below(&profile_user, gpui::point(at.x - px(40.), at.y + px(24.)), cx)));
                        this.open_member_menu(state, at, cx);
                    }))
                };
                row = row
                    .on_mouse_down(gpui::MouseButton::Right, menu_handler(menu.clone()))
                    .child(
                        // PersonButton: their profile opens below them (side bottom).
                        div()
                            .id(SharedString::from(format!("friend-person-{fid}")))
                            .min_w_0()
                            .flex_1()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| this.open_profile_below(&profile_user, profile_at(ev), cx)))
                            .child(person(&fid, &u, Some(status), mobile, subtitle, 16., &emoji_names, &th))
                            // FRIEND_ROW_TRIGGER: the popover's trigger, a button, rounded-row.
                            .focus_stop(radius::ROW, None)
                            .menu(menu_handler(menu.clone())),
                    )
                    .child(
                        card_icon_button(SharedString::from(format!("message-{fid}")), "message-square", false, &th)
                            .tooltip(ui_tooltip(t("people_friends_message")))
                            .menu(menu_handler(menu.clone()))
                            .on_click(cx.listener(move |this, _, _, cx| this.open_friend_dm(&dm_user, crate::shell::pane::OpenHow::Here, cx))),
                    )
                    .child(
                        card_icon_button(SharedString::from(format!("unfriend-{fid}")), "user-x", true, &th)
                            .tooltip(ui_tooltip(t("people_friends_remove")))
                            .menu(menu_handler(menu))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                // Removing a friend can't be undone from here: it asks first.
                                let id = user_id.clone();
                                let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || {
                                    friends_api::remove_friend(&id).map(|_| None).map_err(|e| crate::api::api_error(&e, &t("dialog_error_fallback")))
                                });
                                this.confirm_action(tv("people_friend_remove_confirm", &[("name", name.clone().into())]), t("people_remove_action"), t("people_remove_busy"), run, cx);
                            })),
                    );
                ul = ul.child(row);
            }
            list = list.child(ul);
        }
        list
    }

    fn pending_list(&mut self, st: &State, cx: &mut Context<Self>) -> Div {
        let th = theme(cx).clone();
        let emoji_names = crate::chat::emoji_data::emoji_names(st);
        if st.pending.is_empty() {
            return empty("requests-empty", Mood::Shy, t("people_requests_empty_title"), t("people_requests_empty_line"), None, &th);
        }
        let me = st.me().map(str::to_string);
        let mut ul = div().flex().flex_col().gap(px(8.));
        for req in &st.pending {
            let other = req.other(me.as_deref());
            let (accept_id, reject_id) = (req.id.clone(), req.id.clone());
            let decline_hover = th.c.danger;
            let hover_bg = th.c.bg;
            // Its menu (#445): Accept and Decline, as its buttons, then the person's Profile and their ID.
            let menu: SharedMenu = {
                let (id, user) = (req.id.clone(), other.id.clone());
                std::rc::Rc::new(crate::chat::context_menus::on_right_click(cx.entity().downgrade(), move |this, _, cx| {
                    use crate::chat::context_menus::Item;
                    if !crate::store::store(cx).read(cx).state.pending.iter().any(|r| r.id == id) {
                        return vec![];
                    }
                    // Their card below them, from where the menu was opened, as their name's click opens it.
                    let at = this.context_menu.as_ref().map(|m| m.at).unwrap_or_default();
                    let (a, d, p) = (id.clone(), id.clone(), user.clone());
                    vec![
                        vec![Item::new("user-check", t("people_requests_accept"), move |_, _, cx| accept_request(&a, cx)), Item::new("user-x", t("people_requests_decline"), move |_, _, cx| delete_request(&d, "decline", cx)).danger()],
                        vec![
                            Item::new("user", t("people_menu_profile"), move |this, _, cx| this.open_profile_below(&p, gpui::point(at.x - px(40.), at.y + px(24.)), cx)),
                            Item::copy("copy", t("people_menu_copy_id"), user.clone()),
                        ],
                    ]
                }))
            };
            ul = ul.child(
                div()
                    .on_mouse_down(gpui::MouseButton::Right, menu_handler(menu.clone()))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .p(px(12.))
                    .rounded(radius::CARD)
                    .bg(th.c.card)
                    .shadow(th.shadow.raised.clone())
                    .child({
                        // Its card offers to accept the request, as the row's button does: below the person.
                        let uid = other.id.clone();
                        div()
                            .id(SharedString::from(format!("pending-person-{}", req.id)))
                            .min_w_0()
                            .flex_1()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| this.open_profile_below(&uid, profile_at(ev), cx)))
                            .child(person(&req.id, &other, None, false, None, 12., &emoji_names, &th))
                            .focus_stop(radius::ROW, None)
                            .menu(menu_handler(menu.clone()))
                    })
                    .children(crate::i18n::format_date(&req.created_at).map(|d| div().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(d)))
                    .child(
                        div()
                            .id(SharedString::from(format!("accept-{}", req.id)))
                            .h(px(36.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .px(px(12.))
                            .rounded(px(12.))
                            .bg(th.c.accent)
                            .text_color(th.c.on_accent)
                            .shadow(th.shadow.raised.clone())
                            .text_size(px(13.))
                            .font_weight(FontWeight::BOLD)
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.94))
                            .on_click(move |_, _, cx| accept_request(&accept_id, cx))
                            .child(ui::lucide("user-check", 16., th.c.on_accent))
                            .child(t("people_requests_accept"))
                            .focus_stop(px(12.), None)
                            .menu(menu_handler(menu.clone())),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("decline-{}", req.id)))
                            .size(px(36.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(12.))
                            .text_color(th.c.ink2)
                            .cursor_pointer()
                            .lit_hover(move |s| s.bg(hover_bg).text_color(decline_hover))
                            .tooltip(ui_tooltip(t("people_requests_decline")))
                            .on_click(move |_, _, cx| delete_request(&reject_id, "decline", cx))
                            .child(ui::lit_lucide("x", 16., th.c.ink2, decline_hover))
                            .focus_stop(px(12.), None)
                            .menu(menu_handler(menu)),
                    ),
            );
        }
        ul
    }

    fn sent_list(&mut self, st: &State, cx: &mut Context<Self>) -> Div {
        let th = theme(cx).clone();
        let emoji_names = crate::chat::emoji_data::emoji_names(st);
        if st.sent.is_empty() {
            let action = accent_button("sent-empty-add", "user-plus", t("people_friends_empty_action"), &th).on_click(cx.listener(|this, _, _, cx| {
                this.friends_tab = FriendsTab::Add;
                cx.notify();
            }));
            return empty("sent-empty", Mood::Peek, t("people_sent_empty_title"), t("people_sent_empty_line"), Some((String::new(), action)), &th);
        }
        let me = st.me().map(str::to_string);
        let mut ul = div().flex().flex_col().gap(px(8.));
        for req in &st.sent {
            let other = req.other(me.as_deref());
            let id = req.id.clone();
            let hover_bg = th.c.bg;
            let danger = th.c.danger;
            // Its menu (#445): Cancel request, as its button, and the person's ID.
            let menu: SharedMenu = {
                let (id, user) = (req.id.clone(), other.id.clone());
                std::rc::Rc::new(crate::chat::context_menus::on_right_click(cx.entity().downgrade(), move |_, _, cx| {
                    use crate::chat::context_menus::Item;
                    if !crate::store::store(cx).read(cx).state.sent.iter().any(|r| r.id == id) {
                        return vec![];
                    }
                    let c = id.clone();
                    vec![vec![Item::new("x", t("people_requests_cancel"), move |_, _, cx| delete_request(&c, "cancel", cx)), Item::copy("copy", t("people_menu_copy_id"), user.clone())]]
                }))
            };
            ul = ul.child(
                div()
                    .on_mouse_down(gpui::MouseButton::Right, menu_handler(menu.clone()))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .p(px(12.))
                    .rounded(radius::CARD)
                    .bg(th.c.card)
                    .shadow(th.shadow.raised.clone())
                    .child(person(&req.id, &other, None, false, None, 12., &emoji_names, &th))
                    .child(div().flex().items_center().gap(px(6.)).text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(ui::lucide("clock", 14., th.c.ink2)).child(t("people_sent_waiting")))
                    .child(
                        div()
                            .id(SharedString::from(format!("cancel-{}", req.id)))
                            .h(px(36.))
                            .flex()
                            .items_center()
                            .px(px(12.))
                            .rounded(px(12.))
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.c.ink2)
                            .cursor_pointer()
                            .lit_hover(move |s| s.bg(hover_bg).text_color(danger))
                            .on_click(move |_, _, cx| delete_request(&id, "cancel", cx))
                            .child(t("dialog_cancel"))
                            .focus_stop(px(12.), None)
                            .menu(menu_handler(menu)),
                    ),
            );
        }
        ul
    }

    fn add_form(&mut self, st: &State, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let th = theme(cx).clone();
        let has_id = !self.add_id.read(cx).text().trim().is_empty();
        let field = ui::field(&self.add_id, false, false, None, window, cx).min_w_0().flex_1();
        let loading = self.add_state.loading;
        let send = div()
            .id("send-request")
            .h(px(40.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .px(px(16.))
            .rounded(px(12.))
            .bg(th.c.accent)
            .text_color(th.c.on_accent)
            .shadow(th.shadow.raised.clone())
            .text_size(px(14.)).line_height(px(20.))
            .font_weight(FontWeight::BOLD)
            .when(loading, |d| d.opacity(0.6))
            .when(!loading, |d| d.cursor_pointer().hover(|s| s.opacity(0.94)))
            .on_click(cx.listener(|this, _, _, cx| this.send_request(cx)))
            .when(loading, |d| d.child(t("people_friends_sending")))
            .when(!loading, |d| d.child(ui::lucide("send", 16., th.c.on_accent)).child(t("people_friends_send_request")))
            .focus_stop(px(12.), None)
            .skip(loading);
        let mut card = div()
            .relative()
            .mx_auto()
            .mt(px(40.))
            .w(CARD_WIDTH)
            .max_w_full()
            .px(px(24.))
            .pt(px(56.))
            .pb(px(24.))
            .rounded(radius::CARD)
            .bg(th.c.card)
            .shadow(th.shadow.raised.clone())
            .child(div().absolute().top(px(-48.)).left_0().right_0().flex().justify_center().child(mascot(if has_id { Mood::Awake } else { Mood::Peek }, 0., th.mode, px(96.))))
            .child(div().text_center().text_size(px(18.)).line_height(px(28.)).font_weight(FontWeight::BOLD).child(t("people_friends_add_title")))
            .child(div().mt(px(4.)).text_center().text_size(px(14.)).line_height(px(20.)).text_color(th.c.ink2).child(t("people_friends_add_line")))
            .child(div().mt(px(20.)).flex().gap(px(8.)).child(field).child(send));
        if self.add_state.missing_id || self.add_state.error.is_some() {
            let msg = if self.add_state.missing_id { t("people_friends_enter_id") } else { self.add_state.error.clone().unwrap_or_default() };
            card = card.child(div().mt(px(12.)).text_size(px(14.)).line_height(px(20.)).text_color(th.c.danger).child(msg));
        }
        if self.add_state.sent {
            card = card.child(div().mt(px(12.)).text_size(px(14.)).line_height(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.alive_text).child(t("people_friend_request_sent")));
        }
        let mut col = div().flex().flex_col().child(card);
        if let Some(me) = st.current_user.clone() {
            col = col.child(self.duvet_code(&me, cx));
        }
        col
    }

    /// The user's own Duvet code: their ID, which a friend types or scans.
    fn duvet_code(&mut self, me: &GatewayUser, cx: &mut Context<Self>) -> Div {
        let th = theme(cx).clone();
        let shown = me.alias.clone().filter(|a| !a.is_empty()).unwrap_or_else(|| me.username.clone());
        let id = me.id.clone();
        div()
            .mx_auto()
            .mt(px(16.))
            .w(CARD_WIDTH)
            .max_w_full()
            .p(px(24.))
            .rounded(radius::CARD)
            .bg(th.c.card)
            .shadow(th.shadow.raised.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(24.))
                    .child(code_image(&me.id, &shown, avatar_url(me.avatar.as_deref()), &th))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(18.)).line_height(px(28.)).font_weight(FontWeight::BOLD).child(t("people_code_title")))
                            .child(div().mt(px(4.)).text_size(px(14.)).line_height(px(20.)).text_color(th.c.ink2).child(t("people_code_line")))
                            .child(div().mt(px(16.)).truncate().text_size(px(14.)).line_height(px(20.)).font_weight(FontWeight::SEMIBOLD).child(shown.clone()))
                            .child(div().truncate().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(format!("@{}", me.username)))
                            .child(div().mt(px(8.)).font_family(faces::MONO).text_size(px(11.)).text_color(th.c.ink2).child(me.id.clone()))
                            .child(
                                // Copied for 2 s after a copy (copyMyId); GPUI's clipboard write can't fail.
                                div().mt(px(12.)).flex().child(
                                    ui::button("copy-id", if self.id_copied { t("people_invite_copied") } else { t("people_menu_copy_id") }, Variant::Secondary, Size::Sm, false, cx)
                                        .flex_row_reverse()
                                        .child(ui::lucide(if self.id_copied { "check" } else { "copy" }, 14., th.c.accent_text))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(id.clone()));
                                            this.id_copied = true;
                                            this.id_copy_round += 1;
                                            let round = this.id_copy_round;
                                            cx.notify();
                                            cx.spawn(async move |this, cx| {
                                                cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                                                let _ = this.update(cx, |this, cx| {
                                                    if this.id_copy_round == round {
                                                        this.id_copied = false;
                                                        cx.notify();
                                                    }
                                                });
                                            })
                                            .detach();
                                        })),
                                ),
                            ),
                    ),
            )
    }

    pub(crate) fn send_request(&mut self, cx: &mut Context<Self>) {
        if self.add_state.loading {
            return;
        }
        let id = self.add_id.read(cx).text().trim().to_string();
        self.add_state = AddState::default();
        if id.is_empty() {
            self.add_state.missing_id = true;
            cx.notify();
            return;
        }
        self.add_state.loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let done = cx.background_spawn(async move { friends_api::send_friend_request(&id) }).await;
            let _ = this.update(cx, |this, cx| {
                this.add_state.loading = false;
                match done {
                    Ok(_) => {
                        this.add_state.sent = true;
                        this.add_id.update(cx, |i, cx| i.set_text("", cx));
                    }
                    Err(e) => this.add_state.error = Some(api::api_error(&e, &t("people_friends_send_failed"))),
                }
                cx.notify();
            });
        })
        .detach();
    }
}


/// A request received, accepted: the API's answer comes back as the gateway's events.
fn accept_request(id: &str, cx: &mut gpui::App) {
    let id = id.to_string();
    cx.background_spawn(async move {
        if let Err(e) = friends_api::accept_friend_request(&id) {
            log::warn!("accept: {}", api::api_error(&e, "accept"));
        }
    })
    .detach();
}

/// A request declined (received) or cancelled (sent): the same route.
fn delete_request(id: &str, what: &'static str, cx: &mut gpui::App) {
    let id = id.to_string();
    cx.background_spawn(async move {
        if let Err(e) = friends_api::delete_friend_request(&id) {
            log::warn!("{what}: {e}");
        }
    })
    .detach();
}

fn ui_tooltip(text: String) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView + 'static {
    crate::ui::tooltip::tip(text, None)
}

/// DuvetCode.svelte: the code on a white tile (white in either theme: scanners read dark on light), the avatar in its
/// centre.
fn code_image(id: &str, name: &str, avatar_src: Option<String>, th: &Theme) -> AnyElement {
    use crate::duvet_code::{AVATAR, SIDE, TILE_RADIUS};
    let size = 5. * SIDE as f32;
    let face = (2. * AVATAR as f32 * size) / SIDE as f32;
    div()
        .relative()
        .flex_none()
        .size(px(size))
        .rounded(px((TILE_RADIUS as f32 * size) / SIDE as f32))
        .bg(gpui::white())
        .shadow(th.shadow.prism.clone())
        .child(crate::ui::svg_image::svg_image(&crate::duvet_code::svg(id)).size(px(size)))
        .child(div().absolute().inset_0().flex().items_center().justify_center().child(avatar(SharedString::from(format!("code-{id}")), avatar_src, name, face)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::bar_room;

    // #514: the bar's title, its lists, the search and Add friend each took their own width, so in a narrow window Add
    // friend went past its edge. They fold by the room the bar has, at the source's widths (desktop#906), and past that
    // the lists scroll.
    #[test]
    fn in_a_narrow_window_the_bars_parts_fold_and_the_lists_scroll() {
        // The app's smallest window, 940 px, beside the sidebar's 288, with the tabs shown, then hidden, whose bar holds
        // the window's corners (Show tabs' 40 px, the end's 10); then with the sidebar hidden.
        assert_eq!(bar_room(652., true, None), 629.);
        assert_eq!(bar_room(652., true, Some(50.)), 577.);
        assert_eq!(bar_room(940., false, None), 918.);
        // The file as committed: a Windows checkout has CRLF.
        let file = include_str!("friends.rs").replace("\r\n", "\n");
        let view = &file[file.find("pub(super) fn friends_view(").unwrap()..file.find("fn friends_list(").unwrap()];
        for fold in ["EVERYWHERE, room < 768., window, cx)", "let icon_only = room < 672.;", ".when(room >= 512., |d| {"] {
            assert!(view.contains(fold), "{fold}");
        }
        assert!(view.contains("div().id(\"friends-tabs\").min_w_0().overflow_x_scroll()"));
        let search = include_str!("../chat/search.rs").replace("\r\n", "\n");
        assert!(search.contains(".when(space == EVERYWHERE, |mut d| {\n                d.style().flex_shrink = Some(999.);\n                d.min_w(px(width.min(144.)))"));
    }

    // #506: the code card's line ran past its edge, laid out for the page's width, as the card was full width with 512 px
    // at most. Both cards have their own width, and the page's at most.
    #[test]
    fn add_friends_cards_are_laid_out_at_their_own_width() {
        // The file as committed: a Windows checkout has CRLF.
        let file = include_str!("friends.rs").replace("\r\n", "\n");
        let view = &file[..file.find("#[cfg(test)]").unwrap()];
        assert_eq!(view.matches(".w(CARD_WIDTH)\n            .max_w_full()").count(), 2);
        assert!(!view.contains(".max_w(CARD_WIDTH)"));
    }
}
