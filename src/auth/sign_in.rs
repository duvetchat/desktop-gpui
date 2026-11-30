//! routes/(auth)/sign-in: an email and a password, sent once both are there; the API's refusal said in its words.
use gpui::{App, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement, Render, Styled, Window, div, prelude::*, px};

use crate::app::{Navigate, Route};
use crate::auth::fields::{AuthNote, auth_field, eye_button, submit};
use crate::auth::scene::{Scene, scene};
use crate::auth_form::{Focused, email_valid, mascot_look, mascot_mood, sign_in_missing};
use crate::i18n::t;
use crate::theme::theme;
use crate::ui::{self, text_input::{InputEvent, TextInput}};

pub struct SignIn {
    email: Entity<TextInput>,
    password: Entity<TextInput>,
    show_password: bool,
    busy: bool,
    error: Option<String>,
    focused: Option<Focused>,
    mail_cue: u32,
    send_cue: u32,
    email_looked: bool,
    focus: FocusHandle,
}

impl SignIn {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let email = cx.new(|cx| {
            let mut i = TextInput::new(cx, t("auth_email_placeholder"));
            i.set_max_len(254);
            i
        });
        let password = cx.new(|cx| {
            let mut i = TextInput::new(cx, t("auth_sign_in_password_placeholder"));
            i.set_masked(true, cx);
            i.set_max_len(128);
            i
        });
        for (input, kind) in [(&email, Focused::Text), (&password, Focused::Secret)] {
            cx.subscribe_in(input, window, move |this: &mut Self, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Focused => {
                    this.focused = Some(kind);
                    cx.notify();
                }
                InputEvent::Blurred => {
                    if this.focused == Some(kind) {
                        this.focused = None;
                    }
                    cx.notify();
                }
                InputEvent::Changed => {
                    let valid = email_valid(this.email.read(cx).text());
                    if valid && !this.email_looked {
                        this.mail_cue += 1;
                    }
                    this.email_looked = valid;
                    cx.notify();
                }
                InputEvent::Submitted => this.submit(window, cx),
            })
            .detach();
        }
        window.focus(&email.read(cx).focus_handle(cx));
        SignIn {
            email,
            password,
            show_password: false,
            busy: false,
            error: None,
            focused: None,
            mail_cue: 0,
            send_cue: 0,
            email_looked: false,
            focus: cx.focus_handle(),
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let email = self.email.read(cx).text().to_string();
        let password = self.password.read(cx).text().to_string();
        // An empty form isn't sent: the form says what it lacks, and the field waits for it.
        if let Some(missing) = sign_in_missing(&email, &password) {
            self.error = Some(t(missing));
            let target = if email.trim().is_empty() { &self.email } else { &self.password };
            window.focus(&target.read(cx).focus_handle(cx));
            cx.notify();
            return;
        }
        self.send_cue += 1;
        self.busy = true;
        self.error = None;
        for i in [&self.email, &self.password] {
            i.update(cx, |i, cx| i.set_disabled(true, cx));
        }
        cx.notify();
        let task = cx.background_spawn(async move { crate::api::auth::log_in(&email, &password) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = false;
                for i in [&this.email, &this.password] {
                    i.update(cx, |i, cx| i.set_disabled(false, cx));
                }
                match result {
                    Ok(_) => cx.emit(Navigate(Route::App)),
                    Err(err) => {
                        this.error = Some(err.to_string());
                        window.focus(&this.password.read(cx).focus_handle(cx));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl gpui::EventEmitter<Navigate> for SignIn {}

impl Focusable for SignIn {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SignIn {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = theme(cx).clone();
        let typed = self.email.read(cx).text().chars().count();
        let mood = mascot_mood(self.focused, self.show_password);
        let look = mascot_look(self.focused, typed);
        let busy = self.busy;
        let shown = self.show_password;
        let password = self.password.clone();
        let eye = eye_button(shown, busy, cx.listener(move |this, _, _, cx| {
            this.show_password = !this.show_password;
            let masked = !this.show_password;
            password.update(cx, |p, cx| p.set_masked(masked, cx));
            cx.notify();
        }), cx);

        let email_field = auth_field(t("auth_email_label"), None, ui::field(&self.email, false, false, None, window, cx), None, cx);
        let forgot = ui::link("forgot", t("auth_forgot_link"), cx)
            .text_size(px(13.))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Navigate(Route::ForgotPassword))));
        let password_field = auth_field(
            t("auth_password_label"),
            Some(forgot.into_any_element()),
            ui::field(&self.password, false, false, Some(eye.into_any_element()), window, cx),
            None,
            cx,
        );

        let mut form = div().flex().flex_col().gap(px(16.)).child(email_field).child(password_field);
        if let Some(err) = &self.error {
            form = form.child(AuthNote::error(err.clone(), cx));
        }
        form = form.child(
            div().mt(px(8.)).child(
                submit("sign-in", if busy { t("auth_sign_in_busy") } else { t("auth_sign_in") }, busy, false, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
            ),
        );

        let footer = div()
            .mt(px(24.))
            .flex()
            .justify_center()
            .gap(px(4.))
            .text_color(th.c.ink2)
            .text_size(px(14.))
            .child(t("auth_sign_in_new"))
            .child(
                ui::link("create", t("auth_sign_in_create_account"), cx)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Navigate(Route::SignUp)))),
            );

        let licenses = cx.entity().downgrade();
        scene(
            Scene { mood, look, title: Some(t("auth_sign_in_title")), lead: Some(t("auth_sign_in_lead")), wide: false },
            vec![form.into_any_element(), footer.into_any_element()],
            move |_, cx| {
                licenses.update(cx, |_, cx| cx.emit(Navigate(Route::Licenses))).ok();
            },
            window,
            cx,
        )
        .track_focus(&self.focus)
    }
}
