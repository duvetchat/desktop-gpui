//! Clicks in a wlroots compositor (tools/shot.sh's headless sway, whose seat has no pointer) through the
//! wlr-virtual-pointer protocol: `vpointer <width> <height> x,y [x,y …]`, each a left click at that point of the
//! output, a second and a half apart. `wait:ms` waits; `move:x,y` only moves.
use std::{thread::sleep, time::Duration};

use wayland_client::{
    Connection, Dispatch, QueueHandle,
    protocol::{wl_pointer::ButtonState, wl_registry, wl_seat::WlSeat},
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

const BTN_LEFT: u32 = 0x110;

#[derive(Default)]
struct State {
    seat: Option<WlSeat>,
    manager: Option<ZwlrVirtualPointerManagerV1>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(state: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_seat" => state.seat = Some(registry.bind(name, version.min(7), qh, ())),
                "zwlr_virtual_pointer_manager_v1" => state.manager = Some(registry.bind(name, version.min(2), qh, ())),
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
ignore_events!(WlSeat, ZwlrVirtualPointerManagerV1, ZwlrVirtualPointerV1);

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
    let mut time = 0u32;
    let mut tick = |ms: u32| {
        time += ms;
        time
    };
    for step in &args[2..] {
        if let Some(ms) = step.strip_prefix("wait:") {
            sleep(Duration::from_millis(ms.parse().unwrap_or(0)));
            continue;
        }
        let (only_move, at) = match step.strip_prefix("move:") {
            Some(at) => (true, at),
            None => (false, step.as_str()),
        };
        let Some((x, y)) = at.split_once(',').and_then(|(x, y)| Some((x.parse::<u32>().ok()?, y.parse::<u32>().ok()?))) else {
            eprintln!("vpointer: skipping {step}");
            continue;
        };
        pointer.motion_absolute(tick(10), x, y, w, h);
        pointer.frame();
        conn.flush().expect("flush");
        sleep(Duration::from_millis(120));
        if !only_move {
            pointer.button(tick(10), BTN_LEFT, ButtonState::Pressed);
            pointer.frame();
            conn.flush().expect("flush");
            sleep(Duration::from_millis(60));
            pointer.button(tick(60), BTN_LEFT, ButtonState::Released);
            pointer.frame();
            conn.flush().expect("flush");
        }
        queue.roundtrip(&mut state).expect("roundtrip");
        sleep(Duration::from_millis(1500));
    }
    pointer.destroy();
    conn.flush().ok();
}
