//! MemberProfilePopover: a person's card beside what opened it (a member's row, a message's author, a mention): the
//! banner (their picture, else their highest coloured role's colour), the avatar with its status, the friend button
//! and View permissions, then their name, @username, badges, About, activities, roles, permissions and the roles
//! the user may assign; Send direct message for someone they can chat with.
use gpui::{
    AnyElement, AppContext, Context, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement, Pixels, Point,
    SharedString, StatefulInteractiveElement, Styled, Window, div, img, prelude::FluentBuilder, px, relative,
};

use crate::i18n::{t, tv};
use crate::model::{GatewayRole, Space};
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{radius, theme};
use crate::ui::{self, avatar::avatar, focus::FocusStop};

/// Whose card is open, and beside what.
pub struct ProfileOpen {
    pub user: String,
    pub space: Option<String>,
    pub at: Point<Pixels>,
    /// The card's side of its anchor: right of it (a message's author), or left (the members column).
    pub right: bool,
    /// Below its anchor instead, its left edge at the anchor's (a friend's row: side bottom).
    pub below: bool,
    pub show_permissions: bool,
    /// The friend button's request: idle, loading, sent, error.
    pub request: &'static str,
    /// The card's height as last drawn, which keeps it inside the window.
    pub height: std::rc::Rc<std::cell::Cell<f32>>,
    /// The friend request whose menu's Profile opened it (#753): it shows beside the request's card in the Now section
    /// while the card is there.
    pub for_request: Option<String>,
    /// Beside an anchor (a mention's chip, a message's author, a card) rather than its row's own button: the focus isn't
    /// handed back as it closes (MemberProfilePopover's onCloseAutoFocus, #267).
    pub anchored: bool,
}

/// A person as the card shows them.
#[derive(Clone, Debug, Default)]
pub struct Person {
    pub id: String,
    pub member_id: Option<String>,
    pub name: String,
    pub username: String,
    pub avatar: Option<String>,
    pub banner: Option<String>,
    pub bio: String,
    /// Their custom status, each None when they have none.
    pub status_text: Option<String>,
    pub status_emoji: Option<String>,
    pub badges: i64,
    pub status: u8,
    pub mobile: bool,
    pub bot: bool,
    pub owner: bool,
    pub roles: Vec<GatewayRole>,
}

/// The person from the Space's members, else the conversations' or the friends', else the user's own profile.
pub fn person_of(user: &str, space: Option<&Space>, st: &crate::store::state::State) -> Option<Person> {
    if let Some(sp) = space {
        if let Some(u) = sp.users.iter().find(|u| u.id == user) {
            let m = sp.members.iter().find(|m| m.user_id == user);
            let role_ids = sp.member_roles.get(user).cloned().unwrap_or_default();
            let mut roles: Vec<GatewayRole> = sp.roles.iter().filter(|r| role_ids.contains(&r.id) && r.id != sp.id).cloned().collect();
            roles.sort_by(|a, b| b.position.cmp(&a.position));
            return Some(Person {
                id: u.id.clone(),
                member_id: m.map(|m| m.id.clone()),
                name: m.and_then(|m| m.alias.clone()).or_else(|| u.alias.clone()).unwrap_or_else(|| u.username.clone()),
                username: u.username.clone(),
                avatar: crate::common::avatar_url(u.avatar.as_deref()),
                banner: crate::common::avatar_url(u.banner.as_deref()),
                bio: u.bio.clone().unwrap_or_default(),
                status_text: u.status_text.clone(),
                status_emoji: u.status_emoji.clone(),
                badges: u.badges,
                status: st.member_status(&u.id, &sp.id, u.is_bot),
                mobile: st.mobile_only(&u.id),
                bot: u.is_bot,
                owner: u.id == sp.owner_id,
                roles,
            });
        }
    }
    for c in &st.conversations {
        if let Some(m) = c.members.iter().find(|m| m.user_id == user) {
            return Some(Person {
                id: user.to_string(),
                name: m.user.alias.clone().unwrap_or_else(|| m.user.username.clone()),
                username: m.user.username.clone(),
                avatar: crate::common::avatar_url(m.user.avatar.as_deref()),
                banner: crate::common::avatar_url(m.user.banner.as_deref()),
                bio: m.user.bio.clone().unwrap_or_default(),
                status_text: m.user.status_text.clone(),
                status_emoji: m.user.status_emoji.clone(),
                badges: m.user.badges.unwrap_or(0),
                status: if st.statuses.contains_key(user) { st.status_of(user) } else { m.status_id.unwrap_or(0) },
                mobile: st.mobile_only(user),
                bot: m.user.is_bot.unwrap_or(false),
                ..Default::default()
            });
        }
    }
    // A friend, or someone a request is with: their user as the friends list has it.
    let me_id = st.me().map(str::to_string);
    let listed = st
        .friends
        .iter()
        .map(|f| f.other(me_id.as_deref()))
        .chain(st.pending.iter().map(|r| r.other(me_id.as_deref())))
        .chain(st.sent.iter().map(|r| r.other(me_id.as_deref())))
        .find(|u| u.id == user);
    if let Some(u) = listed {
        return Some(Person {
            id: u.id.clone(),
            name: u.alias.clone().filter(|a| !a.is_empty()).unwrap_or_else(|| u.username.clone()),
            username: u.username.clone(),
            avatar: crate::common::avatar_url(u.avatar.as_deref()),
            banner: crate::common::avatar_url(u.banner.as_deref()),
            bio: u.bio.clone().unwrap_or_default(),
            status_text: u.status_text.clone(),
            status_emoji: u.status_emoji.clone(),
            badges: u.badges,
            status: st.status_of(&u.id),
            mobile: st.mobile_only(&u.id),
            bot: u.is_bot,
            ..Default::default()
        });
    }
    let me = st.current_user.as_ref().filter(|u| u.id == user)?;
    Some(Person {
        id: me.id.clone(),
        name: me.alias.clone().unwrap_or_else(|| me.username.clone()),
        username: me.username.clone(),
        avatar: crate::common::avatar_url(me.avatar.as_deref()),
        banner: crate::common::avatar_url(me.banner.as_deref()),
        bio: me.bio.clone().unwrap_or_default(),
        status_text: me.status_text.clone(),
        status_emoji: me.status_emoji.clone(),
        badges: me.badges,
        status: st.status_of(&me.id),
        ..Default::default()
    })
}

fn color(n: i64) -> gpui::Hsla {
    gpui::rgb((n as u32) & 0xff_ffff).into()
}

/// getMemberBannerStyle: the highest coloured role's colour, a gradient of its stops; else the ink half over the card.
fn banner_fill(p: &Person, th: &crate::theme::Theme) -> gpui::Background {
    match p.roles.iter().filter(|r| r.color_from.is_some()).max_by_key(|r| r.position) {
        Some(r) => match r.color_to {
            Some(to) => gpui::linear_gradient(90., gpui::linear_color_stop(color(r.color_from.unwrap_or(0)), 0.), gpui::linear_color_stop(color(to), 1.)),
            None => color(r.color_from.unwrap_or(0)).into(),
        },
        None => crate::theme::mix(th.c.ink2, th.c.card, 0.5).into(),
    }
}

fn role_dot(r: &GatewayRole, th: &crate::theme::Theme) -> gpui::Div {
    div().size(px(9.)).flex_none().rounded_full().bg(r.color_from.map(color).unwrap_or(th.c.ink2))
}

/// A profile of someone this device may verify is observed as it opens, so its mark (and a changed key's notice) is the
/// identity the API serves now.
fn observe_contact(user: &str, cx: &mut Context<AppView>) {
    if crate::e2e::app::state().name() != "ready" {
        return;
    }
    let user = user.to_string();
    cx.background_spawn(async move {
        crate::e2e::app::contact(&user);
    })
    .detach();
}

impl AppView {
    pub(crate) fn open_profile(&mut self, user: &str, space: Option<String>, at: Point<Pixels>, right: bool, cx: &mut Context<Self>) {
        if self.profile.as_ref().is_some_and(|p| p.user == user) {
            self.profile = None;
        } else {
            self.profile = Some(ProfileOpen { user: user.to_string(), space, at, right, below: false, show_permissions: false, request: "idle", height: Default::default(), for_request: None, anchored: true });    observe_contact(user, cx);
        }
        cx.notify();
    }

    /// A profile below what opened it (a friend's row), its left edge at `at`.
    pub(crate) fn open_profile_below(&mut self, user: &str, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.profile.as_ref().is_some_and(|p| p.user == user) {
            self.profile = None;
        } else {
            self.profile = Some(ProfileOpen { user: user.to_string(), space: None, at, right: false, below: true, show_permissions: false, request: "idle", height: Default::default(), for_request: None, anchored: false });    observe_contact(user, cx);
        }
        cx.notify();
    }

    fn send_profile_request(&mut self, user: &str, cx: &mut Context<Self>) {
        let Some(p) = self.profile.as_mut() else { return };
        p.request = "loading";
        cx.notify();
        let user = user.to_string();
        cx.spawn(async move |this, cx| {
            let u = user.clone();
            let res = cx.background_spawn(async move { crate::api::friends::send_friend_request(&u) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = this.profile.as_mut().filter(|p| p.user == user) {
                    p.request = if res.is_ok() { "sent" } else { "error" };
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_member_role(&mut self, space: &str, member: &str, role: &str, has: bool, cx: &mut Context<Self>) {
        let path = format!("/api/spaces/{space}/members/{member}/roles/{role}");
        cx.background_spawn(async move {
            if let Err(e) = crate::api::request(if has { "DELETE" } else { "PUT" }, &path, None, crate::api::ANSWER_MS) {
                log::warn!("[roles] {e}");
            }
        })
        .detach();
    }

    pub(crate) fn profile_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.profile.as_ref()?;
        // A request's sender, from its menu's Profile, goes with the request's card (#753).
        if open.for_request.as_deref().is_some_and(|id| !self.now_shows_request(id, cx)) {
            self.profile = None;
            cx.notify();
            return None;
        }
        let open = self.profile.as_ref()?;
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let space = open.space.as_ref().and_then(|id| st.space(id)).cloned();
        let p = person_of(&open.user, space.as_ref(), &st)?;
        let me = st.me().map(str::to_string).unwrap_or_default();
        let friend = st.friends.iter().any(|f| (f.sender_id == me && f.recipient_id == p.id) || (f.sender_id == p.id && f.recipient_id == me));
        let asked_me = st.pending.iter().find(|r| r.sender_id == p.id).map(|r| r.id.clone());
        let dm = st.conversations.iter().any(|c| c.kind == 1 && c.members.iter().any(|m| m.user_id == p.id));
        let can_message = !me.is_empty() && me != p.id && !p.bot && (dm || friend);
        let entity = cx.entity().downgrade();
        // The friend button.
        let mut actions = div().relative().mt(px(8.)).h(px(40.)).w_full().flex().items_center().justify_end().gap(px(8.));
        if !me.is_empty() && p.id != me && !p.bot {
            let small = |id: &str, glyph: &str, tip: String, th: &crate::theme::Theme| {
                div().id(SharedString::from(id.to_string())).h(px(28.)).w(px(32.)).flex().items_center().justify_center().rounded(radius::TILE).bg(th.c.secondary_fill).cursor_pointer().tooltip(ui::tooltip::tip(tip, None)).child(ui::lucide(glyph, 16., th.c.accent_text)).focus_stop(radius::TILE, None)
            };
            let done = |id: &str, tip: String, th: &crate::theme::Theme| {
                div().id(SharedString::from(id.to_string())).h(px(28.)).w(px(32.)).flex().items_center().justify_center().rounded(radius::TILE).bg(crate::theme::mix_alpha(th.c.alive, 0.15)).tooltip(ui::tooltip::tip(tip, None)).child(ui::lucide("user-check", 16., th.c.alive_text))
            };
            if friend {
                actions = actions.child(done("pf-friends", t("people_profile_friends"), &th));
            } else if let Some(req) = asked_me {
                actions = actions.child(small("pf-accept", "user-plus", t("people_profile_accept"), &th).on_click(cx.listener(move |_, _, _, cx| {
                    let r = req.clone();
                    cx.background_spawn(async move {
                        if let Err(e) = crate::api::friends::accept_friend_request(&r) {
                            log::warn!("[friends] {e}");
                        }
                    })
                    .detach();
                })));
            } else if open.request == "sent" || st.sent.iter().any(|r| r.recipient_id == p.id) {
                actions = actions.child(done("pf-sent", t("people_profile_request_sent"), &th));
            } else {
                let (glyph, tip) = match open.request {
                    "loading" => ("loader-2", t("people_profile_add_friend")),
                    "error" => ("rotate-ccw", t("people_profile_retry")),
                    _ => ("user-plus", t("people_profile_add_friend")),
                };
                let id = p.id.clone();
                // Disabled while its request is on its way.
                actions = actions.child(small("pf-add", glyph, tip, &th).on_click(cx.listener(move |this, _, _, cx| this.send_profile_request(&id, cx))).skip(open.request == "loading"));
            }
        }
        // Their security number, to compare and verify (Task 28): someone else, a person, a friend or someone the user
        // shares a conversation with, while this device's encrypted conversations are ready.
        let shared = st.conversations.iter().any(|c| c.members.iter().any(|m| m.user_id == p.id));
        let verified = crate::e2e::app::shown().contacts.verified.get(&p.id).copied().unwrap_or(false);
        if !me.is_empty() && p.id != me && !p.bot && (friend || shared) && crate::e2e::app::state().name() == "ready" {
            let (id, name) = (p.id.clone(), p.username.clone());
            actions = actions.child(
                div()
                    .id("pf-verify")
                    .h(px(28.))
                    .w(px(32.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::TILE)
                    .bg(th.c.secondary_fill)
                    .cursor_pointer()
                    .tooltip(ui::tooltip::tip(t("e2e_verify_number"), None))
                    .child(ui::lucide("shield-check", 16., th.c.accent_text))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.profile = None;
                        this.open_safety_number(&id, &name, cx);
                    }))
                    .focus_stop(radius::TILE, None),
            );
        }
        if space.is_some() {
            let label = if open.show_permissions { t("people_profile_hide_permissions") } else { t("people_profile_view_permissions") };
            actions = actions.child(ui::button("pf-perms", label, ui::Variant::Secondary, ui::Size::Sm, false, cx).on_click(cx.listener(|this, _, _, cx| {
                if let Some(p) = this.profile.as_mut() {
                    p.show_permissions = !p.show_permissions;
                }
                cx.notify();
            })));
        }
        // The sunk box: who they are, then what's theirs.
        let separator = || div().my(px(12.)).h(px(1.)).w_full().bg(th.c.line);
        let overline = |s: String| div().mb(px(6.)).text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(s.to_uppercase());
        let mut sunk = div()
            .id("pf-sunk")
            .mt(px(16.))
            .max_h(px((f32::from(window.viewport_size().height) - if can_message { 376. } else { 330. }).max(160.)))
            .overflow_y_scroll()
            .rounded(px(14.))
            .bg(th.c.sunk)
            .p(px(12.))
            .child(div().flex().items_center().gap(px(2.)).text_size(px(16.)).line_height(relative(1.15)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(p.name.clone()).when(verified, |d| d.child(div().id("pf-verified").tooltip(ui::tooltip::tip(t("e2e_verified"), None)).child(crate::chat::conversation::verified_mark(&th)))))
            .child(div().mt(px(2.)).text_size(px(12.5)).text_color(th.c.ink2).child(format!("@{}", p.username)))
            // Their custom status under their @username, wrapping (desktop#694).
            .children(crate::chat::markdown::custom_status(p.status_text.as_deref(), p.status_emoji.as_deref(), &crate::chat::emoji_data::emoji_names(&st), 13., th.c.ink, &th, 0, false).map(|s| div().mt(px(6.)).line_height(relative(1.4)).child(s)));
        if p.badges & 1 != 0 {
            sunk = sunk.child(div().mt(px(8.)).flex().gap(px(4.)).child(img("badges/silly.webp").size(px(24.)).rounded(px(6.)).id("badge-silly").tooltip(ui::tooltip::tip(t("shell_badge_silly"), None))));
        }
        if !p.bio.trim().is_empty() {
            let names = space.as_ref().map(|s| crate::chat::view::chip_names(s.rooms.first().map(|r| r.id.as_str()).unwrap_or(""), &st)).unwrap_or_default();
            // A bio's links open (LinkDrawing); its mentions and rooms take no click.
            let md = crate::chat::markdown::Names {
                users: names.users,
                rooms: Default::default(),
                emojis: names.emojis,
                colors: Default::default(),
                hits: vec![],
                on_click: Some(std::rc::Rc::new(|target: &crate::chat::markdown::Target, _: gpui::Point<gpui::Pixels>, _: &mut Window, cx: &mut gpui::App| {
                    if let crate::chat::markdown::Target::Link(url) = target {
                        cx.open_url(url);
                    }
                })),
                on_menu: Some(crate::chat::default_menu::link_menu(cx.entity().downgrade())),
                inert_mentions: true,
            };
            sunk = sunk
                .child(separator())
                .child(overline(t("people_profile_about")))
                .child(div().font_family(crate::theme::faces::CONTENT).text_size(px(13.5)).line_height(relative(1.4)).child(crate::chat::markdown::render_at(&p.bio, &md, 13.5, th.c.ink, crate::chat::markdown::Tone::Page, &th)));
        }
        let now = crate::common::now_ms() as f64;
        let acts = crate::activity::shown_activities(st.activities.get(&p.id), now);
        if !acts.is_empty() {
            // ActivityList: Spotify's as the song with its progress, any other with its icons and how long it has gone.
            let mut list = div().flex().flex_col().gap(px(8.));
            let text = |a: &serde_json::Value, k: &str| a.get(k).and_then(serde_json::Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
            for (n, a) in acts.iter().enumerate() {
                let start = a.pointer("/timestamps/start").and_then(serde_json::Value::as_f64);
                if crate::activity::is_spotify(a) {
                    let start = start.unwrap_or(now);
                    let length = (a.pointer("/timestamps/end").and_then(serde_json::Value::as_f64).unwrap_or(start) - start).max(0.);
                    let elapsed = (now - start).max(0.).min(length);
                    let url = crate::activity::spotify_search_url(a);
                    let mut lines = div().flex().flex_col().min_w_0().child(
                        // An <a>, so a tab stop: the box round its line, as the line's own clip (truncate) would hide the
                        // ring drawn round it.
                        div()
                            .id(SharedString::from(format!("act-song-{n}")))
                            .min_w_0()
                            .cursor_pointer()
                            .tooltip(ui::tooltip::tip(t("call_activity_spotify_find"), None))
                            .on_click(move |_, _, cx| cx.open_url(&url))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(14.)).line_height(px(20.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.c.ink)
                                    // An <a>: the base layer underlines it.
                                    .underline()
                                    .child(text(a, "details").unwrap_or_default()),
                            )
                            .focus_stop(px(0.), None),
                    );
                    if let Some(artist) = text(a, "state") {
                        lines = lines.child(div().truncate().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(tv("call_activity_spotify_artist", &[("artist", artist.into())])));
                    }
                    if let Some(album) = a.pointer("/assets/large_text").and_then(serde_json::Value::as_str).filter(|s| !s.is_empty()) {
                        lines = lines.child(div().truncate().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(tv("call_activity_spotify_album", &[("album", album.to_string().into())])));
                    }
                    let mut block = div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(div().text_size(px(12.)).line_height(px(16.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(t("call_activity_spotify_listening")))
                        .child(div().flex().items_center().gap(px(8.)).child(div().size(px(40.)).flex_none().rounded(px(4.)).bg(th.c.card).flex().items_center().justify_center().child(crate::ui::svg_image::svg_image(SPOTIFY_LOGO).size(px(24.)))).child(lines));
                    if length > 0. {
                        block = block.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(10.))
                                .text_color(th.c.ink2)
                                .child(crate::activity::format_playback_time(elapsed))
                                .child(div().h(px(4.)).flex_1().rounded_full().overflow_hidden().bg(crate::theme::mix_alpha(th.c.ink, 0.1)).child(div().h_full().rounded_full().bg(th.c.ink).w(relative((elapsed / length) as f32))))
                                .child(crate::activity::format_playback_time(length)),
                        );
                    }
                    list = list.child(block);
                } else {
                    let large = crate::activity::image_of(a.pointer("/assets/large_image").and_then(serde_json::Value::as_str), true);
                    let small = crate::activity::image_of(a.pointer("/assets/small_image").and_then(serde_json::Value::as_str), false);
                    let tip = |k: &str| a.pointer(&format!("/assets/{k}")).and_then(serde_json::Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
                    let mut icons = div().relative().flex_none().size(px(40.));
                    if let Some(img) = large {
                        let mut el = div().id(SharedString::from(format!("act-large-{n}"))).size(px(40.)).rounded(px(4.)).overflow_hidden().child(crate::ui::picture::picture_bytes(img, 40., 40., gpui::ObjectFit::Cover).size(px(40.)));
                        if let Some(t) = tip("large_text") {
                            el = el.tooltip(ui::tooltip::tip(t, None));
                        }
                        icons = icons.child(el);
                    }
                    if let Some(img) = small {
                        let mut el = div()
                            .id(SharedString::from(format!("act-small-{n}")))
                            .absolute()
                            .right(px(-4.))
                            .bottom(px(-4.))
                            .size(px(20.))
                            .p(px(2.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(th.c.line)
                            .bg(th.c.card)
                            .child(crate::ui::picture::picture_bytes(img, 14., 14., gpui::ObjectFit::Contain).size(px(14.)));
                        if let Some(t) = tip("small_text") {
                            el = el.tooltip(ui::tooltip::tip(t, None));
                        }
                        icons = icons.child(el);
                    }
                    let mut lines = div().flex().flex_col().min_w_0().child(div().truncate().text_size(px(14.)).line_height(px(20.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(a["name"].as_str().unwrap_or("").to_string()));
                    for k in ["details", "state"] {
                        if let Some(v) = text(a, k) {
                            lines = lines.child(div().truncate().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(v));
                        }
                    }
                    if let Some(start) = start.filter(|s| *s > 0.) {
                        lines = lines.child(div().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(crate::activity::elapsed_text(start, now)));
                    }
                    list = list.child(div().flex().items_center().gap(px(8.)).child(icons).child(lines));
                }
            }
            sunk = sunk.child(div().my(px(12.)).h(px(1.)).w_full().bg(th.c.card)).child(div().mb(px(6.)).text_size(px(13.)).font_weight(FontWeight::BOLD).text_color(th.c.ink2).child(tv("call_activity_heading", &[("count", acts.len().into())]))).child(list);
            // The times go on: the card draws again a second later, while it shows them.
            if !self.activity_tick {
                self.activity_tick = true;
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                    let _ = this.update(cx, |this, cx| {
                        this.activity_tick = false;
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        if !p.roles.is_empty() {
            let mut chips = div().flex().flex_wrap().gap(px(4.));
            for r in &p.roles {
                chips = chips.child(div().h(px(22.)).px(px(8.)).flex().items_center().gap(px(6.)).rounded(radius::CHIP).bg(th.c.secondary_fill).child(role_dot(r, &th)).child(div().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(r.name.clone())));
            }
            sunk = sunk.child(separator()).child(overline(t("people_profile_roles"))).child(chips);
        }
        if open.show_permissions {
            if let Some(sp) = space.as_ref() {
                let mut combined: u32 = if p.owner { crate::permissions::flag::ADMINISTRATOR } else { 0 };
                for r in &p.roles {
                    combined |= r.permissions as u32;
                }
                if let Some(every) = sp.roles.iter().find(|r| r.id == sp.id) {
                    combined |= every.permissions as u32;
                }
                let mut names: Vec<String> = crate::permissions::ALL.iter().filter(|(f, _, _)| combined & f == *f).map(|(_, n, _)| t(n)).collect();
                names.sort();
                let mut list = div().flex().flex_col().gap(px(6.));
                if names.is_empty() {
                    list = list.child(div().text_size(px(12.)).italic().text_color(th.c.ink2).child(t("people_profile_no_permissions")));
                }
                for n in names {
                    list = list.child(div().flex().items_center().text_size(px(12.)).text_color(th.c.ink).child(div().mr(px(8.)).size(px(4.)).rounded_full().bg(th.c.ink2)).child(n));
                }
                sunk = sunk.child(separator()).child(overline(t("people_profile_permissions"))).child(list);
            }
        }
        if let (Some(sp), Some(member)) = (space.as_ref(), p.member_id.clone()) {
            if crate::permissions::has_space_permission(sp, crate::permissions::flag::MANAGE_ROLES) {
                let mut roles: Vec<&GatewayRole> = sp.roles.iter().filter(|r| r.id != sp.id).collect();
                roles.sort_by(|a, b| b.position.cmp(&a.position));
                if !roles.is_empty() {
                    let mut col = div().id("pf-assign").max_h(px(128.)).overflow_y_scroll().flex().flex_col().gap(px(6.));
                    for r in roles {
                        let has = p.roles.iter().any(|x| x.id == r.id);
                        let manageable = crate::permissions::can_manage_role_at(sp, r.position);
                        let (sid, mid, rid) = (sp.id.clone(), member.clone(), r.id.clone());
                        col = col.child(
                            div()
                                .id(SharedString::from(format!("pf-role-{}", r.id)))
                                .h(px(22.))
                                .w_auto()
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .px(px(8.))
                                .rounded(radius::CHIP)
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .when(has, |d| d.bg(th.c.chosen).text_color(th.c.chosen_ink))
                                .when(!has, |d| d.bg(th.c.secondary_fill).text_color(th.c.ink))
                                .when(!manageable, |d| d.opacity(0.45).tooltip(ui::tooltip::tip(t("people_profile_role_locked"), None)))
                                .when(manageable, |d| d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.toggle_member_role(&sid, &mid, &rid, has, cx))))
                                .child(role_dot(r, &th))
                                .child(r.name.clone())
                                .when(has, |d| d.child(div().text_size(px(10.)).child("✓")))
                                // A <button>, disabled where the user can't manage the role.
                                .focus_stop(radius::CHIP, None)
                                .skip(!manageable),
                        );
                    }
                    sunk = sunk.child(separator()).child(overline(t("people_profile_assign_roles"))).child(div().flex().child(col));
                }
            }
        }
        let mut body = div().relative().px(px(16.)).pb(px(16.));
        // The avatar, with its status dot, over the banner's lower left.
        body = body.child(
            div()
                .absolute()
                .top(px(-48.))
                .left(px(16.))
                .rounded_full()
                // The ring as padding: GPUI draws a border over what's placed at the box's edge (the status dot), which
                // stands at the avatar's lower right, inside the ring, as inside the source's border.
                .p(px(4.))
                .bg(th.c.pop_ring)
                .child(avatar(SharedString::from(format!("pf-av-{}", p.id)), p.avatar.clone(), &p.name, 80.))
                // The dot ringed in the card's colour (`text-duvet-pop-ring`), as the frame round the avatar is and as the
                // source's MemberProfilePopover and Settings' preview ring it (desktop#773).
                .child(crate::shell::sidebar::status_dot(p.status, p.mobile, crate::shell::sidebar::Dot::Avatar(80.), th.c.pop_ring, &th).absolute().right(px(4.)).bottom(px(4.))),
        );
        body = body.child(actions).child(sunk);
        if can_message {
            let id = p.id.clone();
            body = body.child(
                ui::button("pf-message", t("people_profile_message"), ui::Variant::Primary, ui::Size::Md, false, cx)
                    .mt(px(12.))
                    .w_full()
                    .flex_row_reverse()
                    .justify_center()
                    .child(ui::lucide("message-circle", 16., th.c.on_accent))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.profile = None;
                        this.open_friend_dm(&id, crate::shell::pane::OpenHow::Here, cx);
                    })),
            );
        }
        // Kick and Ban, when the API would let the user act on this member: in a Space only.
        if let Some((target, kick, ban)) = space.as_ref().and_then(|sp| crate::chat::moderation::moderation_of(sp, &p.id, p.member_id.as_deref(), &p.name)) {
            let mut items = div().mt(px(12.)).pt(px(8.)).border_t_1().border_color(th.c.line).flex().flex_col().gap(px(2.));
            if kick {
                let t2 = target.clone();
                let e = entity.clone();
                items = items.child(ui::menu::menu_item_button("pf-kick", Some("user-minus"), tv("people_kick_member", &[("name", p.name.clone().into())]), true, false, move |_, _, cx| {
                    let t2 = t2.clone();
                    let _ = e.update(cx, |this, cx| {
                        this.profile = None;
                        this.kick_from_space(t2, cx);
                    });
                }, cx));
            }
            if ban {
                let e = entity.clone();
                items = items.child(ui::menu::menu_item_button("pf-ban", Some("ban"), tv("people_ban_member", &[("name", p.name.clone().into())]), true, false, move |_, window, cx| {
                    let target = target.clone();
                    let _ = e.update(cx, |this, cx| {
                        this.profile = None;
                        this.ask_ban(target, window, cx);
                    });
                }, cx));
            }
            body = body.child(items);
        }
        let banner: AnyElement = match &p.banner {
            Some(src) => div().h(px(128.)).w_full().rounded_t(px(15.)).overflow_hidden().child(crate::ui::picture::picture(src.clone(), 340., 128., ObjectFit::Cover).size_full()).into_any_element(),
            None => div().h(px(128.)).w_full().rounded_t(px(15.)).bg(banner_fill(&p, &th)).into_any_element(),
        };
        let vp = window.viewport_size();
        let w = 320.;
        let left = if open.below {
            f32::from(open.at.x)
        } else if open.right {
            f32::from(open.at.x) + 10.
        } else {
            f32::from(open.at.x) - 10. - w
        };
        let left = left.max(10.).min(f32::from(vp.width) - w - 10.);
        // bits-ui's collision avoidance: the card keeps 10 px inside the window, by the height it was last drawn at.
        let height = open.height.clone();
        // Until it's been drawn once, a card's height is taken as a typical one (620 px), so its first frame already sits
        // inside the window.
        let drawn = if height.get() > 0. { height.get() } else { 620. };
        let top = (f32::from(open.at.y)).min(f32::from(vp.height) - drawn - 10.).max(10.);
        let anchored = open.anchored;
        let card = div()
            .id("profile")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(w))
            .occlude()
            .rounded(radius::CARD)
            .bg(th.c.card)
            // FLOATING_CARD's edge (#808), the card's outer pixel, under the banner, which covers it on three sides
            // as the source's banner covers the card's border (#800): GPUI paints an element's border over its
            // children, so the edge is a line of its own, drawn before them where the border would lie, its corners
            // the card's (a ring rounds its width more than the radius it's given). The card's paddings stay as
            // they are: with the source's border, its 15 px and its banner's -mx-px -mt-px are the same places.
            .child(ui::ring(1., th.c.line, radius::CARD - px(1.)).inset_0())
            .shadow(th.shadow.float.clone())
            .text_color(th.c.ink)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                // A link's menu over it (the bio's) takes the press first.
                if this.a_menu_is_open() {
                    return;
                }
                this.profile = None;
                cx.notify();
            }))
            // Esc closes it, as a Popover's does.
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.profile = None;
                    cx.notify();
                }
            }))
            .child(
                gpui::canvas(
                    move |b, window, _| {
                        let h = f32::from(b.size.height);
                        if (h - height.get()).abs() > 0.5 {
                            height.set(h);
                            window.refresh();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(banner)
            .child(body);
        // float-in and fade-in, and float-out once it's closed (#400). Its Popover keeps the focus, which goes back as it
        // closes only to its row's button, not beside an anchor (#267).
        Some(crate::motion::surface(crate::motion::Surface::Float, "profile-shown", crate::ui::focus::scope(card, crate::ui::focus::Opens::First).returns(!anchored)))
    }
}

/// Spotify's mark, in its green (ActivityList's inline SVG).
const SPOTIFY_LOGO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#1ED760" d="M12 0C5.4 0 0 5.4 0 12s5.4 12 12 12 12-5.4 12-12S18.66 0 12 0zm5.521 17.34c-.24.359-.66.48-1.021.24-2.82-1.74-6.36-2.101-10.561-1.141-.418.122-.779-.179-.899-.539-.12-.421.18-.78.54-.9 4.56-1.021 8.52-.6 11.64 1.32.42.18.479.659.301 1.02zm1.44-3.3c-.301.42-.841.6-1.262.3-3.239-1.98-8.159-2.58-11.939-1.38-.479.12-1.02-.12-1.14-.6-.12-.48.12-1.021.6-1.141C9.6 9.9 15 10.561 18.72 12.84c.361.181.54.78.241 1.2zm.12-3.36C15.24 8.4 8.82 8.16 5.16 9.301c-.6.179-1.2-.181-1.38-.721-.18-.601.18-1.2.72-1.381 4.26-1.26 11.28-1.02 15.721 1.621.539.3.719 1.02.419 1.56-.299.421-1.02.599-1.559.3z"/></svg>"##;
