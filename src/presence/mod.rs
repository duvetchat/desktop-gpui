//! The user's own activities, as the source's Bun process gathers them and its connection sends them (src/bun/index.ts,
//! activities.ts; lib/api/ws/connection.ts): what the apps that speak to Duvet's IPC socket set (`ipc`), each fitted
//! to the gateway's limits, its images by URL made small inline ones (`images`). They go out as ACTIVITY_UPDATE once a
//! second at most on a change (the last change never lost), again every 45 s while there are any (the gateway keeps
//! them 2 minutes), and on each new session.
pub mod discord;
pub mod images;
pub mod ipc;
pub mod spotify;

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::App;
use serde_json::{Map, Value, json};

/// MAX_ACTIVITIES: the gateway keeps five; a list past it is ignored whole.
pub const MAX_ACTIVITIES: usize = 5;
const MAX_TEXT: usize = 128;
/// The most bytes an activity's image takes: the gateway keeps only data URIs this long at most.
pub const MAX_IMAGE_BYTES: usize = 8 << 10;
/// ACTIVITY_UPDATE_MS: how often the activities go out at most.
const UPDATE_EVERY: Duration = Duration::from_secs(1);
/// ACTIVITY_RESEND_MS.
const RESEND_EVERY: Duration = Duration::from_secs(45);

/// clip: a text cut to the gateway's 128 characters (code points), ending in an ellipsis when cut.
pub fn clip(value: &str) -> String {
    if value.chars().count() <= MAX_TEXT {
        return value.to_string();
    }
    let mut out: String = value.chars().take(MAX_TEXT - 1).collect();
    out.push('…');
    out
}

/// fitActivity: an IPC app's activity as the gateway takes it, or none when it has no name. Texts are clipped, an image
/// too big is left out, a type other than listening shows as playing, and a field of the wrong type is dropped. An
/// image by URL is still a URL here: `images` makes it inline, or leaves it out.
pub fn fit_activity(data: Option<&Value>) -> Option<Value> {
    let data = data?.as_object()?;
    let name = data.get("name")?.as_str().filter(|n| !n.is_empty())?;
    let text = |v: Option<&Value>| v.and_then(Value::as_str).map(clip);
    let image = |v: Option<&Value>| v.and_then(Value::as_str).filter(|s| s.len() <= MAX_IMAGE_BYTES).map(str::to_string);
    // Unix milliseconds the gateway reads as an integer.
    let time = |v: Option<&Value>| v.and_then(Value::as_f64).map(f64::round).filter(|t| t.abs() <= 9_007_199_254_740_991.).map(|t| t as i64);
    let mut out = Map::new();
    if data.get("type").and_then(Value::as_f64) == Some(2.) {
        out.insert("type".into(), json!(2));
    }
    out.insert("name".into(), json!(clip(name)));
    for (k, v) in [("details", text(data.get("details"))), ("state", text(data.get("state")))] {
        if let Some(v) = v {
            out.insert(k.into(), json!(v));
        }
    }
    if let Some(ts) = data.get("timestamps").and_then(Value::as_object) {
        let mut t = Map::new();
        if let Some(v) = time(ts.get("start")) {
            t.insert("start".into(), json!(v));
        }
        if let Some(v) = time(ts.get("end")) {
            t.insert("end".into(), json!(v));
        }
        out.insert("timestamps".into(), Value::Object(t));
    }
    if let Some(a) = data.get("assets").and_then(Value::as_object) {
        let mut assets = Map::new();
        for (k, v) in [("large_image", image(a.get("large_image"))), ("large_text", text(a.get("large_text"))), ("small_image", image(a.get("small_image"))), ("small_text", text(a.get("small_text")))] {
            if let Some(v) = v {
                assets.insert(k.into(), json!(v));
            }
        }
        out.insert("assets".into(), Value::Object(assets));
    }
    Some(Value::Object(out))
}

/// What goes to the gateway now: the IPC apps' activities, in the order each client's first came, then Spotify's
/// (its place kept among the five).
struct Shared {
    clients: Vec<(u64, Value)>,
    spotify: Option<Value>,
    /// A change not yet sent.
    dirty: bool,
}

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    static S: OnceLock<Mutex<Shared>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Shared { clients: vec![], spotify: None, dirty: false })).lock().unwrap_or_else(|e| e.into_inner())
}

/// A client's activity shown (or replaced), with its images as they're known now.
pub(crate) fn show(client: u64, activity: Value) {
    let mut s = shared();
    match s.clients.iter_mut().find(|(c, _)| *c == client) {
        Some(slot) => slot.1 = activity,
        None => s.clients.push((client, activity)),
    }
    s.dirty = true;
}

/// A client's activity gone: it cleared it, or left.
pub(crate) fn clear(client: u64) {
    let mut s = shared();
    s.clients.retain(|(c, _)| *c != client);
    s.dirty = true;
}

/// Spotify's activity, or none.
pub(crate) fn set_spotify(activity: Option<Value>) {
    let mut s = shared();
    if s.spotify != activity {
        s.spotify = activity;
        s.dirty = true;
    }
}

/// broadcastAggregatedActivities' list: the IPC apps' first, Spotify's last, five at most; none as null.
fn all() -> Value {
    let s = shared();
    let spotify: Vec<Value> = s.spotify.iter().cloned().collect();
    let mut list: Vec<Value> = s.clients.iter().map(|(_, a)| a.clone()).take(MAX_ACTIVITIES - spotify.len()).collect();
    list.extend(spotify);
    if list.is_empty() { Value::Null } else { Value::Array(list) }
}

/// The IPC server, and the loop that sends: a change once a second at most, the list again every 45 s while it has
/// any (or after one that found no connection), and on each READY.
pub fn init(cx: &mut App) {
    ipc::start();
    let store = crate::store::store(cx);
    cx.subscribe(&store, |_, ev: &crate::store::StoreEvent, cx| {
        if matches!(ev, crate::store::StoreEvent::Gateway(k) if k == "READY") {
            send(cx, false);
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        let mut last_resend = Instant::now();
        loop {
            cx.background_executor().timer(UPDATE_EVERY).await;
            // Spotify's reader runs while Settings → Activity Privacy lets it.
            spotify::follow_setting();
            // So is the games' pipe (Discord's).
            discord::follow_setting();
            let changed = std::mem::take(&mut shared().dirty);
            let resend = last_resend.elapsed() >= RESEND_EVERY;
            if resend {
                last_resend = Instant::now();
            }
            if (changed || resend) && cx.update(|cx| send(cx, changed)).is_err() {
                return;
            }
        }
    })
    .detach();
}

/// Whether the last list couldn't go (no connection): an empty one isn't resent otherwise.
static UNSENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The last list there was, for "an empty list after an empty list isn't news".
static LAST: Mutex<Value> = Mutex::new(Value::Null);

/// Whether a list goes: on a change (`news`), unless it's empty after empty; else (the 45 s resend, a READY) while it
/// has any, or the last couldn't go.
fn due(news: bool, list: &Value, last: &Value, unsent: bool) -> bool {
    if news { !(list.is_null() && last.is_null()) } else { !list.is_null() || unsent }
}

/// sendActivities.
fn send(cx: &mut App, news: bool) {
    let list = all();
    let go = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let go = due(news, &list, &last, UNSENT.load(std::sync::atomic::Ordering::SeqCst));
        *last = list.clone();
        go
    };
    if !go {
        return;
    }
    let store = crate::store::store(cx);
    let connected = store.read(cx).connected();
    UNSENT.store(!connected, std::sync::atomic::Ordering::SeqCst);
    store.read(cx).send("ACTIVITY_UPDATE", json!({ "activities": list }));
}

/// The tests that touch the process's one list take turns.
#[cfg(test)]
pub(crate) static TEST_LIST: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_activity_is_fitted_to_the_gateways_limits() {
        assert_eq!(fit_activity(Some(&json!({ "details": "x" }))), None);
        assert_eq!(fit_activity(Some(&json!({ "name": "" }))), None);
        assert_eq!(fit_activity(Some(&json!("Code"))), None);
        let long = "é".repeat(200);
        let big = format!("data:image/png;base64,{}", "A".repeat(9000));
        let a = fit_activity(Some(&json!({
            "type": 3, "name": "Code", "details": long, "state": 7,
            "timestamps": { "start": 1700000000123.6, "end": "soon" },
            "assets": { "large_image": big, "small_image": "https://img.example/a.png", "small_text": "TS" }
        })))
        .unwrap();
        assert!(a.get("type").is_none());
        assert_eq!(a["details"].as_str().unwrap().chars().count(), 128);
        assert!(a["details"].as_str().unwrap().ends_with('…'));
        assert!(a.get("state").is_none());
        assert_eq!(a["timestamps"], json!({ "start": 1700000000124i64 }));
        assert_eq!(a["assets"], json!({ "small_image": "https://img.example/a.png", "small_text": "TS" }));
        assert_eq!(fit_activity(Some(&json!({ "type": 2, "name": "Music" }))).unwrap()["type"], json!(2));
    }

    #[test]
    fn spotify_keeps_its_place_among_the_five() {
        let _turn = TEST_LIST.lock().unwrap_or_else(|e| e.into_inner());
        for c in 0..7u64 {
            show(1000 + c, json!({ "name": format!("App {c}") }));
        }
        set_spotify(Some(json!({ "type": 2, "name": "Spotify" })));
        let list = all();
        let names: Vec<&str> = list.as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["App 0", "App 1", "App 2", "App 3", "Spotify"]);
        for c in 0..7u64 {
            clear(1000 + c);
        }
        set_spotify(None);
        assert!(all().is_null());
    }

    #[test]
    fn a_list_goes_on_news_and_again_while_it_has_any() {
        let some = json!([{ "name": "Code" }]);
        assert!(due(true, &some, &Value::Null, false));
        assert!(due(true, &Value::Null, &some, false));
        assert!(!due(true, &Value::Null, &Value::Null, false));
        assert!(due(false, &some, &some, false));
        assert!(!due(false, &Value::Null, &Value::Null, false));
        assert!(due(false, &Value::Null, &Value::Null, true));
    }
}
