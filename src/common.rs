//! lib/common/common.ts: the API's and the gateway's addresses, by target (`DUVET_TARGET`, as the source's
//! VITE_DOMAIN_TARGET_ENV: duvet, local, n128, andremor), and `DUVET_API_URL`/`DUVET_WS_URL` over both.
pub const DUVET_DOMAIN: &str = "https://duvet.chat";

fn target() -> String {
    std::env::var("DUVET_TARGET").unwrap_or_else(|_| "duvet".into())
}

pub fn host_url() -> String {
    if let Ok(url) = std::env::var("DUVET_API_URL") {
        if !url.is_empty() {
            return url;
        }
    }
    match target().as_str() {
        "n128" => "https://duvet-api.n128.xyz".into(),
        "local" => "http://localhost:9876".into(),
        "andremor" => "https://duvet-api.andremor.eu.org".into(),
        _ => "https://api.duvet.chat".into(),
    }
}

pub fn ws_host_url() -> String {
    if let Ok(url) = std::env::var("DUVET_WS_URL") {
        if !url.is_empty() {
            return url;
        }
    }
    match target().as_str() {
        "n128" => "wss://duvet-gateway.n128.xyz".into(),
        "local" => "ws://localhost:8765".into(),
        "andremor" => "wss://duvet-ws.andremor.eu.org".into(),
        _ => "wss://ws.duvet.chat".into(),
    }
}

/// An avatar's URL: only an attachment's ID makes one.
pub fn avatar_url(avatar: Option<&str>) -> Option<String> {
    avatar.filter(|a| is_uuid(a)).map(|a| format!("{}/attachments/{a}", host_url()))
}

pub fn is_uuid(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => *c == b'-',
            _ => c.is_ascii_hexdigit(),
        })
}

pub fn now_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

/// The app's version, the source's root package.json at the pinned commit.
pub const APP_VERSION: &str = "1.2.26";

/// duvetClient (lib/e2e/client.ts): `<platform>/<version>`, the desktop app by its system.
pub fn duvet_client() -> String {
    // A debug build may say it's another client (`DUVET_CLIENT`), to run end-to-end encryption where its platform has
    // none yet: the API's word on encryption goes by it.
    if cfg!(debug_assertions) {
        if let Ok(c) = std::env::var("DUVET_CLIENT") {
            return c;
        }
    }
    let platform = if cfg!(target_os = "windows") {
        "desktop-windows"
    } else if cfg!(target_os = "macos") {
        "desktop-macos"
    } else {
        "desktop-linux"
    };
    format!("{platform}/{APP_VERSION}")
}

/// clientPlatform (identify's `platform`): the packaged app is `desktop`.
pub fn client_platform() -> &'static str {
    "desktop"
}
