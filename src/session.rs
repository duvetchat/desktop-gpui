//! The session's tokens and their renewal (lib/session.ts, and refreshSession / keepSessionFresh in lib/api/api.ts).
//! Tokens last 24 h; the app renews them once they're an hour old as it starts or comes back, and past 23 h on its
//! 10-minute tick. A renewal is single-flight; one that fails with a network error goes once more 3 s later, inside the
//! API's 30 s rotation grace. A renewal the API refuses (401, 403) ends the session.
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

use serde_json::Value;

use crate::common::{host_url, now_ms};
use crate::storage::Storage;

pub const RENEW_ON_RETURN_MS: u128 = 60 * 60 * 1000;
pub const RENEW_ON_TICK_MS: u128 = 23 * 60 * 60 * 1000;
pub const LOST_RENEWAL_RETRY: Duration = Duration::from_millis(3000);
pub const REFRESHED_AT_KEY: &str = "duvet_session_refreshed_at";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Start,
    Visible,
    Tick,
}

pub fn renewal_due(check: Check, refreshed_at: u128, now: u128) -> bool {
    now.saturating_sub(refreshed_at) >= if check == Check::Tick { RENEW_ON_TICK_MS } else { RENEW_ON_RETURN_MS }
}

/// The tokens are in their last hour, which the gateway would refuse: renew before connecting.
pub fn renewal_first(refreshed_at: u128, now: u128) -> bool {
    now.saturating_sub(refreshed_at) >= RENEW_ON_TICK_MS
}

pub fn refreshed_at() -> u128 {
    Storage::shared().get(REFRESHED_AT_KEY).and_then(|v| v.parse().ok()).unwrap_or(0)
}

pub fn token() -> Option<String> {
    Storage::shared().get("duvet_session_token")
}

#[derive(Debug, Clone)]
pub enum RefreshError {
    /// The API refused it: the session is over.
    Refused(u16),
    /// Another status, or no answer.
    Failed(String),
}

impl std::fmt::Display for RefreshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RefreshError::Refused(s) => write!(f, "{}", crate::i18n::tv("error_session_refresh_failed", &[("status", s.to_string().into())])),
            RefreshError::Failed(e) => write!(f, "{e}"),
        }
    }
}

struct Flight {
    running: bool,
    last: Option<Result<String, RefreshError>>,
}

fn flight() -> &'static (Mutex<Flight>, Condvar) {
    static F: OnceLock<(Mutex<Flight>, Condvar)> = OnceLock::new();
    F.get_or_init(|| (Mutex::new(Flight { running: false, last: None }), Condvar::new()))
}

/// What happens when the session ends: set once by the app, which goes to sign in.
pub fn on_signed_out(f: impl Fn() + Send + Sync + 'static) {
    let _ = signed_out_hook().set(Box::new(f));
}

fn signed_out_hook() -> &'static OnceLock<Box<dyn Fn() + Send + Sync>> {
    static H: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
    &H
}

pub fn sign_out_locally() {
    let store = Storage::shared();
    store.remove("duvet_session_token");
    // onSignOut(stopEngine): the core closes, and its database stays (decision 13).
    crate::e2e::app::stop();
    // The pictures' bytes kept for this account, in memory and on disk, go.
    crate::ui::picture::forget_fetched();
    if let Some(h) = signed_out_hook().get() {
        h();
    }
}

fn request_refresh() -> Result<String, RefreshError> {
    let store = Storage::shared();
    let agent = ureq::AgentBuilder::new().timeout_read(Duration::from_millis(crate::api::ANSWER_MS)).build();
    let renew = || -> Result<Value, RefreshError> {
        let mut attempt = 0;
        loop {
            let mut req = agent.post(&format!("{}/api/auth/refresh", host_url())).set("X-Duvet-Client", &crate::common::duvet_client());
            if let Some(s) = store.get("duvet_refresh_token") {
                req = req.set("X-Session-Token", &s);
            }
            match req.call() {
                Ok(res) => return res.into_json::<Value>().map_err(|e| RefreshError::Failed(e.to_string())),
                // A 429 is asked again after the wait it gives, three times at most.
                Err(ureq::Error::Status(429, res)) if attempt < 3 => {
                    attempt += 1;
                    let wait = res
                        .header("Retry-After")
                        .or(res.header("X-RateLimit-Reset-After"))
                        .and_then(|v| v.parse::<f64>().ok())
                        .unwrap_or(1.0)
                        .ceil()
                        .min(20.0);
                    std::thread::sleep(Duration::from_secs_f64(wait));
                }
                Err(ureq::Error::Status(code, _)) => return Err(RefreshError::Refused(code)),
                Err(e) => return Err(RefreshError::Failed(e.to_string())),
            }
        }
    };
    // renewOnceMore: a renewal with no answer may have rotated: once more, with the same session token.
    let data = match renew() {
        Err(RefreshError::Failed(_)) => {
            std::thread::sleep(LOST_RENEWAL_RETRY);
            renew()
        }
        other => other,
    };
    match data {
        Ok(d) => {
            let Some(new_token) = d.get("token").and_then(Value::as_str).map(str::to_string) else {
                return Err(RefreshError::Failed("no token".into()));
            };
            store.set("duvet_session_token", &new_token);
            if let Some(s) = d.get("session_token").and_then(Value::as_str) {
                store.set("duvet_refresh_token", s);
            }
            store.set(REFRESHED_AT_KEY, &now_ms().to_string());
            Ok(new_token)
        }
        Err(RefreshError::Refused(code)) if code == 401 || code == 403 => {
            sign_out_locally();
            Err(RefreshError::Refused(code))
        }
        Err(e) => Err(e),
    }
}

/// refreshSession: one renewal at a time; a caller that comes while one runs gets its outcome. Blocking.
pub fn refresh_session() -> Result<String, RefreshError> {
    let (lock, cv) = flight();
    let mut f = lock.lock().unwrap_or_else(|p| p.into_inner());
    if f.running {
        while f.running {
            f = cv.wait(f).unwrap_or_else(|p| p.into_inner());
        }
        return f.last.clone().unwrap_or(Err(RefreshError::Failed("no renewal".into())));
    }
    f.running = true;
    drop(f);
    let outcome = request_refresh();
    let mut f = lock.lock().unwrap_or_else(|p| p.into_inner());
    f.running = false;
    f.last = Some(outcome.clone());
    cv.notify_all();
    outcome
}

/// keepSessionFresh's check: renews when it's due for `check`. Blocking.
pub fn check(check: Check) {
    if Storage::shared().get("duvet_refresh_token").is_none() {
        return;
    }
    if renewal_due(check, refreshed_at(), now_ms()) {
        if let Err(err) = refresh_session() {
            log::error!("[API] Session refresh ahead of expiry failed: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due() {
        let h = 60 * 60 * 1000;
        assert!(!renewal_due(Check::Start, 0, h - 1));
        assert!(renewal_due(Check::Visible, 0, h));
        assert!(!renewal_due(Check::Tick, 0, 22 * h));
        assert!(renewal_due(Check::Tick, 0, 23 * h));
        assert!(renewal_first(0, 23 * h));
    }
}
