//! Reduced motion (lib/motion.ts, #399): as picked in Settings → Appearance and saved on this device, or as the system
//! asks while the pick is Same as system. While motion is reduced nothing moves: the animations rest (`Moving`), a
//! message that comes is simply there, and a picture that moves keeps its first frame but while the pointer is on it
//! (ui::picture's `Picture`); a face's eyes stay open and look ahead (UserAvatar's motion-reduce rules). The spinner
//! turns all the same, as the source's animate-spin does.
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};

use gpui::{Animation, AnimationExt as _, AnyElement, App, ElementId, IntoElement};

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
}
