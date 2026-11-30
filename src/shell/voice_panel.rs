//! MediaControls with MediaPanel and VoiceStatus: the call panel at the sidebar's foot, above the profile row, while
//! the user is in voice. Its first row says where they are: the signal tile (alive while connected), "Voice connected"
//! (or how far the connection is) over the room and its Space, which opens it, the faces of who's there, and
//! Disconnect. Under it the controls: the microphone with its picker's chevron, the sound, noise suppression, the camera
//! and the screen.
use gpui::{AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, div, prelude::*, px, relative};

use crate::common::avatar_url;
use crate::i18n::t;
use crate::shell::AppView;
use crate::store::state::State;
use crate::theme::{Theme, theme};
use crate::ui;
use crate::voice::Conn;

/// MediaButton's panel shape: 30 tall, as wide as its cell; pressed mute and deafen in the call red.
fn panel_button(id: &str, icon: &'static str, tip: String, pressed: bool, danger: bool, disabled: bool, th: &Theme) -> gpui::Stateful<gpui::Div> {
    let (bg, ink) = if pressed && danger {
        (th.c.call_red, gpui::white())
    } else if pressed {
        (th.c.ink, th.c.bg)
    } else {
        (th.c.secondary_fill, th.c.ink)
    };
    let group = SharedString::from(format!("{id}-group"));
    let hover = th.c.hover;
    div()
        .id(SharedString::from(id.to_string()))
        .group(group.clone())
        .relative()
        .h(px(30.))
        .min_w_0()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(10.))
        .bg(bg)
        .when(disabled, |d| d.opacity(0.45).cursor_not_allowed())
        .when(!disabled, |d| d.cursor_pointer())
        .when(!disabled && !pressed, |d| d.child(div().absolute().inset_0().rounded(px(10.)).invisible().group_hover(group, move |s| s.visible().bg(hover))))
        .tooltip(ui::tooltip::tip(tip, None))
        .child(ui::lucide(icon, 16., ink))
}

impl AppView {
    pub(super) fn voice_panel(&mut self, st: &State, cx: &mut Context<Self>) -> Option<AnyElement> {
        let snap = crate::voice::snapshot();
        let room_id = snap.room.clone()?;
        let th = theme(cx).clone();
        let space = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == room_id));
        let room = space.and_then(|s| s.rooms.iter().find(|r| r.id == room_id));
        let can_speak = match (space, room) {
            (Some(s), Some(r)) => crate::permissions::has_permission(s, r, crate::permissions::flag::SPEAK_IN_VOICE),
            _ => true,
        };
        let live = snap.conn == Conn::Connected;
        let title = match snap.conn {
            Conn::Connected => t("call_status_voice_connected"),
            Conn::Failed => t("call_status_failed"),
            _ => t("call_status_connecting"),
        };
        let place = match (room, space) {
            (Some(r), Some(s)) => format!("{} · {}", r.name, s.name),
            _ => String::new(),
        };
        let signal = div()
            .id("vp-signal")
            .size(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(10.))
            .bg(if live { crate::theme::mix_alpha(th.c.alive, 0.14) } else { th.c.secondary_fill })
            .tooltip(ui::tooltip::tip(t("call_ping_measuring"), None))
            .child(ui::lucide("signal-high", 16., if live { th.c.alive_text } else { th.c.ink2 }));
        // Who's there, three faces at most.
        let people: Vec<_> = space.map(|s| s.voice_states.iter().filter(|v| v.room_id == room_id).filter_map(|v| s.users.iter().find(|u| u.id == v.user_id)).cloned().collect()).unwrap_or_default();
        // FaceStack: each face but the first 4 px over the one before, placed by hand (GPUI sizes a row of avatars
        // short, and Disconnect covered them).
        let shown = people.len().min(3);
        let faces = div().flex_none().w(px(18. + 14. * shown.saturating_sub(1) as f32)).h(px(18.)).relative().children(people.iter().take(3).enumerate().map(|(i, u)| {
            div().absolute().top_0().left(px(14. * i as f32)).size(px(18.)).rounded_full().child(ui::avatar::avatar(SharedString::from(format!("vpf-{}", u.id)), avatar_url(u.avatar.as_deref()), u.name(), 18.)).child(ui::ring(1.5, th.c.sb_ring, px(9.)))
        }));
        let (space_id, open_room) = (space.map(|s| s.id.clone()).unwrap_or_default(), room_id.clone());
        let hover_ink = th.c.ink;
        let status = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(signal)
            .child(
                div()
                    .id("vp-place")
                    .group("vp-place")
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.open_room(&space_id, &open_room, crate::shell::pane::OpenHow::Here, cx)))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(div().w_full().h(px(15.6)).overflow_hidden().line_clamp(1).text_ellipsis().text_size(px(12.5)).line_height(px(15.6)).font_weight(FontWeight::SEMIBOLD).text_color(if live { th.c.alive_text } else { th.c.ink2 }).child(title))
                            .child(div().w_full().h(px(14.4)).overflow_hidden().line_clamp(1).text_ellipsis().text_size(px(11.5)).line_height(px(14.4)).text_color(th.c.ink2).group_hover("vp-place", move |s| s.text_color(hover_ink).underline()).child(place)),
                    ),
            )
            .when(!people.is_empty(), |d| d.child(faces))
            .child(
                div()
                    .id("vp-leave")
                    .size(px(30.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(10.))
                    .bg(th.c.danger)
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.94))
                    .tooltip(ui::tooltip::tip(t("call_disconnect"), None))
                    .on_click(|_, _, _| crate::voice::leave())
                    .child(ui::lucide("phone-off", 15., th.c.on_danger)),
            );
        let muted = snap.muted;
        let deafened = snap.deafened;
        let noise = crate::voice::noise_suppression();
        let mic_tip = if !can_speak {
            t("call_cannot_speak")
        } else if muted {
            t("call_unmute")
        } else {
            t("call_mute")
        };
        let mic = div()
            .min_w_0()
            .flex()
            .gap(px(1.))
            .flex_grow()
            .child(panel_button("vp-mic", if muted { "mic-off" } else { "mic" }, mic_tip, muted, true, !can_speak, &th).rounded_r(px(3.)).on_click(move |_, _, _| {
                if can_speak {
                    crate::voice::toggle_mute();
                }
            }))
            .child(div().id("vp-mic-pick").h(px(30.)).w(px(18.)).flex_none().flex().items_center().justify_center().rounded_l(px(3.)).rounded_r(px(10.)).bg(th.c.secondary_fill).tooltip(ui::tooltip::tip(t("call_choose_microphone"), None)).child(ui::lucide("chevron-down", 12., th.c.ink)));
        // grid-cols-[1.5fr_1fr_1fr_1fr_1fr]
        let controls = div()
            .flex()
            .gap(px(6.))
            .child(div().flex().min_w_0().flex_grow().flex_basis(relative(0.)).w(relative(1.5 / 5.5)).child(mic))
            .child(panel_button("vp-deafen", if deafened { "headphone-off" } else { "headphones" }, if deafened { t("call_undeafen") } else { t("call_deafen") }, deafened, true, false, &th).on_click(|_, _, _| crate::voice::toggle_deafen()))
            .child(panel_button("vp-noise", "audio-lines", if noise { t("call_noise_suppression_on") } else { t("call_noise_suppression_off") }, noise, false, false, &th).on_click(|_, _, _| crate::voice::toggle_noise_suppression()))
            .child(panel_button("vp-camera", "video-off", t("call_video_not_connected"), false, false, true, &th))
            .child(panel_button("vp-screen", "screen-share", t("call_share_screen"), false, false, true, &th));
        Some(div().flex().flex_col().gap(px(8.)).p(px(8.)).rounded(px(14.)).bg(th.c.sb_card).shadow(th.shadow.raised.clone()).child(status).child(controls).into_any_element())
    }
}
