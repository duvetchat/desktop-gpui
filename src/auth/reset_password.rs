//! routes/(auth)/reset-password: a new password typed twice, and whether every device goes too; then how it turned out.
use gpui::{App, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement, Render, Styled, Window, div, prelude::*, px, relative};

use crate::app::{Navigate, Route};
use crate::auth::fields::{AuthNote, Hint, auth_field, eye_button, submit};
use crate::auth::result::{Outcome, result};
use crate::auth::scene::{Scene, scene};
use crate::auth::{FormPage, input, text, watch};
use crate::auth_form::{Focused, PASSWORD_MIN, can_reset_password, mascot_mood};
use crate::i18n::{t, tv};
use crate::theme::theme;
use crate::ui::{self, text_input::TextInput};

enum Status {
    Form,
    Loading,
    Success,
    Error(String),
}

pub struct ResetPassword {
    token: Option<String>,
    password: Entity<TextInput>,
    confirm: Entity<TextInput>,
    show_password: bool,
    remove_devices: bool,
    status: Status,
    /// Why the API refused the new password, under the fields: the link still takes another.
    refusal: Option<String>,
    focused: Option<Focused>,
    focus: FocusHandle,
}

impl FormPage for ResetPassword {
    fn set_focused(&mut self, focused: Option<Focused>, kind: Focused) {
        if focused.is_some() || self.focused == Some(kind) {
            self.focused = focused;
        }
    }
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send(window, cx);
    }
}

impl ResetPassword {
    pub fn new(token: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let password = input(cx, tv("auth_reset_password_placeholder", &[("count", PASSWORD_MIN.into())]), 128, true);
        let confirm = input(cx, t("auth_reset_confirm_placeholder"), 128, true);
        watch(&password, Focused::Secret, window, cx);
        watch(&confirm, Focused::Secret, window, cx);
        let status = if token.as_deref().is_some_and(|t| !t.is_empty()) { Status::Form } else { Status::Error(t("auth_reset_no_token")) };
        ResetPassword {
            token,
            password,
            confirm,
            show_password: false,
            remove_devices: false,
            status,
            refusal: None,
            focused: None,
            focus: cx.focus_handle(),
        }
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (pw, cf) = (text(&self.password, cx), text(&self.confirm, cx));
        if !matches!(self.status, Status::Form) || !can_reset_password(&pw, &cf) {
            return;
        }
        let token = self.token.clone().unwrap_or_default();
        let remove = self.remove_devices;
        self.status = Status::Loading;
        self.refusal = None;
        cx.notify();
        let task = cx.background_spawn(async move { crate::api::auth::reset_password(&token, &pw, remove) });
        cx.spawn_in(window, async move |this, cx| {
            let r = task.await;
            this.update(cx, |this, cx| {
                this.status = match r {
                    Ok(()) => Status::Success,
                    Err(err) => match err.downcast_ref::<crate::api::auth::PasswordRefused>() {
                        Some(refused) => {
                            this.refusal = Some(refused.0.clone());
                            Status::Form
                        }
                        None => Status::Error(err.to_string()),
                    },
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl gpui::EventEmitter<Navigate> for ResetPassword {}

impl Focusable for ResetPassword {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ResetPassword {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = theme(cx).clone();
        let mood = mascot_mood(self.focused, self.show_password);
        let to_sign_in = |label: String, cx: &mut Context<Self>| {
            submit("to-sign-in", label, false, false, cx)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Navigate(Route::SignIn))))
                .into_any_element()
        };
        let (title, lead, body) = match &self.status {
            Status::Form => {
                let (pw, cf) = (text(&self.password, cx), text(&self.confirm, cx));
                let differ = !cf.is_empty() && pw != cf;
                let (p, c) = (self.password.clone(), self.confirm.clone());
                let eye = eye_button(self.show_password, false, cx.listener(move |this, _, _, cx| {
                    this.show_password = !this.show_password;
                    let masked = !this.show_password;
                    p.update(cx, |i, cx| i.set_masked(masked, cx));
                    c.update(cx, |i, cx| i.set_masked(masked, cx));
                    cx.notify();
                }), cx);
                let remove = self.remove_devices;
                let form = div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(auth_field(t("auth_new_password_label"), None, ui::field(&self.password, false, false, Some(eye), window, cx), None, cx))
                    .child(auth_field(
                        t("auth_confirm_password_label"),
                        None,
                        ui::field(&self.confirm, false, differ, None, window, cx),
                        differ.then(|| Hint::Error(t("auth_passwords_differ"))),
                        cx,
                    ))
                    .children(self.refusal.clone().map(|why| AuthNote::error(why, cx)))
                    .child(
                        div()
                            .id("remove-devices")
                            .flex()
                            .items_start()
                            .gap(px(10.))
                            .text_size(px(13.5))
                            .line_height(relative(1.45))
                            .text_color(th.c.ink)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.remove_devices = !this.remove_devices;
                                cx.notify();
                            }))
                            .child(div().mt(px(2.)).child(ui::checkbox("remove-devices-box", remove, cx).size(px(16.)).on_click(ui::keyed_click(cx.listener(|this, _, _, cx| {
                                this.remove_devices = !this.remove_devices;
                                cx.notify();
                            })))))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .child(t("auth_reset_remove_devices"))
                                    .child(div().text_color(th.c.ink2).child(t("auth_reset_remove_devices_note"))),
                            ),
                    )
                    .child(
                        div().mt(px(8.)).child(
                            submit("reset", t("auth_reset_submit"), false, !can_reset_password(&pw, &cf), cx)
                                .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
                        ),
                    );
                (Some(t("auth_reset_title")), Some(t("auth_reset_lead")), form.into_any_element())
            }
            Status::Loading => (None, None, result(Outcome::Loading, None, Some(t("auth_reset_busy")), vec![], cx).into_any_element()),
            Status::Success => {
                let b = to_sign_in(t("auth_sign_in"), cx);
                (None, None, result(Outcome::Success, Some(t("auth_reset_done_title")), Some(t("auth_reset_done_text")), vec![b], cx).into_any_element())
            }
            Status::Error(why) => {
                let why = why.clone();
                let b = to_sign_in(t("auth_go_to_sign_in"), cx);
                (None, None, result(Outcome::Error, Some(t("auth_reset_failed_title")), Some(why), vec![b], cx).into_any_element())
            }
        };
        let me = cx.entity().downgrade();
        scene(
            Scene { mood, look: 0., title, lead, wide: false },
            vec![body],
            move |_, cx| {
                me.update(cx, |_, cx| cx.emit(Navigate(Route::Licenses))).ok();
            },
            window,
            cx,
        )
        .track_focus(&self.focus)
    }
}
