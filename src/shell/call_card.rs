//! CallCard.svelte: a call ringing here, or one the user places, as a notice at the top centre of the main column, under
//! the title line where the mentions' notices sit (they start under it). It covers nothing else and takes no focus.
//! Who calls (with the group a call comes from), or whom a placed call calls; Decline and Accept, or Cancel. A click on
//! its name opens the call's chat. The call rings (voice_calling, looped) while it shows, but one coming in during do
//! not disturb, which shows without its ring.
use std::time::Duration;

use gpui::{Animation, AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px, relative};

use crate::common::avatar_url;
use crate::i18n::t;
use crate::motion::Moving;
use crate::shell::{AppView, SharedMenu, menu_handler};
use crate::store::calls::{ActiveCall, CallState};
use crate::store::state::State;
use crate::store::store;
use crate::theme::{faces, theme};
use crate::ui::{self, focus::FocusStop};

/// callCardFace: whose photo (None for a group, or a conversation this client doesn't know, drawn with the group's
/// mark), the name, and the group a ringing call comes from.
pub fn card_face(call: &ActiveCall, st: &State) -> (Option<(String, Option<String>)>, String, Option<String>) {
    let conv = st.conversations.iter().find(|c| c.id == call.conversation_id);
    if call.state == CallState::Ringing {
        let place = conv.filter(|c| c.kind == 2).map(|c| crate::shell::pane::conversation_title(c, st.me()));
        return (Some((call.initiator_id.clone(), call.initiator_avatar.clone())), call.initiator_name.clone(), place);
    }
    let Some(conv) = conv else { return (None, t("call_unknown_chat"), None) };
    let name = crate::shell::pane::conversation_title(conv, st.me());
    let face = if conv.kind == 2 { None } else { crate::shell::pane::other_member(conv, st.me()).map(|m| (m.user_id.clone(), m.user.avatar.clone())) };
    (face, name, None)
}

/// The card's height, which the mentions' notices start under.
pub const CARD_HEIGHT: f32 = 60.;

impl AppView {
    /// The ring: the call card's, while a call rings here or is placed from here (callRings).
    pub(crate) fn keep_call_ringing(&self, st: &State) {
        let status = st.current_user.as_ref().and_then(|u| u.status);
        let rings = st.active_call.as_ref().is_some_and(|c| crate::store::calls::rings(c.state, status));
        crate::sounds::set_looping(rings.then_some(crate::sounds::Sound::VoiceCalling));
    }

    pub(crate) fn call_card_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let st = store(cx).read(cx).state.clone();
        let call = st.active_call.clone().filter(|c| c.state != CallState::Connected)?;
        let th = theme(cx).clone();
        let ringing = call.state == CallState::Ringing;
        let (face, name, place) = card_face(&call, &st);
        // noticePlace: 10 px under the title line, centred on the main column, 420 wide or as it leaves room for.
        let column_left = if self.nav_docked() { self.sidebar_prefs.width } else { 0. };
        let column = f32::from(window.viewport_size().width) - column_left;
        let width = 420f32.min(column - 32.).max(0.);
        let left = column_left + (column - width) / 2.;
        // The face's ring, pulsing out: alive while it rings, the ink's while it calls.
        let pulse = if ringing { crate::theme::mix_alpha(th.c.alive, 0.5) } else { crate::theme::mix_alpha(th.c.ink2, 0.45) };
        let photo: AnyElement = match face {
            Some((id, avatar)) => ui::avatar::avatar(SharedString::from(format!("call-card-{id}")), avatar_url(avatar.as_deref()), &name, 36.),
            None => crate::shell::sidebar::group_mark(36., &th),
        };
        let pulse_ring = move |d: gpui::Div, grow: f32, alpha: f32| {
            let inset = 4. + 18. * (grow - 1.);
            d.child(ui::ring(2., gpui::Hsla { a: alpha, ..pulse }, px(18. + inset)).top(px(-inset - 2.)).left(px(-inset - 2.)).right(px(-inset - 2.)).bottom(px(-inset - 2.)))
        };
        let face_el = div()
            .relative()
            .flex_none()
            .size(px(36.))
            .child(div().absolute().inset_0().moving_or(
                "call-pulse",
                Animation::new(Duration::from_millis(1500)).repeat(),
                move |d, t| {
                    // call-pulse: from 0.95 at half its colour to 1.15 and gone, eased out.
                    let e = 1. - (1. - t).powi(2);
                    pulse_ring(d, 0.95 + 0.2 * e, pulse.a * (1. - e))
                },
                // With motion reduced, the ring as it is without the pulse (motion-safe:animate-call-pulse).
                move |d| pulse_ring(d, 1., pulse.a),
            ))
            .child(photo);
        let line: AnyElement = if ringing {
            div()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(6.))
                .font_family(faces::CONTENT)
                .text_size(px(13.5))
                .line_height(relative(1.35))
                .child(ui::lucide("phone-incoming", 13., th.c.alive_text).flex_none())
                .child(div().min_w_0().truncate().child(t("call_incoming")).children(place.map(|p| div().text_color(th.c.ink2).child(format!(" · {p}")))))
                .into_any_element()
        } else {
            div().flex().items_center().gap(px(6.)).font_family(faces::CONTENT).text_size(px(13.5)).line_height(relative(1.35)).text_color(th.c.ink2).child(ui::lucide("phone-outgoing", 13., th.c.ink2).flex_none()).child(t("call_calling")).into_any_element()
        };
        // Its menu (#445): Accept and Decline, or Cancel, as its buttons, then Open the chat, as its name does. It goes
        // with the card, once the call is answered or over. Its buttons open it from the menu key too, as the keyboard's
        // contextmenu goes up to the card's ContextMenu.
        let menu: SharedMenu = std::rc::Rc::new(crate::chat::context_menus::on_right_click(cx.entity().downgrade(), |_, _, cx| {
            use crate::chat::context_menus::Item;
            let Some(call) = store(cx).read(cx).state.active_call.clone().filter(|c| c.state != CallState::Connected) else { return vec![] };
            let own = if call.state == CallState::Ringing {
                vec![
                    Item::new("phone", t("call_accept_call"), |_, _, cx| store(cx).update(cx, |s, cx| {
                        s.accept_call();
                        cx.notify();
                    })),
                    Item::new("phone-off", t("call_decline_call"), |_, _, cx| store(cx).update(cx, |s, cx| {
                        s.decline_call();
                        cx.notify();
                    })).danger(),
                ]
            } else {
                vec![Item::new("phone-off", t("call_cancel_call"), |_, _, cx| store(cx).update(cx, |s, cx| {
                        s.cancel_call();
                        cx.notify();
                    })).danger()]
            };
            let conv = call.conversation_id.clone();
            vec![own, vec![Item::new("message-circle", t("call_card_open_chat"), move |this, _, cx| this.open_conversation(&conv, crate::shell::pane::OpenHow::Here, cx))]]
        }));
        let conv = call.conversation_id.clone();
        let button = |id: &'static str, icon: &'static str, bg: gpui::Hsla, ink: gpui::Hsla, tip: String| {
            div().id(id).h(px(36.)).w(px(40.)).flex_none().flex().items_center().justify_center().rounded(px(12.)).bg(bg).cursor_pointer().hover(|s| s.opacity(0.92)).tooltip(ui::tooltip::tip(tip, None)).child(ui::lucide(icon, 16., ink))
        };
        let mut buttons = div().flex_none().flex().items_center().gap(px(8.));
        if ringing {
            buttons = buttons
                .child(button("call-decline", "phone-off", th.c.call_red, gpui::white(), t("call_decline")).on_click(cx.listener(|_, _, _, cx| store(cx).update(cx, |s, cx| {
                    s.decline_call();
                    cx.notify();
                }))).focus_stop(px(12.), None).menu(menu_handler(menu.clone())))
                .child({
                    // animate-ring: the alive halo out to 6 px at 20 % at each beat's middle.
                    let alive = th.c.alive;
                    button("call-accept", "phone", th.c.alive, th.c.on_alive, t("call_accept"))
                        .relative()
                        .child(div().absolute().inset_0().moving("call-accept-ring", Animation::new(Duration::from_millis(1200)).repeat(), move |d, t| {
                            let b = if t < 0.5 { t * 2. } else { (1. - t) * 2. };
                            d.child(ui::ring(6. * b, crate::theme::mix_alpha(alive, 0.2 * b), px(12.)))
                        }))
                        .on_click(cx.listener(|_, _, _, cx| store(cx).update(cx, |s, cx| {
                            s.accept_call();
                            cx.notify();
                        })))
                        .focus_stop(px(12.), None)
                        .menu(menu_handler(menu.clone()))
                });
        } else {
            buttons = buttons.child(button("call-cancel", "phone-off", th.c.call_red, gpui::white(), t("call_cancel")).on_click(cx.listener(|_, _, _, cx| store(cx).update(cx, |s, cx| {
                s.cancel_call();
                cx.notify();
            }))).focus_stop(px(12.), None).menu(menu_handler(menu.clone())));
        }
        Some(
            div()
                .absolute()
                .top(px(62.))
                .left(px(left))
                .w(px(width))
                // notice-in, and its `out:fly` 20 px up (#400).
                .child(crate::motion::surface(
                    crate::motion::Surface::Notice,
                    "call-card-shown",
                    div()
                        .id("call-card")
                        .on_mouse_down(gpui::MouseButton::Right, menu_handler(menu.clone()))
                        .occlude()
                        .relative()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        // FLOATING_CARD (#808): its edge is a border inside the box, its padding 1 px less, so what's
                        // inside stays (#800).
                        .py(px(11.))
                        .pr(px(11.))
                        .pl(px(13.))
                        .rounded(px(18.))
                        .bg(th.c.card)
                        .shadow(th.shadow.float.clone())
                        .border_1()
                        .border_color(th.c.line)
                        .text_color(th.c.ink)
                        .child(
                            div()
                                .id("call-card-open")
                                .relative()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .cursor_pointer()
                                .tooltip(ui::tooltip::tip(t("call_card_open_chat"), None))
                                .on_click(cx.listener(move |this, _, _, cx| this.open_conversation(&conv, crate::shell::pane::OpenHow::Here, cx)))
                                .child(face_el)
                                .child(div().min_w_0().flex().flex_col().gap(px(2.)).child(div().truncate().text_size(px(13.5)).line_height(relative(1.25)).font_weight(FontWeight::SEMIBOLD).child(name)).child(line))
                                // A button, the app's default ring round its rounded-xl.
                                .focus_stop(px(12.), None)
                                .menu(menu_handler(menu)),
                        )
                        .child(div().relative().child(buttons)),
                ))
                .into_any_element(),
        )
    }
}
