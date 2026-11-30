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

use super::AppView;
use crate::i18n::{t, tv};
use crate::store::state::State;
use crate::theme::theme;
use crate::ui;

/// WATCH_GRACE_MS.
pub const WATCH_GRACE: Duration = Duration::from_secs(60);
const WIDTH: f32 = 320.;
const HEIGHT: f32 = 180.;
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
}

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

    /// The eye: a stream's viewers counted, and their list on hover.
    pub(crate) fn eye_badge(&mut self, key: &str, viewers: Vec<Person>, me: Option<String>, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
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
        let at = gpui::point(open.at.origin.x, open.at.origin.y + open.at.size.height + px(6.));
        Some(
            gpui::deferred(
                gpui::anchored().position(at).anchor(gpui::Corner::TopLeft).snap_to_window_with_margin(px(10.)).child(
                    div()
                        .id("eye-list")
                        .occlude()
                        .relative()
                        .w(px(224.))
                        .max_h(px(240. + 36.))
                        .overflow_y_scroll()
                        .p(px(6.))
                        .rounded(crate::theme::radius::PANEL)
                        .bg(th.c.bg)
                        .child(div().absolute().inset_0().rounded(crate::theme::radius::PANEL).bg(th.c.glass_strong))
                        .shadow(th.shadow.float.clone())
                        .child(ui::ring(1., th.c.glass_edge, crate::theme::radius::PANEL).top_0().left_0().right_0().bottom_0())
                        .on_hover(cx.listener(|this, on: &bool, _, cx| {
                            this.streams.on_list = *on;
                            if !*on {
                                this.later_eye(None, cx);
                            }
                        }))
                        .flex()
                        .flex_col()
                        .children(items),
                ),
            )
            .with_priority(1000)
            .into_any_element(),
        )
    }

    /// The window, while there's a stream to show and its view isn't on screen.
    pub(crate) fn stream_window_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let st = &crate::store::store(cx).read(cx).state;
        let place = voice_place(st);
        let me = st.me().map(str::to_string);
        self.keep_watched_streams(place.as_ref());
        let place = place?;
        if self.chats_on_screen().contains(&place.id) {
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
        // Inside the app's window, which can shrink after a drag.
        let vp = window.viewport_size();
        let right = clamp(self.streams.spot.right, f32::from(vp.width) - WIDTH);
        let bottom = clamp(self.streams.spot.bottom, f32::from(vp.height) - HEIGHT);
        let eye = self.eye_badge("stream-window", viewers, me.clone(), cx);
        let own_share = shown == Shown::Own;
        let stop_tip = if own_share { t("call_stop_sharing") } else { t("call_stop_watching") };
        let sharer_for_stop = sharer.clone();
        let (place_id, space_id, is_call) = (place.id.clone(), place.space_id.clone(), place.call);
        let dragging = self.streams.drag.is_some();
        let view = cx.entity().downgrade();
        let red = th.c.call_red;
        Some(
            div()
                .absolute()
                .right(px(right))
                .bottom(px(bottom))
                .w(px(WIDTH))
                .h(px(HEIGHT))
                .child(
                    div()
                        .id("stream-window")
                        .group("stream-window")
                        .occlude()
                        .relative()
                        .size_full()
                        .overflow_hidden()
                        .rounded(px(16.))
                        .bg(th.c.stage)
                        .shadow(th.shadow.float.clone())
                        .cursor_pointer()
                        .child(gpui::img(gpui::ImageSource::Render(frame)).absolute().inset_0().size_full().object_fit(ObjectFit::Contain))
                        .child(ui::ring(1., gpui::hsla(0., 0., 1., 0.08), px(16.)).top_0().left_0().right_0().bottom_0())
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
                                .when(self.streams.eye.as_ref().is_some_and(|e| e.key == "stream-window"), |d| d.visible())
                                .child(eye)
                                .child(div().min_w_0().truncate().px(px(10.)).py(px(5.)).rounded(px(10.)).bg(th.c.media_scrim).text_size(px(12.)).line_height(gpui::relative(1.2)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.media_ink).child(title))
                                .child(div().flex_1())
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
                                        }),
                                ),
                        )
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                            this.streams.drag = Some(Drag { from: e.position, spot: this.streams.spot, moved: false });
                            cx.notify();
                        }))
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
                                                this.streams.spot = Spot { right: clamp(drag.spot.right - dx, f32::from(vp.width) - WIDTH), bottom: clamp(drag.spot.bottom - dy, f32::from(vp.height) - HEIGHT) };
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
                        }),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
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
