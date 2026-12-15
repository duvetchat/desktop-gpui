//! Reduced motion (lib/motion.ts, #399): as picked in Settings → Appearance and saved on this device, or as the system
//! asks while the pick is Same as system. While motion is reduced nothing moves: the animations rest (`Moving`), a
//! message that comes is simply there, and a picture that moves keeps its first frame but while the pointer is on it
//! (ui::picture's `Picture`); a face's eyes stay open and look ahead (UserAvatar's motion-reduce rules). The spinner
//! turns all the same, as the source's animate-spin does.
//!
//! What opens with an animation closes with one (app.css's arrivals and exits, #400): a menu, a popover, a dialog, a
//! tooltip, a toast comes in as `Surface` says and leaves as the mirror of its arrival, in less time and accelerating
//! away, while what's under it already takes the pointer (`surface`).
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, SurfaceLeave, SurfaceMotion, Window, point, px,
};

use crate::storage::Storage;

/// The motion the user picked, saved on this device.
pub const MOTION_KEY: &str = "duvet.motion.v1";

/// System follows the system's reduced-motion setting; Reduce keeps what moves still; Full lets it move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pref {
    System,
    Reduce,
    Full,
}

pub fn parse_pref(raw: Option<&str>) -> Pref {
    match raw {
        Some("reduce") => Pref::Reduce,
        Some("full") => Pref::Full,
        _ => Pref::System,
    }
}

fn raw(pref: Pref) -> &'static str {
    match pref {
        Pref::System => "system",
        Pref::Reduce => "reduce",
        Pref::Full => "full",
    }
}

/// Whether what moves keeps still: as picked, or as the system asks while the pick is System.
pub fn resolve(pref: Pref, system_reduces: bool) -> bool {
    match pref {
        Pref::System => system_reduces,
        Pref::Reduce => true,
        Pref::Full => false,
    }
}

/// The pick (0 System, 1 Reduce, 2 Full), the system's setting as last read, and what the two come to, which every
/// animation and every moving picture asks as it's drawn.
static PICKED: AtomicU8 = AtomicU8::new(0);
static SYSTEM_REDUCES: AtomicBool = AtomicBool::new(false);
static REDUCED: AtomicBool = AtomicBool::new(false);

/// The motion picked in Appearance.
pub fn pref() -> Pref {
    match PICKED.load(Relaxed) {
        1 => Pref::Reduce,
        2 => Pref::Full,
        _ => Pref::System,
    }
}

fn pick(pref: Pref) {
    PICKED.store(
        match pref {
            Pref::System => 0,
            Pref::Reduce => 1,
            Pref::Full => 2,
        },
        Relaxed,
    );
    REDUCED.store(resolve(pref, SYSTEM_REDUCES.load(Relaxed)), Relaxed);
}

/// Whether what moves keeps still, as the pick and the system say.
pub fn reduced() -> bool {
    REDUCED.load(Relaxed)
}

/// As the app starts: the pick saved, and the system's setting.
pub fn init(cx: &mut App) {
    pick(parse_pref(Storage::shared().get(MOTION_KEY).as_deref()));
    read_system(cx);
}

/// Appearance's pick: saved, and every window drawn again by it, the pop-out's too.
pub fn set_pref(pref: Pref, cx: &mut App) {
    Storage::shared().set(MOTION_KEY, raw(pref));
    pick(pref);
    cx.refresh_windows();
}

/// The system's setting read again: as the app starts, and as its window comes forward (app::Router).
/// shortcut: read then, not as it changes; listen to the system's own notice of it (NSWorkspace's
/// accessibilityDisplayOptionsDidChange, WM_SETTINGCHANGE, `gsettings monitor`) if a change made while Duvet is in front
/// must show at once.
pub fn read_system(cx: &mut App) {
    // Linux's is a process's answer: read off the window's thread.
    #[cfg(target_os = "linux")]
    {
        let read = cx.background_executor().spawn(async { system_reduces() });
        cx.spawn(async move |cx| {
            let reduces = read.await;
            if let Err(e) = cx.update(|cx| note_system(reduces, cx)) {
                log::debug!("[motion] the app is gone: {e}");
            }
        })
        .detach();
    }
    #[cfg(not(target_os = "linux"))]
    note_system(system_reduces(), cx);
}

fn note_system(reduces: bool, cx: &mut App) {
    if SYSTEM_REDUCES.swap(reduces, Relaxed) != reduces {
        pick(pref());
        cx.refresh_windows();
    }
}

/// macOS: Accessibility → Display → Reduce motion.
#[cfg(target_os = "macos")]
fn system_reduces() -> bool {
    use objc::Message as _;
    use objc::runtime::{BOOL, Class, NO, Object, Sel};
    let Some(workspace) = Class::get("NSWorkspace") else { return false };
    // SAFETY: two of NSWorkspace's own messages, as documented: the class's shared instance, and a getter that takes
    // nothing and answers a BOOL.
    unsafe {
        let Ok(shared) = workspace.send_message::<(), *mut Object>(Sel::register("sharedWorkspace"), ()) else { return false };
        let Some(shared) = shared.as_ref() else { return false };
        shared.send_message::<(), BOOL>(Sel::register("accessibilityDisplayShouldReduceMotion"), ()).is_ok_and(|on| on != NO)
    }
}

/// Windows: Settings → Accessibility → Visual effects → Animation effects, off.
#[cfg(windows)]
fn system_reduces() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
    let mut on: i32 = 1;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL, an i32, where it's pointed.
    let read = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut i32 as *mut std::ffi::c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    read.is_ok() && on == 0
}

/// Linux: GNOME's Reduce animation (Settings → Accessibility), its animations turned off. Another desktop has no such
/// setting here, which is no reduced motion.
#[cfg(target_os = "linux")]
fn system_reduces() -> bool {
    std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "enable-animations"])
        .output()
        .is_ok_and(|out| out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "false")
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn system_reduces() -> bool {
    false
}

/// `with_animation`, which runs only while motion isn't reduced: with motion reduced, what it animates shows at rest,
/// as it's built (a loop rests, what comes is simply there), as app.css's reduced rules turn its animations off.
pub trait Moving: IntoElement + Sized + 'static {
    fn moving(self, id: impl Into<ElementId>, animation: Animation, animator: impl Fn(Self, f32) -> Self + 'static) -> AnyElement {
        self.moving_or(id, animation, animator, |el| el)
    }

    /// `moving` for an element whose rest isn't as it's built: `at_rest` makes it so (a pulse's ring at its own size).
    fn moving_or(self, id: impl Into<ElementId>, animation: Animation, animator: impl Fn(Self, f32) -> Self + 'static, at_rest: impl FnOnce(Self) -> Self) -> AnyElement {
        if reduced() { at_rest(self).into_any_element() } else { self.with_animation(id, animation, animator).into_any_element() }
    }
}

impl<E: IntoElement + 'static> Moving for E {}

/// A timing function: CSS's cubic-bezier, or Svelte's cubicIn, which the source's `out:` transitions take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ease {
    Bezier(f32, f32, f32, f32),
    CubicIn,
}

/// CSS's `ease`, `ease-in`, and app.css's --ease-overshoot, which comes past its end and settles back.
pub const EASE: Ease = Ease::Bezier(0.25, 0.1, 0.25, 1.);
pub const EASE_IN: Ease = Ease::Bezier(0.42, 0., 1., 1.);
pub const OVERSHOOT: Ease = Ease::Bezier(0.34, 1.12, 0.64, 1.);

impl Ease {
    /// The progress at `x`, a fraction of the time.
    pub fn at(self, x: f32) -> f32 {
        if x <= 0. || x >= 1. {
            return x.clamp(0., 1.);
        }
        match self {
            Ease::CubicIn => x * x * x,
            Ease::Bezier(x1, y1, x2, y2) => {
                let curve = |a1: f32, a2: f32, t: f32| {
                    let u = 1. - t;
                    3. * u * u * t * a1 + 3. * u * t * t * a2 + t * t * t
                };
                // The curve's x grows with t (x1 and x2 are within 0 and 1): halve the span until it's x's.
                let (mut lo, mut hi) = (0f32, 1f32);
                for _ in 0..24 {
                    let mid = (lo + hi) / 2.;
                    if curve(x1, x2, mid) < x { lo = mid } else { hi = mid }
                }
                curve(y1, y2, (lo + hi) / 2.)
            }
        }
    }
}

/// One of an arrival's animations: from `from` to the surface as it's laid out, in `secs`, along `ease`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    pub secs: f32,
    pub ease: Ease,
    pub from: SurfaceMotion,
}

/// How a surface leaves: to `to`, in `secs`, along `ease`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exit {
    pub secs: f32,
    pub ease: Ease,
    pub to: SurfaceMotion,
}

/// What comes and goes with an animation, as app.css and the components' `out:` transitions have it. GPUI has no
/// transform-origin per side, so a popover scales about its middle where bits-ui's scales about the side it opens from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// MENU_PANEL and the popovers: float-in and fade-in, float-out.
    Float,
    /// Tooltips: tip-in, tip-out.
    Tip,
    /// A dialog's, a sheet's or Settings' card: sheet-in, sheet-out.
    Sheet,
    /// SCRIM, and the image viewer's backdrop: scrim-in, scrim-out.
    Scrim,
    /// The quick switcher (origin-top): pop, pop-out.
    Pop,
    /// Toast, NotificationPermissionBar and EncryptionGate's bar: toast-in, `out:fly` 14 px down.
    Toast,
    /// Notice and CallCard: notice-in, `out:fly` 20 px up.
    Notice,
    /// The keyboard's help and the Now section's calls: fade-in, `out:fade`.
    Fade,
    /// A room's add-role menu (ChannelSettings), and a profile's status pill (MemberProfilePopover, desktop#844):
    /// float-in and fade-in, `out:scale` from 0.97.
    AddRole,
}

fn motion(opacity: f32, scale: f32, y: f32) -> SurfaceMotion {
    SurfaceMotion { opacity, scale, origin: point(0.5, 0.5), offset: point(px(0.), px(y)) }
}

impl Surface {
    /// Its arrival's animations (app.css's --animate-*-in).
    pub fn arrival(self) -> &'static [Track] {
        const FLOAT: [Track; 2] = [
            Track { secs: 0.28, ease: OVERSHOOT, from: SurfaceMotion { scale: 0.97, ..SurfaceMotion::NONE } },
            Track { secs: 0.16, ease: EASE, from: SurfaceMotion { opacity: 0., ..SurfaceMotion::NONE } },
        ];
        const TIP: [Track; 1] = [Track { secs: 0.12, ease: EASE, from: SurfaceMotion { opacity: 0., ..SurfaceMotion::NONE } }];
        const SCRIM: [Track; 1] = [Track { secs: 0.18, ease: EASE, from: SurfaceMotion { opacity: 0., ..SurfaceMotion::NONE } }];
        const FADE: [Track; 1] = [Track { secs: 0.2, ease: EASE, from: SurfaceMotion { opacity: 0., ..SurfaceMotion::NONE } }];
        const SHEET: [Track; 1] = [Track { secs: 0.32, ease: OVERSHOOT, from: SurfaceMotion { opacity: 0., scale: 0.98, offset: gpui::Point { x: Pixels::ZERO, y: px(14.) }, ..SurfaceMotion::NONE } }];
        const TOAST: [Track; 1] = [Track { secs: 0.3, ease: OVERSHOOT, from: SHEET[0].from }];
        const TOP_POP: [Track; 1] = [Track { secs: 0.28, ease: OVERSHOOT, from: SurfaceMotion { opacity: 0., scale: 0.96, origin: gpui::Point { x: 0.5, y: 0. }, ..SurfaceMotion::NONE } }];
        const NOTICE: [Track; 1] = [Track { secs: 0.45, ease: OVERSHOOT, from: SurfaceMotion { opacity: 0., scale: 0.96, offset: gpui::Point { x: Pixels::ZERO, y: px(-20.) }, ..SurfaceMotion::NONE } }];
        match self {
            Surface::Float | Surface::AddRole => &FLOAT,
            Surface::Tip => &TIP,
            Surface::Scrim => &SCRIM,
            Surface::Fade => &FADE,
            Surface::Sheet => &SHEET,
            Surface::Toast => &TOAST,
            Surface::Pop => &TOP_POP,
            Surface::Notice => &NOTICE,
        }
    }

    /// Its exit: the mirror of its arrival, in less time, accelerating away (--animate-*-out, or the `out:`
    /// transition).
    pub fn exit(self) -> Exit {
        let (secs, ease, to) = match self {
            Surface::Float => (0.14, EASE_IN, motion(0., 0.97, 0.)),
            Surface::Tip => (0.1, EASE_IN, motion(0., 1., 0.)),
            Surface::Sheet => (0.18, EASE_IN, motion(0., 0.98, 14.)),
            Surface::Scrim => (0.15, EASE_IN, motion(0., 1., 0.)),
            Surface::Pop => (0.14, EASE_IN, SurfaceMotion { origin: point(0.5, 0.), ..motion(0., 0.96, 0.) }),
            Surface::Toast => (0.18, Ease::CubicIn, motion(0., 1., 14.)),
            Surface::Notice => (0.18, Ease::CubicIn, motion(0., 1., -20.)),
            Surface::Fade => (0.15, Ease::CubicIn, motion(0., 1., 0.)),
            Surface::AddRole => (0.14, Ease::CubicIn, motion(0., 0.97, 0.)),
        };
        Exit { secs, ease, to }
    }

    /// The motion `secs` into its arrival: each animation's at that time, together.
    pub fn arriving(self, secs: f32) -> SurfaceMotion {
        self.arrival().iter().fold(SurfaceMotion::NONE, |m, track| {
            let at = track.from.at(1. - track.ease.at(secs / track.secs));
            SurfaceMotion {
                opacity: (m.opacity * at.opacity).clamp(0., 1.),
                scale: m.scale * at.scale,
                origin: if at.scale != 1. { at.origin } else { m.origin },
                offset: m.offset + at.offset,
            }
        })
    }

    fn arrival_secs(self) -> f32 {
        self.arrival().iter().map(|t| t.secs).fold(0., f32::max)
    }
}

/// `element` as a surface of its kind: it comes in with its arrival, and leaves with its exit once it's no longer
/// built (GPUI keeps what it painted last for that time, which takes no input: the page under it takes the pointer at
/// once). `id` names it among what's drawn where it is. With motion reduced it neither comes nor goes.
pub fn surface(kind: Surface, id: impl Into<ElementId>, element: impl IntoElement) -> AnyElement {
    let id = id.into();
    let leave = (!reduced()).then(|| {
        let exit = kind.exit();
        SurfaceLeave { duration: Duration::from_secs_f32(exit.secs), easing: Rc::new(move |x| exit.ease.at(x)), to: exit.to }
    });
    let shown = Shown { id: id.clone(), element: Some(element.into_any_element()), motion: SurfaceMotion::NONE, leave };
    let secs = kind.arrival_secs();
    shown.moving(id, Animation::new(Duration::from_secs_f32(secs)), move |mut shown, t| {
        shown.motion = kind.arriving(t * secs);
        shown
    })
}

/// A surface being drawn (`surface`): its element, painted as GPUI's `paint_moving` moves it.
struct Shown {
    id: ElementId,
    element: Option<AnyElement>,
    motion: SurfaceMotion,
    leave: Option<SurfaceLeave>,
}

impl IntoElement for Shown {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for Shown {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (self.element.as_mut().expect("built").request_layout(window, cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        self.element.as_mut().expect("built").prepaint(window, cx);
    }

    fn paint(&mut self, id: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        let element = self.element.as_mut().expect("built");
        let Some(id) = id else { return element.paint(window, cx) };
        window.paint_moving(id, bounds, self.motion, self.leave.clone(), |window| element.paint(window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::menu::tests::sources;
    use std::path::Path;

    /// The pick is Same as system unless On or Off was saved, and reduces motion as the system asks under Same as
    /// system, whatever it asks otherwise (lib/motion.test.ts's).
    #[test]
    fn the_pick_follows_the_system_only_while_it_is_same_as_system() {
        assert_eq!(parse_pref(None), Pref::System);
        for odd in ["", "on", "Reduce", "system"] {
            assert_eq!(parse_pref(Some(odd)), Pref::System, "{odd}");
        }
        for pref in [Pref::System, Pref::Reduce, Pref::Full] {
            assert_eq!(parse_pref(Some(raw(pref))), pref);
        }
        assert!(resolve(Pref::System, true) && !resolve(Pref::System, false));
        assert!(resolve(Pref::Reduce, true) && resolve(Pref::Reduce, false));
        assert!(!resolve(Pref::Full, true) && !resolve(Pref::Full, false));
    }

    /// Everything that animates asks the pick: no `with_animation` but `Moving`'s and the spinner's, which turns whatever
    /// the pick, as animate-spin does.
    #[test]
    fn every_animation_rests_while_motion_is_reduced() {
        let mut files = vec![];
        sources(Path::new("src"), &mut files);
        let kept = ["src/motion.rs", "src/ui/mod.rs"];
        let mut found = vec![];
        for (path, text) in &files {
            let name = path.to_string_lossy().replace('\\', "/");
            let code = text.split("#[cfg(test)]").next().unwrap_or(text);
            if code.contains(".with_animation(") && !kept.contains(&name.as_str()) {
                found.push(name);
            }
        }
        assert!(found.is_empty(), "with_animation outside motion::Moving: {found:?}");
        let spinner = files.iter().find(|(p, _)| p.ends_with("ui/mod.rs")).map(|(_, t)| t.matches(".with_animation(").count());
        assert_eq!(spinner, Some(1), "the spinner's alone in ui/mod.rs");
    }

    type Keyframe = (f32, Ease, f32, f32, f32);

    fn keyframe(secs: f32, ease: Ease, m: SurfaceMotion) -> Keyframe {
        (secs, ease, m.opacity, m.scale, f32::from(m.offset.y))
    }

    /// app.css's arrivals (--animate-float-in, tip-in, sheet-in, scrim-in, pop, toast-in, notice-in, fade-in) and
    /// exits (float-out, tip-out, sheet-out, scrim-out, pop-out, and the components' `out:fly`, `out:fade` and
    /// `out:scale`), as #822 has them: time, curve, opacity, scale and how far down.
    #[test]
    fn every_surface_comes_and_goes_as_the_source_has_it() {
        let float_in = vec![(0.28, OVERSHOOT, 1., 0.97, 0.), (0.16, EASE, 0., 1., 0.)];
        let table: [(Surface, Vec<Keyframe>, Keyframe); 9] = [
            (Surface::Float, float_in.clone(), (0.14, EASE_IN, 0., 0.97, 0.)),
            (Surface::AddRole, float_in, (0.14, Ease::CubicIn, 0., 0.97, 0.)),
            (Surface::Tip, vec![(0.12, EASE, 0., 1., 0.)], (0.1, EASE_IN, 0., 1., 0.)),
            (Surface::Sheet, vec![(0.32, OVERSHOOT, 0., 0.98, 14.)], (0.18, EASE_IN, 0., 0.98, 14.)),
            (Surface::Scrim, vec![(0.18, EASE, 0., 1., 0.)], (0.15, EASE_IN, 0., 1., 0.)),
            (Surface::Pop, vec![(0.28, OVERSHOOT, 0., 0.96, 0.)], (0.14, EASE_IN, 0., 0.96, 0.)),
            (Surface::Toast, vec![(0.3, OVERSHOOT, 0., 0.98, 14.)], (0.18, Ease::CubicIn, 0., 1., 14.)),
            (Surface::Notice, vec![(0.45, OVERSHOOT, 0., 0.96, -20.)], (0.18, Ease::CubicIn, 0., 1., -20.)),
            (Surface::Fade, vec![(0.2, EASE, 0., 1., 0.)], (0.15, Ease::CubicIn, 0., 1., 0.)),
        ];
        for (kind, arrival, exit) in table {
            let came: Vec<Keyframe> = kind.arrival().iter().map(|t| keyframe(t.secs, t.ease, t.from)).collect();
            assert_eq!(came, arrival, "{kind:?}'s arrival");
            let e = kind.exit();
            assert_eq!(keyframe(e.secs, e.ease, e.to), exit, "{kind:?}'s exit");
            // The mirror of its arrival, in less time: it ends unseen, as far down as it came from, and the switcher
            // scales about its top both ways (origin-top).
            assert!(e.secs < kind.arrival_secs(), "{kind:?} leaves faster than it comes");
            let start = kind.arriving(0.);
            assert_eq!((start.opacity, start.offset), (e.to.opacity, e.to.offset), "{kind:?}");
            if e.to.scale != 1. {
                assert_eq!((start.scale, start.origin), (e.to.scale, e.to.origin), "{kind:?}");
            }
        }
        assert_eq!(Surface::Pop.exit().to.origin, point(0.5, 0.));
    }

    /// CSS's ease and ease-in, the overshoot that comes past its end and settles back, and Svelte's cubicIn.
    #[test]
    fn the_curves_are_the_sources() {
        for ease in [EASE, EASE_IN, OVERSHOOT, Ease::CubicIn] {
            assert_eq!((ease.at(0.), ease.at(1.), ease.at(-1.), ease.at(2.)), (0., 1., 0., 1.), "{ease:?}");
        }
        assert!((EASE.at(0.5) - 0.8024).abs() < 1e-3, "{}", EASE.at(0.5));
        assert!((EASE_IN.at(0.5) - 0.3154).abs() < 1e-3, "{}", EASE_IN.at(0.5));
        assert_eq!(Ease::CubicIn.at(0.5), 0.125);
        let peak = (0..=100).map(|i| OVERSHOOT.at(i as f32 / 100.)).fold(0., f32::max);
        assert!(peak > 1. && peak < 1.01, "{peak}");
    }

    /// An arrival starts at its keyframe and ends as the surface is laid out; its opacity never passes 1, though the
    /// overshoot takes its scale a little past its size. A float's fade ends before its scale settles.
    #[test]
    fn an_arrival_ends_as_the_surface_is_laid_out() {
        let sheet = Surface::Sheet.arriving(0.);
        assert_eq!((sheet.opacity, sheet.scale, f32::from(sheet.offset.y)), (0., 0.98, 14.));
        for kind in [Surface::Float, Surface::Sheet, Surface::Pop, Surface::Toast, Surface::Notice, Surface::Tip] {
            assert_eq!(kind.arriving(kind.arrival_secs()), SurfaceMotion { origin: kind.arriving(kind.arrival_secs()).origin, ..SurfaceMotion::NONE });
            for i in 0..=50 {
                let m = kind.arriving(kind.arrival_secs() * i as f32 / 50.);
                assert!((0. ..=1.).contains(&m.opacity), "{kind:?} at {i}: {}", m.opacity);
            }
        }
        let float = Surface::Float.arriving(0.16);
        assert!(float.opacity == 1. && float.scale > 0.99 && float.scale != 1., "{float:?}");
        // GPUI's own step from no motion to an exit's end.
        let to = Surface::Sheet.exit().to;
        assert_eq!((to.at(0.), to.at(1.)), (SurfaceMotion::NONE, to));
    }

    /// exits.test.ts: what opens with an animation goes through `surface`, which pairs its arrival with its exit, and
    /// the native selects' lists and the media menu, Chromium's own popups, neither.
    #[test]
    fn every_surface_that_opens_with_an_animation_closes_with_one() {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{p}: {e}")).replace("\r\n", "\n");
        let surfaces = [
            ("src/ui/menu.rs", "surface(Surface::Float, \"menu-panel\", content)"),
            ("src/ui/menu.rs", "surface(Surface::Float, \"menu-sub-panel\", sub)"),
            ("src/ui/menu.rs", "Some(kind) => surface(kind, \"popover-panel\", popover)"),
            ("src/ui/sheet.rs", "surface(Surface::Scrim, \"sheet-scrim-shade\""),
            ("src/ui/sheet.rs", "surface(Surface::Sheet, \"sheet-card\", scope(card, opens))"),
            ("src/settings/frame.rs", "surface(Surface::Scrim, \"settings-scrim-shade\""),
            ("src/settings/frame.rs", "surface(Surface::Sheet, \"settings-card\", crate::ui::focus::scope(card, crate::ui::focus::Opens::First))"),
            ("src/shell/switcher.rs", "Surface::Scrim, \"switcher-shade\""),
            ("src/shell/switcher.rs", "Surface::Pop, \"switcher-panel\", crate::ui::focus::scope(panel, crate::ui::focus::Opens::First))"),
            ("src/chat/image_preview.rs", "Surface::Scrim, \"image-preview-shown\", crate::ui::focus::scope(scope, crate::ui::focus::Opens::First))"),
            ("src/ui/tooltip.rs", "Surface::Tip,\n            \"tip\""),
            ("src/ui/toast.rs", "Surface::Toast,\n                SharedString::from(format!(\"toast-shown-{id}\"))"),
            ("src/shell/e2e_gate.rs", "Surface::Toast,\n                    \"e2e-gate-shown\""),
            ("src/shell/notices.rs", "surface(crate::motion::Surface::Notice, shown, div()"),
            ("src/shell/call_card.rs", "Surface::Notice,\n                    \"call-card-shown\""),
            ("src/shell/keyboard.rs", "surface(crate::motion::Surface::Fade, \"keys-sheet-shown\", card)"),
            ("src/shell/now.rs", "Surface::Fade,\n                    SharedString::from(format!(\"now-call-shown-{id}\"))"),
            ("src/space_settings/room.rs", "Surface::AddRole,\n                        \"room-ow-add-shown\""),
            ("src/chat/members.rs", "Surface::Float, \"members-popover-shown\", crate::ui::focus::scope(popover, crate::ui::focus::Opens::First))"),
            ("src/chat/pins.rs", "Surface::Float, \"pins-panel-shown\", crate::ui::focus::scope(panel, crate::ui::focus::Opens::First))"),
            ("src/chat/search.rs", "Surface::Float,\n            SharedString::from(format!(\"search-panel-shown-{leaf}\"))"),
            ("src/chat/profile.rs", "Surface::Float, \"profile-shown\", crate::ui::focus::scope(card, crate::ui::focus::Opens::First).returns(!anchored))"),
            ("src/chat/profile.rs", "surface(crate::motion::Surface::AddRole, \"pf-status-pill-shown\", pill)"),
            ("src/chat/calls.rs", "surface(crate::motion::Surface::Float, \"calls-popover-shown\", crate::ui::focus::scope(panel, crate::ui::focus::Opens::First))"),
            ("src/chat/component_select.rs", "surface(crate::motion::Surface::Float, \"select-panel-shown\", panel)"),
            ("src/ui/volume.rs", "Surface::Float,\n                    SharedString::from(format!(\"{key}-panel-shown\"))"),
            ("src/shell/stream_window.rs", "Surface::Float,\n                    \"eye-list-shown\""),
            ("src/settings/app_media.rs", "select_menu(f.language.get(), options, Some(crate::motion::Surface::Float),"),
            ("src/chat/command_mode.rs", "popover_panel(menu::Place::Beside(under), rows, Some(crate::motion::Surface::Float),"),
        ];
        for (path, call) in surfaces {
            assert!(read(path).contains(call), "{path}: {call}");
        }
        assert!(read("src/media/element.rs").contains("Place::At(pos, gpui::Corner::BottomRight), items, None,"));
        // The scrims' shades are surfaces of their own: no scrim colours what it holds, whose fade isn't the card's.
        for path in ["src/ui/sheet.rs", "src/settings/frame.rs", "src/shell/switcher.rs"] {
            let code = read(path);
            assert_eq!(code.matches(".bg(th.c.scrim)").count(), 1, "{path}");
            assert!(code.contains("size_full().bg(th.c.scrim)))"), "{path}");
        }
    }

    // What a frame keeps of the last one draws its pictures' tiles again: a surface leaving, what it painted last
    // (#400), and a part of the window kept between frames (shell/region.rs), its last paint (#501). A picture they show
    // stays in the atlas until they don't. A drop (`Window::drop_image`, which a video's next frame and an animated
    // picture's make) waits while the last frame, the one being drawn or a surface leaving shows the picture, and goes
    // once neither the frame painted nor a surface leaving does, after the frame's leaving surfaces are painted; a
    // picture drawn again after its drop stays, as GPUI keeps it. A surface's pictures are those the frame painted in
    // it, a cached view's replayed in it included. A change of scale ends the exits, whose paint is in the old scale's
    // pixels. GPUI's copy has a test that draws it (`dropped_pictures`, PLAN.md).
    #[test]
    fn a_picture_the_window_still_shows_stays_until_it_does_not() {
        fn body<'a>(code: &'a str, name: &str) -> &'a str {
            let start = code.find(name).unwrap_or_else(|| panic!("{name}"));
            &code[start..start + code[start..].find("\n    }\n").unwrap()]
        }
        fn before(code: &str, first: &str, then: &str) -> bool {
            let at = |part: &str| code.find(part).unwrap_or_else(|| panic!("{part}"));
            at(first) < at(then)
        }
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{p}: {e}")).replace("\r\n", "\n");
        let window = read("vendor/gpui/src/window.rs");
        let kept = "let drawn = |frame: &Frame| frame.images.iter().any(|(_, id)| *id == data.id);\n        if drawn(&self.rendered_frame)\n            || drawn(&self.next_frame)\n            || self.leaving.iter().any(|l| l.capture.images.contains(&data.id))\n        {\n            self.held_images.push(data);\n            return Ok(());";
        assert!(before(body(&window, "pub fn drop_image("), kept, "remove_image(&*self.sprite_atlas, &data);"));
        let painted = body(&window, "pub fn paint_image(");
        assert!(painted.contains("self.next_frame.images.push((self.next_frame.scene.len(), data.id));"));
        assert!(painted.contains("self.held_images.retain(|held| held.id != data.id);"));
        let moving = body(&window, "pub fn paint_moving(");
        assert!(before(moving, "let images = self.next_frame.images.len();", "f(self);"));
        assert!(before(moving, "f(self);", "capture.images = self.next_frame.images[images..].iter().map(|(_, id)| *id).collect();"));
        let reused = body(&window, "pub(crate) fn reuse_paint(");
        assert!(reused.contains("let from = images.partition_point(|(index, _)| *index < range.start.scene_index);"));
        assert!(reused.contains(".map(|(index, id)| (start + index - range.start.scene_index, *id)),"));
        let released = body(&window, "fn drop_held_images(");
        assert!(released.contains("let (drawn, leaving, atlas) = (&self.next_frame.images, &self.leaving, &*self.sprite_atlas);"));
        assert!(released.contains("let shown = drawn.iter().any(|(_, id)| *id == data.id)\n                || leaving.iter().any(|l| l.capture.images.contains(&data.id));\n            if !shown {\n                remove_image(atlas, data);"));
        assert!(body(&window, "fn draw_roots(").contains("self.paint_leaving();\n        self.drop_held_images();"));
        assert!(before(body(&window, "fn bounds_changed("), "if scale_factor != self.scale_factor {\n            self.leaving.clear();\n        }", "self.scale_factor = scale_factor;"));
        assert!(read("vendor/gpui/src/scene.rs").contains("if let Some(capture) = self.captures.last_mut() {\n            capture.primitives.push(primitive.clone());"));
    }
}
