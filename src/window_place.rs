//! The main window's frame (desktop#421, src/bun/main-window.ts and window-frame.ts): where it opens the first time,
//! what is kept of it on this device, and where it opens after that.
//!
//! The first time, it is sized to the primary display and centred on it. After that it opens where it was left, at the
//! size it was left, maximized or full screen if it was, and on a display that is there when its own is gone. The frame
//! goes into `WindowOptions`, so it never opens at one frame and jumps to another.
//!
//! GPUI's frames are in logical pixels on every system, so nothing is kept of a display's scale (the source keeps
//! Windows'). GPUI 0.2.2 tells no display's work area, so a display's whole bounds stand in for it, and the first
//! launch takes the primary display, as it can't say which one is under the cursor.
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{App, Bounds, Pixels, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};

/// A frame in the displays' coordinates, in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    fn of(b: Bounds<Pixels>) -> Rect {
        Rect { x: f32::from(b.origin.x), y: f32::from(b.origin.y), width: f32::from(b.size.width), height: f32::from(b.size.height) }
    }
    fn bounds(self) -> Bounds<Pixels> {
        Bounds::new(point(px(self.x), px(self.y)), size(px(self.width), px(self.height)))
    }
    /// How much of `other` this frame covers.
    fn overlap(self, other: Rect) -> f32 {
        let w = (self.x + self.width).min(other.x + other.width) - self.x.max(other.x);
        let h = (self.y + self.height).min(other.y + other.height) - self.y.max(other.y);
        w.max(0.) * h.max(0.)
    }
    fn contains(self, other: Rect) -> bool {
        other.x >= self.x && other.y >= self.y && other.x + other.width <= self.x + self.width && other.y + other.height <= self.y + self.height
    }
    fn valid(self) -> bool {
        [self.x, self.y, self.width, self.height].iter().all(|v| v.is_finite()) && self.width > 0. && self.height > 0.
    }
}

/// The smallest the window gets: the sidebar at its narrowest beside a pane with the members column.
pub const MIN_SIZE: (f32, f32) = (940., 600.);
/// The first launch's share of the display, and its least and most.
const FIRST_SHARE: (f32, f32) = (0.7, 0.75);
const FIRST_MIN: (f32, f32) = (1100., 700.);
const FIRST_MAX: (f32, f32) = (1440., 920.);
/// What the window leaves free on each side of a display too small for the size it would take.
pub const MARGIN: f32 = 16.;
/// A move or a resize is kept once the window has rested this long.
pub const KEEP_AFTER: Duration = Duration::from_millis(300);
/// The display taken for a system that names none: the window still opens, at the first size.
const UNKNOWN_AREA: Rect = Rect { x: 0., y: 0., width: 1440., height: 900. };

/// minimumSize: MIN_SIZE, or what a smaller display has room for.
pub fn minimum_size(area: Rect) -> (f32, f32) {
    (MIN_SIZE.0.min((area.width - 2. * MARGIN).max(1.)), MIN_SIZE.1.min((area.height - 2. * MARGIN).max(1.)))
}

/// firstFrame: a share of the display, held between the first size's least and most, less a margin where the display
/// is smaller than that, centred.
pub fn first_frame(area: Rect) -> Rect {
    let side = |room: f32, share: f32, least: f32, most: f32| (room * share).max(least).min(most).min((room - 2. * MARGIN).max(1.)).round();
    let width = side(area.width, FIRST_SHARE.0, FIRST_MIN.0, FIRST_MAX.0);
    let height = side(area.height, FIRST_SHARE.1, FIRST_MIN.1, FIRST_MAX.1);
    Rect { x: (area.x + (area.width - width) / 2.).round(), y: (area.y + (area.height - height) / 2.).round(), width, height }
}

/// What is kept of the window on this device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Prefs {
    /// Its frame while it neither filled a display nor was full screen; None before any was kept.
    pub frame: Option<Rect>,
    pub maximized: bool,
    pub full_screen: bool,
}

/// parsePrefs: the kept prefs as their file has them; anything unreadable is no prefs, never an error.
pub fn parse_prefs(text: Option<&str>) -> Prefs {
    let Some(prefs) = text.and_then(|t| serde_json::from_str::<serde_json::Value>(t).ok()) else { return Prefs::default() };
    let Some(frame) = prefs.get("frame").and_then(|f| serde_json::from_value::<Rect>(f.clone()).ok()).filter(|f| f.valid()) else { return Prefs::default() };
    Prefs { frame: Some(frame), maximized: prefs.get("maximized") == Some(&true.into()), full_screen: prefs.get("fullScreen") == Some(&true.into()) }
}

/// How the window opens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opening {
    /// Its frame while it fills nothing, which a restore from maximized or full screen gives back.
    pub normal: Rect,
    /// The display it opens on, by its index among those given.
    pub display: Option<usize>,
    pub maximized: bool,
    pub full_screen: bool,
    /// The smallest it may be made there.
    pub minimum: (f32, f32),
}

/// nearestDisplay: the display a frame covers most, else the one nearest its centre.
fn nearest_display(displays: &[Rect], frame: Rect) -> Option<usize> {
    let covered = displays.iter().enumerate().map(|(i, d)| (i, d.overlap(frame))).filter(|(_, o)| *o > 0.).max_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((i, _)) = covered {
        return Some(i);
    }
    let (cx, cy) = (frame.x + frame.width / 2., frame.y + frame.height / 2.);
    let distance = |d: &Rect| {
        let dx = (d.x - cx).max(0.).max(cx - (d.x + d.width));
        let dy = (d.y - cy).max(0.).max(cy - (d.y + d.height));
        dx * dx + dy * dy
    };
    displays.iter().enumerate().min_by(|a, b| distance(a.1).total_cmp(&distance(b.1))).map(|(i, _)| i)
}

/// wholeOn: whether a frame lies whole on one display.
fn whole_on(displays: &[Rect], frame: Rect) -> bool {
    displays.iter().any(|d| d.contains(frame))
}

/// fitted: a frame moved into a display, and made no larger than it, less its margin where it's smaller.
fn fitted(frame: Rect, area: Rect) -> Rect {
    let width = frame.width.min((area.width - 2. * MARGIN).max(1.));
    let height = frame.height.min((area.height - 2. * MARGIN).max(1.));
    let x = frame.x.clamp(area.x + MARGIN.min((area.width - width) / 2.), area.x + area.width - width - MARGIN.min((area.width - width) / 2.));
    let y = frame.y.clamp(area.y + MARGIN.min((area.height - height) / 2.), area.y + area.height - height - MARGIN.min((area.height - height) / 2.));
    Rect { x: x.round(), y: y.round(), width, height }
}

/// openingOf: as it was kept, on the displays there are now; with nothing kept, the first frame on the primary display
/// (the first given). A frame that no longer fits them (a monitor unplugged, another resolution) is moved into the
/// nearest display and made to fit it; it's never smaller than the window may be made.
pub fn opening_of(prefs: Prefs, displays: &[Rect]) -> Opening {
    if let (Some(kept), Some(on)) = (prefs.frame, prefs.frame.and_then(|f| nearest_display(displays, f))) {
        let area = displays[on];
        let least = minimum_size(area);
        let sized = Rect { x: kept.x.round(), y: kept.y.round(), width: kept.width.round().max(least.0), height: kept.height.round().max(least.1) };
        let normal = if whole_on(displays, sized) { sized } else { fitted(sized, area) };
        return Opening { normal, display: Some(on), maximized: prefs.maximized, full_screen: prefs.full_screen, minimum: least };
    }
    let area = displays.first().copied().unwrap_or(UNKNOWN_AREA);
    Opening { normal: first_frame(area), display: (!displays.is_empty()).then_some(0), maximized: false, full_screen: false, minimum: minimum_size(area) }
}

impl Opening {
    /// The frame GPUI opens the window at.
    pub fn window_bounds(&self) -> WindowBounds {
        let b = self.normal.bounds();
        if self.full_screen {
            WindowBounds::Fullscreen(b)
        } else if self.maximized {
            WindowBounds::Maximized(b)
        } else {
            WindowBounds::Windowed(b)
        }
    }
}

/// What the window says of itself as it's looked at.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    pub frame: Rect,
    pub maximized: bool,
    pub full_screen: bool,
}

/// MainWindowKeeper's look: what is kept after a look at the window. Its frame while it fills nothing, and whether
/// it's maximized or full screen; full screen, what it comes back to is what it was before. Full screen for a stream,
/// nothing of it is kept: not the display's frame, nor that it was full screen.
pub fn looked(prefs: Prefs, seen: Seen, for_stream: bool) -> Prefs {
    if for_stream {
        return prefs;
    }
    if seen.full_screen {
        return Prefs { full_screen: true, ..prefs };
    }
    if seen.maximized {
        return Prefs { maximized: true, full_screen: false, ..prefs };
    }
    if !seen.frame.valid() {
        return prefs;
    }
    Prefs { frame: Some(seen.frame), maximized: false, full_screen: false }
}

/// Made full screen by the app for a stream (shell::stream_window), not by the user: it comes back as it was before,
/// which is what stays kept, and doesn't open full screen the next time.
pub static FULL_SCREEN_FOR_STREAM: AtomicBool = AtomicBool::new(false);

fn prefs_path() -> std::path::PathBuf {
    crate::storage::data_dir().join("main-window.json")
}

/// The prefs kept on this device.
pub fn kept() -> Prefs {
    parse_prefs(std::fs::read_to_string(prefs_path()).ok().as_deref())
}

/// The displays, the primary one first, by their bounds.
pub fn displays(cx: &App) -> Vec<Rect> {
    let mut all = cx.displays();
    if let Some(primary) = cx.primary_display() {
        all.sort_by_key(|d| d.id() != primary.id());
    }
    all.iter().map(|d| Rect::of(d.bounds())).collect()
}

/// The window looked at now: its frame and states.
pub fn seen(window: &gpui::Window) -> Seen {
    Seen { frame: Rect::of(window.bounds()), maximized: window.is_maximized(), full_screen: window.is_fullscreen() }
}

/// Keeps what's looked at in the file; a folder that isn't there yet is made, and a failure is only logged.
pub fn keep(prefs: Prefs) {
    let path = prefs_path();
    let wrote = path.parent().map(std::fs::create_dir_all).transpose().and_then(|_| std::fs::write(&path, serde_json::to_string(&prefs).unwrap_or_default()));
    if let Err(e) = wrote {
        log::warn!("[window] couldn't keep the window's place: {e}");
    }
}

/// Whether the app has the window full screen for a stream now.
pub fn for_stream() -> bool {
    FULL_SCREEN_FOR_STREAM.load(Ordering::Relaxed)
}

/// What would be kept now: the window as it opened, then as it was last looked at.
static NOW: std::sync::Mutex<Option<Prefs>> = std::sync::Mutex::new(None);

fn now() -> std::sync::MutexGuard<'static, Option<Prefs>> {
    NOW.lock().unwrap_or_else(|e| e.into_inner())
}

/// The window opened so: what's kept until it's looked at.
pub fn opened(opening: &Opening) {
    *now() = Some(Prefs { frame: Some(opening.normal), maximized: opening.maximized, full_screen: opening.full_screen });
}

/// keepNow: looks at the window and keeps what it finds, at once.
pub fn keep_now(window: &gpui::Window) {
    let mut now = now();
    let prefs = looked(now.unwrap_or_else(kept), seen(window), for_stream());
    *now = Some(prefs);
    drop(now);
    keep(prefs);
}

/// As the app quits: what the window was when it was last looked at.
pub fn keep_last() {
    let last = *now();
    if let Some(prefs) = last {
        keep(prefs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Rect = Rect { x: 0., y: 0., width: 1920., height: 1080. };
    const TWO: Rect = Rect { x: 1920., y: 0., width: 2560., height: 1440. };

    #[test]
    fn the_first_frame_is_a_share_of_the_display_held_and_centred() {
        assert_eq!(first_frame(ONE), Rect { x: 288., y: 135., width: 1344., height: 810. });
        // A large display: the most, centred.
        assert_eq!(first_frame(TWO), Rect { x: 1920. + 560., y: 260., width: 1440., height: 920. });
        // A small one: the least, then less its margins.
        let small = Rect { x: 0., y: 0., width: 1024., height: 640. };
        assert_eq!(first_frame(small), Rect { x: 16., y: 16., width: 992., height: 608. });
        assert_eq!(minimum_size(small), (940., 600.));
        assert_eq!(minimum_size(Rect { x: 0., y: 0., width: 800., height: 500. }), (768., 468.));
    }

    #[test]
    fn prefs_read_leniently() {
        assert_eq!(parse_prefs(None), Prefs::default());
        assert_eq!(parse_prefs(Some("not json")), Prefs::default());
        assert_eq!(parse_prefs(Some(r#"{"frame":null,"maximized":true}"#)), Prefs::default());
        assert_eq!(parse_prefs(Some(r#"{"frame":{"x":1,"y":2,"width":0,"height":5}}"#)), Prefs::default());
        let p = parse_prefs(Some(r#"{"frame":{"x":10,"y":20,"width":1000,"height":700},"maximized":true,"fullScreen":"yes"}"#));
        assert_eq!(p, Prefs { frame: Some(Rect { x: 10., y: 20., width: 1000., height: 700. }), maximized: true, full_screen: false });
        // What's kept reads back.
        let kept = Prefs { frame: Some(Rect { x: 5., y: 6., width: 1200., height: 800. }), maximized: false, full_screen: true };
        assert_eq!(parse_prefs(Some(&serde_json::to_string(&kept).unwrap())), kept);
    }

    #[test]
    fn a_kept_frame_opens_as_it_was_on_the_displays_there_are() {
        let displays = [ONE, TWO];
        // Nothing kept: the first frame on the primary display.
        let first = opening_of(Prefs::default(), &displays);
        assert_eq!((first.normal, first.display), (first_frame(ONE), Some(0)));
        // On the second display, as it was, maximized.
        let frame = Rect { x: 2100., y: 100., width: 1200., height: 800. };
        let o = opening_of(Prefs { frame: Some(frame), maximized: true, full_screen: false }, &displays);
        assert_eq!((o.normal, o.display, o.maximized), (frame, Some(1), true));
        assert!(matches!(o.window_bounds(), WindowBounds::Maximized(_)));
        // The second display gone: moved into the first, its size kept as far as it fits.
        let o = opening_of(Prefs { frame: Some(frame), ..Default::default() }, &[ONE]);
        assert_eq!(o.display, Some(0));
        assert_eq!(o.normal, Rect { x: 1920. - 1200. - 16., y: 100., width: 1200., height: 800. });
        // Too large for its display: made to fit it.
        let o = opening_of(Prefs { frame: Some(Rect { x: -50., y: 0., width: 3000., height: 2000. }), ..Default::default() }, &[ONE]);
        assert_eq!(o.normal, Rect { x: 16., y: 16., width: 1888., height: 1048. });
        // Never smaller than the window may be made.
        let o = opening_of(Prefs { frame: Some(Rect { x: 10., y: 10., width: 300., height: 200. }), ..Default::default() }, &[ONE]);
        assert_eq!((o.normal.width, o.normal.height), (940., 600.));
        // No display named: the first size.
        assert_eq!(opening_of(Prefs::default(), &[]).normal, first_frame(UNKNOWN_AREA));
    }

    #[test]
    fn a_look_keeps_the_frame_it_fills_nothing_with() {
        let was = Prefs { frame: Some(Rect { x: 10., y: 10., width: 1000., height: 700. }), maximized: false, full_screen: false };
        let moved = Rect { x: 50., y: 60., width: 1100., height: 750. };
        assert_eq!(looked(was, Seen { frame: moved, maximized: false, full_screen: false }, false), Prefs { frame: Some(moved), maximized: false, full_screen: false });
        // Maximized or full screen: the frame before stays, what it comes back to.
        assert_eq!(looked(was, Seen { frame: ONE, maximized: true, full_screen: false }, false), Prefs { maximized: true, ..was });
        assert_eq!(looked(was, Seen { frame: ONE, maximized: false, full_screen: true }, false), Prefs { full_screen: true, ..was });
        // Full screen for a stream: nothing of it.
        assert_eq!(looked(was, Seen { frame: ONE, maximized: false, full_screen: true }, true), was);
    }
}
