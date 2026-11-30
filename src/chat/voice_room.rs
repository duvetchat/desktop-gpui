//! VoiceChannelView: a voice room in a pane. Its people as tiles in a grid (one, two or three columns), each their face
//! with the live ring and its glow while they speak, and a label of their name with their mute or deafen mark; no one
//! there, the shy mascot and "No one connected". Over its foot floats a glass bar: before joining, the room's name, how
//! many are there with their faces, and Join (locked without ViewChannels and JoinVoice); joined, the controls: the
//! microphone, the sound, the camera and the screen (with their views, phase 6's video), and Leave.
use gpui::{AnimationExt, AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px, relative};

use crate::common::avatar_url;
use crate::i18n::{t, tv};
use crate::model::Space;
use crate::permissions::{flag, has_permission};
use crate::shell::AppView;
use crate::theme::{Theme, faces, theme};
use crate::ui;

/// gridColumns.
pub fn grid_columns(count: usize) -> usize {
    match count {
        0 | 1 => 1,
        2..=4 => 2,
        _ => 3,
    }
}

/// eyesToward over the grid's cells (tilePlaces without a stage): where each face looks, by its place in `count`
/// tiles of `columns`, toward the speaker's cell, within 1 each way; straight ahead for the speaker or in silence.
pub fn eyes_toward(count: usize, columns: usize, speaker: Option<usize>) -> Vec<(f32, f32)> {
    let place = |i: usize| ((i % columns.max(1)) as f32, (i / columns.max(1)) as f32);
    (0..count)
        .map(|i| {
            let Some(s) = speaker.filter(|s| *s != i && *s < count) else { return (0., 0.) };
            let ((sx, sy), (x, y)) = (place(s), place(i));
            let (dx, dy) = (sx - x, sy - y);
            let dist = (dx * dx + dy * dy).sqrt();
            if dist == 0. { (0., 0.) } else { ((dx / dist).clamp(-1., 1.), (dy / dist).clamp(-1., 1.)) }
        })
        .collect()
}

/// animate-speak's halo, 1.4 s a breath: out to 12 px at 8 % at its middle, eased as CSS's default.
fn breath(t: f32) -> f32 {
    let half = if t < 0.5 { t * 2. } else { (1. - t) * 2. };
    // cubic-bezier(0.25, 0.1, 0.25, 1), near enough as a smoothstep.
    half * half * (3. - 2. * half)
}

/// MediaButton in a room's bar: 44 × 38 (Leave 54), its pressed look the ink's or, for mute and deafen, the call red.
fn media_button(id: &str, icon: &'static str, tip: String, pressed: bool, danger: bool, leave: bool, disabled: bool, th: &Theme) -> gpui::Stateful<gpui::Div> {
    let (bg, ink) = if leave {
        (th.c.danger, th.c.on_danger)
    } else if pressed && danger {
        (th.c.call_red, gpui::white())
    } else if pressed {
        (th.c.ink, th.c.bg)
    } else {
        (th.c.secondary_fill, th.c.ink)
    };
    let hover = th.c.hover;
    div()
        .id(SharedString::from(id.to_string()))
        .h(px(38.))
        .w(px(if leave { 54. } else { 44. }))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(12.))
        .bg(bg)
        .when(disabled, |d| d.opacity(0.45).cursor_not_allowed())
        .when(!disabled, |d| d.cursor_pointer())
        // The hover's wash over the fill (inset shadow of --duvet-hover in the source).
        .relative()
        .group(SharedString::from(format!("{id}-group")))
        .when(!disabled && !pressed && !leave, |d| d.child(div().absolute().inset_0().rounded(px(12.)).invisible().group_hover(SharedString::from(format!("{id}-group")), move |s| s.visible().bg(hover))))
        .when(leave, |d| d.hover(|s| s.opacity(0.94)))
        .tooltip(ui::tooltip::tip(tip, None))
        .child(ui::lucide(icon, 18., ink))
}

impl AppView {
    pub(crate) fn voice_room(&mut self, space: &Space, room_id: &str, room_name: &str, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let snap = crate::voice::snapshot();
        let connected = snap.room.as_deref() == Some(room_id);
        if !connected && snap.room.is_none() {
            // Out of voice, the camera's options go with the bar.
            self.camera_menu = false;
        }
        let room = space.rooms.iter().find(|r| r.id == room_id);
        let can_join = room.is_some_and(|r| has_permission(space, r, flag::VIEW_CHANNELS | flag::JOIN_VOICE));
        let can_speak = room.is_some_and(|r| has_permission(space, r, flag::SPEAK_IN_VOICE));
        let can_video = room.is_some_and(|r| has_permission(space, r, flag::VIDEO));
        let people: Vec<_> = space.voice_states.iter().filter(|v| v.room_id == room_id).cloned().collect();
        let me = crate::store::store(cx).read(cx).state.me().map(str::to_string);
        let faces_only = crate::settings::app_media::voice_faces();
        let speaking_now: Vec<bool> = people.iter().map(|v| !v.muted && (connected || me.as_deref() != Some(v.user_id.as_str())) && crate::voice::speaking(&v.user_id)).collect();
        // The last of them speaking, whom the faces look at.
        let last_speaker = speaking_now.iter().rposition(|s| *s);
        let eyes = eyes_toward(people.len(), grid_columns(people.len()), last_speaker);
        // The tiles: each person's face, its ring lit while they speak.
        let body: AnyElement = if people.is_empty() {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(4.))
                .text_color(th.c.ink2)
                .child(div().mb(px(12.)).child(crate::auth::mascot::mascot(crate::auth_form::Mood::Shy, 0., th.mode, px(120.))))
                .child(div().font_family(faces::SERIF).text_size(px(19.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(t("call_room_empty_title")))
                .when(!connected, |d| d.child(div().text_size(px(13.)).child(t("call_room_empty_line"))))
                .into_any_element()
        } else {
            let columns = grid_columns(people.len());
            let rows = people.len().div_ceil(columns);
            let mut grid = div().size_full().flex().flex_col().gap(px(10.));
            for row in 0..rows {
                let mut line = div().flex_1().min_h_0().flex().gap(px(10.));
                for col in 0..columns {
                    let Some(v) = people.get(row * columns + col) else {
                        line = line.child(div().flex_1());
                        continue;
                    };
                    let user = space.users.iter().find(|u| u.id == v.user_id);
                    let name = user.map(|u| u.name().to_string()).unwrap_or_else(|| t("shell_unknown_person"));
                    let index = row * columns + col;
                    // Faces in voice: everyone's animated face, never their picture.
                    let src = if faces_only { None } else { user.and_then(|u| avatar_url(u.avatar.as_deref())) };
                    let speaking = speaking_now[index];
                    let mark = if v.deafened {
                        Some("headphone-off")
                    } else if v.muted {
                        Some("mic-off")
                    } else {
                        None
                    };
                    let mouth = crate::voice::amplitude(&v.user_id);
                    // Whoever speaks gets the live ring, breathing, around their face: the halo a disc behind it (a
                    // thick border would show GPUI's seams), the ring over it.
                    let alive = th.c.alive;
                    let face = div()
                        .relative()
                        .rounded_full()
                        .shadow(vec![gpui::BoxShadow { color: gpui::hsla(0., 0., 0., 0.18), offset: gpui::point(px(0.), px(8.)), blur_radius: px(24.), spread_radius: px(0.) }])
                        .when(speaking, |d| {
                            d.child(div().absolute().inset_0().with_animation(SharedString::from(format!("vt-breath-{}", v.user_id)), gpui::Animation::new(std::time::Duration::from_millis(1400)).repeat(), move |d, t| {
                                let w = 3. + 9. * breath(t);
                                d.child(div().absolute().top(px(-w)).left(px(-w)).size(px(84. + 2. * w)).rounded_full().bg(crate::theme::mix_alpha(alive, 0.08 * breath(t))))
                            }))
                        })
                        .child(ui::avatar::live_avatar(SharedString::from(format!("vt-{}", v.user_id)), src, &name, 84., mouth, eyes[index]))
                        .when(speaking, |d| d.child(ui::ring(3., alive, px(42.))));
                    let mut tile = div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(20.))
                        .bg(th.c.card)
                        // Speaking, its glow takes the raised shadow's place.
                        .shadow(if speaking { vec![gpui::BoxShadow { color: crate::theme::mix_alpha(th.c.alive, 0.6), offset: gpui::point(px(0.), px(0.)), blur_radius: px(32.), spread_radius: px(-6.) }] } else { th.shadow.raised.clone() })
                        .child(face)
                        .child(
                            div()
                                .absolute()
                                .bottom(px(10.))
                                .left(px(10.))
                                .max_w(relative(0.9))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .px(px(10.))
                                .py(px(5.))
                                .rounded(px(10.))
                                .bg(th.c.media_scrim)
                                .text_size(px(12.5))
                                .line_height(relative(1.2))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.c.media_ink)
                                .children(mark.map(|m| ui::lucide(m, 13., th.c.call_red_ink)))
                                .child(div().truncate().child(name.clone())),
                        );
                    if speaking {
                        tile = tile.child(ui::ring(2., th.c.alive, px(20.)));
                    }
                    line = line.child(tile);
                }
                grid = grid.child(line);
            }
            grid.into_any_element()
        };
        // The bar over the foot: who is there and Join, or the controls.
        let bar = if connected {
            let muted = snap.muted;
            let deafened = snap.deafened;
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .p(px(6.))
                .rounded(px(18.))
                .bg(th.c.bg)
                .child(div().absolute().inset_0().rounded(px(18.)).bg(th.c.glass))
                .shadow(th.shadow.float.clone())
                .child(ui::ring(1., th.c.glass_edge, px(18.)).top_0().left_0().right_0().bottom_0())
                .child(media_button("vr-mic", if muted { "mic-off" } else { "mic" }, if muted { t("call_unmute") } else { t("call_mute") }, muted, true, false, !can_speak, &th).on_click(move |_, _, _| {
                    if can_speak {
                        crate::voice::toggle_mute();
                    }
                }))
                .child(media_button("vr-deafen", if deafened { "headphone-off" } else { "headphones" }, if deafened { t("call_undeafen") } else { t("call_deafen") }, deafened, true, false, false, &th).on_click(|_, _, _| crate::voice::toggle_deafen()))
                // The camera, and its options' chevron.
                .child(
                    div()
                        .flex()
                        .gap(px(1.))
                        .child(
                            media_button("vr-camera", "video-off", if can_video { t("call_camera_turn_on") } else { tv("call_video_not_allowed", &[("place", "room".into())]) }, false, false, false, !can_video, &th)
                                .rounded_r(px(3.))
                                .on_click(move |_, _, _| {
                                    if can_video {
                                        crate::voice::toggle_camera();
                                    }
                                }),
                        )
                        .child({
                            let hover = th.c.hover;
                            div()
                                .id("vr-camera-options")
                                .group("vr-camera-options")
                                .relative()
                                .h(px(38.))
                                .w(px(18.))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_l(px(3.))
                                .rounded_r(px(12.))
                                .bg(th.c.secondary_fill)
                                .cursor_pointer()
                                .child(div().absolute().inset_0().rounded_l(px(3.)).rounded_r(px(12.)).invisible().group_hover("vr-camera-options", move |s| s.visible().bg(hover)))
                                .child(gpui::canvas(|b, _, _| CAMERA_OPTIONS.set(b), |_, _, _, _| {}).absolute().size_full())
                                .tooltip(ui::tooltip::tip(t("call_camera_options"), None))
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_camera_menu(cx)))
                                .child(ui::lucide("chevron-up", 12., th.c.ink))
                        }),
                )
                .child(media_button("vr-screen", "screen-share", t("call_share_screen"), false, false, false, true, &th))
                .child(div().mx(px(2.)).h(px(22.)).w(px(1.)).flex_none().bg(th.c.line))
                .child(media_button("vr-leave", "phone-off", t("call_leave_voice_room"), false, false, true, false, &th).on_click(|_, _, cx| crate::store::store(cx).update(cx, |s, cx| {
                        s.disconnect_voice();
                        cx.notify();
                    })))
                .into_any_element()
        } else {
            let id = room_id.to_string();
            let count = people.len();
            let mut who = div().flex().items_center().gap(px(6.)).text_size(px(12.)).line_height(relative(1.2)).text_color(th.c.ink2);
            who = if count == 0 {
                who.child(t("call_room_empty"))
            } else {
                // FaceStack: each face but the first 4 px over the one before, placed by hand (GPUI sizes a row of
                // avatars short).
                let shown = count.min(3);
                let faces: Vec<_> = people
                    .iter()
                    .take(3)
                    .enumerate()
                    .map(|(i, v)| {
                        let user = space.users.iter().find(|u| u.id == v.user_id);
                        let name = user.map(|u| u.name().to_string()).unwrap_or_default();
                        div().absolute().top_0().left(px(14. * i as f32)).size(px(18.)).rounded_full().child(ui::avatar::avatar(SharedString::from(format!("vf-{}", v.user_id)), user.and_then(|u| avatar_url(u.avatar.as_deref())), &name, 18.)).child(ui::ring(1.5, th.c.card, px(9.)))
                    })
                    .collect();
                who.child(div().truncate().child(tv("call_people_in_room", &[("count", (count as i64).into())]))).child(div().relative().flex_none().w(px(18. + 14. * shown.saturating_sub(1) as f32)).h(px(18.)).children(faces))
            };
            let join = div()
                .id("vr-join")
                .flex_none()
                .h(px(36.))
                .px(px(14.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(12.))
                .bg(th.c.accent)
                .shadow(th.shadow.control.clone())
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.c.on_accent)
                .when(!can_join, |d| d.opacity(0.45).cursor_not_allowed())
                .when(can_join, |d| d.cursor_pointer().hover(|s| s.opacity(0.94)))
                .tooltip(ui::tooltip::tip(if can_join { t("call_join_room_tip") } else { t("call_cannot_join_room") }, None))
                .on_click(move |_, _, _| {
                    if can_join {
                        crate::voice::join(&id);
                    }
                })
                .child(ui::lucide(if can_join { "phone" } else { "lock" }, 15., th.c.on_accent))
                .child(t("call_join_room"));
            div()
                .relative()
                .max_w_full()
                .flex()
                .items_center()
                .gap(px(16.))
                .py(px(8.))
                .pr(px(8.))
                .pl(px(16.))
                .rounded(px(18.))
                .bg(th.c.bg)
                .child(div().absolute().inset_0().rounded(px(18.)).bg(th.c.glass))
                .shadow(th.shadow.float.clone())
                .child(ui::ring(1., th.c.glass_edge, px(18.)).top_0().left_0().right_0().bottom_0())
                .child(div().relative().min_w_0().flex().flex_col().gap(px(2.)).child(div().truncate().font_family(faces::SERIF).text_size(px(16.)).line_height(relative(1.2)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(room_name.to_string())).child(who))
                .child(div().relative().child(join))
                .into_any_element()
        };
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(th.c.bg)
            .child(div().flex_1().min_h_0().px(px(14.)).pt(px(14.)).pb(px(78.)).child(body))
            .child(div().absolute().left_0().right_0().bottom(px(16.)).flex().justify_center().px(px(14.)).child(bar))
            .children(if connected && self.camera_menu { Some(self.camera_menu_view(cx)) } else { None })
            .into_any_element()
    }
}

/// MediaButton's stage tone and shape (42 × 36, Leave 52): white at 14 % on the dark stage, whatever the theme; pressed,
/// the call red (mute, deafen) or the stage's light fill.
#[allow(clippy::too_many_arguments)]
fn stage_button(id: &str, icon: &'static str, tip: String, pressed: bool, danger: bool, leave: bool, disabled: bool, th: &Theme) -> gpui::Stateful<gpui::Div> {
    let (bg, ink) = if leave || (pressed && danger) {
        (th.c.call_red, gpui::white())
    } else if pressed {
        (th.c.media_ink, th.c.stage)
    } else {
        (gpui::hsla(0., 0., 1., 0.14), th.c.media_ink)
    };
    div()
        .id(SharedString::from(id.to_string()))
        .h(px(36.))
        .w(px(if leave { 52. } else { 42. }))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(12.))
        .bg(bg)
        .when(disabled, |d| d.opacity(0.45).cursor_not_allowed())
        .when(!disabled, |d| d.cursor_pointer())
        .when(!disabled && !pressed && !leave, |d| d.hover(|s| s.bg(gpui::hsla(0., 0., 1., 0.22))))
        .when(leave, |d| d.hover(|s| s.opacity(0.94)))
        .tooltip(ui::tooltip::tip(tip, None))
        .child(ui::lucide(icon, 18., ink))
}

/// A person in a call's voice: their ID, picture, name, and their mute and deafen.
type CallPerson = (String, Option<String>, String, bool, bool);

impl AppView {
    /// VoiceChannelView in callMode: the call of a DM or group in place above its chat, a dark stage whatever the theme,
    /// which folds to its bar alone. Its people in a row of tiles (180 × 136, their faces 64), then the bar: how the
    /// call's connection is, the controls (the microphone, the sound, the camera, the screen, Leave call), and the fold.
    pub(crate) fn call_stage(&mut self, conv: &crate::model::Conversation, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let st = crate::store::store(cx).read(cx).state.clone();
        let snap = crate::voice::snapshot();
        let me = st.current_user.clone();
        let voice_live = snap.room.as_deref() == Some(conv.id.as_str());
        let faces_only = crate::settings::app_media::voice_faces();
        // Who's in the call's voice, the user's own mute and deafen as this client has them, at once; the user too
        // while connected, before the gateway's echo.
        let mut people: Vec<CallPerson> = st
            .call_voice_states
            .iter()
            .filter(|v| v.room_id == conv.id)
            .map(|v| {
                let mine = me.as_ref().is_some_and(|u| u.id == v.user_id);
                let m = conv.members.iter().find(|m| m.user_id == v.user_id);
                let name = m.map(|m| m.user.alias.clone().unwrap_or_else(|| m.user.username.clone())).unwrap_or_else(|| v.user_id.chars().take(8).collect());
                (v.user_id.clone(), m.and_then(|m| m.user.avatar.clone()), name, if mine { snap.muted } else { v.muted }, if mine { snap.deafened } else { v.deafened })
            })
            .collect();
        if let Some(u) = me.as_ref().filter(|u| voice_live && !people.iter().any(|p| p.0 == u.id)) {
            people.push((u.id.clone(), u.avatar.clone(), u.name().to_string(), snap.muted, snap.deafened));
        }
        let speaking_now: Vec<bool> = people.iter().map(|p| !p.3 && crate::voice::speaking(&p.0)).collect();
        let last_speaker = speaking_now.iter().rposition(|s| *s);
        // A call's tiles are a row: one column per tile.
        let eyes = eyes_toward(people.len(), people.len().max(1), last_speaker);
        let mut row = div().size_full().flex().items_center().justify_center().gap(px(14.)).overflow_hidden();
        for (i, (id, avatar, name, muted, deafened)) in people.iter().enumerate() {
            let speaking = speaking_now[i];
            let src = if faces_only { None } else { avatar_url(avatar.as_deref()) };
            let mark = if *deafened {
                Some("headphone-off")
            } else if *muted {
                Some("mic-off")
            } else {
                None
            };
            let alive = th.c.alive;
            let face = div()
                .relative()
                .rounded_full()
                .shadow(vec![gpui::BoxShadow { color: gpui::hsla(0., 0., 0., 0.18), offset: gpui::point(px(0.), px(8.)), blur_radius: px(24.), spread_radius: px(0.) }])
                .when(speaking, |d| {
                    d.child(div().absolute().inset_0().with_animation(SharedString::from(format!("ct-breath-{id}")), gpui::Animation::new(std::time::Duration::from_millis(1400)).repeat(), move |d, t| {
                        let w = 3. + 9. * breath(t);
                        d.child(div().absolute().top(px(-w)).left(px(-w)).size(px(64. + 2. * w)).rounded_full().bg(crate::theme::mix_alpha(alive, 0.08 * breath(t))))
                    }))
                })
                .child(ui::avatar::live_avatar(SharedString::from(format!("ct-{id}")), src, name, 64., crate::voice::amplitude(id), eyes[i]))
                .when(speaking, |d| d.child(ui::ring(3., alive, px(32.))));
            row = row.child(
                div()
                    .relative()
                    .flex_none()
                    .w(px(180.))
                    .h(px(136.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(18.))
                    .bg(gpui::hsla(0., 0., 1., 0.08))
                    .when(speaking, |d| d.shadow(vec![gpui::BoxShadow { color: crate::theme::mix_alpha(alive, 0.6), offset: gpui::point(px(0.), px(0.)), blur_radius: px(32.), spread_radius: px(-6.) }]))
                    .child(ui::ring(1., gpui::hsla(0., 0., 1., 0.08), px(18.)).top_0().left_0().right_0().bottom_0())
                    .when(speaking, |d| d.child(ui::ring(2., alive, px(18.))))
                    .child(face)
                    .child(
                        div()
                            .absolute()
                            .bottom(px(10.))
                            .left(px(10.))
                            .max_w(px(160.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .px(px(10.))
                            .py(px(5.))
                            .rounded(px(10.))
                            .bg(th.c.media_scrim)
                            .text_size(px(12.5))
                            .line_height(relative(1.2))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.c.media_ink)
                            .children(mark.map(|m| ui::lucide(m, 13., th.c.call_red_ink)))
                            .child(div().truncate().child(name.clone())),
                    ),
            );
        }
        let connected = voice_live && snap.conn == crate::voice::Conn::Connected;
        let status = match (voice_live, snap.conn) {
            (true, crate::voice::Conn::Connected) => t("call_status_in_call"),
            (true, crate::voice::Conn::Failed) => t("call_status_failed"),
            _ => t("call_status_connecting"),
        };
        let (muted, deafened) = (snap.muted, snap.deafened);
        let video_tip = if voice_live { None } else { Some(t("call_video_not_connected")) };
        let controls = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(stage_button("cs-mic", if muted { "mic-off" } else { "mic" }, if muted { t("call_unmute") } else { t("call_mute") }, muted, true, false, false, &th).on_click(|_, _, _| crate::voice::toggle_mute()))
            .child(stage_button("cs-deafen", if deafened { "headphone-off" } else { "headphones" }, if deafened { t("call_undeafen") } else { t("call_deafen") }, deafened, true, false, false, &th).on_click(|_, _, _| crate::voice::toggle_deafen()))
            // The camera, and its options' chevron, as a room's bar has them.
            .child(
                div()
                    .flex()
                    .gap(px(1.))
                    .child(stage_button("cs-camera", "video-off", video_tip.clone().unwrap_or_else(|| t("call_camera_turn_on")), false, false, false, !voice_live, &th).rounded_r(px(3.)).on_click(move |_, _, _| {
                        if voice_live {
                            crate::voice::toggle_camera();
                        }
                    }))
                    .child(
                        div()
                            .id("cs-camera-options")
                            .relative()
                            .h(px(36.))
                            .w(px(18.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_l(px(3.))
                            .rounded_r(px(12.))
                            .bg(gpui::hsla(0., 0., 1., 0.14))
                            .cursor_pointer()
                            .hover(|s| s.bg(gpui::hsla(0., 0., 1., 0.22)))
                            .child(gpui::canvas(|b, _, _| CAMERA_OPTIONS.set(b), |_, _, _, _| {}).absolute().size_full())
                            .tooltip(ui::tooltip::tip(t("call_camera_options"), None))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_camera_menu(cx)))
                            .child(ui::lucide("chevron-up", 12., th.c.media_ink)),
                    ),
            )
            .child(stage_button("cs-screen", "screen-share", video_tip.unwrap_or_else(|| t("call_share_screen")), false, false, false, true, &th))
            .child(div().mx(px(2.)).h(px(22.)).w(px(1.)).flex_none().bg(gpui::hsla(0., 0., 1., 0.14)))
            .child(stage_button("cs-leave", "phone-off", t("call_leave_call"), false, false, true, false, &th).on_click(|_, _, cx| {
                crate::store::store(cx).update(cx, |s, cx| {
                    s.disconnect_voice();
                    cx.notify();
                })
            }));
        let folded = self.call_folded;
        let bar = div()
            .h(px(52.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .pr(px(12.))
            .pl(px(16.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(connected, |d| d.child(div().size(px(8.)).flex_none().rounded_full().bg(th.c.alive)))
                    .when(!connected, |d| d.child(ui::lucide("phone-call", 14., crate::theme::mix_alpha(th.c.media_ink, 0.7))))
                    .child(div().truncate().child(status)),
            )
            .child(controls)
            .child(
                div().min_w_0().flex_1().flex().justify_end().child(
                    div()
                        .id("cs-fold")
                        .size(px(32.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(10.))
                        .cursor_pointer()
                        .hover(|s| s.bg(gpui::hsla(0., 0., 1., 0.14)))
                        .tooltip(ui::tooltip::tip(if folded { t("call_show_call") } else { t("call_hide_call") }, None))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.call_folded = !this.call_folded;
                            cx.notify();
                        }))
                        .child(ui::lucide(if folded { "chevron-down" } else { "chevron-up" }, 15., th.c.media_ink)),
                ),
            );
        div()
            .flex_none()
            .flex()
            .flex_col()
            .border_b_1()
            .border_color(th.c.line)
            .child(
                div()
                    .m(px(12.))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(20.))
                    .bg(th.c.stage)
                    .shadow(th.shadow.lifted.clone())
                    .text_color(th.c.media_ink)
                    .when(!folded, |d| d.child(div().h(px(184.)).flex().flex_col().gap(px(10.)).px(px(14.)).pt(px(14.)).child(row)))
                    .child(bar),
            )
            .children(if voice_live && self.camera_menu { Some(self.camera_menu_view(cx)) } else { None })
            .into_any_element()
    }
}

thread_local! {
    /// The camera options' chevron, which their menu opens over.
    static CAMERA_OPTIONS: std::cell::Cell<gpui::Bounds<gpui::Pixels>> = std::cell::Cell::new(gpui::Bounds::default());
}

impl AppView {
    /// The camera's options open (the cameras looked for again), or close.
    fn toggle_camera_menu(&mut self, cx: &mut Context<Self>) {
        self.camera_menu = !self.camera_menu;
        if self.camera_menu {
            cx.spawn(async move |this, cx| {
                let found = cx.background_spawn(async { crate::camera::cameras() }).await;
                let _ = this.update(cx, |this, cx| {
                    this.menu_cameras = found;
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// cameraOptions: "Camera", each one (the one picked ticked) or "No cameras found", then Incoming video, which
    /// keeps the menu open. Over the chevron, centred on it.
    fn camera_menu_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let picked = crate::camera::chosen();
        let mut items = vec![div().px(px(8.)).pt(px(4.)).pb(px(6.)).text_size(px(11.5)).line_height(relative(1.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(t("call_camera")).into_any_element()];
        if self.menu_cameras.is_empty() {
            items.push(div().px(px(8.)).py(px(6.)).text_size(px(13.)).text_color(th.c.ink2).child(t("call_no_cameras")).into_any_element());
        } else {
            for (i, c) in self.menu_cameras.iter().enumerate() {
                let id = c.id.clone();
                items.push(ui::menu::check_item(SharedString::from(format!("vr-cam-{i}")), None, crate::camera::name(c, i), !c.id.is_empty() && c.id == picked, cx.listener(move |this, _, _, cx| {
                    crate::camera::set_chosen(&id);
                    this.camera_menu = false;
                    cx.notify();
                }), cx));
            }
        }
        items.push(ui::menu::menu_separator(cx));
        items.push(ui::menu::check_item_hint("vr-incoming-video", t("call_incoming_video"), t("call_incoming_video_hint"), crate::voice::incoming_video(), cx.listener(|_, _, _, cx| {
            crate::voice::toggle_incoming_video();
            cx.notify();
        }), cx));
        let b = CAMERA_OPTIONS.get();
        // Centred on the chevron: GPUI anchors by a corner, so by the width this menu takes (its hint is its widest line).
        let at = gpui::point(b.origin.x + b.size.width / 2. - px(141.), b.origin.y - px(6.));
        let view = cx.entity().downgrade();
        ui::menu::menu_panel(at, gpui::Corner::BottomLeft, items, move |_, cx| {
            let _ = view.update(cx, |this, cx| {
                this.camera_menu = false;
                cx.notify();
            });
        }, cx)
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_look_toward_the_speakers_cell() {
        // Two columns: 0 1 / 2 3; 3 speaks.
        let eyes = eyes_toward(4, 2, Some(3));
        assert_eq!(eyes[3], (0., 0.));
        assert_eq!(eyes[1], (0., 1.));
        assert_eq!(eyes[2], (1., 0.));
        let d = std::f32::consts::FRAC_1_SQRT_2;
        assert!((eyes[0].0 - d).abs() < 1e-6 && (eyes[0].1 - d).abs() < 1e-6);
        // In silence, straight ahead.
        assert!(eyes_toward(3, 2, None).iter().all(|e| *e == (0., 0.)));
    }

    #[test]
    fn a_breath_peaks_at_its_middle() {
        assert_eq!(breath(0.), 0.);
        assert_eq!(breath(0.5), 1.);
        assert!(breath(0.25) > 0. && breath(0.25) < 1.);
    }

    #[test]
    fn the_grid_has_one_two_or_three_columns() {
        assert_eq!([0, 1, 2, 4, 5, 9].map(grid_columns), [1, 1, 2, 2, 3, 3]);
    }
}
