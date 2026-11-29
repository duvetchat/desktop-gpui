//! AuthResult.svelte: how a link's page turned out. A 64 px tile with a spinner, a check, a cross or a warning; the
//! title; the text; the way on.
use gpui::{AnyElement, App, Div, FontWeight, IntoElement, ParentElement, Styled, div, prelude::*, px, relative};

use crate::theme::{faces, theme};
use crate::ui;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Loading,
    Success,
    Error,
    Warning,
}

pub fn result(state: Outcome, title: Option<String>, text: Option<String>, way_on: Vec<AnyElement>, cx: &App) -> Div {
    let th = theme(cx);
    let ink = match state {
        Outcome::Success => th.c.alive_text,
        Outcome::Error => th.c.danger,
        Outcome::Warning => th.c.warn,
        Outcome::Loading => th.c.ink2,
    };
    let glyph: AnyElement = match state {
        Outcome::Loading => ui::spinner("auth-result-spin", 28., th.c.line, th.c.accent_text).into_any_element(),
        Outcome::Success => ui::lucide("check", 28., ink).into_any_element(),
        Outcome::Error => ui::lucide("x", 28., ink).into_any_element(),
        Outcome::Warning => ui::lucide("triangle-alert", 28., ink).into_any_element(),
    };
    let has_title = title.is_some();
    div()
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .size(px(64.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(16.))
                .bg(th.c.card)
                .shadow(th.shadow.raised.clone())
                .child(glyph),
        )
        .when_some(title, |d, title| {
            d.child(
                div()
                    .mt(px(20.))
                    .text_color(th.c.ink)
                    .text_size(px(26.))
                    .line_height(relative(1.15))
                    .font_weight(FontWeight::BOLD)
                    .text_center()
                    .child(title),
            )
        })
        .when_some(text, |d, text| {
            d.child(
                div()
                    .mt(px(if has_title { 8. } else { 20. }))
                    .text_color(th.c.ink2)
                    .font_family(faces::CONTENT)
                    .text_size(px(14.))
                    .line_height(relative(1.4))
                    .text_center()
                    .child(text),
            )
        })
        .when(!way_on.is_empty(), |d| d.child(div().mt(px(24.)).w_full().flex().flex_col().gap(px(8.)).children(way_on)))
}
