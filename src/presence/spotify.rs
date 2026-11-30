//! src/bun/spotify.ts: what Spotify plays on this computer, for the "Listening to Spotify" activity, without Spotify's
//! servers or an account:
//! - Windows: the System Media Transport Controls (what the volume flyout shows), through spotify-smtc.ps1, a Windows
//!   PowerShell that runs while Spotify does, which the reader looks for every 10 s in Windows' process list;
//! - macOS: Spotify's AppleScript, every 5 s, only while `pgrep` finds Spotify's process;
//! - Linux: playerctl, over Spotify's MPRIS, every 5 s, when it's installed.
//!
//! Windows gives no track ID or cover, so the activity carries neither on any system: clients show Spotify's logo and
//! link a search for the song. It runs while Settings → Activity Privacy lets it (`duvet_share_spotify`).
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::clip;

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// When the song started playing and when it ends, in Unix milliseconds.
    pub start: f64,
    pub end: f64,
}

/// A start this close to the last one is the same playback read again; further off, the user sought.
const SEEK_TOLERANCE_MS: f64 = 3000.;
const POLL: Duration = Duration::from_secs(5);
/// Windows dates the position when Spotify last reported it, and gives year 1 when it has no date.
#[cfg_attr(not(windows), allow(dead_code))]
const YEAR_2000_MS: f64 = 946_684_800_000.;
/// SPOTIFY_CHECK_MS.
#[cfg_attr(not(windows), allow(dead_code))]
const CHECK_RUNNING: Duration = Duration::from_secs(10);

/// spotifyActivity: the activity for a track Spotify plays, or none (stopped, paused, an ad without artist).
pub fn activity(track: Option<&Track>) -> Option<Value> {
    let t = track?;
    if t.title.is_empty() || t.artist.is_empty() || !(t.end > t.start) {
        return None;
    }
    let mut a = json!({
        "type": 2, "name": "Spotify", "details": clip(&t.title), "state": clip(&t.artist),
        "timestamps": { "start": t.start.round() as i64, "end": t.end.round() as i64 },
    });
    if !t.album.is_empty() {
        a["assets"] = json!({ "large_text": clip(&t.album) });
    }
    Some(a)
}

/// sameSpotifyActivity: the same song, started within a few seconds of each other.
pub fn same(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            let n = |v: &Value, p: &str| v.pointer(p).and_then(Value::as_f64).unwrap_or(0.);
            a["details"] == b["details"]
                && a["state"] == b["state"]
                && a.pointer("/assets/large_text") == b.pointer("/assets/large_text")
                && (n(a, "/timestamps/start") - n(b, "/timestamps/start")).abs() < SEEK_TOLERANCE_MS
                && (n(a, "/timestamps/end") - n(b, "/timestamps/end")).abs() < SEEK_TOLERANCE_MS
        }
        _ => false,
    }
}

/// trackFromSmtc: a line spotify-smtc.ps1 printed. The song started at the date Windows gave the position, minus the
/// position.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn track_from_smtc(line: &str, now: f64) -> Option<Track> {
    let data: Value = serde_json::from_str(line.trim_start_matches('\u{feff}')).ok()?;
    if data.get("playing") != Some(&Value::Bool(true)) {
        return None;
    }
    let num = |k: &str| data.get(k).and_then(Value::as_f64).unwrap_or(0.);
    let s = |k: &str| data.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let updated = if num("updated") > YEAR_2000_MS { num("updated") } else { now };
    let start = updated - num("position");
    Some(Track { title: s("title"), artist: s("artist"), album: s("album"), start, end: start + num("duration") })
}

/// The AppleScript the macOS reader runs: it asks only while Spotify runs, as a `tell` would start it otherwise.
const APPLESCRIPT: &str = "if application \"Spotify\" is running then\n\ttell application \"Spotify\"\n\t\tif player state is playing then\n\t\t\tset t to current track\n\t\t\treturn (name of t) & tab & (artist of t) & tab & (album of t) & tab & ((player position * 1000) as integer) & tab & (duration of t)\n\t\tend if\n\tend tell\nend if\nreturn \"\"";

/// trackFromAppleScript: the title, artist and album, then the position and the length in milliseconds.
pub fn track_from_applescript(out: &str, now: f64) -> Option<Track> {
    let line = out.strip_suffix('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).unwrap_or(out);
    let parts: Vec<&str> = line.split('\t').collect();
    let [title, artist, album, position, duration] = parts.as_slice() else { return None };
    let start = now - position.parse::<f64>().unwrap_or(0.);
    Some(Track { title: title.to_string(), artist: artist.to_string(), album: album.to_string(), start, end: start + duration.parse::<f64>().unwrap_or(0.) })
}

const PLAYERCTL_FORMAT: &str = "{{status}}\t{{title}}\t{{artist}}\t{{album}}\t{{position}}\t{{mpris:length}}";

/// trackFromPlayerctl: the status, title, artist and album, then the position and the length in microseconds. Spotify's
/// MPRIS can report position 0 all along: a song that was already playing then keeps the start it had.
pub fn track_from_playerctl(out: &str, now: f64, last: Option<&Track>) -> Option<Track> {
    let line = out.strip_suffix('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).unwrap_or(out);
    let parts: Vec<&str> = line.split('\t').collect();
    let ["Playing", title, artist, album, position, length] = parts.as_slice() else { return None };
    let position_ms = position.parse::<f64>().unwrap_or(0.) / 1000.;
    let keep = position_ms == 0. && last.is_some_and(|l| l.title == *title && l.artist == *artist && l.album == *album);
    let start = if keep { last.map(|l| l.start).unwrap_or(now) } else { now - position_ms };
    Some(Track { title: title.to_string(), artist: artist.to_string(), album: album.to_string(), start, end: start + length.parse::<f64>().unwrap_or(0.) / 1000. })
}

/// readerRestartDelay: one that worked (it read, and ran 10 s at least) starts again soon; any other tries again less
/// and less often, up to every 5 minutes.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn reader_restart_delay(worked: bool, last: Duration) -> Duration {
    if worked {
        return Duration::from_secs(5);
    }
    (last * 2).clamp(Duration::from_secs(30), Duration::from_secs(300))
}

fn now_ms() -> f64 {
    crate::common::now_ms() as f64
}

/// What a command prints, or nothing when it fails (playerctl with no Spotify running, osascript not allowed); an
/// error when it can't run at all (missing).
fn output(cmd: &[&str]) -> std::io::Result<String> {
    let out = std::process::Command::new(cmd[0]).args(&cmd[1..]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output()?;
    Ok(if out.status.success() { String::from_utf8_lossy(&out.stdout).into_owned() } else { String::new() })
}

/// The reader running now, and its stop.
static READER: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

/// setSpotifyActivity: the reader started or stopped as the setting says; stopped, Spotify's activity goes.
pub fn follow_setting() {
    let on = crate::settings::app_media::share_spotify();
    let mut reader = READER.lock().unwrap_or_else(|e| e.into_inner());
    match (on, reader.is_some()) {
        (true, false) => {
            let stop = Arc::new(AtomicBool::new(false));
            *reader = Some(stop.clone());
            let _ = std::thread::Builder::new().name("spotify".into()).spawn(move || run(stop));
        }
        (false, true) => {
            if let Some(stop) = reader.take() {
                stop.store(true, Ordering::SeqCst);
            }
            super::set_spotify(None);
        }
        _ => {}
    }
}

/// The reader, until `stop`: each change of what plays goes to the activities.
fn run(stop: Arc<AtomicBool>) {
    let current: Mutex<Option<Value>> = Mutex::new(None);
    let report = |track: Option<&Track>| {
        let next = activity(track);
        let mut cur = current.lock().unwrap_or_else(|e| e.into_inner());
        if stop.load(Ordering::SeqCst) || same(cur.as_ref(), next.as_ref()) {
            return;
        }
        *cur = next.clone();
        super::set_spotify(next);
    };
    if cfg!(windows) {
        read_windows(&stop, &report);
        return;
    }
    let mut last: Option<Track> = None;
    while !stop.load(Ordering::SeqCst) {
        let read = if cfg!(target_os = "macos") {
            output(&["pgrep", "-x", "Spotify"]).and_then(|running| if running.trim().is_empty() { Ok(None) } else { output(&["osascript", "-e", APPLESCRIPT]).map(|o| track_from_applescript(&o, now_ms())) })
        } else {
            output(&["playerctl", "--player=spotify", "metadata", "--format", PLAYERCTL_FORMAT]).map(|o| track_from_playerctl(&o, now_ms(), last.as_ref()))
        };
        match read {
            Ok(track) => {
                last = track.clone();
                report(track.as_ref());
            }
            // playerctl or osascript missing: nothing to read until the setting is turned on again.
            Err(e) => {
                log::warn!("[Spotify] Can't read Spotify: {e}");
                report(None);
                return;
            }
        }
        sleep_unless(&stop, POLL);
    }
}

fn sleep_unless(stop: &AtomicBool, d: Duration) {
    let until = std::time::Instant::now() + d;
    while std::time::Instant::now() < until && !stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// readWhileRunning with readWindows: the PowerShell reader runs while Spotify.exe does, started again after it ends.
#[cfg(windows)]
fn read_windows(stop: &AtomicBool, report: &dyn Fn(Option<&Track>)) {
    use std::io::BufRead;
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let script: Vec<u16> = include_str!("spotify-smtc.ps1").encode_utf16().collect();
    let bytes: Vec<u8> = script.iter().flat_map(|u| u.to_le_bytes()).collect();
    use base64::Engine as _;
    let command = base64::engine::general_purpose::STANDARD.encode(bytes);
    let mut delay = Duration::ZERO;
    while !stop.load(Ordering::SeqCst) {
        if !process_running("spotify.exe") {
            report(None);
            sleep_unless(stop, CHECK_RUNNING);
            continue;
        }
        let started = std::time::Instant::now();
        let child = std::process::Command::new("powershell.exe")
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-EncodedCommand", &command])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                delay = reader_restart_delay(false, delay);
                log::warn!("[Spotify] The Windows reader can't run ({e}); trying again in {} s", delay.as_secs());
                sleep_unless(stop, delay);
                continue;
            }
        };
        let mut read = false;
        if let Some(out) = child.stdout.take() {
            let lines = std::io::BufReader::new(out).lines();
            // Lines come every 3 s; the check for Spotify and the stop are looked at between them.
            let mut last_check = std::time::Instant::now();
            for line in lines {
                let Ok(line) = line else { break };
                read = true;
                report(track_from_smtc(&line, now_ms()).as_ref());
                if stop.load(Ordering::SeqCst) || (last_check.elapsed() >= CHECK_RUNNING && { last_check = std::time::Instant::now(); !process_running("spotify.exe") }) {
                    break;
                }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        report(None);
        let worked = read && started.elapsed() >= Duration::from_secs(10);
        delay = reader_restart_delay(worked, delay);
        if !worked {
            log::warn!("[Spotify] The Windows reader can't run; trying again in {} s", delay.as_secs());
        }
        sleep_unless(stop, delay);
    }
}

#[cfg(not(windows))]
fn read_windows(_: &AtomicBool, _: &dyn Fn(Option<&Track>)) {}

/// processRunning: whether a program whose executable has this name (in any case) runs, from Windows' process list
/// (Toolhelp32), starting nothing. A look that fails counts as running.
#[cfg(windows)]
fn process_running(exe: &str) -> bool {
    use std::ffi::c_void;
    #[repr(C)]
    struct ProcessEntry32W {
        size: u32,
        usage: u32,
        process_id: u32,
        default_heap_id: usize,
        module_id: u32,
        threads: u32,
        parent_process_id: u32,
        pri_class_base: i32,
        flags: u32,
        exe_file: [u16; 260],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> *mut c_void;
        fn Process32FirstW(snapshot: *mut c_void, entry: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snapshot: *mut c_void, entry: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    const TH32CS_SNAPPROCESS: u32 = 0x2;
    // SAFETY: the snapshot is walked with an entry whose size is set, and closed once.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot.is_null() || snapshot as isize == -1 {
            return true;
        }
        let mut entry: ProcessEntry32W = std::mem::zeroed();
        entry.size = std::mem::size_of::<ProcessEntry32W>() as u32;
        let mut found = false;
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            let end = entry.exe_file.iter().position(|c| *c == 0).unwrap_or(entry.exe_file.len());
            if String::from_utf16_lossy(&entry.exe_file[..end]).eq_ignore_ascii_case(exe) {
                found = true;
                break;
            }
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_reads_as_the_activity() {
        let t = Track { title: "Song".into(), artist: "Artist".into(), album: "Album".into(), start: 1000.4, end: 181000.6 };
        let a = activity(Some(&t)).unwrap();
        assert_eq!(a, json!({ "type": 2, "name": "Spotify", "details": "Song", "state": "Artist", "timestamps": { "start": 1000, "end": 181001 }, "assets": { "large_text": "Album" } }));
        assert!(activity(Some(&Track { artist: String::new(), ..t.clone() })).is_none());
        assert!(activity(Some(&Track { end: 0., ..t.clone() })).is_none());
        let moved = activity(Some(&Track { start: 2500., end: 182500., ..t.clone() }));
        assert!(same(Some(&a), moved.as_ref()));
        let sought = activity(Some(&Track { start: 9000., end: 189000., ..t }));
        assert!(!same(Some(&a), sought.as_ref()));
        assert!(same(None, None) && !same(Some(&a), None));
    }

    #[test]
    fn each_systems_output_reads() {
        let smtc = r#"{"playing":true,"title":"S","artist":"A","album":"B","position":30000,"duration":200000,"updated":1700000000000}"#;
        let t = track_from_smtc(smtc, 1.).unwrap();
        assert_eq!((t.start, t.end), (1_699_999_970_000., 1_700_000_170_000.));
        // Year 1: now.
        let t = track_from_smtc(r#"{"playing":true,"title":"S","artist":"A","position":1000,"duration":5000,"updated":-62135596800000}"#, 10_000.).unwrap();
        assert_eq!(t.start, 9000.);
        assert!(track_from_smtc(r#"{"playing":false}"#, 0.).is_none());
        let t = track_from_applescript("S\tA\tB\t30000\t200000\n", 100_000.).unwrap();
        assert_eq!((t.start, t.end), (70_000., 270_000.));
        assert!(track_from_applescript("", 0.).is_none());
        let t = track_from_playerctl("Playing\tS\tA\tB\t30000000\t200000000\n", 100_000., None).unwrap();
        assert_eq!((t.start, t.end), (70_000., 270_000.));
        // A position of 0 for the song already playing keeps its start.
        let again = track_from_playerctl("Playing\tS\tA\tB\t0\t200000000\n", 150_000., Some(&t)).unwrap();
        assert_eq!(again.start, 70_000.);
        assert!(track_from_playerctl("Paused\tS\tA\tB\t0\t1\n", 0., None).is_none());
        assert_eq!(reader_restart_delay(true, Duration::from_secs(300)), Duration::from_secs(5));
        assert_eq!(reader_restart_delay(false, Duration::ZERO), Duration::from_secs(30));
        assert_eq!(reader_restart_delay(false, Duration::from_secs(200)), Duration::from_secs(300));
    }
}
