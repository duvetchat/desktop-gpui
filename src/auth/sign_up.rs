//! routes/(auth)/sign-up: its steps show one after another (signUpSteps): the names, then the email once the username
//! reads right, the password once the email does, the confirmation, the terms and the button once it's long enough.
use gpui::{App, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement, Render, Styled, Window, div, prelude::*, px};

use crate::app::{Navigate, Route};
use crate::auth::fields::{AuthNote, Hint, auth_field, eye_button, submit};
use crate::auth::scene::{Scene, scene};
use crate::auth::{FormPage, input, text, watch};
use crate::auth_form::{Focused, PASSWORD_MIN, can_sign_up, mascot_look, mascot_mood, sign_up_steps, username_valid};
use crate::i18n::{Piece, rich, t, tv};
use crate::motion::Moving;
use crate::theme::theme;
use crate::ui::{self, sheet::{SheetParts, sheet, sheet_text}, text_input::TextInput};

pub struct SignUp {
    alias: Entity<TextInput>,
    username: Entity<TextInput>,
    email: Entity<TextInput>,
    password: Entity<TextInput>,
    confirm: Entity<TextInput>,
    show_password: bool,
    accept_terms: bool,
    busy: bool,
    error: Option<String>,
    focused: Option<Focused>,
    terms_open: bool,
    focus: FocusHandle,
}

impl FormPage for SignUp {
    fn set_focused(&mut self, focused: Option<Focused>, kind: Focused) {
        if focused.is_some() || self.focused == Some(kind) {
            self.focused = focused;
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send(window, cx);
    }
}

impl SignUp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let alias = input(cx, t("auth_display_name_placeholder"), 32, false);
        let username = input(cx, t("auth_username_placeholder"), 32, false);
        let email = input(cx, t("auth_email_placeholder"), 254, false);
        let password = input(cx, tv("auth_sign_up_password_placeholder", &[("count", PASSWORD_MIN.into())]), 128, true);
        let confirm = input(cx, t("auth_sign_up_confirm_placeholder"), 128, true);
        for i in [&alias, &username, &email] {
            watch(i, Focused::Text, window, cx);
        }
        for i in [&password, &confirm] {
            watch(i, Focused::Secret, window, cx);
        }
        window.focus(&alias.read(cx).focus_handle(cx));
        SignUp {
            alias,
            username,
            email,
            password,
            confirm,
            show_password: false,
            accept_terms: false,
            busy: false,
            error: None,
            focused: None,
            terms_open: false,
            focus: cx.focus_handle(),
        }
    }

    fn can_submit(&self, cx: &App) -> bool {
        can_sign_up(
            &text(&self.username, cx),
            &text(&self.email, cx),
            &text(&self.password, cx),
            &text(&self.confirm, cx),
            self.accept_terms,
        )
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || !self.can_submit(cx) {
            return;
        }
        self.busy = true;
        self.error = None;
        let (username, alias, email, password) =
            (text(&self.username, cx), text(&self.alias, cx), text(&self.email, cx), text(&self.password, cx));
        for i in self.inputs() {
            i.update(cx, |i, cx| i.set_disabled(true, cx));
        }
        cx.notify();
        let task = cx.background_spawn(async move {
            let alias = if alias.is_empty() { None } else { Some(alias.as_str()) };
            crate::api::auth::sign_up(&username, alias, &email, &password)?;
            crate::api::auth::log_in(&email, &password)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, _, cx| {
                this.busy = false;
                for i in this.inputs() {
                    i.update(cx, |i, cx| i.set_disabled(false, cx));
                }
                match result {
                    Ok(_) => cx.emit(Navigate(Route::App)),
                    Err(err) => this.error = Some(err.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn inputs(&self) -> [Entity<TextInput>; 5] {
        [self.alias.clone(), self.username.clone(), self.email.clone(), self.password.clone(), self.confirm.clone()]
    }
}

impl gpui::EventEmitter<Navigate> for SignUp {}

impl Focusable for SignUp {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The step's entrance: hidden ones are 8 px down and transparent (`translate-y-2 opacity-0`), and fade up in 260 ms.
/// Checkbox.Root's own mark for the keyboard's focus (focus-override): unchecked, its border in the accent and the
/// accent's tint 3 px round it; checked, the card's colour over its border and 1 px out, then the accent's 2 px. Its
/// parts are placed inside the box's 1 px border, so each goes out by one more.
fn terms_box_mark(checked: bool, cx: &App) -> gpui::Div {
    let th = theme(cx);
    let band = |out: f32, width: f32, color: gpui::Hsla| div().absolute().inset(px(-1. - out)).rounded(px(7. + out)).border(px(width)).border_color(color);
    let mark = div().absolute().inset_0();
    if checked {
        mark.child(band(1., 2., th.c.card)).child(band(3., 2., th.c.accent))
    } else {
        mark.child(band(0., 1., th.c.accent)).child(band(3., 3., th.c.accent_tint))
    }
}

fn step(id: &'static str, shown: bool, el: impl IntoElement) -> gpui::AnyElement {
    if !shown {
        return div().opacity(0.).top(px(8.)).relative().child(el).into_any_element();
    }
    div()
        .relative()
        .child(el)
        .moving(id, gpui::Animation::new(std::time::Duration::from_millis(260)).with_easing(gpui::ease_in_out), |d, t| {
            d.opacity(t).top(px(8. * (1. - t)))
        })
}

impl Render for SignUp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = theme(cx).clone();
        let username = text(&self.username, cx);
        let email = text(&self.email, cx);
        let password = text(&self.password, cx);
        let confirm = text(&self.confirm, cx);
        let shown = sign_up_steps(&username, &email, &password);
        // inert: a hidden step can't be reached, its fields locked while it hides.
        for (i, from) in [(&self.email, 2u8), (&self.password, 3), (&self.confirm, 4)] {
            let locked = shown < from || self.busy;
            if i.read(cx).is_disabled() != locked {
                i.update(cx, |i, cx| i.set_disabled(locked, cx));
            }
        }
        let username_wrong = !username.is_empty() && !username_valid(&username);
        // The text field focused: its characters typed, for where the mascot looks.
        let typed = self
            .inputs()
            .iter()
            .find(|i| i.read(cx).is_focused(window))
            .map(|i| i.read(cx).text().chars().count())
            .unwrap_or(0);
        let mood = mascot_mood(self.focused, self.show_password);
        let look = mascot_look(self.focused, typed);
        let busy = self.busy;
        let can = self.can_submit(cx);

        let (pw, cf) = (self.password.clone(), self.confirm.clone());
        let eye = eye_button(self.show_password, busy, cx.listener(move |this, _, _, cx| {
            this.show_password = !this.show_password;
            let masked = !this.show_password;
            pw.update(cx, |p, cx| p.set_masked(masked, cx));
            cf.update(cx, |p, cx| p.set_masked(masked, cx));
            cx.notify();
        }), cx);

        let names = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(div().flex_1().child(auth_field(t("auth_display_name_label"), None, ui::field(&self.alias, false, false, None, window, cx), None, cx)))
                    .child(div().flex_1().child(auth_field(t("auth_username_label"), None, ui::field(&self.username, false, username_wrong, None, window, cx), None, cx))),
            )
            .child(
                div()
                    .mt(px(6.))
                    .text_size(px(12.5))
                    .text_color(if username_wrong { th.c.danger } else { th.c.ink2 })
                    .child(t("auth_username_hint")),
            );
        let email_field = auth_field(t("auth_email_label"), None, ui::field(&self.email, false, false, None, window, cx), None, cx);
        let differ = !confirm.is_empty() && password != confirm;
        let passwords = div()
            .flex()
            .items_start()
            .gap(px(12.))
            .child(div().flex_1().child(step(
                "step-3",
                shown >= 3,
                auth_field(
                    tv("auth_sign_up_password_label", &[("count", PASSWORD_MIN.into())]),
                    None,
                    ui::field(&self.password, false, false, Some(eye), window, cx),
                    None,
                    cx,
                ),
            )))
            .child(div().flex_1().child(step(
                "step-4a",
                shown >= 4,
                auth_field(
                    t("auth_confirm_password_label"),
                    None,
                    ui::field(&self.confirm, false, differ, None, window, cx),
                    differ.then(|| Hint::Error(t("auth_passwords_differ"))),
                    cx,
                ),
            )));

        let terms_line = {
            let mut line = div().flex().flex_wrap().text_color(th.c.ink2).text_size(px(14.));
            for piece in rich(&t("auth_terms_agree")) {
                line = match piece {
                    Piece::Plain(p) => line.child(p),
                    // A button in the form's fieldset, which a request disables, and in its last step, inert while hidden.
                    Piece::Tag(_, inner) => line.child(
                        ui::link("terms", inner, cx).skip(busy || shown < 4).on_click(cx.listener(|this, _, _, cx| {
                            this.terms_open = true;
                            cx.notify();
                        })),
                    ),
                };
            }
            line
        };
        let checked = self.accept_terms;
        let last = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(ui::checkbox("accept-terms", checked, cx).skip(busy || shown < 4).mark(terms_box_mark(checked, cx)).on_click(cx.listener(|this, _, _, cx| {
                        if this.busy {
                            return;
                        }
                        this.accept_terms = !this.accept_terms;
                        cx.notify();
                    })))
                    .child(terms_line),
            )
            .child(
                submit("sign-up", if busy { t("auth_sign_up_busy") } else { t("auth_sign_up_submit") }, busy, !can, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
            );

        let mut form = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(names)
            .child(step("step-2", shown >= 2, email_field))
            .child(passwords);
        if let Some(err) = &self.error {
            form = form.child(AuthNote::error(err.clone(), cx));
        }
        form = form.child(step("step-4", shown >= 4, last));

        let footer = div()
            .mt(px(24.))
            .flex()
            .justify_center()
            .gap(px(4.))
            .text_color(th.c.ink2)
            .text_size(px(14.))
            .child(t("auth_sign_up_have_account"))
            .child(ui::link("to-sign-in", t("auth_sign_in"), cx).on_click(cx.listener(|_, _, _, cx| cx.emit(Navigate(Route::SignIn)))));

        let me = cx.entity().downgrade();
        let page = scene(
            Scene { mood, look, title: Some(t("auth_sign_up_title")), lead: Some(t("auth_sign_up_lead")), wide: true },
            vec![form.into_any_element(), footer.into_any_element()],
            move |_, cx| {
                me.update(cx, |_, cx| cx.emit(Navigate(Route::Licenses))).ok();
            },
            window,
            cx,
        )
        .track_focus(&self.focus);
        let close = cx.entity().downgrade();
        page.when(self.terms_open, |p| {
            p.child(sheet(
                SheetParts {
                    title: t("auth_terms_title").into(),
                    description: None,
                    body: vec![sheet_text(t("auth_terms_text"), cx).into_any_element()],
                    foot: vec![],
                    width: 520.,
                    lead: None,
                    close_outside: true,
                },
                move |_, cx| {
                    close
                        .update(cx, |this, cx| {
                            this.terms_open = false;
                            cx.notify();
                        })
                        .ok();
                },
                window,
                cx,
            ))
        })
    }
}
