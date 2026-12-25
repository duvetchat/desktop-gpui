//! The API client (lib/api/api.ts): requests to the host `common.rs` picks, with the session's token, a 20 s limit
//! without an answer (requestLimits.answerMs), and the API's `{error}` as the failure's text.
pub mod auth;
pub mod friends;
pub mod lists;

use std::sync::atomic::{AtomicBool, Ordering};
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
    /// The whole JSON answer, for the fields beside `error` (a 409's `files`, a 413's `missing_bytes`).
    pub body: Option<Value>,
    /// What a refusal's Retry-After asks to wait, in milliseconds (its seconds).
    pub retry_after_ms: Option<u64>,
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

pub mod wording;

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
            let retry_after_ms = res.header("Retry-After").and_then(|v| v.trim().parse::<f64>().ok()).filter(|s| s.is_finite() && *s >= 0.).map(|s| (s * 1000.) as u64);
            let text = res.into_string().unwrap_or_default();
            let body = serde_json::from_str::<Value>(&text).ok();
            let said = body.as_ref().and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string));
            Err(ApiError { status, said, detail: format!("Request failed with status code {status}"), body, retry_after_ms }.into())
        }
        Err(err) => Err(ApiError { status: 0, said: None, detail: err.to_string(), body: None, retry_after_ms: None }.into()),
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

/// A request with a raw body (a history package's part, a backup's day), blocking, with the session and the 401
/// renewal `request` has.
pub fn request_bytes(method: &str, path: &str, bytes: &[u8], ms: u64) -> anyhow::Result<Value> {
    let url = format!("{}{}", host_url(), path);
    let send = || with_session(agent(ms).request(method, &url)).set("Content-Type", "application/octet-stream").send_bytes(bytes);
    let sent_with = Storage::shared().get("duvet_session_token");
    match send() {
        Err(ureq::Error::Status(401, _)) if sent_with.is_some() => {
            let current = Storage::shared().get("duvet_session_token");
            if current.is_none() || current == sent_with {
                crate::session::refresh_session().map_err(|e| anyhow::anyhow!(e.to_string()))?;
            }
            read(send())
        }
        other => read(other),
    }
}

/// A GET with another session's access token than the one in use (logInForAccount's look at who it is).
pub fn get_as(path: &str, token: &str) -> anyhow::Result<Value> {
    let url = format!("{}{}", host_url(), path);
    read(agent(ANSWER_MS).get(&url).set("Authorization", &format!("Bearer {token}")).set("X-Duvet-Client", &crate::common::duvet_client()).set("Accept", "application/json").call())
}

/// A POST with a session's tokens that storage no longer holds (a sign-out's).
pub fn post_as(path: &str, token: &str, session: Option<&str>) -> anyhow::Result<Value> {
    let url = format!("{}{}", host_url(), path);
    let mut req = agent(ANSWER_MS).post(&url).set("Authorization", &format!("Bearer {token}")).set("X-Duvet-Client", &crate::common::duvet_client()).set("Accept", "application/json");
    if let Some(s) = session {
        req = req.set("X-Session-Token", s);
    }
    read(req.call())
}

pub fn get<T: DeserializeOwned>(path: &str) -> anyhow::Result<T> {
    Ok(serde_json::from_value(request("GET", path, None, ANSWER_MS)?)?)
}

pub fn post(path: &str, body: Option<&Value>) -> anyhow::Result<Value> {
    request("POST", path, body, ANSWER_MS)
}

/// A part of a multipart form: a text field, or a file with its name and type.
#[derive(Clone, Debug)]
pub enum Part {
    Text(String, String),
    File { name: String, filename: String, content_type: String, bytes: Vec<u8> },
}

/// The form's body and its boundary, as a browser's FormData writes it (CRLF line breaks).
pub fn form_body(parts: &[Part]) -> (String, Vec<u8>) {
    let boundary = format!("----duvet{}", crate::common::now_ms());
    let mut body = Vec::new();
    for p in parts {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        match p {
            Part::Text(name, value) => {
                body.extend_from_slice(format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes());
                body.extend_from_slice(value.replace("\r\n", "\n").replace('\n', "\r\n").as_bytes());
            }
            Part::File { name, filename, content_type, bytes } => {
                let safe = filename.replace(['"', '\r', '\n'], "_");
                body.extend_from_slice(format!("Content-Disposition: form-data; name=\"{name}\"; filename=\"{safe}\"\r\nContent-Type: {content_type}\r\n\r\n").as_bytes());
                body.extend_from_slice(bytes);
            }
        }
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (boundary, body)
}

/// formBytes: what a form sends, to refuse one over the API's 32 MiB before anything goes.
pub const FORM_LIMIT: usize = 32 * 1024 * 1024;

/// TooLargeError's words for a form of `size` bytes, over the limit. `what`: "file", "message" or, for its files, "files".
pub fn too_large(what: &str, size: usize) -> String {
    use crate::i18n::{chat_file_size, tv};
    let over = size.saturating_sub(FORM_LIMIT) as u64;
    tv("error_too_large", &[("what", what.to_string().into()), ("size", chat_file_size(size as u64).into()), ("over", chat_file_size(over).into()), ("limit", "32 MB".into())])
}

/// A form's bytes on their way up, until `stop` is set: the read then fails, and the upload with it.
struct Upload<'a> {
    left: &'a [u8],
    stop: &'a AtomicBool,
}

impl std::io::Read for Upload<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.stop.load(Ordering::SeqCst) {
            // Not Interrupted, which io::copy tries again.
            return Err(std::io::Error::other("the upload was cancelled"));
        }
        std::io::Read::read(&mut self.left, buf)
    }
}

/// A multipart request (an upload), blocking, with the session and the 401 renewal `request` has. Its answer time is
/// the upload's: 60 s a file plus 2 s per 256 KiB.
pub fn send_form(method: &str, path: &str, parts: &[Part]) -> anyhow::Result<Value> {
    send_form_until(method, path, parts, &AtomicBool::new(false))
}

/// `send_form`, given up as soon as `stop` is set, while its bytes are still going up.
pub fn send_form_until(method: &str, path: &str, parts: &[Part], stop: &AtomicBool) -> anyhow::Result<Value> {
    let (boundary, body) = form_body(parts);
    let files = parts.iter().filter(|p| matches!(p, Part::File { .. })).count().max(1) as u64;
    let ms = 60_000 * files + 2_000 * (body.len() as u64 / (256 * 1024));
    let url = format!("{}{}", host_url(), path);
    let send = || with_session(agent(ms).request(method, &url)).set("Content-Type", &format!("multipart/form-data; boundary={boundary}")).set("Content-Length", &body.len().to_string()).send(Upload { left: &body, stop });
    let sent_with = Storage::shared().get("duvet_session_token");
    match send() {
        Err(ureq::Error::Status(401, _)) if sent_with.is_some() => {
            let current = Storage::shared().get("duvet_session_token");
            if current.is_none() || current == sent_with {
                crate::session::refresh_session().map_err(|e| anyhow::anyhow!(e.to_string()))?;
            }
            read(send())
        }
        other => read(other),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    #[test]
    fn an_upload_reads_its_bytes_and_ends_as_soon_as_its_stopped() {
        let stop = AtomicBool::new(false);
        let mut sent = vec![];
        Upload { left: b"hello", stop: &stop }.read_to_end(&mut sent).unwrap();
        assert_eq!(sent, b"hello");
        let mut upload = Upload { left: b"hello", stop: &stop };
        assert_eq!(upload.read(&mut [0; 2]).unwrap(), 2);
        stop.store(true, Ordering::SeqCst);
        // An Interrupted read is one its reader makes again.
        let ended = upload.read(&mut [0; 2]).unwrap_err();
        assert_ne!(ended.kind(), std::io::ErrorKind::Interrupted);
    }

    #[test]
    fn a_form_over_the_limit_says_by_how_much() {
        let words = too_large("message", FORM_LIMIT + 1024 * 1024);
        assert!(words.contains("33.0 MB") && words.contains("1.0 MB") && words.contains("32 MB"), "{words}");
    }
}
