//! lib/components/auth: AuthField (a label, its aside, the field, a hint or an error), AuthNote, AuthSubmit and
//! PasswordEye.
use gpui::{AnyElement, App, ClickEvent, Div, FontWeight, IntoElement, ParentElement, SharedString, Styled, Window, div, prelude::*, px, relative};

use crate::i18n::t;
use crate::theme::{mix_alpha, radius, theme};
use crate::ui::{self, Size, Variant};

pub enum Hint {
    Rule(String, bool),
    Error(String),
}

pub fn auth_field(label: String, aside: Option<AnyElement>, field: Div, hint: Option<Hint>, cx: &App) -> Div {
    let th = theme(cx);
    let mut d = div()
        .flex()
        .flex_col()
        .child(
            div()
                .mb(px(6.))
                .flex()
                .items_end()
                .justify_between()
                .gap(px(12.))
                .child(
                    div()
                        .text_color(th.c.ink)
                        .text_size(px(13.))
                        .line_height(relative(1.2))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label),
                )
                .children(aside),
        )
        .child(field);
    match hint {
        Some(Hint::Rule(text, invalid)) => {
            d = d.child(
                div()
                    .mt(px(6.))
                    .text_size(px(12.5))
                    .line_height(relative(1.3))
                    .text_color(if invalid { th.c.danger } else { th.c.ink2 })
                    .child(text),
            )
        }
        Some(Hint::Error(text)) => {
            d = d.child(div().mt(px(6.)).text_size(px(12.5)).line_height(relative(1.3)).text_color(th.c.danger).child(text))
        }
        None => {}
    }
    d
}

pub struct AuthNote;

impl AuthNote {
    pub fn error(text: impl Into<SharedString>, cx: &App) -> Div {
        let th = theme(cx);
        div()
            .flex()
            .items_start()
            .gap(px(8.))
            .rounded(px(12.))
            .bg(mix_alpha(th.c.danger, 0.12))
            .px(px(12.))
            .py(px(10.))
            .text_size(px(13.))
            .line_height(relative(1.35))
            .text_color(th.c.danger)
            .child(div().mt(px(1.)).child(ui::lucide("circle-alert", 16., th.c.danger)))
            .child(div().min_w_0().flex_1().child(text.into()))
    }

    pub fn sent(text: impl Into<SharedString>, cx: &App) -> Div {
        let th = theme(cx);
        div()
            .flex()
            .items_start()
            .gap(px(12.))
            .rounded(radius::CARD_LG)
            .bg(th.c.card)
            .shadow(th.shadow.raised.clone())
            .p(px(16.))
            .text_size(px(13.))
            .line_height(relative(1.4))
            .text_color(th.c.ink)
            .child(ui::lucide("mail-check", 20., th.c.ink))
            .child(div().min_w_0().flex_1().child(text.into()))
    }
}

/// AuthSubmit: the primary button the width of the form, 40 tall, its spinner while busy.
/// AuthSubmit: disabled while `disabled` or `busy`, and with a spinner beside its words only while `busy` (the form is
/// being sent).
pub fn submit(id: &'static str, label: String, busy: bool, disabled: bool, cx: &App) -> ui::focus::Stop<ui::Lit> {
    let th = theme(cx);
    let mut b = ui::button(id, "", Variant::Primary, Size::Md, busy || disabled, cx)
        .ring_radius(px(12.))
        .w_full()
        .h(px(40.))
        .rounded(px(12.))
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD);
    if busy {
        b = b.child(ui::button_spinner(th.c.on_accent));
    }
    b.child(label)
}

pub fn eye_button(
    shown: bool,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let _label = if shown { t("auth_password_hide") } else { t("auth_password_show") };
    ui::icon_button("eye", if shown { "eye-off" } else { "eye" }, Size::Md, false, disabled, on_click, cx).into_any_element()
}
