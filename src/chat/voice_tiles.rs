//! VoiceChannelView's tiles, for a voice room and a call alike: a tile per person (their camera, else their face with the
//! mouth, the eyes and the speaking ring) and one more for each screen being shared (its video while the user watches it,
//! else the sharer's face and Watch stream). A screen share takes the stage, with everyone in a strip under it; a press
//! on a tile puts it there, and a press on the staged one gives the grid back. A call's tiles are a row on its dark
//! stage.
use std::collections::HashMap;
use std::sync::Arc;

use gpui::{AnyElement, Context, FontWeight, ImageSource, InteractiveElement, IntoElement, ObjectFit, ParentElement, RenderImage, SharedString, StatefulInteractiveElement, Styled, StyledImage, div, img, prelude::*, px, relative};

use crate::motion::Moving;
use crate::chat::voice_stage::{self, Choice, Tile, TileKind};
use crate::common::avatar_url;
use crate::i18n::{t, tv};
use crate::shell::AppView;
use crate::theme::{Theme, theme};
use crate::ui::{self, focus::FocusStop};

/// Someone in a voice room or a call, as their tiles draw them.
#[derive(Clone, Debug)]
pub struct VoicePerson {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
    pub muted: bool,
    pub deafened: bool,
    /// A moderator muted or deafened them (MuteMembers, desktop#672).
    pub server_muted: bool,
    pub server_deafened: bool,
    pub camera: bool,
    pub screen: bool,
    pub watching: Vec<String>,
}

/// ServerVoiceMark: a moderator's mute or deafen of someone in voice, wherever their voice shows (the tiles, the sidebar's
/// voice people, the voice panel for the user's own): the glyph of a mute or a deafen on a round tint of the destructive
/// colour, so it reads apart from one they chose, with its own name.
pub fn server_voice_mark(muted: bool, size: f32, th: &crate::theme::Theme) -> AnyElement {
    let label = if muted { crate::i18n::t("call_server_muted") } else { crate::i18n::t("call_server_deafened") };
    div()
        .id(SharedString::from(if muted { "server-muted" } else { "server-deafened" }))
        .flex_none()
        .p(px(3.))
        .rounded_full()
        .bg(crate::theme::mix_alpha(th.c.danger, 0.2))
        .tooltip(ui::tooltip::tip(label, None))
        .child(ui::lucide(if muted { "mic-off" } else { "headphone-off" }, size, th.c.danger))
        .into_any_element()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Size {
    Grid,
    Stage,
    Strip,
    Call,
}

impl Size {
    fn face(self) -> f32 {
        match self {
            Size::Strip => 44.,
            Size::Call => 64.,
            Size::Stage => 96.,
            Size::Grid => 84.,
        }
    }
}

/// What a stage keeps between frames: the user's choice, and the tiles it was made over.
#[derive(Default)]
pub struct StageState {
    choice: Choice,
    before: Vec<Tile>,
}

/// The frames the view drew, by stream: a newer one or a stream gone lets the older go (its texture).
#[derive(Default)]
pub struct ShownFrames {
    by_stream: HashMap<String, Arc<RenderImage>>,
    pub to_drop: Vec<Arc<RenderImage>>,
}

impl ShownFrames {
    pub(crate) fn shown(&mut self, stream: &str, frame: &Arc<RenderImage>) {
        if let Some(old) = self.by_stream.insert(stream.to_string(), frame.clone()) {
            if !Arc::ptr_eq(&old, frame) {
                self.to_drop.push(old);
            }
        }
    }

    /// Those no stream has now go too.
    pub fn sweep(&mut self) {
        let live = crate::voice::video::all_frames();
        let gone: Vec<String> = self.by_stream.iter().filter(|(_, f)| !live.iter().any(|l| Arc::ptr_eq(l, f))).map(|(k, _)| k.clone()).collect();
        for k in gone {
            if let Some(f) = self.by_stream.remove(&k) {
                self.to_drop.push(f);
            }
        }
    }
}

impl AppView {
    /// The tiles of a voice room (its grid, or the stage with its strip) or of a call (a row, or the stage with its
    /// strip). `scope` keeps the stage's choice.
    pub(crate) fn voice_tiles(&mut self, scope: &str, people: &[VoicePerson], call: bool, connected: bool, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let tiles = voice_stage::tiles_of(&people.iter().map(|p| (p.id.clone(), p.screen)).collect::<Vec<_>>());
        let state = self.stages.entry(scope.to_string()).or_default();
        state.choice = voice_stage::after_tiles(&state.choice, &state.before, &tiles);
        state.before = tiles.clone();
        let staged = voice_stage::staged_key(&tiles, &state.choice);
        let columns = if call { tiles.len().max(1) } else { super::voice_room::grid_columns(tiles.len()) };
        let places = voice_stage::tile_places(&tiles, staged.as_deref(), columns);
        let speaking: HashMap<String, bool> = people.iter().map(|p| (p.id.clone(), !p.muted && crate::voice::speaking(&p.id))).collect();
        // The last of them speaking, whom the faces look at.
        let last_speaker = people.iter().rev().find(|p| speaking.get(&p.id).copied().unwrap_or(false)).map(|p| p.id.clone());
        let eyes = voice_stage::eyes_toward(&tiles, &places, last_speaker.as_deref());
        let by_key: HashMap<&str, usize> = tiles.iter().enumerate().map(|(i, t)| (t.key.as_str(), i)).collect();
        let alone = tiles.len() == 1;
        let draw = |this: &mut AppView, tile: &Tile, size: Size, cx: &mut Context<AppView>| -> AnyElement {
            let i = by_key[tile.key.as_str()];
            let Some(person) = people.iter().find(|p| p.id == tile.user) else { return div().into_any_element() };
            let contain = staged.as_deref() == Some(tile.key.as_str()) || (!call && alone);
            this.tile_view(scope, &tiles, tile, person, size, eyes[i], speaking.get(&person.id).copied().unwrap_or(false), connected, call, contain, people, cx)
        };
        if let Some(staged) = staged.clone() {
            let stage_tile = tiles.iter().find(|t| t.key == staged).cloned();
            let strip: Vec<Tile> = tiles.iter().filter(|t| t.key != staged).cloned().collect();
            let mut col = div().size_full().flex().flex_col().gap(px(10.));
            if let Some(st) = stage_tile {
                col = col.child(div().min_h_0().flex_1().child(draw(self, &st, Size::Stage, cx)));
            }
            if !strip.is_empty() {
                let mut row = div().h(px(104.)).flex_none().flex().justify_center().gap(px(8.));
                for tile in &strip {
                    row = row.child(draw(self, tile, Size::Strip, cx));
                }
                col = col.child(row);
            }
            return col.into_any_element();
        }
        if call {
            let mut row = div().size_full().flex().items_center().justify_center().gap(px(14.)).overflow_hidden();
            for tile in &tiles {
                row = row.child(draw(self, tile, Size::Call, cx));
            }
            return row.into_any_element();
        }
        let rows = tiles.len().div_ceil(columns);
        let mut grid = div().size_full().flex().flex_col().gap(px(10.));
        for r in 0..rows {
            let mut line = div().flex_1().min_h_0().flex().gap(px(10.));
            for c in 0..columns {
                match tiles.get(r * columns + c) {
                    Some(tile) => line = line.child(draw(self, tile, Size::Grid, cx)),
                    None => line = line.child(div().flex_1()),
                }
            }
            grid = grid.child(line);
        }
        let _ = th;
        grid.into_any_element()
    }

    /// The tile on the stage of a room or call, or None for its grid.
    pub(crate) fn staged_tile(&self, scope: &str, people: &[VoicePerson]) -> Option<String> {
        let tiles = voice_stage::tiles_of(&people.iter().map(|p| (p.id.clone(), p.screen)).collect::<Vec<_>>());
        let choice = self.stages.get(scope).map(|s| s.choice.clone()).unwrap_or_default();
        voice_stage::staged_key(&tiles, &choice)
    }

    #[allow(clippy::too_many_arguments)]
    fn tile_view(&mut self, scope: &str, tiles: &[Tile], tile: &Tile, person: &VoicePerson, size: Size, eye: (f32, f32), speaking: bool, connected: bool, call: bool, contain: bool, people: &[VoicePerson], cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let me = crate::store::store(cx).read(cx).state.me().map(str::to_string);
        let local = connected && me.as_deref() == Some(person.id.as_str());
        let small = size == Size::Strip;
        let incoming = crate::voice::incoming_video();
        let faces_only = crate::settings::app_media::voice_faces();
        let src = if faces_only { None } else { avatar_url(person.avatar.as_deref()) };
        let face_size = size.face();
        let alive = th.c.alive;
        let face = |key: &str, px_size: f32, speaking: bool| {
            div()
                .relative()
                .rounded_full()
                .shadow(vec![gpui::BoxShadow { color: gpui::hsla(0., 0., 0., 0.18), offset: gpui::point(px(0.), px(8.)), blur_radius: px(24.), spread_radius: px(0.) }])
                .when(speaking, |d| {
                    d.child(div().absolute().inset_0().moving(SharedString::from(format!("breath-{key}")), gpui::Animation::new(std::time::Duration::from_millis(1400)).repeat(), move |d, t| {
                        let w = 3. + 9. * super::voice_room::breath(t);
                        d.child(div().absolute().top(px(-w)).left(px(-w)).size(px(px_size + 2. * w)).rounded_full().bg(crate::theme::mix_alpha(alive, 0.08 * super::voice_room::breath(t))))
                    }))
                })
                .child(ui::avatar::live_avatar(SharedString::from(format!("face-{key}")), src.clone(), &person.name, px_size, crate::voice::amplitude(&person.id), eye))
                .when(speaking, |d| d.child(ui::ring(3., alive, px(px_size / 2.))))
        };
        let fit = if contain { ObjectFit::Contain } else { ObjectFit::Cover };
        let key = format!("{scope}-{}", tile.key);
        let mut content: Vec<AnyElement> = vec![];
        match tile.kind {
            TileKind::Person => {
                // Their camera while it shows a frame; its view's off for the user while their incoming video is.
                let stream = crate::voice::video::camera_stream(&person.id);
                let frame = (person.camera && (local || incoming)).then(|| crate::voice::video::frame(&stream)).flatten();
                match frame {
                    Some(frame) => {
                        self.shown_frames.shown(&stream, &frame);
                        content.push(img(ImageSource::Render(frame)).absolute().inset_0().size_full().object_fit(fit).into_any_element());
                    }
                    None => {
                        content.push(
                            div()
                                .relative()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(face(&key, face_size, speaking))
                                .when(person.camera && !local && !incoming, |d| {
                                    d.child(div().absolute().right(px(-4.)).bottom(px(-4.)).p(px(6.)).rounded(px(8.)).bg(th.c.media_scrim).child(ui::lucide("video-off", if small { 11. } else { 14. }, th.c.media_ink)))
                                })
                                .into_any_element(),
                        );
                    }
                }
            }
            TileKind::Screen => {
                let watching = local || (connected && crate::voice::watching().iter().any(|w| w == &person.id));
                if !local && !incoming {
                    content.push(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(8.))
                            .text_color(if call { crate::theme::mix_alpha(th.c.media_ink, 0.7) } else { th.c.ink2 })
                            .child(ui::lucide("eye-off", if small { 16. } else { 24. }, if call { crate::theme::mix_alpha(th.c.media_ink, 0.7) } else { th.c.ink2 }))
                            .when(!small, |d| d.child(div().text_size(px(12.)).child(t("call_incoming_video_off"))))
                            .into_any_element(),
                    );
                } else if watching {
                    let frame = crate::voice::video::frame(&person.id);
                    if let Some(frame) = frame.clone() {
                        self.shown_frames.shown(&person.id, &frame);
                        // The picture itself is placed absolutely: as `size_full` in a box, taffy took its height from its aspect.
                        content.push(div().absolute().inset_0().bg(th.c.stage).into_any_element());
                        content.push(img(ImageSource::Render(frame)).absolute().inset_0().size_full().object_fit(ObjectFit::Contain).into_any_element());
                    } else {
                        // Until its first frame: the loader over the stage's colour.
                        content.push(div().absolute().inset_0().flex().items_center().justify_center().bg(crate::theme::mix_alpha(th.c.stage, 0.8)).child(ui::spinner(SharedString::from(format!("screen-load-{key}")), if small { 18. } else { 32. }, crate::theme::mix_alpha(th.c.media_ink, 0.3), th.c.media_ink)).into_any_element());
                    }
                    if !local && !small {
                        let sharer = person.id.clone();
                        let hover = th.c.call_red;
                        // Over someone else's stream, in the tile's corner: full screen, then Stop (desktop#697). The
                        // user's own share has neither: full screen, it would show itself inside itself.
                        let full = person.id.clone();
                        let corner = div().absolute().top(px(10.)).right(px(10.)).flex().items_center().gap(px(6.));
                        let corner = corner
                                .child(
                                    div()
                                        .id(SharedString::from(format!("full-screen-{key}")))
                                        .size(px(26.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(10.))
                                        .bg(th.c.media_scrim)
                                        // Faded out, not hidden: Tab still reaches it, and the keyboard's focus shows it.
                                        .opacity(0.)
                                        .group_hover(SharedString::from(format!("tile-{key}")), |s| s.opacity(1.))
                                        .when(ui::focus::keyed(), |d| d.focus(|s| s.opacity(1.)))
                                        .hover(|s| s.bg(gpui::hsla(0., 0., 1., 0.22)))
                                        .cursor_pointer()
                                        .tooltip(ui::tooltip::tip(t("call_full_screen"), None))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.enter_stream_full_screen(&full, cx);
                                        }))
                                        .child(ui::lucide("maximize", 13., th.c.media_ink))
                                        .focus_stop(px(10.), None)
                                        // The tile's menu on the menu key too, as the source's contextmenu reaches the tile
                                        // from what's in it (pickTile).
                                        .menu(tile_menu(scope, tile, person, call, connected, tiles, cx.entity().downgrade())),
                                );
                        content.push(
                            corner.child(
                            div()
                                .id(SharedString::from(format!("stop-watching-{key}")))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .px(px(10.))
                                .py(px(5.))
                                .rounded(px(10.))
                                .bg(th.c.media_scrim)
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.c.media_ink)
                                .opacity(0.)
                                .group_hover(SharedString::from(format!("tile-{key}")), |s| s.opacity(1.))
                                .when(ui::focus::keyed(), |d| d.focus(|s| s.opacity(1.)))
                                .hover(move |s| s.bg(hover))
                                .cursor_pointer()
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.stop_propagation();
                                    crate::voice::stop_watching(&sharer);
                                    cx.notify();
                                }))
                                .child(ui::lucide("screen-share-off", 13., th.c.media_ink))
                                .child(t("call_stop_watching_short"))
                                .focus_stop(px(10.), None)
                                .menu(tile_menu(scope, tile, person, call, connected, tiles, cx.entity().downgrade())),
                            )
                            .into_any_element(),
                        );
                    }
                } else {
                    // Someone else shares and the user isn't watching: Watch, only from the voice they're in.
                    let sharer = person.id.clone();
                    content.push(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(12.))
                            .child(ui::avatar::live_avatar(SharedString::from(format!("share-face-{key}")), src.clone(), &person.name, if small { 36. } else { 64. }, crate::voice::amplitude(&person.id), eye))
                            .when(connected, |d| {
                                d.child(
                                    ui::button(SharedString::from(format!("watch-{key}")), if small { t("call_watch") } else { t("call_watch_stream") }, ui::Variant::Primary, if small { ui::Size::Sm } else { ui::Size::Md }, false, cx)
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.stop_propagation();
                                            crate::voice::start_watching(&sharer);
                                            cx.notify();
                                        }))
                                        .menu(tile_menu(scope, tile, person, call, connected, tiles, cx.entity().downgrade())),
                                )
                            })
                            .into_any_element(),
                    );
                }
                // The eye: how many watch it.
                let me_watching = crate::voice::watching();
                let states: Vec<(String, Vec<String>)> = people.iter().map(|p| (p.id.clone(), p.watching.clone())).collect();
                let viewers = voice_stage::viewers_of(&person.id, &states, me.as_deref().filter(|_| connected).map(|m| (m, me_watching.as_slice())));
                let named: Vec<crate::shell::stream_window::Person> = viewers
                    .iter()
                    .map(|id| match people.iter().find(|p| &p.id == id) {
                        Some(p) => crate::shell::stream_window::Person { id: p.id.clone(), name: p.name.clone(), avatar: p.avatar.clone() },
                        None => crate::shell::stream_window::Person { id: id.clone(), name: crate::i18n::t("shell_unknown_person"), avatar: None },
                    })
                    .collect();
                let badge = self.eye_badge(&key, named, me.clone(), cx).menu(tile_menu(scope, tile, person, call, connected, tiles, cx.entity().downgrade()));
                content.push(div().absolute().top(px(10.)).left(px(10.)).child(badge).into_any_element());
            }
        }
        // A moderator's mute or deafen has a mark of its own (ServerVoiceMark).
        let mark_size = if small { 10. } else { 11. };
        let mark: Option<AnyElement> = if person.server_deafened {
            Some(server_voice_mark(false, mark_size, &th))
        } else if person.deafened {
            Some(ui::lucide("headphone-off", if small { 12. } else { 13. }, th.c.call_red_ink).into_any_element())
        } else if person.server_muted {
            Some(server_voice_mark(true, mark_size, &th))
        } else if person.muted {
            Some(ui::lucide("mic-off", if small { 12. } else { 13. }, th.c.call_red_ink).into_any_element())
        } else {
            None
        };
        // Muted for the user alone, which takes the sound of their screen too (voice/people.rs): not the user's own, whom
        // another account may have muted on this device.
        let muted_for_me = me.as_deref() != Some(person.id.as_str()) && crate::voice::people::person_sound(&person.id).muted;
        let label = div()
            .absolute()
            .flex()
            .items_center()
            .rounded(px(if small { 8. } else { 10. }))
            .bg(th.c.media_scrim)
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(relative(1.2))
            .text_color(th.c.media_ink)
            .map(|d| if small { d.bottom(px(6.)).left(px(6.)).gap(px(4.)).px(px(7.)).py(px(4.)).text_size(px(11.5)) } else { d.bottom(px(10.)).left(px(10.)).gap(px(6.)).px(px(10.)).py(px(5.)).text_size(px(12.5)) })
            .when(muted_for_me, |d| {
                d.child(
                    div()
                        .id("muted-for-me")
                        .flex_none()
                        .tooltip(ui::tooltip::tip(t("call_muted_for_me"), None))
                        .child(ui::lucide("volume-x", if small { 12. } else { 13. }, th.c.call_red_ink)),
                )
            })
            .map(|d| match tile.kind {
                TileKind::Screen => d.child(ui::lucide("screen-share", if small { 12. } else { 13. }, th.c.media_ink)).child(div().truncate().child(tv("call_stream_of", &[("name", person.name.clone().into())]))),
                TileKind::Person => d.children(mark).child(div().truncate().child(person.name.clone())),
            });
        let tile_speaking = speaking && tile.kind == TileKind::Person;
        let press = (scope.to_string(), tile.key.clone(), tiles.to_vec());
        let radius = px(match size {
            Size::Strip => 16.,
            Size::Call => 18.,
            _ => 20.,
        });
        let mut el = div().relative().size_full().min_w_0().min_h_0().flex().items_center().justify_center().overflow_hidden().rounded(radius);
        // A call's tile: its edge a border inside its box, which frames the video where a ring lay over it; its badges sit
        // 1 px further in (#800).
        el = if call {
            el.bg(gpui::hsla(0., 0., 1., 0.08)).border_1().border_color(gpui::hsla(0., 0., 1., 0.08))
        } else {
            el.bg(th.c.card).shadow(if tile_speaking { glow(&th) } else { th.shadow.raised.clone() })
        };
        if call && tile_speaking {
            el = el.shadow(glow(&th));
        }
        let el = el.children(content).child(label).when(tile_speaking, |d| d.child(ui::ring(2., th.c.alive, radius)));
        // The tile is a role=button Tab reaches (tabindex 0), Enter and Space its click. Its ring goes 2 px out, which
        // the tile's own clip would cut, as an outline isn't: the stop is a box of the tile's size round it.
        let stop = div()
            .id(SharedString::from(format!("tile-{key}")))
            .group(SharedString::from(format!("tile-{key}")))
            .relative()
            .min_w_0()
            .min_h_0()
            .flex()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.press_tile(&press.0, &press.2, &press.1, cx)));
        match size {
            Size::Strip => stop.h_full().max_w(px(150.)).flex_1(),
            Size::Call => stop.w(px(180.)).h(px(136.)).flex_none(),
            _ => stop.size_full().flex_1(),
        }
        .child(el)
        .focus_stop(radius, None)
        // A tile's menu on a right-click, and on the menu key: its person's member menu (desktop#672), as the sidebar's
        // voice people have it, with the voice items the user may use on them in a Space's voice room, or a
        // conversation's in a call; then the tile's own (#445): Focus or Back to grid, as its click, and on someone's
        // screen Watch stream or Stop watching.
        .menu(tile_menu(scope, tile, person, call, connected, tiles, cx.entity().downgrade()))
        .into_any_element()
    }
}

/// A tile's right-click (pickTile): its person as the Space has them (a room) or as the conversation lists them (a
/// call), whose Profile opens beside the tile while they're known there, whose Mention writes in the call's box (a
/// Space's voice room has none), and whose Share history is the call's conversation's; then the tile's own items, worked
/// out at each draw (tile_menu), which close the menu once the tile is gone.
fn tile_menu(scope: &str, tile: &Tile, person: &VoicePerson, call: bool, connected: bool, tiles: &[Tile], view: gpui::WeakEntity<AppView>) -> impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    let (scope, key, user, name, screen, tiles) = (scope.to_string(), tile.key.clone(), person.id.clone(), person.name.clone(), tile.kind == TileKind::Screen, tiles.to_vec());
    move |ev, _, cx| {
        let at = ev.position;
        let opened = view
            .update(cx, |this, cx| {
                let st = crate::store::store(cx).read(cx).state.clone();
                let space = (!call).then(|| st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == scope)).cloned()).flatten();
                let (member_id, known_name, bot, known) = match &space {
                    Some(sp) => {
                        let member = sp.members.iter().find(|m| m.user_id == user);
                        (member.map(|m| m.id.clone()), None, sp.users.iter().find(|u| u.id == user).is_some_and(|u| u.is_bot), member.is_some())
                    }
                    None => {
                        let member = st.conversations.iter().find(|c| c.id == scope).and_then(|c| crate::chat::members::conversation_members(c, &st).into_iter().find(|m| m.user_id == user));
                        (None, member.as_ref().map(|m| m.name.clone()), member.as_ref().is_some_and(|m| m.bot), member.is_some())
                    }
                };
                if !call && space.is_none() {
                    return false;
                }
                let person = crate::chat::member_menu::person_of(&user, member_id.as_deref(), known_name.as_deref().unwrap_or(&name), bot, space.as_ref());
                let mut state = crate::chat::member_menu::MemberMenuState::new(person, space.as_ref().map(|s| s.id.clone()), call.then(|| scope.clone()), gpui::point(at.x + px(20.), at.y - px(20.)), true);
                state.profile = known;
                state.remove_from_group = false;
                let (scope, key, user, tiles) = (scope.clone(), key.clone(), user.clone(), tiles.clone());
                state.extra = Some(std::rc::Rc::new(move |this: &mut AppView, _: &mut gpui::Window, cx: &mut gpui::Context<AppView>| {
                    use crate::chat::context_menus::{Item, TileFocus, TileNow, TileOf, TileStream, tile_menu};
                    let me = crate::store::store(cx).read(cx).state.me().map(str::to_string);
                    let staged = this.stages.get(&scope).and_then(|s| voice_stage::staged_key(&tiles, &s.choice));
                    let (focus, stream) = tile_menu(
                        TileOf { screen, own: connected && me.as_deref() == Some(user.as_str()) },
                        TileNow { staged: staged.as_deref() == Some(key.as_str()), connected, incoming_video: crate::voice::incoming_video(), watched: crate::voice::watching().iter().any(|w| w == &user) },
                    );
                    let (s1, k1, t1, u1, u2) = (scope.clone(), key.clone(), tiles.clone(), user.clone(), user.clone());
                    let mut items = vec![match focus {
                        TileFocus::Grid => Item::new("layout-grid", crate::i18n::t("call_tile_grid"), move |this, _, cx| this.press_tile(&s1, &t1, &k1, cx)),
                        TileFocus::Focus => Item::new("focus", crate::i18n::t("call_tile_focus"), move |this, _, cx| this.press_tile(&s1, &t1, &k1, cx)),
                    }];
                    match stream {
                        Some(TileStream::Watch) => items.push(Item::new("screen-share", crate::i18n::t("call_watch_stream"), move |_, _, _| crate::voice::start_watching(&u1))),
                        Some(TileStream::Stop) => items.push(Item::new("screen-share-off", crate::i18n::t("call_stop_watching"), move |_, _, _| crate::voice::stop_watching(&u2))),
                        None => {}
                    }
                    vec![items]
                }));
                this.open_member_menu(state, at, cx);
                true
            })
            .unwrap_or(false);
        if opened {
            cx.stop_propagation();
        }
    }
}

impl AppView {
    /// A tile's click (pressTile): it goes on the stage, or the staged one gives the grid back.
    fn press_tile(&mut self, scope: &str, tiles: &[Tile], key: &str, cx: &mut Context<Self>) {
        let state = self.stages.entry(scope.to_string()).or_default();
        state.choice = voice_stage::press_tile(tiles, &state.choice, key);
        cx.notify();
    }
}

fn glow(th: &Theme) -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow { color: crate::theme::mix_alpha(th.c.alive, 0.6), offset: gpui::point(px(0.), px(0.)), blur_radius: px(32.), spread_radius: px(-6.) }]
}

#[cfg(test)]
mod tests {
    // desktop#696: someone muted for the user has the mark on their tile and on their screen's, before what the label says,
    // in every size; the user's own tiles never do.
    #[test]
    fn someone_muted_for_the_user_is_marked_on_their_tile_and_their_screens() {
        let source = include_str!("voice_tiles.rs").replace("\r\n", "\n");
        let code = &source[..source.find("mod tests {").unwrap()];
        assert!(code.contains("let muted_for_me = me.as_deref() != Some(person.id.as_str()) && crate::voice::people::person_sound(&person.id).muted;"));
        let label = &code[code.find("let label = div()").unwrap()..];
        let (mark, kinds) = (label.find(".when(muted_for_me, |d| {").unwrap(), label.find(".map(|d| match tile.kind {").unwrap());
        assert!(mark < kinds, "before the screen's icon or their own marks");
        assert!(label[mark..kinds].contains(".tooltip(ui::tooltip::tip(t(\"call_muted_for_me\"), None))"));
        assert!(label[mark..kinds].contains("ui::lucide(\"volume-x\", if small { 12. } else { 13. }, th.c.call_red_ink)"));
    }
}
