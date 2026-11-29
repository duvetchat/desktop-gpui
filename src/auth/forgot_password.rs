//! routes/(auth)/forgot-password: an email, and the API's word that a reset email is on its way if the account exists.
use gpui::{App, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement, Render, Styled, Window, div, prelude::*, px};

use crate::app::{Navigate, Route};
use crate::auth::fields::{AuthNote, auth_field, submit};
use crate::auth::scene::{Scene, scene};
use crate::auth::{FormPage, input, text, watch};
use crate::auth_form::{Focused, Mood, mascot_look};
use crate::i18n::t;
use crate::theme::theme;
use crate::ui::{self, text_input::TextInput};

pub struct ForgotPassword {
    email: Entity<TextInput>,
    busy: bool,
    failed: bool,
    sent: bool,
    focused: Option<Focused>,
    focus: FocusHandle,
}

impl FormPage for ForgotPassword {
    fn set_focused(&mut self, focused: Option<Focused>, kind: Focused) {
        if focused.is_some() || self.focused == Some(kind) {
            self.focused = focused;
        }
    }
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send(window, cx);
    }
}

impl ForgotPassword {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let email = input(cx, t("auth_email_placeholder"), 254, false);
        watch(&email, Focused::Text, window, cx);
        window.focus(&email.read(cx).focus_handle(cx));
        ForgotPassword { email, busy: false, failed: false, sent: false, focused: None, focus: cx.focus_handle() }
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let email = text(&self.email, cx);
        if self.busy || email.trim().is_empty() {
            return;
        }
        self.busy = true;
        self.failed = false;
        self.sent = false;
        self.email.update(cx, |i, cx| i.set_disabled(true, cx));
        cx.notify();
        let task = cx.background_spawn(async move { crate::api::auth::forgot_password(&email) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.busy = false;
                this.email.update(cx, |i, cx| i.set_disabled(false, cx));
                match result {
                    Ok(()) => this.sent = true,
                    Err(_) => this.failed = true,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl gpui::EventEmitter<Navigate> for ForgotPassword {}

impl Focusable for ForgotPassword {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ForgotPassword {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = theme(cx).clone();
        let email = text(&self.email, cx);
        let look = mascot_look(self.focused, email.chars().count());
        let busy = self.busy;
        let mut form = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(auth_field(t("auth_email_label"), None, ui::field(&self.email, false, false, None, window, cx), None, cx));
        if self.failed {
            form = form.child(AuthNote::error(t("auth_forgot_failed"), cx));
        }
        if self.sent {
            form = form.child(AuthNote::sent(t("auth_forgot_sent"), cx));
        }
        form = form.child(
            div().mt(px(8.)).child(
                submit("forgot", if busy { t("auth_forgot_busy") } else { t("auth_forgot_submit") }, busy || email.trim().is_empty(), cx)
                    .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
            ),
        );
        let footer = div()
            .mt(px(24.))
            .flex()
            .justify_center()
            .gap(px(4.))
            .text_color(th.c.ink2)
            .text_size(px(14.))
            .child(t("auth_forgot_remembered"))
            .child(ui::link("back", t("auth_back_to_sign_in"), cx).on_click(cx.listener(|_, _, _, cx| cx.emit(Navigate(Route::SignIn)))));
        let me = cx.entity().downgrade();
        scene(
            Scene { mood: Mood::Awake, look, title: Some(t("auth_forgot_title")), lead: Some(t("auth_forgot_lead")), wide: false },
            vec![form.into_any_element(), footer.into_any_element()],
            move |_, cx| {
                me.update(cx, |_, cx| cx.emit(Navigate(Route::Licenses))).ok();
            },
            window,
            cx,
        )
        .track_focus(&self.focus)
    }
}
