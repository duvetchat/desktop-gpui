//! lib/api/auth.ts: signing in and up, and the email links' routes.
use serde_json::{Value, json};

use super::{ANSWER_MS, SLOW_ANSWER_MS, api_error, request};
use crate::i18n::t;
use crate::storage::Storage;

fn reason(err: anyhow::Error, fallback: &str) -> anyhow::Error {
    anyhow::anyhow!(api_error(&err, fallback))
}

pub struct LoggedIn {
    pub token: String,
    pub session_token: Option<String>,
}

/// logIn: the API's tokens for an email and password, stored as the session (localStorage's
/// duvet_session_token and duvet_refresh_token, and when they were issued).
pub fn log_in(email: &str, password: &str) -> anyhow::Result<LoggedIn> {
    let data = request("POST", "/api/auth/login", Some(&json!({"email": email, "password": password})), ANSWER_MS)
        .map_err(|e| reason(e, &t("error_sign_in_failed")))?;
    let Some(token) = data.get("token").and_then(Value::as_str).map(str::to_string) else {
        return Err(anyhow::anyhow!(t("error_sign_in_failed")));
    };
    let session_token = data.get("session_token").and_then(Value::as_str).map(str::to_string);
    let store = Storage::shared();
    store.set("duvet_session_token", &token);
    if let Some(s) = &session_token {
        store.set("duvet_refresh_token", s);
    }
    store.set("duvet_session_refreshed_at", &crate::common::now_ms().to_string());
    Ok(LoggedIn { token, session_token })
}

/// signIn (the API's sign-up): the API's reason stands alone; without one, what was tried and what went wrong.
pub fn sign_up(username: &str, alias: Option<&str>, email: &str, password: &str) -> anyhow::Result<()> {
    let body = json!({"username": username, "alias": alias, "email": email, "password": password});
    request("POST", "/api/auth/signin", Some(&body), SLOW_ANSWER_MS).map(|_| ()).map_err(|err| {
        let said = err.downcast_ref::<super::ApiError>().and_then(|e| e.said.clone());
        match said {
            Some(s) if !s.is_empty() => anyhow::anyhow!(super::wording::in_app_words(&s, &t("error_sign_up_failed"))),
            _ => anyhow::anyhow!(crate::i18n::tv("error_sign_up_failed_because", &[("reason", err.to_string().into())])),
        }
    })
}

pub fn verify_email(token: &str) -> anyhow::Result<()> {
    request("POST", "/api/auth/verify", Some(&json!({"token": token})), ANSWER_MS)
        .map(|_| ())
        .map_err(|e| reason(e, &t("error_email_verification_failed")))
}

pub fn reset_password(token: &str, password: &str, remove_devices: bool) -> anyhow::Result<()> {
    let mut body = json!({"token": token, "password": password});
    if remove_devices {
        body["remove_devices"] = json!(true);
    }
    request("POST", "/api/auth/reset-password", Some(&body), ANSWER_MS)
        .map(|_| ())
        .map_err(|e| reason(e, &t("error_password_reset_failed")))
}

pub fn forgot_password(email: &str) -> anyhow::Result<()> {
    request("POST", "/api/auth/forgot-password", Some(&json!({"email": email})), SLOW_ANSWER_MS)
        .map(|_| ())
        .map_err(|e| reason(e, &t("error_reset_email_not_sent")))
}

pub fn change_email(token: &str, email: &str) -> anyhow::Result<()> {
    request("POST", "/api/auth/change-email", Some(&json!({"token": token, "email": email})), ANSWER_MS)
        .map(|_| ())
        .map_err(|e| reason(e, &t("error_email_change_failed")))
}

/// logout: best effort with the API, then the session is forgotten whatever it answered.
pub fn log_out() {
    if let Err(err) = request("POST", "/api/auth/logout", None, ANSWER_MS) {
        eprintln!("logout: {err}");
    }
    let store = Storage::shared();
    store.remove("duvet_session_token");
    store.remove("duvet_refresh_token");
}
