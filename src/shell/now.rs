//! NowSection.svelte and lib/now.ts: what's going on now, between the sidebar's rows and its foot. What asks the user
//! something (a call to join, a friend request, a team invite), the voice rooms with people in them, and the online
//! friends (off for now: SHOW_ONLINE_FRIENDS). Nothing when there's none. Its folds are kept in `duvet.nav.now.v1`.
use serde::{Deserialize, Serialize};
use serde_json::Value;

use std::rc::Rc;

use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::*, px, relative,
};

use crate::api::friends as friends_api;
use crate::common::avatar_url;
use crate::i18n::{t, tv};
use crate::model::ROOM_VOICE;
use crate::permissions::{flag, has_permission, shown_rooms};
use crate::shell::pane::OpenHow;
use crate::shell::sidebar::{chevron, chevron_in, space_icon, with_presence};
use crate::shell::{AppView, SharedMenu, menu_handler};
use crate::store::state::State;
use crate::theme::{Theme, theme};
use crate::ui::{self, LitHover, Size, avatar::avatar, focus::FocusStop};

pub const NOW_PREFS_KEY: &str = "duvet.nav.now.v1";
/// The busiest voice rooms shown before "N more rooms".
pub const NOW_ROOMS: usize = 3;
/// The faces a room's or a call's row shows before "+N".
pub const NOW_ROOM_FACES: usize = 4;
/// The online friends' group, off for now: it isn't drawn, and it doesn't make the section show by itself. Everything of
/// it stays (its heading, its faces, its fold in the prefs), as it may come back: true here brings it back as it was.
pub const SHOW_ONLINE_FRIENDS: bool = false;

/// The online friends' faces before "+N".
pub const NOW_FRIENDS: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NowPrefs {
    pub rooms_folded: bool,
    pub friends_folded: bool,
    pub all_rooms: bool,
}

pub fn load_now_prefs() -> NowPrefs {
    crate::storage::Storage::shared().get(NOW_PREFS_KEY).and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default()
}

pub fn save_now_prefs(p: &NowPrefs) {
    if let Ok(s) = serde_json::to_string(p) {
        crate::storage::Storage::shared().set(NOW_PREFS_KEY, &s);
    }
}

/// busiestRooms: the rooms with people in them, the busiest first; rooms as busy keep their order.
pub fn busiest<R: Clone>(rooms: &[(R, usize)]) -> Vec<(R, usize)> {
    let mut v: Vec<(usize, R, usize)> = rooms.iter().enumerate().filter(|(_, (_, n))| *n > 0).map(|(i, (r, n))| (i, r.clone(), *n)).collect();
    v.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
    v.into_iter().map(|(_, r, n)| (r, n)).collect()
}

/// capFaces: the first `max`, and how many more.
pub fn cap_faces<T: Clone>(items: &[T], max: usize) -> (Vec<T>, usize) {
    let faces: Vec<T> = items.iter().take(max).cloned().collect();
    let more = items.len() - faces.len();
    (faces, more)
}

/// fitFaces: all when they fit `slots`, else one place fewer, for the "+N".
pub fn fit_faces<T: Clone>(items: &[T], slots: usize) -> (Vec<T>, usize) {
    cap_faces(items, if items.len() <= slots { slots } else { slots.saturating_sub(1) })
}

/// callName: a group's name, or the other person's in a direct message.
pub fn call_name(st: &State, conversation_id: &str) -> String {
    let Some(conv) = st.conversations.iter().find(|c| c.id == conversation_id) else { return t("shell_call_untitled") };
    if conv.kind == 2 {
        return conv.name.clone().unwrap_or_else(|| t("shell_group_call_untitled"));
    }
    conv.members
        .iter()
        .find(|m| Some(m.user_id.as_str()) != st.me())
        .map(|m| m.user.alias.clone().unwrap_or_else(|| m.user.username.clone()))
        .unwrap_or_else(|| t("shell_call_untitled"))
}

/// A call card's note and whether it offers Join: the user's own call, placed on another device and still ringing the
/// others from there (callingFromAnotherDevice), says so, without Join; any other is going on, with Join.
pub fn call_card(waits: bool) -> (&'static str, bool) {
    if waits { ("shell_now_call_elsewhere", false) } else { ("shell_now_call_going_on", true) }
}

/// FaceStack: overlapping faces ringed in what's behind them, then "+N".
fn face_stack(id: &str, faces: &[(String, Option<String>, String)], more: usize, size: f32, th: &Theme) -> Div {
    let mut stack = div().flex().items_center();
    for (i, (uid, src, name)) in faces.iter().enumerate() {
        stack = stack.child(
            div()
                .relative()
                .when(i > 0, |d| d.ml(px(-6.)))
                .rounded_full()
                .child(avatar(SharedString::from(format!("{id}-{uid}")), src.clone(), name, size))
                .child(ui::ring(2., th.c.sb_ring, px(size / 2.))),
        );
    }
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(6.))
        .when(!faces.is_empty(), |d| d.child(stack))
        .when(more > 0, |d| d.child(div().text_size(px(12.)).line_height(px(16.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(format!("+{more}"))))
}

fn card(th: &Theme) -> Div {
    div().flex().items_center().gap(px(4.)).p(px(6.)).rounded(px(14.)).bg(th.c.sb_card).shadow(th.shadow.raised.clone())
}

fn card_text(name: String, note: String, th: &Theme) -> Div {
    div()
        .flex()
        .min_w_0()
        .flex_1()
        .flex_col()
        .child(div().truncate().text_size(px(13.5)).line_height(relative(1.25)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(name))
        .child(div().truncate().text_size(px(12.5)).line_height(relative(1.3)).text_color(th.c.ink2).child(note))
}

impl AppView {
    pub(super) fn now_section(&mut self, st: &State, cx: &mut Context<Self>) -> Option<Div> {
        let th = theme(cx).clone();
        let me = st.me().map(str::to_string);
        // joinableCalls: calls going on that the column offers to join; not the one this client shows (the call card's,
        // or the one it's in), nor one in the conversation the focused pane shows.
        let open_conv = self.active_tab().filter(|t| t.is_conversation()).map(|t| t.channel_id.clone());
        let shown = st.active_call.as_ref().map(|c| c.conversation_id.clone());
        let calls: Vec<String> = st.conversations_with_calls.iter().filter(|id| Some(*id) != open_conv.as_ref() && Some(*id) != shown.as_ref()).cloned().collect();
        let requests = if self.show_friends { vec![] } else { st.pending.clone() };
        let invites = st.team_invites.clone();
        // The voice rooms of the user's Spaces with people in them, those they can join; not the one they're in, which
        // is the call panel's.
        let mut rooms: Vec<((String, String), usize)> = vec![];
        let mine = crate::voice::snapshot().room;
        for sp in &st.spaces {
            for r in shown_rooms(sp) {
                if r.kind != ROOM_VOICE || !has_permission(sp, r, flag::JOIN_VOICE) || mine.as_deref() == Some(r.id.as_str()) {
                    continue;
                }
                let n = sp.voice_states.iter().filter(|v| v.room_id == r.id).count();
                rooms.push(((sp.id.clone(), r.id.clone()), n));
            }
        }
        let live = busiest(&rooms);
        let online: Vec<(String, Option<String>, String, u8, bool)> = st
            .friends
            .iter()
            .filter(|_| SHOW_ONLINE_FRIENDS)
            .filter_map(|f| {
                let u = f.other(me.as_deref());
                let status = st.status_of(&u.id);
                (status != 0).then(|| (u.id.clone(), avatar_url(u.avatar.as_deref()), u.alias.clone().unwrap_or(u.username.clone()), status, st.mobile_only(&u.id)))
            })
            .collect();
        let asks = calls.len() + requests.len() + invites.len();
        if asks == 0 && live.is_empty() && online.is_empty() {
            return None;
        }
        let mut body = div().id("now").min_h_0().flex().flex_col().overflow_y_scroll().px(px(8.)).pb(px(8.));
        if asks > 0 {
            let mut list = div().flex().flex_col().gap(px(6.)).px(px(2.)).pt(px(8.));
            for id in &calls {
                let name = call_name(st, id);
                let (note, offers_join) = call_card(crate::store::calls::calling_from_another_device(id, &st.own_calls_ringing, st.active_call.as_ref()));
                let open = id.clone();
                let hover = th.c.sb_hover;
                // Its right-click opens its chat, as the card's click does, and joins it, as its Join, but while the
                // user's own call, placed on another device, still rings there (#753).
                let menu: SharedMenu = {
                    let (id, name) = (id.clone(), name.clone());
                    Rc::new(crate::chat::context_menus::on_right_click(cx.entity().downgrade(), move |_, _, cx| {
                        use crate::chat::context_menus::Item;
                        let st = &crate::store::store(cx).read(cx).state;
                        if !st.conversations_with_calls.contains(&id) {
                            return vec![];
                        }
                        let waits = crate::store::calls::calling_from_another_device(&id, &st.own_calls_ringing, st.active_call.as_ref());
                        let members = st.conversations.iter().find(|c| c.id == id).map(|c| c.members.iter().map(|m| m.user_id.clone()).collect::<Vec<_>>()).unwrap_or_default();
                        let (open, join) = (id.clone(), id.clone());
                        let mut items = vec![Item::new("message-circle", tv("shell_now_open_call", &[("name", name.clone().into())]), move |this, _, cx| this.open_conversation(&open, OpenHow::Here, cx))];
                        if !waits {
                            items.push(Item::new("phone", t("shell_now_join"), move |_, _, cx| {
                                let (join, members) = (join.clone(), members.clone());
                                crate::store::store(cx).update(cx, |s, cx| {
                                    s.join_conversation_call(&join, members);
                                    cx.notify();
                                });
                            }));
                        }
                        vec![items]
                    }))
                };
                // A call comes with fade-in and goes with its `out:fade` (#400).
                list = list.child(crate::motion::surface(
                    crate::motion::Surface::Fade,
                    SharedString::from(format!("now-call-shown-{id}")),
                    card(&th)
                        .on_mouse_down(gpui::MouseButton::Right, menu_handler(menu.clone()))
                        .child(
                            div()
                                .id(SharedString::from(format!("now-call-{id}")))
                                .relative()
                                .child(crate::shell::keyboard::jump_spot({
                                    let open = id.clone();
                                    move |this, _, cx| this.open_conversation(&open, OpenHow::Here, cx)
                                }))
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .p(px(2.))
                                .rounded(px(10.))
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .on_click(cx.listener(move |this, _, _, cx| this.open_conversation(&open, OpenHow::Here, cx)))
                                .child(div().size(px(32.)).flex_none().flex().items_center().justify_center().rounded(px(10.)).bg(crate::theme::mix_alpha(th.c.alive, 0.14)).child(ui::lucide("phone", 16., th.c.alive_text)))
                                .child(card_text(name, t(note), &th))
                                // The card's row button (FOCUS_RING_INSET); the card itself takes no focus (withoutFocus).
                                .focus_stop(px(10.), None)
                                .ring_inside(px(0.))
                                .menu(menu_handler(menu.clone())),
                        )
                        .children(offers_join.then(|| {
                            let (join, members) = (id.clone(), st.conversations.iter().find(|c| &c.id == id).map(|c| c.members.iter().map(|m| m.user_id.clone()).collect::<Vec<_>>()).unwrap_or_default());
                            ui::button(SharedString::from(format!("now-join-{id}")), t("shell_now_join"), ui::Variant::Primary, Size::Sm, false, cx).menu(menu_handler(menu.clone())).on_click(cx.listener(move |_, _, _, cx| {
                                let (join, members) = (join.clone(), members.clone());
                                crate::store::store(cx).update(cx, |s, cx| {
                                    s.join_conversation_call(&join, members);
                                    cx.notify();
                                });
                            }))
                        })),
                ));
            }
            for req in &requests {
                let other = req.other(me.as_deref());
                let name = other.alias.clone().unwrap_or(other.username.clone());
                let busy = self.answering.contains(&req.id);
                let (yes, no) = (req.id.clone(), req.id.clone());
                // Its right-click has its answers while none is on its way, then who sent it: their profile beside the
                // card, and their ID (#753).
                let at: std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>> = Default::default();
                let menu: SharedMenu = {
                    let (id, user, at) = (req.id.clone(), other.id.clone(), at.clone());
                    Rc::new(crate::chat::context_menus::on_right_click(cx.entity().downgrade(), move |this, _, cx| {
                        use crate::chat::context_menus::Item;
                        if !crate::store::store(cx).read(cx).state.pending.iter().any(|r| r.id == id) {
                            return vec![];
                        }
                        let mut answers = vec![];
                        if !this.answering.contains(&id) {
                            let (a, d) = (id.clone(), id.clone());
                            answers.push(Item::new("check", t("shell_now_accept"), move |this, _, cx| this.answer_request(&a, true, cx)));
                            answers.push(Item::new("x", t("shell_now_decline"), move |this, _, cx| this.answer_request(&d, false, cx)).danger());
                        }
                        let (p, at, request) = (user.clone(), at.clone(), id.clone());
                        vec![
                            answers,
                            vec![
                                Item::new("user", t("people_menu_profile"), move |this, _, cx| {
                                    let card = at.get();
                                    this.open_profile(&p, None, gpui::point(card.right(), card.top()), true, cx);
                                    if let Some(open) = this.profile.as_mut().filter(|o| o.user == p) {
                                        open.for_request = Some(request.clone());
                                    }
                                }),
                                Item::copy("copy", t("people_menu_copy_id"), user.clone()),
                            ],
                        ]
                    }))
                };
                list = list.child(
                    card(&th)
                        .relative()
                        .child({
                            let at = at.clone();
                            gpui::canvas(move |b, _, _| at.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
                        })
                        .on_mouse_down(gpui::MouseButton::Right, menu_handler(menu.clone()))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .p(px(2.))
                                .child(avatar(SharedString::from(format!("now-req-{}", req.id)), avatar_url(other.avatar.as_deref()), &name, 32.))
                                .child(card_text(name.clone(), t("shell_now_wants_friends"), &th)),
                        )
                        .child(ui::icon_button(SharedString::from(format!("now-accept-{}", req.id)), "check", Size::Md, false, busy, cx.listener(move |this, _, _, cx| this.answer_request(&yes, true, cx)), cx).menu(menu_handler(menu.clone())).tooltip(ui::tooltip::tip(t("shell_now_accept"), None)))
                        .child(ui::icon_button(SharedString::from(format!("now-decline-{}", req.id)), "x", Size::Md, false, busy, cx.listener(move |this, _, _, cx| this.answer_request(&no, false, cx)), cx).menu(menu_handler(menu.clone())).tooltip(ui::tooltip::tip(t("shell_now_decline"), None))),
                );
            }
            for inv in &invites {
                let id = inv.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                let team = inv.get("team_name").and_then(Value::as_str).unwrap_or("").to_string();
                let by = inv.get("invited_by_username").and_then(Value::as_str).unwrap_or("").to_string();
                let busy = self.answering.contains(&id);
                let (yes, no) = (id.clone(), id.clone());
                // Its right-click has its answers, while none is on its way (#753).
                let menu: SharedMenu = {
                    let id = id.clone();
                    Rc::new(crate::chat::context_menus::on_right_click(cx.entity().downgrade(), move |this, _, cx| {
                        use crate::chat::context_menus::Item;
                        let pending = crate::store::store(cx).read(cx).state.team_invites.iter().any(|i| i.get("id").and_then(Value::as_str) == Some(id.as_str()));
                        if !pending || this.answering.contains(&id) {
                            return vec![];
                        }
                        let (a, d) = (id.clone(), id.clone());
                        vec![vec![
                            Item::new("check", t("shell_now_accept"), move |this, _, cx| this.answer_invite(&a, true, cx)),
                            Item::new("x", t("shell_now_decline"), move |this, _, cx| this.answer_invite(&d, false, cx)).danger(),
                        ]]
                    }))
                };
                list = list.child(
                    card(&th)
                        .on_mouse_down(gpui::MouseButton::Right, menu_handler(menu.clone()))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .p(px(2.))
                                .child(div().size(px(32.)).flex_none().flex().items_center().justify_center().rounded(px(10.)).bg(th.c.secondary_fill).child(ui::lucide("users", 16., th.c.accent_text)))
                                .child(card_text(team, tv("shell_now_team_invite", &[("name", by.into())]), &th)),
                        )
                        .child(ui::icon_button(SharedString::from(format!("now-accept-{id}")), "check", Size::Md, false, busy, cx.listener(move |this, _, _, cx| this.answer_invite(&yes, true, cx)), cx).menu(menu_handler(menu.clone())).tooltip(ui::tooltip::tip(t("shell_now_accept"), None)))
                        .child(ui::icon_button(SharedString::from(format!("now-decline-{id}")), "x", Size::Md, false, busy, cx.listener(move |this, _, _, cx| this.answer_invite(&no, false, cx)), cx).menu(menu_handler(menu.clone())).tooltip(ui::tooltip::tip(t("shell_now_decline"), None))),
                );
            }
            body = body.child(list);
        }
        let prefs = self.now_prefs;
        if !live.is_empty() {
            body = body.child(self.group_heading("now-rooms", t("shell_now_in_voice"), live.len(), prefs.rooms_folded, |p| p.rooms_folded = !p.rooms_folded, &th, cx));
            if !prefs.rooms_folded {
                let shown: Vec<_> = if prefs.all_rooms { live.clone() } else { live.iter().take(NOW_ROOMS).cloned().collect() };
                for ((space_id, room_id), _) in &shown {
                    let Some(sp) = st.space(space_id) else { continue };
                    let Some(room) = sp.rooms.iter().find(|r| &r.id == room_id) else { continue };
                    let people: Vec<(String, Option<String>, String)> = sp
                        .voice_states
                        .iter()
                        .filter(|v| &v.room_id == room_id)
                        .map(|v| {
                            let u = sp.users.iter().find(|u| u.id == v.user_id);
                            (v.user_id.clone(), u.and_then(|u| avatar_url(u.avatar.as_deref())), u.map(|u| u.username.clone()).unwrap_or_default())
                        })
                        .collect();
                    let (faces, more) = cap_faces(&people, NOW_ROOM_FACES);
                    let (s, r) = (space_id.clone(), room_id.clone());
                    let hover = th.c.sb_hover;
                    body = body.child(
                        div()
                            .id(SharedString::from(format!("now-room-{room_id}")))
                            .relative()
                            .child(crate::shell::keyboard::jump_spot({
                                let (space, room) = (space_id.clone(), room_id.clone());
                                move |this, _, cx| this.open_room(&space, &room, OpenHow::Here, cx)
                            }))
                            .h(px(34.))
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .pl(px(6.))
                            .pr(px(8.))
                            .rounded(px(10.))
                            .cursor_pointer()
                            .hover(move |st| st.bg(hover))
                            .tooltip(ui::tooltip::tip(tv("shell_now_room_in_space", &[("room", room.name.clone().into()), ("space", sp.name.clone().into())]), None))
                            .on_click(cx.listener(move |this, _, _, cx| this.open_room(&s, &r, OpenHow::Here, cx)))
                            .child(space_icon(sp.icon.as_deref().and_then(|i| avatar_url(Some(i))), &sp.name, 22., &th))
                            .child(div().size(px(7.)).flex_none().rounded_full().bg(th.c.alive))
                            .child(div().min_w_0().flex_1().truncate().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(room.name.clone()))
                            .child(face_stack(&format!("now-room-{room_id}"), &faces, more, 18., &th))
                            // A tab stop, as its button (FOCUS_RING_INSET). Its right-click, and its menu key, open it, as its
                            // click does, join its voice, as the room's Join does, and have the room's own Copy room ID (#753).
                            .focus_stop(px(10.), None)
                            .ring_inside(px(0.))
                            .menu({
                                let (space, room) = (space_id.clone(), room_id.clone());
                                crate::chat::context_menus::on_right_click(cx.entity().downgrade(), move |_, _, cx| {
                                    use crate::chat::context_menus::Item;
                                    // Gone with its row: once nobody's in its voice, or the user is.
                                    let people = crate::store::store(cx).read(cx).state.space(&space).is_some_and(|sp| sp.voice_states.iter().any(|v| v.room_id == room));
                                    if !people || crate::voice::snapshot().room.as_deref() == Some(room.as_str()) {
                                        return vec![];
                                    }
                                    let (s, r, join) = (space.clone(), room.clone(), room.clone());
                                    vec![
                                        vec![
                                            Item::new("volume-2", t("shell_open_room"), move |this, _, cx| this.open_room(&s, &r, OpenHow::Here, cx)),
                                            Item::new("phone", t("call_join_room"), move |_, _, _| crate::voice::join(&join)),
                                        ],
                                        vec![Item::copy("copy", t("shell_room_copy_id"), room.clone())],
                                    ]
                                })
                            }),
                    );
                }
                let more_rooms = live.len().saturating_sub(NOW_ROOMS);
                if more_rooms > 0 {
                    let ink = th.c.ink;
                    body = body.child(
                        div()
                            .id("now-more-rooms")
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .pl(px(11.))
                            .pr(px(10.))
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(th.c.ink2)
                            .cursor_pointer()
                            .lit_hover(move |s| s.text_color(ink))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.now_prefs.all_rooms = !this.now_prefs.all_rooms;
                                save_now_prefs(&this.now_prefs);
                                cx.notify();
                            }))
                            .child(ui::lit_lucide(if prefs.all_rooms { "chevron-up" } else { "chevron-down" }, 13., th.c.ink2, ink))
                            .child(if prefs.all_rooms { t("shell_now_busiest_only") } else { tv("shell_now_more_rooms", &[("count", more_rooms.into())]) })
                            // Its button's ring, inside its rounded-lg edge (rowFocus).
                            .focus_stop(px(8.), None)
                            .ring_inside(px(0.)),
                    );
                }
            }
        }
        if !online.is_empty() {
            body = body.child(self.group_heading("now-friends", t("shell_now_online_friends"), online.len(), prefs.friends_folded, |p| p.friends_folded = !p.friends_folded, &th, cx));
            if !prefs.friends_folded {
                let (faces, more) = fit_faces(&online, NOW_FRIENDS);
                let mut row = div().px(px(8.)).pt(px(4.)).pb(px(2.)).flex().flex_wrap().items_center();
                for (i, (uid, src, name, status, mobile)) in faces.iter().enumerate() {
                    // OnlineFriendFaces' presence: do not disturb, away (desktop#775), or else online.
                    let presence = match *status {
                        2 => t("people_presence_dnd"),
                        3 => t("status_idle"),
                        _ => t("people_presence_online"),
                    };
                    let tip = format!("{name} · {presence}");
                    row = row.child(
                        div()
                            .id(SharedString::from(format!("now-friend-{uid}")))
                            .relative()
                            // OnlineFriendFaces' click: the direct conversation with the friend (onFriend, openFriendDM).
                            .child(crate::shell::keyboard::jump_spot({
                                let uid = uid.clone();
                                move |this, _, cx| this.open_friend_dm(&uid, OpenHow::Here, cx)
                            }))
                            .flex_none()
                            .when(i > 0, |d| d.ml(px(-8.)))
                            .rounded_full()
                            .cursor_pointer()
                            .tooltip(ui::tooltip::tip(tip, None))
                            // The face's ring, then the face with the dot its Avatar draws (OnlineFriendFaces).
                            .child(ui::ring(2., th.c.sb_ring, px(13.)))
                            .child(with_presence(avatar(SharedString::from(format!("now-face-{uid}")), src.clone(), name, 26.), 26., Some(*status), *mobile, th.c.sb_ring, &th))
                            // Its button (FOCUS_RING), round.
                            .focus_stop(px(13.), None),
                    );
                }
                if more > 0 {
                    row = row.child(
                        div()
                            .id("now-more-friends")
                            .relative()
                            .child(crate::shell::keyboard::jump_spot(|this, _, cx| this.show_friends_view(cx)))
                            .ml(px(6.))
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.c.ink2)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.show_friends_view(cx)))
                            .child(format!("+{more}"))
                            // Its button (FOCUS_RING), a 26 px circle there.
                            .focus_stop(px(13.), None),
                    );
                }
                body = body.child(row);
            }
        }
        // Under a hairline, its top border, pulled 1 px up over the rows (-mt-px) so the section keeps its room (#800).
        Some(div().mt(px(-1.)).flex_none().max_h(relative(0.5)).flex().flex_col().border_t_1().border_color(th.c.sb_edge).child(body))
    }

    /// A group's heading, the sidebar's section head as a button that folds the group to it and its count.
    #[allow(clippy::too_many_arguments)]
    fn group_heading(&mut self, id: &'static str, title: String, count: usize, folded: bool, toggle: fn(&mut NowPrefs), th: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let ink = th.c.ink;
        div()
            .id(id)
            .h(px(30.))
            .w_full()
            .flex()
            .items_end()
            .gap(px(6.))
            .px(px(10.))
            .pb(px(2.))
            .rounded(px(8.))
            .text_size(px(11.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(th.c.ink2)
            .cursor_pointer()
            .lit_hover(move |s| s.text_color(ink))
            .on_click(cx.listener(move |this, _, _, cx| {
                toggle(&mut this.now_prefs);
                save_now_prefs(&this.now_prefs);
                cx.notify();
            }))
            .child(div().min_w_0().truncate().child(title))
            .when(folded, |d| d.child(count.to_string()))
            .child(div().flex_1())
            .child(div().mb(px(1.)).child(ui::lit_part(chevron(!folded, th), chevron_in(!folded, ink))))
            // Its button's ring, inside its rounded-lg edge (rowFocus).
            .focus_stop(px(8.), None)
            .ring_inside(px(0.))
            .into_any_element()
    }

    /// Whether the Now section shows a friend request's card: in the docked sidebar, outside the Friends view (which
    /// lists the requests itself), while the request waits for an answer.
    pub(crate) fn now_shows_request(&self, id: &str, cx: &gpui::App) -> bool {
        self.nav_docked() && !self.show_friends && crate::store::store(cx).read(cx).state.pending.iter().any(|r| r.id == id)
    }

    /// answerRequest: accepted or declined once; a second click while it goes does nothing.
    fn answer_request(&mut self, id: &str, accept: bool, cx: &mut Context<Self>) {
        if !self.answering.insert(id.to_string()) {
            return;
        }
        cx.notify();
        let rid = id.to_string();
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_spawn({
                    let rid = rid.clone();
                    async move { if accept { friends_api::accept_friend_request(&rid).map(|_| ()) } else { friends_api::delete_friend_request(&rid) } }
                })
                .await;
            if let Err(e) = done {
                log::warn!("{}", crate::api::api_error(&e, &t(if accept { "shell_now_accept_request_failed" } else { "shell_now_decline_request_failed" })));
            }
            let _ = this.update(cx, |this, cx| {
                this.answering.remove(&rid);
                cx.notify();
            });
        })
        .detach();
    }

    /// answerTeamInvite: it goes from the pending ones once the API takes the answer.
    fn answer_invite(&mut self, id: &str, accept: bool, cx: &mut Context<Self>) {
        if !self.answering.insert(id.to_string()) {
            return;
        }
        cx.notify();
        let iid = id.to_string();
        cx.spawn(async move |this, cx| {
            let done = cx.background_spawn({
                let iid = iid.clone();
                async move { friends_api::answer_team_invite(&iid, accept) }
            })
            .await;
            let ok = done.is_ok();
            if let Err(e) = done {
                log::warn!("{}", crate::api::api_error(&e, &t(if accept { "shell_now_accept_invite_failed" } else { "shell_now_decline_invite_failed" })));
            }
            let _ = this.update(cx, |this, cx| {
                this.answering.remove(&iid);
                if ok {
                    crate::store::store(cx).update(cx, |s, cx| {
                        s.state_mut().team_invites.retain(|i| i.get("id").and_then(Value::as_str) != Some(iid.as_str()));
                        cx.notify();
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    // The online friends' group is off for now, and kept: with no friend to list, its heading and faces aren't drawn
    // and it doesn't make the section show.
    #[test]
    #[allow(clippy::assertions_on_constants)]
    fn the_online_friends_are_off_for_now() {
        assert!(!super::SHOW_ONLINE_FRIENDS);
    }

    use super::*;

    #[test]
    fn ones_own_call_still_ringing_from_another_device_is_calling_without_join() {
        let ringing: std::collections::HashSet<String> = ["c".to_string()].into();
        let waits = crate::store::calls::calling_from_another_device("c", &ringing, None);
        assert_eq!(call_card(waits), ("shell_now_call_elsewhere", false));
        // Once someone answers it, it rings no more: going on, with Join.
        let answered = crate::store::calls::calling_from_another_device("c", &Default::default(), None);
        assert_eq!(call_card(answered), ("shell_now_call_going_on", true));
    }

    #[test]
    fn busiest_first_and_faces_capped() {
        let rooms = vec![("a", 1), ("b", 3), ("c", 0), ("d", 3)];
        assert_eq!(busiest(&rooms).iter().map(|r| r.0).collect::<Vec<_>>(), ["b", "d", "a"]);
        assert_eq!(fit_faces(&[1, 2, 3], 3), (vec![1, 2, 3], 0));
        assert_eq!(fit_faces(&[1, 2, 3, 4], 3), (vec![1, 2], 2));
    }
}
