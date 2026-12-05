//! MediaControls with MediaPanel and VoiceStatus: the call panel at the sidebar's foot, above the profile row, while
//! the user is in voice. Its first row says where they are: the signal tile (alive while connected), "Voice connected"
//! (or how far the connection is) over the room and its Space, which opens it, the faces of who's there, and
//! Disconnect. Under it the controls: the microphone with its picker's chevron, the sound, noise suppression, the camera
//! and the screen.
use std::rc::Rc;

use gpui::{AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, div, prelude::*, px, relative};

use crate::common::avatar_url;
use crate::i18n::t;
use crate::shell::{AppView, SharedMenu, menu_handler};
use crate::store::state::State;
use crate::theme::{Theme, theme};
use crate::ui::{self, focus::FocusStop};
use crate::voice::Conn;

thread_local! {
    /// The panel's share button, which its menu opens over.
    static PANEL_SHARE: std::cell::Cell<gpui::Bounds<gpui::Pixels>> = std::cell::Cell::new(gpui::Bounds::default());
}

/// MediaButton's panel shape: 30 tall, as wide as its cell. Held, mute and deafen are the red's tint under its red
/// glyph, deeper under the pointer unless disabled (`ui::held_red`, desktop#807); another switch held is the ink's fill.
fn panel_button(id: &str, icon: &'static str, tip: String, pressed: bool, danger: bool, disabled: bool, th: &Theme) -> gpui::Stateful<gpui::Div> {
    let (red_fill, red, deeper) = ui::held_red(false, &th.c);
    let (bg, ink) = if pressed && danger {
        (red_fill, red)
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
        .when(!disabled && pressed && danger, |d| d.hover(move |s| s.bg(deeper)))
        .tooltip(ui::tooltip::tip(tip, None))
        .child(ui::lucide(icon, 16., ink))
}

impl AppView {
    /// The sidebar's block: the slim row while the controls are popped out, else the call panel while in voice.
    pub(super) fn voice_panel(&mut self, st: &State, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.media_window.is_some() {
            return self.popped_out_row(cx);
        }
        self.voice_panel_of(st, true, cx)
    }

    /// The panel as the pop-out draws it: without its card, and without the pop-out's own button.
    pub(crate) fn voice_panel_unframed(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let st = crate::store::store(cx).read(cx).state.clone();
        self.voice_panel_of(&st, false, cx)
    }

    fn voice_panel_of(&mut self, st: &State, framed: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let snap = crate::voice::snapshot();
        let room_id = snap.room.clone()?;
        let th = theme(cx).clone();
        let space = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == room_id));
        let room = space.and_then(|s| s.rooms.iter().find(|r| r.id == room_id));
        let can_speak = voice_can_speak(st);
        if !can_speak && !snap.muted {
            crate::voice::mute_without_speak();
        }
        let can_video = match (space, room) {
            (Some(s), Some(r)) => crate::permissions::has_permission(s, r, crate::permissions::flag::VIDEO),
            _ => true,
        };
        // A call's voice is in its conversation: "In a call", the chat's name, its people from the call's states.
        let call = if space.is_none() { st.conversations.iter().find(|c| c.id == room_id) } else { None };
        let live = snap.conn == Conn::Connected;
        // videoBlockLabel: not live yet, or no Video there; a call needs none.
        let video_ready = live && can_video;
        let snap_camera = snap.camera;
        let camera_tip = if !live {
            t("call_video_not_connected")
        } else if !can_video {
            crate::i18n::tv("call_video_not_allowed", &[("place", if call.is_some() { "call" } else { "room" }.into())])
        } else if snap_camera {
            t("call_camera_turn_off")
        } else {
            t("call_camera_turn_on")
        };
        let title = match snap.conn {
            Conn::Connected if call.is_some() => t("call_status_in_call"),
            Conn::Connected => t("call_status_voice_connected"),
            Conn::Failed => t("call_status_failed"),
            _ => t("call_status_connecting"),
        };
        // liveIn: what the place shows live, someone's screen, else someone's camera.
        let states: Vec<&crate::model::GatewayVoiceState> = match space {
            Some(sp) => sp.voice_states.iter().filter(|v| v.room_id == room_id).collect(),
            None => st.call_voice_states.iter().filter(|v| v.room_id == room_id).collect(),
        };
        let live_mark = if states.iter().any(|v| v.screen_sharing) {
            Some(("monitor-up", t("call_live_screen")))
        } else if states.iter().any(|v| v.camera) {
            Some(("video", t("call_live_camera")))
        } else {
            None
        };
        let place = match (room, space, call) {
            (Some(r), Some(s), _) => format!("{} · {}", r.name, s.name),
            (_, _, Some(c)) => crate::shell::pane::conversation_title(c, st.me()),
            _ => String::new(),
        };
        // The signal's mark, whose tooltip is the ping: live under 100 ms, the warning colour under 250, the
        // destructive one beyond.
        // In a call the mark is a phone, always fine, and its tooltip says so.
        let level = if call.is_some() { crate::voice::PingLevel::Fine } else { crate::voice::ping_level(crate::voice::ping()) };
        let (tint, ink, glyph) = match level {
            _ if call.is_some() => (crate::theme::mix_alpha(th.c.alive, 0.14), th.c.alive_text, "phone-call"),
            crate::voice::PingLevel::Fine => (crate::theme::mix_alpha(th.c.alive, 0.14), th.c.alive_text, "signal-high"),
            crate::voice::PingLevel::Slow => (crate::theme::mix_alpha(th.c.warn, 0.15), th.c.warn, "signal-medium"),
            crate::voice::PingLevel::Poor => (crate::theme::mix_alpha(th.c.danger, 0.15), th.c.danger, "signal-low"),
        };
        let signal = div()
            .id("vp-signal")
            .size(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(10.))
            .bg(if live { tint } else { th.c.secondary_fill })
            .tooltip(ui::tooltip::tip(if call.is_some() { t("call_status_in_call") } else { crate::voice::ping_label() }, None))
            .child(ui::lucide(glyph, 16., if live { ink } else { th.c.ink2 }))
            // A tab stop, as its Tooltip's trigger is (bits-ui's tabindex 0).
            .focus_stop(px(10.), None);
        // Who's there, three faces at most.
        let people: Vec<(String, Option<String>, String)> = match (space, call) {
            (Some(s), _) => s.voice_states.iter().filter(|v| v.room_id == room_id).filter_map(|v| s.users.iter().find(|u| u.id == v.user_id)).map(|u| (u.id.clone(), u.avatar.clone(), u.name().to_string())).collect(),
            (None, Some(c)) => st.call_voice_states.iter().filter(|v| v.room_id == room_id).filter_map(|v| c.members.iter().find(|m| m.user_id == v.user_id)).map(|m| (m.user_id.clone(), m.user.avatar.clone(), m.user.alias.clone().unwrap_or_else(|| m.user.username.clone()))).collect(),
            _ => vec![],
        };
        // FaceStack: each face but the first 4 px over the one before, placed by hand (GPUI sizes a row of avatars
        // short, and Disconnect covered them).
        let shown = people.len().min(3);
        let faces = div().flex_none().w(px(18. + 14. * shown.saturating_sub(1) as f32)).h(px(18.)).relative().children(people.iter().take(3).enumerate().map(|(i, (id, avatar, name))| {
            div().absolute().top_0().left(px(14. * i as f32)).size(px(18.)).rounded_full().child(ui::avatar::avatar(SharedString::from(format!("vpf-{id}")), avatar_url(avatar.as_deref()), name, 18.)).child(ui::ring(1.5, th.c.sb_ring, px(9.)))
        }));
        let (space_id, open_room, is_call) = (space.map(|s| s.id.clone()).unwrap_or_default(), room_id.clone(), call.is_some());
        let hover_ink = th.c.ink;
        // Its menu on a right-click (PlaceMenuItems), in the main window alone: the pop-out draws this view's panel, and
        // this view's menus draw in the main window. The row's stops open it from the menu key too, as the keyboard's
        // contextmenu goes up to the row's ContextMenu.
        let menu: Option<SharedMenu> = framed.then(|| Rc::new(place_menu(cx.entity().downgrade(), space_id.clone(), room_id.clone(), place.clone(), is_call)) as SharedMenu);
        let status = div()
            .when_some(menu.clone(), |d, m| d.on_mouse_down(gpui::MouseButton::Right, menu_handler(m)))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(signal.when_some(menu.clone(), |d, m| d.menu(menu_handler(m))))
            .child(
                ui::lit(div().id("vp-place"))
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if is_call {
                            this.open_conversation(&open_room, crate::shell::pane::OpenHow::Here, cx)
                        } else {
                            this.open_room(&space_id, &open_room, crate::shell::pane::OpenHow::Here, cx)
                        }
                    }))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(div().min_w_0().h(px(15.6)).overflow_hidden().line_clamp(1).text_ellipsis().text_size(px(12.5)).line_height(px(15.6)).font_weight(FontWeight::SEMIBOLD).text_color(if live { th.c.alive_text } else { th.c.ink2 }).child(title))
                                    // A moderator's mute or deafen of the user's own voice (desktop#672).
                                    .when(snap.server_muted, |d| d.child(crate::chat::voice_tiles::server_voice_mark(true, 10., &th)))
                                    .when(snap.server_deafened, |d| d.child(crate::chat::voice_tiles::server_voice_mark(false, 10., &th)))
                                    .children(live_mark.map(|(icon, tip)| div().id("vp-live").flex_none().tooltip(ui::tooltip::tip(tip, None)).child(ui::lucide(icon, 13., if live { th.c.alive_text } else { th.c.ink2 })))),
                            )
                            .child({
                                let line = |ink: gpui::Hsla| div().w_full().h(px(14.4)).overflow_hidden().line_clamp(1).text_ellipsis().text_size(px(11.5)).line_height(px(14.4)).text_color(ink).child(place.clone());
                                ui::lit_part(line(th.c.ink2), line(hover_ink).underline())
                            }),
                    )
                    // Its button, rounded-lg.
                    .focus_stop(px(8.), None)
                    .when_some(menu.clone(), |d, m| d.menu(menu_handler(m))),
            )
            .when(!people.is_empty(), |d| d.child(faces))
            // Pop out, before Disconnect, in the sidebar.
            .when(framed, |d| {
                d.child(ui::icon_button("vp-pop-out", "picture-in-picture-2", ui::Size::Md, false, false, cx.listener(|this, _, _, cx| this.pop_out_media(cx)), cx).tooltip(ui::tooltip::tip(t("call_pop_out"), None)).when_some(menu.clone(), |d, m| d.menu(menu_handler(m))))
            })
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
                    .tooltip(ui::tooltip::tip(if is_call { t("call_leave_call") } else { t("call_disconnect") }, None))
                    .on_click(|_, _, cx| crate::store::store(cx).update(cx, |s, cx| {
                        s.disconnect_voice();
                        cx.notify();
                    }))
                    .child(ui::lucide("phone-off", 15., th.c.on_danger))
                    // MediaButton's square: a plain button, rounded-[10px].
                    .focus_stop(px(10.), None)
                    .when_some(menu, |d, m| d.menu(menu_handler(m))),
            );
        // A moderator's mute or deafen (desktop#672): held, locked, and in the button's name.
        let muted = snap.muted || snap.server_muted;
        let deafened = snap.deafened || snap.server_deafened;
        let can_speak = can_speak && !snap.server_muted;
        let noise = crate::voice::noise_suppression();
        let mic_tip = if snap.server_muted {
            t("call_server_muted")
        } else if !can_speak {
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
            // A press mutes; a right-click, or the chevron beside it, opens the picker.
            .child(
                panel_button("vp-mic", if muted { "mic-off" } else { "mic" }, mic_tip, muted, true, !can_speak, &th)
                    .rounded_r(px(3.))
                    .on_click(move |_, _, _| {
                        if can_speak {
                            crate::voice::toggle_mute();
                        }
                    })
                    // MediaButton: a tab stop, a held one too (aria-disabled), its ring round its corners, 10 px on the
                    // left and 3 on the right; its right-click menu from the menu key too.
                    .focus_stop(px(10.), None)
                    .mark(ui::focus_ring(px(10.), th.c.accent).rounded_r(px(7.)))
                    .menu(cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_mic_menu(ui::floating::Anchor::pointer(e.position), cx);
                    })),
            )
            .child({
                let hover = th.c.hover;
                div()
                    .id("vp-mic-pick")
                    .group("vp-mic-pick")
                    .relative()
                    .h(px(30.))
                    .w(px(18.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_l(px(3.))
                    .rounded_r(px(10.))
                    .bg(th.c.secondary_fill)
                    .cursor_pointer()
                    .child(div().absolute().inset_0().rounded_l(px(3.)).rounded_r(px(10.)).invisible().group_hover("vp-mic-pick", move |s| s.visible().bg(hover)))
                    .child(gpui::canvas(|b, _, _| MIC_PICK.set(b), |_, _, _, _| {}).absolute().size_full())
                    .tooltip(ui::tooltip::tip(t("call_choose_microphone"), None))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.mic_menu.is_some() {
                            this.mic_menu = None;
                            cx.notify();
                            return;
                        }
                        // side top, align start: over the chevron, from its left edge.
                        this.open_mic_menu(ui::floating::Anchor::new(MIC_PICK.get(), ui::floating::Side::Top, ui::floating::Align::Start, px(6.)), cx);
                    }))
                    .child(ui::lucide("chevron-down", 12., th.c.ink))
                    // Its button: the ring round its corners, 3 px on the left and 10 on the right.
                    .focus_stop(px(10.), None)
                    .mark(ui::focus_ring(px(10.), th.c.accent).rounded_l(px(7.)))
            });
        // grid-cols-[1.5fr_1fr_1fr_1fr_1fr]
        let controls = div()
            .flex()
            .gap(px(6.))
            .child(div().flex().min_w_0().flex_grow().flex_basis(relative(0.)).w(relative(1.5 / 5.5)).child(mic))
            .child(panel_button("vp-deafen", if deafened { "headphone-off" } else { "headphones" }, if snap.server_deafened { t("call_server_deafened") } else if deafened { t("call_undeafen") } else { t("call_deafen") }, deafened, true, snap.server_deafened, &th).on_click(|_, _, _| crate::voice::toggle_deafen()).focus_stop(px(10.), None))
            // MediaButton's plain buttons, each a tab stop, a disabled one too (aria-disabled).
            .child(panel_button("vp-noise", "audio-lines", if noise { t("call_noise_suppression_on") } else { t("call_noise_suppression_off") }, noise, false, false, &th).on_click(|_, _, _| crate::voice::toggle_noise_suppression()).focus_stop(px(10.), None))
            .child(panel_button("vp-camera", if snap_camera { "video" } else { "video-off" }, camera_tip.clone(), snap_camera, false, !video_ready, &th).on_click(move |_, _, _| {
                if video_ready {
                    crate::voice::toggle_camera();
                }
            }).focus_stop(px(10.), None))
            .child(if snap.screen {
                panel_button("vp-screen", "screen-share-off", t("call_stop_sharing"), true, false, false, &th).on_click(|_, _, _| crate::voice::screen::stop()).focus_stop(px(10.), None)
            } else {
                // The system's own picker follows the menu: Duvet draws none.
                panel_button("vp-screen", "screen-share", if video_ready { t("call_share_screen") } else { camera_tip.clone() }, false, false, !video_ready, &th)
                    .child(gpui::canvas(|b, _, _| PANEL_SHARE.set(b), |_, _, _, _| {}).absolute().size_full())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if video_ready {
                            this.open_share_menu(PANEL_SHARE.get(), false, cx);
                        }
                    }))
                    .focus_stop(px(10.), None)
            });
        let block = div().flex().flex_col().gap(px(8.)).child(status).child(controls);
        Some(if framed { block.p(px(8.)).rounded(px(14.)).bg(th.c.sb_card).shadow(th.shadow.raised.clone()) } else { block }.into_any_element())
    }

    /// loadMics, then the menu open: the list is looked for again each time it opens.
    pub(crate) fn open_mic_menu(&mut self, at: ui::floating::Anchor, cx: &mut Context<Self>) {
        self.mic_menu = Some(at);
        self.refresh_mics(cx);
        cx.notify();
    }

    /// The microphones looked for again, off the UI thread.
    pub(crate) fn refresh_mics(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async { crate::audio::input::microphones() }).await;
            let _ = this.update(cx, |this, cx| {
                this.mics = found;
                this.mics_loaded = true;
                cx.notify();
            });
        })
        .detach();
    }

    /// micList: "Microphone", then each one, the one in use ticked; "No microphones found" once the look found none.
    /// Drawn at the window's root, as it opens from the panel or the profile row.
    pub(crate) fn mic_menu_view(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let at = self.mic_menu?;
        let th = theme(cx).clone();
        let picked = crate::audio::input::chosen();
        let mut items = vec![div().px(px(8.)).pt(px(4.)).pb(px(6.)).text_size(px(11.5)).line_height(relative(1.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(t("call_microphone")).into_any_element()];
        if self.mics.is_empty() {
            if self.mics_loaded {
                items.push(div().px(px(8.)).py(px(6.)).text_size(px(13.)).text_color(th.c.ink2).child(t("call_no_microphones")).into_any_element());
            }
        } else {
            for (i, mic) in self.mics.iter().enumerate() {
                let id = mic.id.clone();
                items.push(ui::menu::check_item(SharedString::from(format!("vp-mic-{i}")), None, mic_name(mic, i), crate::audio::input::in_use(mic, &picked), cx.listener(move |this, _, _, cx| {
                    this.mic_menu = None;
                    crate::voice::select_mic(&id);
                    cx.notify();
                }), cx));
            }
        }
        let view = cx.entity().downgrade();
        Some(
            ui::menu::menu_panel(at, items, move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.mic_menu = None;
                    cx.notify();
                });
            }, cx)
            .into_any_element(),
        )
    }
}

/// PlaceMenuItems: the voice the user is in, on a right-click (#445): its room or call (`where_` names it) opens, as the
/// place's own button does, and Disconnect or Leave call takes them out of it. The call panel's place row has it. It
/// goes once the user's voice is elsewhere.
pub(crate) fn place_menu(view: gpui::WeakEntity<AppView>, space_id: String, room: String, where_: String, is_call: bool) -> impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    crate::chat::context_menus::on_right_click(view, move |_, _, _| {
        use crate::chat::context_menus::Item;
        if crate::voice::snapshot().room.as_deref() != Some(room.as_str()) {
            return vec![];
        }
        let mut items = vec![];
        if !where_.is_empty() {
            let (space_id, room) = (space_id.clone(), room.clone());
            items.push(Item::new("arrow-up-right", crate::i18n::tv("call_open_place", &[("place", where_.clone().into())]), move |this, _, cx| {
                if is_call {
                    this.open_conversation(&room, crate::shell::pane::OpenHow::Here, cx)
                } else {
                    this.open_room(&space_id, &room, crate::shell::pane::OpenHow::Here, cx)
                }
            }));
        }
        items.push(
            Item::new("phone-off", t(if is_call { "call_leave_call" } else { "call_disconnect" }), |_, _, cx| {
                crate::store::store(cx).update(cx, |s, cx| {
                    s.disconnect_voice();
                    cx.notify();
                })
            })
            .danger(),
        );
        vec![items]
    })
}

/// canSpeakInVoice: SpeakInVoice in the voice room the user is in; anywhere else nothing stops the microphone.
pub(crate) fn voice_can_speak(st: &State) -> bool {
    let Some(room_id) = crate::voice::snapshot().room else { return true };
    let space = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == room_id));
    match space.and_then(|s| s.rooms.iter().find(|r| r.id == room_id).map(|r| (s, r))) {
        Some((s, r)) => crate::permissions::has_permission(s, r, crate::permissions::flag::SPEAK_IN_VOICE),
        None => true,
    }
}

thread_local! {
    /// The chevron's box, which the picker opens over.
    static MIC_PICK: std::cell::Cell<gpui::Bounds<gpui::Pixels>> = std::cell::Cell::new(gpui::Bounds::default());
}

/// micName: its own name, or its place in the list.
pub(crate) fn mic_name(mic: &crate::audio::input::Microphone, index: usize) -> String {
    if mic.label.is_empty() { crate::i18n::tv("call_microphone_numbered", &[("number", ((index + 1) as i64).into())]) } else { mic.label.clone() }
}
