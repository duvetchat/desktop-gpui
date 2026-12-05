//! AuthScene.svelte: the sign-in pages' frame. On a wide window, the wordmark with the tagline on the left; the form's
//! column (400 wide, 480 for sign-up) with the mascot, the heading and its lead; Licenses at its foot.
use gpui::{AnyElement, App, Div, FontWeight, IntoElement, ParentElement, SharedString, Styled, Window, div, prelude::*, px, relative};

use crate::auth::mascot::mascot;
use crate::auth_form::Mood;
use crate::i18n::t;
use crate::motion::Moving;
use crate::theme::{faces, theme};
use crate::ui;

pub struct Scene {
    pub mood: Mood,
    pub look: f32,
    pub title: Option<String>,
    pub lead: Option<String>,
    pub wide: bool,
}

pub fn scene(s: Scene, body: Vec<AnyElement>, on_licenses: impl Fn(&mut Window, &mut App) + 'static, window: &Window, cx: &App) -> Div {
    let th = theme(cx);
    let width = f32::from(window.viewport_size().width);
    let height = f32::from(window.viewport_size().height);
    let two_columns = width >= 900.;
    let column = if s.wide { 480. } else { 400. };

    let brand = div()
        .flex()
        .flex_col()
        .flex_1()
        .child(
            div()
                .font_family(faces::WORDMARK)
                .text_color(th.c.ink)
                .text_size(px((width * 0.09).clamp(80., 136.)))
                .line_height(relative(0.9))
                .child("Duvet"),
        )
        .child(
            div()
                .font_family(faces::WORDMARK)
                .text_color(th.c.accent_text)
                .mt(px(4.))
                .pl(px((width * 0.045).clamp(40., 68.) * 0.4))
                .text_size(px((width * 0.045).clamp(40., 68.)))
                .line_height(relative(1.))
                .child(".chat"),
        )
        .child(div().mt(px(24.)).text_color(th.c.ink2).text_size(px(20.)).font_family(faces::SANS).child(t("auth_tagline")));

    let mut col = div()
        .flex()
        .flex_col()
        .w_full()
        .max_w(px(column))
        .mx_auto()
        .child(div().flex().justify_center().child(mascot(s.mood, s.look, th.mode, px(120.))));
    if let Some(title) = s.title {
        col = col.child(
            div()
                .mt(px(16.))
                .mb(px(32.))
                .flex()
                .flex_col()
                .items_center()
                .child(
                    div()
                        .text_color(th.c.ink)
                        .text_size(px(36.))
                        .line_height(relative(1.1))
                        .font_weight(FontWeight::BOLD)
                        .font_family(faces::SANS)
                        .child(SharedString::from(title)),
                )
                .when_some(s.lead, |d, lead| {
                    d.child(
                        div()
                            .mt(px(8.))
                            .text_color(th.c.ink2)
                            .font_family(faces::CONTENT)
                            .text_size(px(15.))
                            .line_height(relative(1.4))
                            .text_center()
                            .child(SharedString::from(lead)),
                    )
                }),
        );
    } else {
        col = col.child(div().h(px(24.)));
    }
    col = col.children(body).child(
        div().mt(px(40.)).flex().justify_center().text_size(px(12.5)).child(
            ui::link("licenses", t("auth_licenses"), cx).on_click(move |_, window, cx| on_licenses(window, cx)),
        ),
    );

    // The backdrop: the accent's glow (radial-gradient(40% 50% at 72% 45%, accent-tint, transparent 70%)) and the
    // duvet's folds down the right, drifting 24 px up and back over 18 s.
    let (tint_hex, tint_alpha) = hex_alpha(th.c.accent_tint);
    let glow = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" preserveAspectRatio="none" width="400" height="400"><defs><radialGradient id="g" cx="72" cy="45" r="1" gradientUnits="userSpaceOnUse" gradientTransform="translate(72 45) scale(40 50) translate(-72 -45)"><stop offset="0" stop-color="{tint_hex}" stop-opacity="{tint_alpha}"/><stop offset="0.7" stop-color="{tint_hex}" stop-opacity="0"/></radialGradient></defs><rect width="100" height="100" fill="url(#g)"/></svg>"##
    );
    let (ink_hex, _) = hex_alpha(th.c.ink);
    // w-[min(560px,60%)], the window's height, the drawing sliced to cover it (xMaxYMid slice).
    let fold_w = (width * 0.6).min(560.);
    let fold_h = height;
    let paths: String = (0..16)
        .map(|i| {
            let x = 40.0 + i as f32 * 26.0;
            let a = 18.0 + (i % 4) as f32 * 6.0;
            format!(
                r#"<path d="M {x} -20 C {} 160, {} 320, {} 480 S {} 800, {} 960"/>"#,
                x + a, x - a, x + a * 0.6, x - a, x + a * 0.4
            )
        })
        .collect();
    let folds = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 480 940" preserveAspectRatio="xMaxYMid slice" width="{fw}" height="{fh}" fill="none" stroke="{ink_hex}" stroke-width="1" stroke-opacity="0.07">{paths}</svg>"##,
        fw = fold_w.round(),
        fh = fold_h.round(),
    );
    let backdrop = div()
        .absolute()
        .inset_0()
        .child(crate::ui::svg_image::svg_image(&glow).absolute().inset_0().size_full())
        .child(
            div()
                .absolute()
                .right_0()
                .top_0()
                .w(px(fold_w))
                .h(px(fold_h))
                .child(crate::ui::svg_image::svg_image(&folds).size_full())
                .moving(
                    "auth-drift",
                    gpui::Animation::new(std::time::Duration::from_secs(18)).repeat().with_easing(gpui::ease_in_out),
                    |d, delta| {
                        // alternate: up over the first half, back over the second.
                        let up = if delta < 0.5 { delta * 2. } else { (1. - delta) * 2. };
                        d.top(px(-24. * up))
                    },
                ),
        );

    div()
        .relative()
        .size_full()
        .bg(th.c.bg)
        .child(backdrop)
        .child(div()
        .id("auth-scene")
        .absolute()
        .inset_0()
        .overflow_y_scroll()
        .text_color(th.c.ink)
        .font_family(faces::SANS)
        .child(
            div()
                .min_h(px(height))
                .w_full()
                .max_w(px(1120.))
                .mx_auto()
                .flex()
                .items_center()
                .gap(px(if two_columns { 64. } else { 32. }))
                .px(px(if two_columns { 48. } else { 24. }))
                .py(px(if two_columns { 48. } else { 32. }))
                .when(two_columns, |d| d.child(brand))
                .child(div().flex().flex_col().w(px(column)).flex_shrink_0().when(!two_columns, |d| d.w_full()).child(col)),
        )
        )
}

/// A colour as `#rrggbb` and its alpha, for an SVG's fill and opacity.
fn hex_alpha(c: gpui::Hsla) -> (String, f32) {
    let rgb = c.to_rgb();
    (
        format!("#{:02x}{:02x}{:02x}", (rgb.r * 255.).round() as u8, (rgb.g * 255.).round() as u8, (rgb.b * 255.).round() as u8),
        rgb.a,
    )
}


