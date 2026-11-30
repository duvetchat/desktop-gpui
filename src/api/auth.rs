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
    request("POST", "/api/auth/reset-password", Some(&body), ANSWER_MS).map(|_| ()).map_err(|e| {
        let refused = e.downcast_ref::<super::ApiError>().is_some_and(|a| a.status == 400);
        let why = api_error(&e, &t("error_password_reset_failed"));
        if refused { anyhow::Error::new(PasswordRefused(why)) } else { anyhow::anyhow!(why) }
    })
}

/// passwordRefused: resetPassword failed on the new password (a 400: one of the most common, say), which leaves the link
/// working for another one. An unknown, expired or used link is a 404.
#[derive(Debug)]
pub struct PasswordRefused(pub String);

impl std::fmt::Display for PasswordRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for PasswordRefused {}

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

/// sendVerificationEmail: a new link to verify the account's email.
pub fn send_verification_email() -> anyhow::Result<()> {
    request("POST", "/api/auth/verify/send", None, SLOW_ANSWER_MS).map(|_| ()).map_err(|e| reason(e, &t("error_verification_email_not_sent")))
}

/// sendResetPasswordEmail: a link to set a new password, to the account's email.
pub fn send_reset_password_email() -> anyhow::Result<()> {
    request("POST", "/api/auth/reset-password/send", None, SLOW_ANSWER_MS).map(|_| ()).map_err(|e| reason(e, &t("error_reset_password_email_not_sent")))
}

/// sendChangeEmail: a link to the new address, which changes the account's email once opened.
pub fn send_change_email(email: &str) -> anyhow::Result<()> {
    request("POST", "/api/auth/change-email/send", Some(&json!({"email": email})), SLOW_ANSWER_MS).map(|_| ()).map_err(|e| reason(e, &t("error_email_change_not_sent")))
}

/// Who an account is, as the multi-account list keeps it (profileOf).
pub struct AccountProfile {
    pub id: String,
    pub username: String,
    pub alias: Option<String>,
    pub avatar: Option<String>,
}

/// logInForAccount: an account's session for the multi-account list, its tokens and who they are, without replacing
/// the one in use.
pub fn log_in_for_account(email: &str, password: &str) -> anyhow::Result<(String, Option<String>, AccountProfile)> {
    let data = request("POST", "/api/auth/login", Some(&json!({"email": email, "password": password})), ANSWER_MS)
        .map_err(|e| reason(e, &t("error_sign_in_failed")))?;
    let Some(token) = data.get("token").and_then(Value::as_str).map(str::to_string) else {
        return Err(anyhow::anyhow!(t("error_sign_in_failed")));
    };
    let session_token = data.get("session_token").and_then(Value::as_str).map(str::to_string);
    let user = super::get_as("/api/users/@me", &token).map_err(|e| reason(e, &t("error_sign_in_failed")))?;
    let text = |k: &str| user.get(k).and_then(Value::as_str).map(str::to_string);
    let (Some(id), Some(username)) = (text("id"), text("username")) else {
        return Err(anyhow::anyhow!(t("error_sign_in_failed")));
    };
    Ok((token, session_token, AccountProfile { id, username, alias: text("alias"), avatar: text("avatar") }))
}

/// logout for a session the window has already let go of: the API hears of it with the tokens it had.
pub fn log_out_with(token: Option<String>, refresh: Option<String>) {
    let Some(token) = token else { return };
    if let Err(err) = super::post_as("/api/auth/logout", &token, refresh.as_deref()) {
        eprintln!("logout: {err}");
    }
}
