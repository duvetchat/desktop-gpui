//! ui/Tooltip.svelte: the tip's dark pill, 12 px medium text, with its keys dimmed after it.
use gpui::{Context, FontWeight, IntoElement, ParentElement, Render, SharedString, Styled, Window, div, px, relative};

use crate::theme::{faces, theme};

pub struct Tooltip(pub SharedString, pub Option<SharedString>);

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = theme(cx);
        // tip-in, and tip-out once GPUI no longer shows it (#400).
        div().pl(px(6.)).pt(px(6.)).child(crate::motion::surface(
            crate::motion::Surface::Tip,
            "tip",
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .max_w(px(320.))
                .px(px(8.))
                .py(px(5.))
                .rounded(px(8.))
                .bg(th.c.tip_bg)
                .text_color(th.c.tip_ink)
                .shadow(th.shadow.float.clone())
                .font_family(faces::SANS)
                .text_size(px(12.))
                .line_height(relative(1.2))
                .font_weight(FontWeight::MEDIUM)
                .child(div().truncate().child(self.0.clone()))
                .children(self.1.clone().map(|k| div().text_color(th.c.tip_dim).child(k))),
        ))
    }
}

/// A `.tooltip(…)` builder for a text and, optionally, its keys.
pub fn tip(text: impl Into<SharedString>, keys: Option<&str>) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView + 'static {
    let text = text.into();
    let keys = keys.map(|k| SharedString::from(k.to_string()));
    move |_, cx| gpui::AppContext::new(cx, |_| Tooltip(text.clone(), keys.clone())).into()
}
