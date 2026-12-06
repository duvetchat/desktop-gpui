//! StreamWindow.svelte, StreamViewers.svelte and lib/watching.ts's keepWatchedStreams.
//!
//! - **The window:** a stream the user shares or watches, while the view of its room or call isn't on screen: their own
//!   screen first, else the last one they opened that's here (`streamToShow`). 320x180 at the app's bottom right, 16 px
//!   in; a press that moves more than 4 px drags it, inside the window, and it stays where it's left for the session. A
//!   click opens its room or call; hovered, it shows the eye, whose screen it is, and ✕, which stops the share or the
//!   watching.
//! - **The eye** (on every screen tile and on the window): how many watch it and, on hover, «Watching (N)» with their
//!   faces and names («You» for the user), or «No one is watching yet». It opens 150 ms after the pointer comes, and
//!   closes 150 ms after it leaves both the eye and the list.
//! - **The grace:** a sharer who stopped or left stays among the streams watched for 60 s (WATCH_GRACE_MS): a gateway
//!   deploy brings everyone back without their screen until their next VOICE_SYNC.
use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{AnyElement, Bounds, Context, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled, StyledImage, Window, div, prelude::FluentBuilder, px};

use super::{AppView, SharedMenu, menu_handler};
use crate::i18n::{t, tv};
use crate::store::state::State;
use crate::theme::theme;
use crate::ui::{self, focus::FocusStop};

/// WATCH_GRACE_MS.
pub const WATCH_GRACE: Duration = Duration::from_secs(60);

// lib/stream-sizes.ts (desktop#697): how much room a stream takes where its box is the app's to size, saved on this
// device. The floating stream window, by its width (its height follows, 16 to 9); a call's stage above its chat with a
// tile on it, by its height.

/// STREAM_SIZES_KEY.
const STREAM_SIZES_KEY: &str = "duvet.streams.v1";
pub const STREAM_WINDOW_MIN: f32 = 240.;
pub const STREAM_WINDOW_DEFAULT: f32 = 480.;
pub const STREAM_WINDOW_MAX: f32 = 1280.;
/// How far from the app's edges the stream window at its widest keeps.
const WINDOW_MARGIN: f32 = 16.;
pub const CALL_STAGE_MIN: f32 = 200.;
pub const CALL_STAGE_MAX: f32 = 1600.;
/// What the arrow keys move either by.
pub const SIZE_STEP: f32 = 16.;
/// The resize corner's side.
const CORNER: f32 = 14.;

/// The streams' sizes: the stream window's width, and a call's stage's height (None: the app's own, a share of the
/// window's height).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreamSizes {
    pub window: f32,
    pub call_stage: Option<f32>,
}

pub fn clamp_stream_window_width(width: f32) -> f32 {
    if !width.is_finite() {
        return STREAM_WINDOW_DEFAULT;
    }
    width.clamp(STREAM_WINDOW_MIN, STREAM_WINDOW_MAX).round()
}

pub fn clamp_call_stage_height(height: f32) -> f32 {
    height.clamp(CALL_STAGE_MIN, CALL_STAGE_MAX).round()
}

/// streamWindowSize: the window's box for a width asked for, 16 to 9, never wider or taller than the app's window leaves
/// room for, short of its narrowest. A view not measured yet (0) bounds nothing.
pub fn stream_window_size(width: f32, view_width: f32, view_height: f32) -> (f32, f32) {
    let across = if view_width > 0. { view_width - 2. * WINDOW_MARGIN } else { f32::INFINITY };
    let down = if view_height > 0. { (view_height - 2. * WINDOW_MARGIN) * 16. / 9. } else { f32::INFINITY };
    let widest = STREAM_WINDOW_MAX.min(across).min(down).max(STREAM_WINDOW_MIN);
    let fitted = clamp_stream_window_width(width).min(widest.floor());
    (fitted, (fitted * 9. / 16.).round())
}

/// draggedWindowWidth: the width as the top left corner is dragged by (dx, dy) from where the press began: the corner
/// follows the pointer along whichever way it went farther, and the other side keeps 16 to 9.
pub fn dragged_window_width(from: f32, dx: f32, dy: f32) -> f32 {
    let (across, down) = (-dx, -dy * 16. / 9.);
    clamp_stream_window_width(from + if across.abs() >= down.abs() { across } else { down })
}

/// parseStreamSizes: each size a saved value lacks, or holds something else in, at its default.
pub fn parse_stream_sizes(raw: Option<&str>) -> StreamSizes {
    let mut sizes = StreamSizes { window: STREAM_WINDOW_DEFAULT, call_stage: None };
    let Some(saved) = raw.and_then(|r| serde_json::from_str::<serde_json::Value>(r).ok()).filter(|v| v.is_object()) else { return sizes };
    if let Some(w) = saved.get("window").and_then(serde_json::Value::as_f64) {
        sizes.window = clamp_stream_window_width(w as f32);
    }
    if let Some(h) = saved.get("callStage").and_then(serde_json::Value::as_f64).filter(|h| h.is_finite()) {
        sizes.call_stage = Some(clamp_call_stage_height(h as f32));
    }
    sizes
}

/// The sizes saved on this device.
pub fn stream_sizes() -> StreamSizes {
    parse_stream_sizes(crate::storage::Storage::shared().get(STREAM_SIZES_KEY).as_deref())
}

/// Saves the sizes, at once.
pub fn save_stream_sizes(sizes: StreamSizes) {
    let value = serde_json::json!({ "window": sizes.window, "callStage": sizes.call_stage });
    crate::storage::Storage::shared().set(STREAM_SIZES_KEY, &value.to_string());
}

/// fullScreenToShow (lib/stream-full-screen.ts): the sharer asked for, as long as their stream is there to fill the
/// screen, while the user watches it and it's here. Never the user's own, which would show itself inside itself.
pub fn full_screen_to_show(asked: Option<&str>, me: Option<&str>, watched: &[String], available: &[String]) -> Option<String> {
    let asked = asked?;
    if Some(asked) == me {
        return None;
    }
    (watched.iter().any(|w| w == asked) && available.iter().any(|a| a == asked)).then(|| asked.to_string())
}
/// A press that moves farther than this is a drag, not a click.
const CLICK_SLOP: f32 = 4.;
/// CORNER_MARGIN.
const MARGIN: f32 = 16.;
/// LinkPreview's openDelay and closeDelay.
const EYE_DELAY: Duration = Duration::from_millis(150);

/// Someone in the voice, as the window and the eye name them.
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
}

/// voicePlace: the room or call the user's voice is in, its states and its people.
pub struct VoicePlace {
    pub id: String,
    pub space_id: Option<String>,
    pub name: String,
    pub call: bool,
    /// Each one there: their ID, whether they share their screen, whom they watch.
    pub states: Vec<(String, bool, Vec<String>)>,
    pub people: Vec<Person>,
}

impl VoicePlace {
    pub fn person(&self, id: &str) -> Person {
        self.people.iter().find(|p| p.id == id).cloned().unwrap_or_else(|| Person { id: id.to_string(), name: t("shell_unknown_person"), avatar: None })
    }
}

pub fn voice_place(st: &State) -> Option<VoicePlace> {
    let id = crate::voice::snapshot().room?;
    if let Some(space) = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == id)) {
        let room = space.rooms.iter().find(|r| r.id == id)?;
        let states: Vec<_> = space.voice_states.iter().filter(|v| v.room_id == id).map(|v| (v.user_id.clone(), v.screen_sharing, v.watching.clone())).collect();
        let people = space.users.iter().map(|u| Person { id: u.id.clone(), name: u.name().to_string(), avatar: u.avatar.clone() }).collect();
        return Some(VoicePlace { id: id.clone(), space_id: Some(space.id.clone()), name: room.name.clone(), call: false, states, people });
    }
    let conv = st.conversations.iter().find(|c| c.id == id)?;
    let states = st.call_voice_states.iter().filter(|v| v.room_id == id).map(|v| (v.user_id.clone(), v.screen_sharing, v.watching.clone())).collect();
    let people = conv.members.iter().map(|m| Person { id: m.user_id.clone(), name: m.user.alias.clone().unwrap_or_else(|| m.user.username.clone()), avatar: m.user.avatar.clone() }).collect();
    Some(VoicePlace { id: id.clone(), space_id: None, name: crate::shell::pane::conversation_title(conv, st.me()), call: true, states, people })
}

/// unknownPeople: those in a Space's voice room its users don't have, whose names and avatars the dock, the stream
/// window and its eye would read «Unknown»; a call's members are all known.
pub fn unknown_people(place: &VoicePlace) -> Vec<String> {
    if place.space_id.is_none() {
        return vec![];
    }
    place.states.iter().map(|(id, _, _)| id.clone()).filter(|id| !place.people.iter().any(|p| &p.id == id)).collect()
}

/// nextWatched: the watched streams after a look at who shares now. One away for WATCH_GRACE leaves; one back is no
/// longer away.
pub fn next_watched(watched: &[String], absent_since: &HashMap<String, Instant>, sharing: &[String], now: Instant) -> (Vec<String>, HashMap<String, Instant>) {
    let mut kept = vec![];
    let mut away = HashMap::new();
    for id in watched {
        if sharing.contains(id) {
            kept.push(id.clone());
            continue;
        }
        let since = absent_since.get(id).copied().unwrap_or(now);
        if now.duration_since(since) >= WATCH_GRACE {
            continue;
        }
        kept.push(id.clone());
        away.insert(id.clone(), since);
    }
    (kept, away)
}

/// What the window shows: the user's own screen, or someone's they watch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    Own,
    Of(String),
}

/// streamToShow.
pub fn stream_to_show(own_sharing: bool, watched: &[String], available: &[String]) -> Option<Shown> {
    if own_sharing {
        return Some(Shown::Own);
    }
    watched.iter().rev().find(|id| available.contains(id)).map(|id| Shown::Of(id.clone()))
}

/// The window's place, its distances from the app's right and bottom edges, kept for the session.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub right: f32,
    pub bottom: f32,
}

impl Default for Spot {
    fn default() -> Self {
        Self { right: MARGIN, bottom: MARGIN }
    }
}

/// A press on the window: where it began, where the window was, and whether it moved past the slop.
#[derive(Clone, Copy, Debug)]
pub struct Drag {
    from: gpui::Point<Pixels>,
    spot: Spot,
    moved: bool,
}

/// The eye's list: which eye it's for, its bounds, and who watches.
#[derive(Clone, Debug)]
pub struct EyeOpen {
    key: String,
    at: Bounds<Pixels>,
    viewers: Vec<Person>,
    me: Option<String>,
}

#[derive(Default)]
pub struct StreamState {
    pub spot: Spot,
    drag: Option<Drag>,
    /// Since when each watched sharer has been away.
    absent: HashMap<String, Instant>,
    /// The room or call the watched list was kept for.
    room: Option<String>,
    /// The eye the pointer is on, and whether it's on the open list.
    eye_pointer: Option<String>,
    on_list: bool,
    eye: Option<EyeOpen>,
    eye_turn: u64,
    /// The corner's drag: where the press began and the width then; and the width while it's dragged.
    resize: Option<(gpui::Point<Pixels>, f32)>,
    drag_width: Option<f32>,
    /// StreamFullScreen: whose stream fills the window, whether this app made its window full screen for it, and
    /// until when its bar and the pointer show.
    pub full_screen: Option<String>,
    made_full_screen: bool,
    active_until: Option<Instant>,
    /// The call stage's edge, dragged: where the press began and the stage's height then; and the height meanwhile.
    pub stage_resize: Option<(gpui::Point<Pixels>, f32)>,
    pub stage_drag: Option<f32>,
    /// The stream window's frame's focus, no tab stop: its bar shows while the focus is in the window, the window's own
    /// included (group-focus-within).
    frame_focus: Option<gpui::FocusHandle>,
}

impl StreamState {
    /// Whether this app made its window full screen for a stream, which it no longer does.
    pub fn take_made_full_screen(&mut self) -> bool {
        crate::window_place::FULL_SCREEN_FOR_STREAM.store(false, std::sync::atomic::Ordering::Relaxed);
        std::mem::take(&mut self.made_full_screen)
    }
}

/// How long the full screen's bar and the pointer stay once the pointer rests.
const IDLE: Duration = Duration::from_millis(2500);

fn clamp(v: f32, max: f32) -> f32 {
    v.min(max.max(0.)).max(0.)
}

thread_local! {
    /// Each eye's bounds, with the frame it was last drawn in: an eye not drawn since the frame before is gone.
    static EYE_BOUNDS: std::cell::RefCell<HashMap<String, (Bounds<Pixels>, u64)>> = Default::default();
    static FRAME: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// A new frame is drawn: the eyes it draws stamp themselves with it.
pub fn next_frame() {
    FRAME.with(|f| f.set(f.get() + 1));
}

fn eye_drawn(key: &str) -> Option<Bounds<Pixels>> {
    let now = FRAME.with(|f| f.get());
    EYE_BOUNDS.with(|m| m.borrow().get(key).filter(|(_, at)| *at + 1 >= now).map(|(b, _)| *b))
}

impl AppView {
    /// keepVoicePeopleKnown: the first page of members of the Space whose voice room the user is in, once a gateway
    /// session (load_space_members_once), while that voice has people its users don't have: a READY brings each Space
    /// with the user alone among its users. Someone past that page still reads «Unknown» until a member list reaches them.
    pub(crate) fn keep_voice_people_known(&mut self, cx: &mut Context<Self>) {
        let space = voice_place(&crate::store::store(cx).read(cx).state).filter(|p| !unknown_people(p).is_empty()).and_then(|p| p.space_id);
        if let Some(space) = space {
            crate::store::store(cx).update(cx, |s, cx| s.load_space_members_once(&space, cx));
        }
    }

    /// keepWatchedStreams: emptied when the user changes room or call or leaves voice; a sharer away for WATCH_GRACE
    /// dropped, the gateway told. Runs with every frame drawn, which voice draws 20 times a second.
    pub(crate) fn keep_watched_streams(&mut self, place: Option<&VoicePlace>) {
        let id = place.map(|p| p.id.clone());
        if id != self.streams.room {
            self.streams.room = id;
            self.streams.absent.clear();
            return;
        }
        let Some(place) = place else { return };
        let sharing: Vec<String> = place.states.iter().filter(|(_, s, _)| *s).map(|(id, _, _)| id.clone()).collect();
        let watched = crate::voice::watching();
        let (kept, away) = next_watched(&watched, &self.streams.absent, &sharing, Instant::now());
        self.streams.absent = away;
        if kept.len() != watched.len() {
            for gone in watched.iter().filter(|w| !kept.contains(w)) {
                crate::voice::stop_watching(gone);
            }
        }
    }

    /// The eye: a stream's viewers counted, and their list on hover. A tab stop, as its button is.
    pub(crate) fn eye_badge(&mut self, key: &str, viewers: Vec<Person>, me: Option<String>, cx: &mut Context<Self>) -> crate::ui::focus::Stop<gpui::Stateful<gpui::Div>> {
        let th = theme(cx).clone();
        let count = viewers.len();
        let key = key.to_string();
        // An open list follows who watches as they come and go.
        if let Some(open) = self.streams.eye.as_mut().filter(|o| o.key == key) {
            open.viewers = viewers.clone();
        }
        let k = key.clone();
        div()
            .id(SharedString::from(format!("eye-{key}")))
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(10.))
            .py(px(5.))
            .rounded(px(10.))
            .bg(th.c.media_scrim)
            .text_size(px(12.))
            .line_height(gpui::relative(1.2))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(th.c.media_ink)
            .child(gpui::canvas(move |b, _, _| EYE_BOUNDS.with(|m| m.borrow_mut().insert(k.clone(), (b, FRAME.with(|f| f.get())))), |_, _, _, _| {}).absolute().size_full())
            .child(ui::lucide("eye", 13., th.c.media_ink))
            .child(count.to_string())
            // A click on it does nothing more, and doesn't reach the tile under it.
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                if *on {
                    this.streams.eye_pointer = Some(key.clone());
                    this.later_eye(Some((key.clone(), viewers.clone(), me.clone())), cx);
                } else if this.streams.eye_pointer.as_deref() == Some(key.as_str()) {
                    this.streams.eye_pointer = None;
                    this.later_eye(None, cx);
                }
            }))
            .focus_stop(px(10.), None)
    }

    /// Opens (or, with None, closes) the eye's list after its delay, if the pointer is still where it was.
    fn later_eye(&mut self, open: Option<(String, Vec<Person>, Option<String>)>, cx: &mut Context<Self>) {
        self.streams.eye_turn += 1;
        let turn = self.streams.eye_turn;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(EYE_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                if this.streams.eye_turn != turn {
                    return;
                }
                match &open {
                    Some((key, viewers, me)) if this.streams.eye_pointer.as_deref() == Some(key.as_str()) => {
                        let at = eye_drawn(key).unwrap_or_default();
                        this.streams.eye = Some(EyeOpen { key: key.clone(), at, viewers: viewers.clone(), me: me.clone() });
                    }
                    None if this.streams.eye_pointer.is_none() && !this.streams.on_list => this.streams.eye = None,
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The eye's list, at the root: under the eye, from its start (side bottom, align start, 6 px off).
    pub(crate) fn eye_list_view(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.streams.eye.clone()?;
        // Its eye is gone (the share ended, the view changed): so is the list.
        if eye_drawn(&open.key).is_none() {
            self.streams.eye = None;
            return None;
        }
        let th = theme(cx).clone();
        let mut items: Vec<AnyElement> = vec![];
        if open.viewers.is_empty() {
            items.push(div().px(px(8.)).py(px(6.)).text_size(px(13.)).text_color(th.c.ink2).child(t("call_stream_no_viewers")).into_any_element());
        } else {
            items.push(div().px(px(8.)).pt(px(4.)).pb(px(6.)).text_size(px(11.5)).line_height(gpui::relative(1.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(tv("call_stream_viewers_heading", &[("count", (open.viewers.len() as i64).into())])).into_any_element());
            for v in &open.viewers {
                let name = if open.me.as_deref() == Some(v.id.as_str()) { t("call_you") } else { v.name.clone() };
                items.push(
                    div()
                        .min_h(px(32.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(8.))
                        .rounded(crate::theme::radius::TILE)
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.c.ink)
                        .child(ui::avatar::avatar(SharedString::from(format!("eye-face-{}", v.id)), v.avatar.clone(), &v.name, 20.))
                        .child(div().min_w_0().truncate().child(name))
                        .into_any_element(),
                );
            }
        }
        // StreamViewers' LinkPreview: under the eye, its start at the eye's, 6 px down, or above it where there's no room.
        let at = ui::floating::Anchor::new(open.at, ui::floating::Side::Bottom, ui::floating::Align::Start, px(6.));
        Some(
            gpui::deferred(
                // float-in and fade-in, and float-out once it's closed (#400).
                ui::floating::floating(at).child(crate::motion::surface(
                    crate::motion::Surface::Float,
                    "eye-list-shown",
                    div()
                        .id("eye-list")
                        .occlude()
                        .relative()
                        .w(px(224.))
                        .max_h(px(240. + 36.))
                        .overflow_y_scroll()
                        // FLOATING_CARD (#808): its edge is a border inside the box, its padding 1 px less (#800).
                        .p(px(5.))
                        .rounded(crate::theme::radius::PANEL)
                        .bg(th.c.card)
                        .shadow(th.shadow.float.clone())
                        .border_1()
                        .border_color(th.c.line)
                        .on_hover(cx.listener(|this, on: &bool, _, cx| {
                            this.streams.on_list = *on;
                            if !*on {
                                this.later_eye(None, cx);
                            }
                        }))
                        .flex()
                        .flex_col()
                        .children(items),
                )),
            )
            .with_priority(1000)
            .into_any_element(),
        )
    }

    /// The window, while there's a stream to show and its view isn't on screen.
    /// enterFullScreen: someone's stream fills the app's window, in place of the one that did.
    pub(crate) fn enter_stream_full_screen(&mut self, sharer: &str, cx: &mut Context<Self>) {
        self.streams.full_screen = Some(sharer.to_string());
        self.streams.active_until = Some(Instant::now() + IDLE);
        cx.notify();
    }

    /// leaveFullScreen: back to where the stream showed, and the window as it was.
    pub(crate) fn leave_stream_full_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.streams.full_screen = None;
        if self.streams.take_made_full_screen() && window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        cx.notify();
    }

    /// The pointer moved over the full screen: its bar and the pointer show, until it rests.
    fn wake_full_screen(&mut self, cx: &mut Context<Self>) {
        self.streams.active_until = Some(Instant::now() + IDLE);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(IDLE + Duration::from_millis(50)).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// StreamFullScreen: a stream the user watches, filling the app's window, and the display where the app makes its
    /// window full screen (Linux and macOS, as the source; on Windows it fills the window as it is). Never the user's own
    /// share. Esc, its button or a double click puts it away, and so does the stream going (stopped, no longer watched,
    /// the voice left). Its bar and the pointer go 2.5 s after the pointer rests.
    pub(crate) fn stream_full_screen_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let asked = self.streams.full_screen.clone()?;
        let st = crate::store::store(cx).read(cx).state.clone();
        let me = st.me().map(str::to_string);
        let place = voice_place(&st);
        let available: Vec<String> = match &place {
            Some(p) if crate::voice::incoming_video() => p.states.iter().filter(|(id, s, _)| *s && crate::voice::video::frame(id).is_some()).map(|(id, _, _)| id.clone()).collect(),
            _ => vec![],
        };
        let (Some(place), Some(sharer)) = (place, full_screen_to_show(Some(&asked), me.as_deref(), &crate::voice::watching(), &available)) else {
            // A stream that went takes its full screen with it: it doesn't come back full screen by itself.
            self.leave_stream_full_screen(window, cx);
            return None;
        };
        let frame = crate::voice::video::frame(&sharer)?;
        self.shown_frames.shown(&sharer, &frame);
        // The window follows: full screen while a stream fills it.
        if cfg!(any(target_os = "linux", target_os = "macos")) && !self.streams.made_full_screen && !window.is_fullscreen() {
            self.streams.made_full_screen = true;
            // Nothing of the window is kept while a stream has it full screen (MainWindowKeeper).
            crate::window_place::FULL_SCREEN_FOR_STREAM.store(true, std::sync::atomic::Ordering::Relaxed);
            window.toggle_fullscreen();
        }
        let th = theme(cx).clone();
        let active = self.streams.active_until.is_some_and(|t| Instant::now() < t);
        let watching_now = crate::voice::watching();
        let states: Vec<(String, Vec<String>)> = place.states.iter().map(|(id, _, w)| (id.clone(), w.clone())).collect();
        let viewers: Vec<Person> = crate::chat::voice_stage::viewers_of(&sharer, &states, me.as_deref().map(|m| (m, watching_now.as_slice()))).iter().map(|id| place.person(id)).collect();
        let eye = self.eye_badge("stream-full-screen", viewers, me, cx);
        let title = tv("call_stream_of", &[("name", place.person(&sharer).name.into())]);
        let focus = self.streams_focus.get_or_insert_with(|| cx.focus_handle()).clone();
        // The viewer keeps the focus: its exit button keeps what Tab gave it.
        if !focus.contains_focused(window, cx) {
            window.focus(&focus);
        }
        let viewer = div()
            .id("stream-full-screen")
            .track_focus(&focus)
            .occlude()
            .absolute()
            .inset_0()
            .bg(th.c.stage)
            .when(!active, |d| d.cursor(gpui::CursorStyle::None))
            .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.leave_stream_full_screen(window, cx);
                }
            }))
            .on_mouse_move(cx.listener(|this, _: &gpui::MouseMoveEvent, _, cx| this.wake_full_screen(cx)))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                if e.click_count == 2 {
                    this.leave_stream_full_screen(window, cx);
                } else {
                    this.wake_full_screen(cx);
                }
            }))
            .child(gpui::img(gpui::ImageSource::Render(frame)).absolute().inset_0().size_full().object_fit(ObjectFit::Contain))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .p(px(16.))
                    .when(!active, |d| d.invisible())
                    .child(eye)
                    .child(div().min_w_0().truncate().px(px(12.)).py(px(6.)).rounded(px(10.)).bg(th.c.media_scrim).text_size(px(13.)).line_height(gpui::relative(1.2)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.media_ink).child(title))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("stream-full-screen-exit")
                            .size(px(32.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(10.))
                            .bg(th.c.media_scrim)
                            .cursor_pointer()
                            .hover(|s| s.bg(gpui::hsla(0., 0., 1., 0.22)))
                            .tooltip(ui::tooltip::tip(t("call_exit_full_screen"), None))
                            .child(ui::lucide("minimize", 16., th.c.media_ink))
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, window, cx| this.leave_stream_full_screen(window, cx)))
                            .focus_stop(px(10.), None),
                    ),
            );
        // StreamFullScreen's Dialog: Tab goes round its own stops, and the focus goes back as it closes to what had it
        // before (#267).
        Some(crate::ui::focus::scope(div().id("stream-full-screen-scope").absolute().inset_0().child(viewer), crate::ui::focus::Opens::First).into_any_element())
    }

    /// The window, and none: the window going mid-drag (the stream stopped, or fills the screen) takes its drags with it,
    /// as no release comes to end them, and shown again it would follow the pointer by itself (desktop#697's c4038f8).
    pub(crate) fn stream_window_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shown = self.stream_window(window, cx);
        if shown.is_none() {
            self.streams.drag = None;
            self.streams.resize = None;
            self.streams.drag_width = None;
        }
        shown
    }

    fn stream_window(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let st = &crate::store::store(cx).read(cx).state;
        let place = voice_place(st);
        let me = st.me().map(str::to_string);
        self.keep_watched_streams(place.as_ref());
        let place = place?;
        // A stream filling the screen needs no window while it does.
        if self.chats_on_screen().contains(&place.id) || self.streams.full_screen.is_some() {
            self.streams.drag = None;
            self.streams.resize = None;
            self.streams.drag_width = None;
            return None;
        }
        let incoming = crate::voice::incoming_video();
        let available: Vec<String> = if incoming { place.states.iter().filter(|(id, s, _)| *s && crate::voice::video::frame(id).is_some()).map(|(id, _, _)| id.clone()).collect() } else { vec![] };
        let own = crate::voice::screen::sharing() && me.as_deref().is_some_and(|m| crate::voice::video::frame(m).is_some());
        let shown = stream_to_show(own, &crate::voice::watching(), &available)?;
        let sharer = match &shown {
            Shown::Own => me.clone()?,
            Shown::Of(id) => id.clone(),
        };
        let frame = crate::voice::video::frame(&sharer)?;
        self.shown_frames.shown(&sharer, &frame);
        let th = theme(cx).clone();
        let title = match &shown {
            Shown::Own => t("call_stream_own"),
            Shown::Of(id) => tv("call_stream_of", &[("name", place.person(id).name.into())]),
        };
        let watching_now: Vec<String> = crate::voice::watching();
        let states: Vec<(String, Vec<String>)> = place.states.iter().map(|(id, _, w)| (id.clone(), w.clone())).collect();
        let viewers: Vec<Person> = crate::chat::voice_stage::viewers_of(&sharer, &states, me.as_deref().map(|m| (m, watching_now.as_slice()))).iter().map(|id| place.person(id)).collect();
        // As wide as the user made it, by its top left corner, and remembered: 16 to 9, and never more than the app's
        // window has room for. While the corner is dragged the width is the drag's. Inside the app's window, which can
        // shrink after a drag.
        let vp = window.viewport_size();
        let (vw, vh) = (f32::from(vp.width), f32::from(vp.height));
        let (width, height) = stream_window_size(self.streams.drag_width.unwrap_or(stream_sizes().window), vw, vh);
        let right = clamp(self.streams.spot.right, vw - width);
        let bottom = clamp(self.streams.spot.bottom, vh - height);
        let resizing = self.streams.resize.is_some();
        let full_screen_for = (!matches!(shown, Shown::Own)).then(|| sharer.clone());
        let eye = self.eye_badge("stream-window", viewers, me.clone(), cx);
        let own_share = shown == Shown::Own;
        let stop_tip = if own_share { t("call_stop_sharing") } else { t("call_stop_watching") };
        let sharer_for_stop = sharer.clone();
        let (place_id, space_id, is_call) = (place.id.clone(), place.space_id.clone(), place.call);
        let dragging = self.streams.drag.is_some();
        let view = cx.entity().downgrade();
        // A right-click opens its room or call, as its click does, stops it, as its ✕ does, and puts it back in its
        // corner (#445). The menu goes with the stream: once the user no longer shares it, or watches it, there.
        let menu: SharedMenu = {
            let (place_id, space_id, name, sharer) = (place_id.clone(), space_id.clone(), place.name.clone(), sharer.clone());
            std::rc::Rc::new(crate::chat::context_menus::on_right_click(view.clone(), move |_, _, cx| {
                use crate::chat::context_menus::Item;
                let here = voice_place(&crate::store::store(cx).read(cx).state).is_some_and(|p| p.id == place_id);
                let on = if own_share { crate::voice::screen::sharing() } else { crate::voice::watching().contains(&sharer) };
                if !here || !on {
                    return vec![];
                }
                let (place_id, space_id, sharer) = (place_id.clone(), space_id.clone(), sharer.clone());
                vec![
                    vec![
                        Item::new("arrow-up-right", tv("call_open_place", &[("place", name.clone().into())]), move |this, _, cx| {
                            if is_call {
                                this.open_conversation(&place_id, crate::shell::pane::OpenHow::Here, cx);
                            } else if let Some(space) = &space_id {
                                this.open_room(space, &place_id, crate::shell::pane::OpenHow::Here, cx);
                            }
                        }),
                        Item::new("x", t(if own_share { "call_stop_sharing" } else { "call_stop_watching" }), move |_, _, _| {
                            if own_share {
                                crate::voice::screen::stop();
                            } else {
                                crate::voice::stop_watching(&sharer);
                            }
                        }),
                    ],
                    vec![Item::new("rotate-ccw", t("call_stream_window_reset"), |this, _, _| this.streams.spot = Spot::default())],
                ]
            }))
        };
        let red = th.c.call_red;
        let frame_focus = self.streams.frame_focus.get_or_insert_with(|| cx.focus_handle()).clone();
        let focus_in = frame_focus.contains_focused(window, cx);
        let (open_id, open_space) = (place_id.clone(), space_id.clone());
        Some(
            div()
                .absolute()
                .right(px(right))
                .bottom(px(bottom))
                .w(px(width))
                .h(px(height))
                .track_focus(&frame_focus)
                .child(
                    div()
                        .id("stream-window")
                        .group("stream-window")
                        .occlude()
                        .relative()
                        .size_full()
                        // Nothing in it overflows it, and its ring goes round it (GPUI clips its own children).
                        .rounded(px(16.))
                        .bg(th.c.stage)
                        .shadow(th.shadow.float.clone())
                        .cursor_pointer()
                        // Its edge is a border inside its box, which frames the stream where a ring lay over it; what's
                        // placed in the window sits 1 px further in (#800).
                        .border_1()
                        .border_color(gpui::hsla(0., 0., 1., 0.08))
                        .child(gpui::img(gpui::ImageSource::Render(frame)).absolute().inset_0().size_full().object_fit(ObjectFit::Contain))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .p(px(8.))
                                .invisible()
                                .group_hover("stream-window", |s| s.visible())
                                .when(self.streams.eye.as_ref().is_some_and(|e| e.key == "stream-window") || focus_in, |d| d.visible())
                                .child(eye.menu(menu_handler(menu.clone())))
                                .child(div().min_w_0().truncate().px(px(10.)).py(px(5.)).rounded(px(10.)).bg(th.c.media_scrim).text_size(px(12.)).line_height(gpui::relative(1.2)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.media_ink).child(title))
                                .child(div().flex_1())
                                // Someone else's stream fills the screen from here; the user's own can't.
                                .children(full_screen_for.map(|sharer| {
                                    div()
                                        .id("stream-window-full")
                                        .size(px(26.))
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(crate::theme::radius::TILE)
                                        .bg(th.c.media_scrim)
                                        .hover(|s| s.bg(gpui::hsla(0., 0., 1., 0.22)))
                                        .tooltip(ui::tooltip::tip(t("call_full_screen"), None))
                                        .child(ui::lucide("maximize", 13., th.c.media_ink))
                                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.enter_stream_full_screen(&sharer, cx);
                                        }))
                                        .focus_stop(crate::theme::radius::TILE, None)
                                        .menu(menu_handler(menu.clone()))
                                }))
                                .child(
                                    div()
                                        .id("stream-window-stop")
                                        .size(px(26.))
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(crate::theme::radius::TILE)
                                        .bg(th.c.media_scrim)
                                        .hover(move |s| s.bg(red))
                                        .tooltip(ui::tooltip::tip(stop_tip, None))
                                        .child(ui::lucide("x", 14., th.c.media_ink))
                                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            // Your own screen stops being shared; someone else's stops being watched, at once.
                                            if own_share {
                                                crate::voice::screen::stop();
                                            } else {
                                                crate::voice::stop_watching(&sharer_for_stop);
                                            }
                                        })
                                        .focus_stop(crate::theme::radius::TILE, None)
                                        .menu(menu_handler(menu.clone())),
                                ),
                        )
                        // The top left corner resizes the window, its bottom right one staying where it was put; a press
                        // on it doesn't drag or open the window.
                        .child(
                            div()
                                .id("stream-window-resize")
                                .absolute()
                                .top_0()
                                .left_0()
                                .size(px(CORNER))
                                .rounded_br(px(8.))
                                .cursor(gpui::CursorStyle::ResizeUpLeftDownRight)
                                .when(resizing, |d| d.bg(th.c.accent))
                                // Unseen but there, as Tab reaches it (opacity-0), until the pointer's on the window or
                                // the keyboard's focus is on it (focus-visible).
                                .when(!resizing, |d| d.bg(gpui::hsla(0., 0., 1., 0.45)).opacity(0.).group_hover("stream-window", |s| s.opacity(1.)).when(ui::focus::keyed(), |d| d.focus(|s| s.opacity(1.))))
                                .tooltip(ui::tooltip::tip(t("call_resize_stream_window"), None))
                                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.streams.resize = Some((e.position, width));
                                    this.streams.drag_width = Some(width);
                                    cx.notify();
                                }))
                                // The same corner from the keyboard: the arrows make the window 16 px wider (left, up) or
                                // narrower (right, down).
                                .on_key_down(cx.listener(move |_, e: &gpui::KeyDownEvent, window, cx| {
                                    let wider = match e.keystroke.key.as_str() {
                                        "left" | "up" => true,
                                        "right" | "down" => false,
                                        _ => return,
                                    };
                                    cx.stop_propagation();
                                    let vp = window.viewport_size();
                                    let (fitted, _) = stream_window_size(width + if wider { SIZE_STEP } else { -SIZE_STEP }, f32::from(vp.width), f32::from(vp.height));
                                    save_stream_sizes(StreamSizes { window: fitted, ..stream_sizes() });
                                    cx.notify();
                                }))
                                // A button whose focus is the accent's fill (outline-none, focus-visible:bg-duvet-accent).
                                .focus_stop(px(0.), None)
                                .mark(div().absolute().inset_0().rounded_br(px(8.)).bg(th.c.accent))
                                .menu(menu_handler(menu.clone())),
                        )
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                            this.streams.drag = Some(Drag { from: e.position, spot: this.streams.spot, moved: false });
                            cx.notify();
                        }))
                        // While the corner is held, the width follows the pointer; its release saves the width the
                        // window has, which the app's window may have held under the drag's.
                        .when(resizing, |d| {
                            let view = view.clone();
                            d.child(
                                gpui::canvas(
                                    |_, _, _| {},
                                    move |_, _, window, _| {
                                        let v = view.clone();
                                        window.on_mouse_event(move |e: &gpui::MouseMoveEvent, _, _, cx| {
                                            let _ = v.update(cx, |this, cx| {
                                                let Some((from, w)) = this.streams.resize else { return };
                                                this.streams.drag_width = Some(dragged_window_width(w, f32::from(e.position.x - from.x), f32::from(e.position.y - from.y)));
                                                cx.notify();
                                            });
                                        });
                                        let v = view.clone();
                                        window.on_mouse_event(move |_: &gpui::MouseUpEvent, _, window, cx| {
                                            let vp = window.viewport_size();
                                            let _ = v.update(cx, |this, cx| {
                                                if let Some(w) = this.streams.drag_width.take() {
                                                    let (fitted, _) = stream_window_size(w, f32::from(vp.width), f32::from(vp.height));
                                                    save_stream_sizes(StreamSizes { window: fitted, ..stream_sizes() });
                                                }
                                                this.streams.resize = None;
                                                cx.notify();
                                            });
                                        });
                                    },
                                )
                                .absolute()
                                .size_full(),
                            )
                        })
                        // While a press lasts, the window follows the pointer wherever it goes, and its release decides
                        // between a click and a drag.
                        .when(dragging, |d| {
                            d.child(
                                gpui::canvas(
                                    |_, _, _| {},
                                    move |_, _, window, _| {
                                        let v = view.clone();
                                        window.on_mouse_event(move |e: &gpui::MouseMoveEvent, _, window, cx| {
                                            let vp = window.viewport_size();
                                            let _ = v.update(cx, |this, cx| {
                                                let Some(drag) = this.streams.drag.as_mut() else { return };
                                                let (dx, dy) = (f32::from(e.position.x - drag.from.x), f32::from(e.position.y - drag.from.y));
                                                if !drag.moved && (dx * dx + dy * dy).sqrt() <= CLICK_SLOP {
                                                    return;
                                                }
                                                drag.moved = true;
                                                this.streams.spot = Spot { right: clamp(drag.spot.right - dx, f32::from(vp.width) - width), bottom: clamp(drag.spot.bottom - dy, f32::from(vp.height) - height) };
                                                cx.notify();
                                            });
                                        });
                                        let v = view.clone();
                                        let (place_id, space_id) = (place_id.clone(), space_id.clone());
                                        window.on_mouse_event(move |_: &gpui::MouseUpEvent, _, _, cx| {
                                            let _ = v.update(cx, |this, cx| {
                                                let Some(drag) = this.streams.drag.take() else { return };
                                                // A click opens its room or call.
                                                if !drag.moved {
                                                    if is_call {
                                                        this.open_conversation(&place_id, crate::shell::pane::OpenHow::Here, cx);
                                                    } else if let Some(space) = &space_id {
                                                        this.open_room(space, &place_id, crate::shell::pane::OpenHow::Here, cx);
                                                    }
                                                }
                                                cx.notify();
                                            });
                                        });
                                    },
                                )
                                .absolute()
                                .size_full(),
                            )
                        })
                        // Enter and Space open its room or call, as its click does (a press is the drag's).
                        .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                            if !ev.is_keyboard() {
                                return;
                            }
                            if is_call {
                                this.open_conversation(&open_id, crate::shell::pane::OpenHow::Here, cx);
                            } else if let Some(space) = &open_space {
                                this.open_room(space, &open_id, crate::shell::pane::OpenHow::Here, cx);
                            }
                        }))
                        // role=button with tabindex 0, the app's default ring 2 px out of its 1 px border.
                        .focus_stop(px(16.), None)
                        .mark(ui::focus_ring(px(16.), th.c.accent).inset(px(-5.)))
                        .menu(menu_handler(menu)),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spaces_voice_people_its_users_lack_are_unknown_a_calls_none() {
        let known = Person { id: "a".into(), name: "Ana".into(), avatar: None };
        let mut place = VoicePlace { id: "r".into(), space_id: Some("s".into()), name: "Lounge".into(), call: false, states: vec![("a".into(), false, vec![]), ("b".into(), true, vec![])], people: vec![known] };
        assert_eq!(unknown_people(&place), vec!["b".to_string()]);
        assert_eq!(place.person("b").name, t("shell_unknown_person"));
        place.space_id = None;
        assert!(unknown_people(&place).is_empty());
    }

    // stream-sizes.test.ts's cases.
    #[test]
    fn the_stream_window_is_16_to_9_within_its_bounds_and_the_app_window() {
        assert_eq!(stream_window_size(480., 1280., 800.), (480., 270.));
        assert_eq!(stream_window_size(320., 1280., 800.), (320., 180.));
        assert_eq!(stream_window_size(10., 1920., 1200.).0, STREAM_WINDOW_MIN);
        assert_eq!(stream_window_size(5000., 4000., 3000.).0, STREAM_WINDOW_MAX);
        assert_eq!(stream_window_size(f32::NAN, 1920., 1200.).0, STREAM_WINDOW_DEFAULT);
        assert_eq!(stream_window_size(1000., 800., 2000.).0, 768.);
        assert_eq!(stream_window_size(1000., 2000., 500.), (832., 468.));
        assert_eq!(stream_window_size(480., 200., 150.).0, STREAM_WINDOW_MIN);
        assert_eq!(stream_window_size(480., 0., 0.), (480., 270.));
    }

    #[test]
    fn its_corner_follows_the_pointer_the_way_it_went_farther() {
        assert_eq!(dragged_window_width(480., -100., 0.), 580.);
        assert_eq!(dragged_window_width(480., 100., 0.), 380.);
        assert_eq!(dragged_window_width(480., 0., -90.), 640.);
        assert_eq!(dragged_window_width(480., -40., -90.), 640.);
        assert_eq!(dragged_window_width(480., -200., -90.), 680.);
        assert_eq!(dragged_window_width(480., 2000., 2000.), STREAM_WINDOW_MIN);
        assert_eq!(dragged_window_width(480., -5000., 0.), STREAM_WINDOW_MAX);
    }

    #[test]
    fn the_call_stage_and_the_saved_sizes() {
        assert_eq!(clamp_call_stage_height(10.), CALL_STAGE_MIN);
        assert_eq!(clamp_call_stage_height(99999.), CALL_STAGE_MAX);
        assert_eq!(clamp_call_stage_height(420.6), 421.);
        let default = StreamSizes { window: STREAM_WINDOW_DEFAULT, call_stage: None };
        for raw in [None, Some("{"), Some("[1, 2]"), Some(r#""480""#), Some(r#"{"window": "wide"}"#)] {
            assert_eq!(parse_stream_sizes(raw), default, "{raw:?}");
        }
        assert_eq!(parse_stream_sizes(Some(r#"{"window": 640, "callStage": 500}"#)), StreamSizes { window: 640., call_stage: Some(500.) });
        assert_eq!(parse_stream_sizes(Some(r#"{"window": 99999, "callStage": 5}"#)), StreamSizes { window: STREAM_WINDOW_MAX, call_stage: Some(CALL_STAGE_MIN) });
        assert_eq!(parse_stream_sizes(Some(r#"{"callStage": null, "window": 300}"#)), StreamSizes { window: 300., call_stage: None });
    }

    // stream-full-screen.test.ts's cases.
    #[test]
    fn a_stream_fills_the_screen_while_it_is_watched_and_here_and_never_ones_own() {
        assert_eq!(full_screen_to_show(None, Some("me"), &ids(&["ana"]), &ids(&["ana"])), None);
        assert_eq!(full_screen_to_show(Some("ana"), Some("me"), &ids(&["ben", "ana"]), &ids(&["ana"])), Some("ana".into()));
        assert_eq!(full_screen_to_show(Some("ana"), Some("me"), &ids(&["ben"]), &ids(&["ana"])), None);
        assert_eq!(full_screen_to_show(Some("ana"), Some("me"), &ids(&["ana"]), &ids(&["ben"])), None);
        assert_eq!(full_screen_to_show(Some("me"), Some("me"), &ids(&["me"]), &ids(&["me"])), None);
    }

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    // StreamFullScreen is a dialog (bits-ui's): while a stream fills the window the shell's keys wait, as runShellShortcut
    // and the switcher's key find its role="dialog". It draws only while one is asked for, and one that can't show is put
    // away as it would draw, so the shell asks whether one is asked for.
    #[test]
    fn the_shell_keys_wait_while_a_stream_fills_the_window() {
        let src = |s: &str| s.replace("\r\n", "\n");
        let own = src(include_str!("stream_window.rs"));
        let view = &own[own.find("pub(crate) fn stream_full_screen_view(").unwrap()..];
        let view = &view[..view.find("\n    }\n").unwrap()];
        assert!(view.contains("let asked = self.streams.full_screen.clone()?;"));
        let gone = &view[view.find("full_screen_to_show(Some(&asked)").unwrap()..];
        assert!(gone[..gone.find("return None;").unwrap()].contains("self.leave_stream_full_screen(window, cx);"));
        let shell = src(include_str!("mod.rs"));
        let dialogs = &shell[shell.find("pub(crate) fn dialog_open(&self, cx: &gpui::App) -> bool {").unwrap()..];
        assert!(dialogs[..dialogs.find("\n    }\n").unwrap()].contains("|| self.streams.full_screen.is_some();"));
    }

    #[test]
    fn a_sharer_away_stays_for_the_grace_then_goes() {
        let t0 = Instant::now();
        let (kept, away) = next_watched(&ids(&["a", "b"]), &HashMap::new(), &ids(&["a"]), t0);
        assert_eq!(kept, ids(&["a", "b"]));
        assert!(away.contains_key("b"));
        let (kept, away2) = next_watched(&kept, &away, &ids(&["a"]), t0 + WATCH_GRACE);
        assert_eq!(kept, ids(&["a"]));
        assert!(away2.is_empty());
        // Back within it: no longer away.
        let (kept, away3) = next_watched(&ids(&["a", "b"]), &away, &ids(&["a", "b"]), t0 + Duration::from_secs(10));
        assert_eq!(kept, ids(&["a", "b"]));
        assert!(away3.is_empty());
    }

    #[test]
    fn the_window_shows_ones_own_screen_first_then_the_last_watched() {
        assert_eq!(stream_to_show(true, &ids(&["a"]), &ids(&["a"])), Some(Shown::Own));
        assert_eq!(stream_to_show(false, &ids(&["a", "b"]), &ids(&["a", "b"])), Some(Shown::Of("b".into())));
        assert_eq!(stream_to_show(false, &ids(&["a", "b"]), &ids(&["a"])), Some(Shown::Of("a".into())));
        assert_eq!(stream_to_show(false, &ids(&["a"]), &[]), None);
    }
}
