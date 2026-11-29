//! The API client (lib/api/api.ts): requests to the host `common.rs` picks, with the session's token, a 20 s limit
//! without an answer (requestLimits.answerMs), and the API's `{error}` as the failure's text.
pub mod auth;
pub mod friends;
pub mod lists;

use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::common::host_url;
use crate::storage::Storage;

/// requestLimits (api.ts): a request's answer, and the slower routes' (an email sent, a bucket checked).
pub const ANSWER_MS: u64 = 20_000;
pub const SLOW_ANSWER_MS: u64 = 60_000;

#[derive(Debug, Clone)]
pub struct ApiError {
    /// 0 when no answer came (a network error, a time limit).
    pub status: u16,
    /// The API's `error`, when it sent one.
    pub said: Option<String>,
    pub detail: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.said {
            Some(s) => write!(f, "{s}"),
            None => write!(f, "{}", self.detail),
        }
    }
}

impl std::error::Error for ApiError {}

/// getApiError (api.ts): the API's words, in the app's (error_wording), or the caller's fallback.
pub fn api_error(err: &anyhow::Error, fallback: &str) -> String {
    match err.downcast_ref::<ApiError>().and_then(|e| e.said.clone()) {
        Some(said) if !said.is_empty() => crate::api::wording::in_app_words(&said, fallback),
        _ => fallback.to_string(),
    }
}

pub mod wording {
    /// error-wording.ts's last rule: a text the app doesn't know keeps its words, with a capital first letter;
    /// "internal server error" gives way to what the app was doing.
    pub fn in_app_words(said: &str, fallback: &str) -> String {
        if said.eq_ignore_ascii_case("internal server error") {
            return fallback.to_string();
        }
        let mut c = said.chars();
        match c.next() {
            Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
            None => fallback.to_string(),
        }
    }
}

fn agent(ms: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_millis(ms))
        .timeout_read(Duration::from_millis(ms))
        .build()
}

fn with_session(mut req: ureq::Request) -> ureq::Request {
    let store = Storage::shared();
    req = req.set("X-Duvet-Client", &crate::common::duvet_client());
    if let Some(token) = store.get("duvet_session_token") {
        req = req.set("Authorization", &format!("Bearer {token}"));
    }
    if let Some(session) = store.get("duvet_refresh_token") {
        req = req.set("X-Session-Token", &session);
    }
    req.set("Accept", "application/json")
}

fn read(result: Result<ureq::Response, ureq::Error>) -> anyhow::Result<Value> {
    match result {
        Ok(res) => {
            let text = res.into_string()?;
            if text.trim().is_empty() {
                return Ok(Value::Null);
            }
            Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
        }
        Err(ureq::Error::Status(status, res)) => {
            let text = res.into_string().unwrap_or_default();
            let said = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string));
            Err(ApiError { status, said, detail: format!("Request failed with status code {status}") }.into())
        }
        Err(err) => Err(ApiError { status: 0, said: None, detail: err.to_string() }.into()),
    }
}

/// A request to the API, blocking: callers run it on the background executor. A 401 for the tokens it went with
/// is asked again once with renewed ones (or with those a renewal already brought), as coreFetch does.
pub fn request(method: &str, path: &str, body: Option<&Value>, ms: u64) -> anyhow::Result<Value> {
    let url = format!("{}{}", host_url(), path);
    let send = || {
        let req = with_session(agent(ms).request(method, &url));
        match body {
            Some(b) => req.send_json(b.clone()),
            None => req.call(),
        }
    };
    let sent_with = Storage::shared().get("duvet_session_token");
    match send() {
        Err(ureq::Error::Status(401, _)) if sent_with.is_some() && path != "/api/auth/login" && !path.starts_with("/api/auth/refresh") => {
            let current = Storage::shared().get("duvet_session_token");
            if current.is_none() || current == sent_with {
                crate::session::refresh_session().map_err(|e| anyhow::anyhow!(e.to_string()))?;
            }
            read(send())
        }
        other => read(other),
    }
}

pub fn get<T: DeserializeOwned>(path: &str) -> anyhow::Result<T> {
    Ok(serde_json::from_value(request("GET", path, None, ANSWER_MS)?)?)
}

pub fn post(path: &str, body: Option<&Value>) -> anyhow::Result<Value> {
    request("POST", path, body, ANSWER_MS)
}
