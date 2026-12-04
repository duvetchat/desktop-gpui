//! Clicks and types in a wlroots compositor (tools/shot.sh's headless sway, whose seat has neither pointer nor
//! keyboard) through the wlr-virtual-pointer and virtual-keyboard protocols: `vpointer <width> <height> step…`.
//! `x,y` is a left click at that point of the output, a second and a half apart; `move:x,y` only moves; `wait:ms`
//! waits; `rclick:x,y` is a right click; `slow:x,y` a left click held 300 ms with a 1 px move while held, so the app
//! draws a frame between press and release (GPUI's InteractiveText listens for the release only once the press has been
//! drawn); `type:text` types US-layout characters (`_` for a space); `key:name` presses a key by its xkb name, with
//! `shift+`, `ctrl+`, `alt+` before it (`key:Return`, `key:shift+Return`, `key:alt+Up`); `clip:path` offers that PNG on the
//! clipboard (wlr-data-control), served until vpointer ends; `cliptext:path` offers that file's text as plain text (a
//! file manager's copied files, as a list of `file://` URIs); `down:x,y` presses the left button there and `up` releases
//! it where the pointer is, so `move:` steps between them drag (a shot taken before `up` shows the drag).
use std::{thread::sleep, time::Duration};

use wayland_client::{
    Connection, Dispatch, QueueHandle,
    protocol::{wl_pointer::ButtonState, wl_registry, wl_seat::WlSeat},
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1, zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

#[derive(Default)]
struct State {
    seat: Option<WlSeat>,
    manager: Option<ZwlrVirtualPointerManagerV1>,
    keyboards: Option<ZwpVirtualKeyboardManagerV1>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(state: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_seat" => state.seat = Some(registry.bind(name, version.min(7), qh, ())),
                "zwlr_virtual_pointer_manager_v1" => state.manager = Some(registry.bind(name, version.min(2), qh, ())),
                "zwp_virtual_keyboard_manager_v1" => state.keyboards = Some(registry.bind(name, version.min(1), qh, ())),
                _ => {}
            }
        }
    }
}

macro_rules! ignore_events {
    ($($t:ty),*) => {$(
        impl Dispatch<$t, ()> for State {
            fn event(_: &mut Self, _: &$t, _: <$t as wayland_client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
ignore_events!(WlSeat, ZwlrVirtualPointerManagerV1, ZwlrVirtualPointerV1, ZwpVirtualKeyboardManagerV1, ZwpVirtualKeyboardV1);

/// A US keymap for the virtual keyboard, and how to press a character or a named key on it.
struct Keys {
    keymap: xkbcommon::xkb::Keymap,
    shift: u32,
    ctrl: u32,
    alt: u32,
}

impl Keys {
    fn new() -> Keys {
        use xkbcommon::xkb;
        let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_names(&ctx, "evdev", "pc105", "us", "", None, xkb::KEYMAP_COMPILE_NO_FLAGS).expect("no US keymap");
        let shift = 1 << keymap.mod_get_index(xkb::MOD_NAME_SHIFT);
        let ctrl = 1 << keymap.mod_get_index(xkb::MOD_NAME_CTRL);
        let alt = 1 << keymap.mod_get_index(xkb::MOD_NAME_ALT);
        Keys { keymap, shift, ctrl, alt }
    }

    /// The evdev keycode and whether it takes Shift, for a keysym.
    fn find(&self, sym: xkbcommon::xkb::Keysym) -> Option<(u32, bool)> {
        for code in 8..256u32 {
            let kc = xkbcommon::xkb::Keycode::new(code);
            for level in 0..2 {
                if self.keymap.key_get_syms_by_level(kc, 0, level).contains(&sym) {
                    return Some((code - 8, level == 1));
                }
            }
        }
        None
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (w, h): (u32, u32) = (args[0].parse().expect("width"), args[1].parse().expect("height"));
    let conn = Connection::connect_to_env().expect("no Wayland display");
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = State::default();
    queue.roundtrip(&mut state).expect("roundtrip");
    let manager = state.manager.clone().expect("the compositor has no wlr virtual pointer");
    let pointer = manager.create_virtual_pointer(state.seat.as_ref(), &qh, ());
    queue.roundtrip(&mut state).expect("roundtrip");
    let keys = Keys::new();
    let keyboard = match (state.keyboards.as_ref(), state.seat.as_ref()) {
        (Some(m), Some(seat)) => {
            let kb = m.create_virtual_keyboard(seat, &qh, ());
            let text = keys.keymap.get_as_string(xkbcommon::xkb::KEYMAP_FORMAT_TEXT_V1);
            let fd = memfd::MemfdOptions::default().create("vpointer-keymap").expect("memfd");
            use std::io::Write;
            fd.as_file().write_all(text.as_bytes()).expect("keymap");
            fd.as_file().write_all(&[0]).expect("keymap");
            use std::os::fd::AsFd;
            kb.keymap(1, fd.as_file().as_fd(), text.len() as u32 + 1);
            queue.roundtrip(&mut state).expect("roundtrip");
            eprintln!("vpointer: virtual keyboard ready ({} bytes of keymap)", text.len());
            Some((kb, fd))
        }
        _ => {
            eprintln!("vpointer: the compositor has no virtual keyboard");
            None
        }
    };
    let mut time = 0u32;
    // Where the pointer is: a key step nudges it there and back, as the headless output draws a new frame of the app
    // only after damage a pointer brings.
    let mut at_xy = (w / 2, h / 2);
    let mut tick = |ms: u32| {
        time += ms;
        time
    };
    for step in &args[2..] {
        if let Some(ms) = step.strip_prefix("wait:") {
            sleep(Duration::from_millis(ms.parse().unwrap_or(0)));
            continue;
        }
        if let Some(path) = step.strip_prefix("cliptext:") {
            match std::fs::read(path) {
                Ok(bytes) => match wl_clipboard_rs::copy::Options::new().copy(wl_clipboard_rs::copy::Source::Bytes(bytes.into()), wl_clipboard_rs::copy::MimeType::Text) {
                    Ok(()) => eprintln!("vpointer: {path}'s text is on the clipboard"),
                    Err(e) => eprintln!("vpointer: the clipboard refused {path}: {e}"),
                },
                Err(e) => eprintln!("vpointer: {path} wasn't read: {e}"),
            }
            continue;
        }
        if let Some(path) = step.strip_prefix("clip:") {
            // A thread of the library's serves the paste requests while vpointer runs.
            match std::fs::read(path) {
                Ok(bytes) => match wl_clipboard_rs::copy::Options::new().copy(wl_clipboard_rs::copy::Source::Bytes(bytes.into()), wl_clipboard_rs::copy::MimeType::Specific("image/png".into())) {
                    Ok(()) => eprintln!("vpointer: {path} is on the clipboard"),
                    Err(e) => eprintln!("vpointer: the clipboard refused {path}: {e}"),
                },
                Err(e) => eprintln!("vpointer: {path} wasn't read: {e}"),
            }
            continue;
        }
        let presses: Option<Vec<(u32, u32)>> = if let Some(text) = step.strip_prefix("type:") {
            Some(text.chars().filter_map(|c| {
                let c = if c == '_' { ' ' } else { c };
                let (code, shifted) = keys.find(xkbcommon::xkb::utf32_to_keysym(c as u32))?;
                Some((code, if shifted { keys.shift } else { 0 }))
            }).collect())
        } else if let Some(name) = step.strip_prefix("key:") {
            let mut mods = 0;
            let mut rest = name;
            loop {
                if let Some(r) = rest.strip_prefix("shift+") { mods |= keys.shift; rest = r; }
                else if let Some(r) = rest.strip_prefix("ctrl+") { mods |= keys.ctrl; rest = r; }
                else if let Some(r) = rest.strip_prefix("alt+") { mods |= keys.alt; rest = r; }
                else { break; }
            }
            let sym = xkbcommon::xkb::keysym_from_name(rest, xkbcommon::xkb::KEYSYM_NO_FLAGS);
            keys.find(sym).map(|(code, _)| vec![(code, mods)])
        } else {
            None
        };
        if let Some(presses) = presses {
            eprintln!("vpointer: {step}: {} presses", presses.len());
            let Some((kb, _)) = keyboard.as_ref() else { eprintln!("vpointer: no virtual keyboard"); continue };
            for (code, mods) in presses {
                kb.modifiers(mods, 0, 0, 0);
                kb.key(tick(10), code, 1);
                conn.flush().expect("flush");
                sleep(Duration::from_millis(25));
                kb.key(tick(25), code, 0);
                kb.modifiers(0, 0, 0, 0);
                conn.flush().expect("flush");
                sleep(Duration::from_millis(25));
            }
            for (x, y) in [(at_xy.0.saturating_sub(40), at_xy.1.saturating_sub(40)), at_xy] {
                pointer.motion_absolute(tick(10), x, y, w, h);
                pointer.frame();
                conn.flush().expect("flush");
                sleep(Duration::from_millis(150));
            }
            queue.roundtrip(&mut state).expect("roundtrip");
            sleep(Duration::from_millis(400));
            continue;
        }
        // `scroll:x,y,dy`: the pointer moved there, then a wheel's vertical scroll of dy (positive goes down).
        if let Some(rest) = step.strip_prefix("scroll:") {
            let v: Vec<f64> = rest.split(',').filter_map(|n| n.parse().ok()).collect();
            if let [x, y, dy] = v[..] {
                pointer.motion_absolute(tick(10), x as u32, y as u32, w, h);
                pointer.frame();
                // A touchpad's continuous scroll, in pixels, then its stop.
                pointer.axis_source(wayland_client::protocol::wl_pointer::AxisSource::Finger);
                pointer.axis(tick(10), wayland_client::protocol::wl_pointer::Axis::VerticalScroll, dy);
                pointer.frame();
                pointer.axis_stop(tick(10), wayland_client::protocol::wl_pointer::Axis::VerticalScroll);
                pointer.frame();
                conn.flush().expect("flush");
                queue.roundtrip(&mut state).expect("roundtrip");
                sleep(Duration::from_millis(600));
            }
            continue;
        }
        if let Some(at) = step.strip_prefix("down:") {
            if let Some((x, y)) = at.split_once(',').and_then(|(x, y)| Some((x.parse::<u32>().ok()?, y.parse::<u32>().ok()?))) {
                at_xy = (x, y);
                pointer.motion_absolute(tick(10), x, y, w, h);
                pointer.frame();
                conn.flush().expect("flush");
                sleep(Duration::from_millis(120));
                pointer.button(tick(10), BTN_LEFT, ButtonState::Pressed);
                pointer.frame();
                conn.flush().expect("flush");
                queue.roundtrip(&mut state).expect("roundtrip");
                sleep(Duration::from_millis(300));
            }
            continue;
        }
        if step == "up" {
            pointer.button(tick(10), BTN_LEFT, ButtonState::Released);
            pointer.frame();
            conn.flush().expect("flush");
            queue.roundtrip(&mut state).expect("roundtrip");
            sleep(Duration::from_millis(600));
            continue;
        }
        let slow = step.starts_with("slow:");
        let (only_move, at) = match step.strip_prefix("move:") {
            Some(at) => (true, at),
            None => (false, step.strip_prefix("rclick:").or_else(|| step.strip_prefix("slow:")).unwrap_or(step.as_str())),
        };
        let button = if step.starts_with("rclick:") { BTN_RIGHT } else { BTN_LEFT };
        let Some((x, y)) = at.split_once(',').and_then(|(x, y)| Some((x.parse::<u32>().ok()?, y.parse::<u32>().ok()?))) else {
            eprintln!("vpointer: skipping {step}");
            continue;
        };
        at_xy = (x, y);
        pointer.motion_absolute(tick(10), x, y, w, h);
        pointer.frame();
        conn.flush().expect("flush");
        sleep(Duration::from_millis(120));
        if !only_move {
            pointer.button(tick(10), button, ButtonState::Pressed);
            pointer.frame();
            conn.flush().expect("flush");
            sleep(Duration::from_millis(60));
            if slow {
                // A move while held damages the output, so the app draws the press before the release comes.
                sleep(Duration::from_millis(150));
                pointer.motion_absolute(tick(150), x + 1, y, w, h);
                pointer.frame();
                conn.flush().expect("flush");
                sleep(Duration::from_millis(150));
                pointer.motion_absolute(tick(150), x, y, w, h);
                pointer.frame();
                conn.flush().expect("flush");
                sleep(Duration::from_millis(60));
            }
            pointer.button(tick(60), button, ButtonState::Released);
            pointer.frame();
            conn.flush().expect("flush");
        }
        queue.roundtrip(&mut state).expect("roundtrip");
        sleep(Duration::from_millis(1500));
    }
    pointer.destroy();
    conn.flush().ok();
}
