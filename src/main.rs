//! Duvet's desktop client in GPUI: a port of duvetchat/desktop-electrobun (see PLAN.md for the pinned commit).
// A release build is a windowed program, which Windows opens no console beside (#347); a debug build keeps its console.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod account_deletion;
mod accounts;
mod activity;
mod api;
mod app;
mod audio;
mod assets;
mod auth;
mod auth_form;
mod camera;
mod capture;
mod chat;
mod common;
mod duvet_code;
mod e2e;
mod fonts;
mod gateway;
mod model;
mod permissions;
mod presence;
mod session;
mod settings;
mod sounds;
mod shell;
mod space_settings;
mod store;
mod http;
mod i18n;
mod i18n_units;
mod licenses;
mod local_time;
mod media;
mod memory;
mod motion;
mod storage;
mod theme;
mod toasts;
mod ui;
mod updates;
mod voice;
mod window_place;

use gpui::{App, AppContext, Application, WindowOptions, px, size};

use theme::{Mode, Theme};

/// The `duvet://open` links of toasts clicked, waiting for the app's view to open them.
pub static OPEN_LINKS: std::sync::Mutex<Vec<toasts::Link>> = std::sync::Mutex::new(Vec::new());

fn main() {
    memory::tune();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    // A toast's click starts the app with its link: a Duvet running already takes it, and this start ends. Else this one
    // opens it once it's up, and listens for the links of later starts.
    let link = std::env::args().skip(1).find(|a| toasts::parse_open_url(a).is_some());
    if let Some(l) = link.as_deref().and_then(toasts::parse_open_url) {
        OPEN_LINKS.lock().unwrap_or_else(|e| e.into_inner()).push(l);
    }
    let (link_tx, link_rx) = smol::channel::unbounded::<()>();
    // A version an update opened waits for the one it replaces to end.
    updates::wait_for_previous();
    if !toasts::start(link.as_deref(), move |l| {
        OPEN_LINKS.lock().unwrap_or_else(|e| e.into_inner()).push(l);
        let _ = link_tx.try_send(());
    }) {
        return;
    }
    Application::new().with_assets(assets::Assets).with_http_client(http::UreqClient::new()).run(|cx: &mut App| {
        fonts::load(cx);
        motion::init(cx);
        // Dark until the window says what the system's appearance is (theme::apply, as it opens).
        cx.set_global(Theme::new(Mode::Dark));
        app::init(cx);
        store::init(cx);
        chat::highlight::init(cx);
        chat::voice_notes::init(cx);
        chat::default_stickers::init(cx);
        media::player::init(cx);
        presence::init(cx);
        voice::init(cx);
        e2e::app::init(cx);
        updates::start(cx);
        // A link handed over by a later start: the window comes forward and its view opens it.
        cx.spawn(async move |cx| {
            while link_rx.recv().await.is_ok() {
                let _ = cx.update(|cx| {
                    cx.activate(true);
                    for w in cx.windows() {
                        let _ = w.update(cx, |_, window, _| window.activate_window());
                        break;
                    }
                    cx.refresh_windows();
                });
            }
        })
        .detach();
        // The window's place (desktop#421): where it was left, as it was, on the displays there are; the first time,
        // 70% × 75% of the display, between 1100×700 and 1440×920, centred.
        // Its frame is in the displays' global coordinates, so no display is named: macOS adds a named display's origin
        // to the frame again.
        let opening = window_place::opening_of(window_place::kept(), &window_place::displays(cx));
        window_place::opened(&opening);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(opening.window_bounds()),
                window_min_size: Some(size(px(opening.minimum.0), px(opening.minimum.1))),
                app_id: Some("com.duvet.desktop".into()),
                ..Default::default()
            },
            |window, cx| {
                // The name the system shows the window by, as the source titles it (#349). Through the window, which
                // every system takes: GPUI gives the titlebar options' title to Windows and X11 alone.
                window.set_window_title("Duvet");
                theme::apply(window, cx);
                window
                    .observe_window_appearance(|window, cx| {
                        theme::apply(window, cx);
                        window.refresh();
                    })
                    .detach();
                cx.new(|cx| app::Router::new(window, cx))
            },
        );
        if let Err(err) = opened {
            eprintln!("window: {err:#}");
            cx.quit();
        }
        cx.activate(true);
    });
}
