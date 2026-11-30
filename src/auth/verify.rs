//! routes/(auth)/verify and routes/(auth)/change-email share this page: a link's token sent as the page opens, then how
//! it turned out and the way on.
use gpui::{App, Context, FocusHandle, Focusable, IntoElement, Render, Styled, Window};

use crate::app::{Navigate, Route};
use crate::auth::fields::submit;
use crate::auth::result::{Outcome, result};
use crate::auth::scene::{Scene, scene};
use crate::auth_form::Mood;
use crate::i18n::t;
use gpui::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Verify,
    ChangeEmail,
}

enum Status {
    Loading,
    Success,
    Error(String),
}

pub struct LinkPage {
    kind: Kind,
    status: Status,
    focus: FocusHandle,
}

impl LinkPage {
    pub fn new(kind: Kind, token: Option<String>, email: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let token = token.filter(|t| !t.is_empty());
        let email = email.filter(|e| !e.is_empty());
        let status = match (kind, &token, &email) {
            (Kind::Verify, None, _) => Status::Error(t("auth_verify_no_token")),
            (Kind::ChangeEmail, None, _) | (Kind::ChangeEmail, _, None) => Status::Error(t("auth_change_email_bad_link")),
            _ => Status::Loading,
        };
        if matches!(status, Status::Loading) {
            let (token, email) = (token.unwrap_or_default(), email.unwrap_or_default());
            let task = cx.background_spawn(async move {
                match kind {
                    Kind::Verify => crate::api::auth::verify_email(&token),
                    Kind::ChangeEmail => crate::api::auth::change_email(&token, &email),
                }
            });
            cx.spawn_in(window, async move |this, cx| {
                let r = task.await;
                this.update(cx, |this, cx| {
                    this.status = match r {
                        Ok(()) => Status::Success,
                        Err(err) => Status::Error(err.to_string()),
                    };
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        LinkPage { kind, status, focus: cx.focus_handle() }
    }
}

impl gpui::EventEmitter<Navigate> for LinkPage {}

impl Focusable for LinkPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for LinkPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let go = |label: String, to: Route, cx: &mut Context<Self>| {
            submit("way-on", label, false, false, cx).on_click(cx.listener(move |_, _, _, cx| cx.emit(Navigate(to.clone())))).into_any_element()
        };
        let (busy, done_title, done_text, failed_title) = match self.kind {
            Kind::Verify => ("auth_verify_busy", "auth_verify_done_title", "auth_verify_done_text", "auth_verify_failed_title"),
            Kind::ChangeEmail => (
                "auth_change_email_busy",
                "auth_change_email_done_title",
                "auth_change_email_done_text",
                "auth_change_email_failed_title",
            ),
        };
        let body = match &self.status {
            Status::Loading => result(Outcome::Loading, None, Some(t(busy)), vec![], cx),
            Status::Success => {
                let b = go(t("auth_go_to_duvet"), Route::App, cx);
                result(Outcome::Success, Some(t(done_title)), Some(t(done_text)), vec![b], cx)
            }
            Status::Error(why) => {
                let why = why.clone();
                // A failed verification goes to sign in; a failed email change back to Duvet.
                let b = match self.kind {
                    Kind::Verify => go(t("auth_go_to_sign_in"), Route::SignIn, cx),
                    Kind::ChangeEmail => go(t("auth_go_to_duvet"), Route::App, cx),
                };
                result(Outcome::Error, Some(t(failed_title)), Some(why), vec![b], cx)
            }
        };
        let me = cx.entity().downgrade();
        scene(
            Scene { mood: Mood::Awake, look: 0., title: None, lead: None, wide: false },
            vec![body.into_any_element()],
            move |_, cx| {
                me.update(cx, |_, cx| cx.emit(Navigate(Route::Licenses))).ok();
            },
            window,
            cx,
        )
        .track_focus(&self.focus)
    }
}
