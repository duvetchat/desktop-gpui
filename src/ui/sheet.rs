//! ui/Sheet.svelte: a dialog in the window's middle on the floating card, over a scrim. Its title in the large serif,
//! the close button at its right, then its body and its foot (buttons, the first pushed left). Escape and a click on
//! the scrim close it.
use gpui::{
    AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, deferred, div, prelude::*, px, relative,
};

use crate::motion::{Surface, surface};
use crate::theme::{faces, theme};
use crate::ui::{self, Size};

pub struct SheetParts {
    pub title: SharedString,
    pub description: Option<SharedString>,
    pub body: Vec<AnyElement>,
    pub foot: Vec<AnyElement>,
    pub width: f32,
    /// What comes before the title (InteractionModal's bot avatar).
    pub lead: Option<AnyElement>,
    /// Whether a click on the scrim closes it: a form whose entries would be lost doesn't (interactOutsideBehavior).
    pub close_outside: bool,
}

pub fn sheet(parts: SheetParts, on_close: impl Fn(&mut Window, &mut App) + Clone + 'static, window: &Window, cx: &App) -> impl IntoElement {
    panel(parts, Some(on_close), window, cx)
}

/// Dialog.svelte's AlertDialog that only its buttons answer: no close button, and neither Esc nor a press outside
/// closes it (escapeKeydownBehavior "ignore").
pub fn alert(parts: SheetParts, window: &Window, cx: &App) -> impl IntoElement {
    panel(parts, None::<fn(&mut Window, &mut App)>, window, cx)
}

/// The same sheet in the window's own layer, not a deferred one: what's drawn after it lies over it, pictures too (a
/// deferred layer draws none), as the custom status dialog's emoji picker does. Nothing deferred may be open with it.
pub fn sheet_in_place(parts: SheetParts, on_close: impl Fn(&mut Window, &mut App) + Clone + 'static, window: &Window, cx: &App) -> gpui::AnyElement {
    scrim(parts, Some(on_close), window, cx).into_any_element()
}

fn panel(parts: SheetParts, on_close: Option<impl Fn(&mut Window, &mut App) + Clone + 'static>, window: &Window, cx: &App) -> impl IntoElement {
    deferred(scrim(parts, on_close, window, cx)).with_priority(900)
}

fn scrim(parts: SheetParts, on_close: Option<impl Fn(&mut Window, &mut App) + Clone + 'static>, window: &Window, cx: &App) -> gpui::Stateful<gpui::Div> {
    let closable = on_close.is_some();
    let on_close = move |w: &mut Window, cx: &mut App| {
        if let Some(close) = &on_close {
            close(w, cx);
        }
    };
    let th = theme(cx);
    let vp = window.viewport_size();
    let width = parts.width.min(f32::from(vp.width) - 48.);
    let close_key = on_close.clone();
    let close_scrim = on_close.clone();
    let close_button = on_close;
    let shadow = th.shadow.float.clone();
    let card = div()
        .id("sheet")
        .occlude()
        .w(px(width))
        .max_h(relative(0.84))
        .flex()
        .flex_col()
        .gap(px(12.))
        .rounded(px(24.))
        // FLOATING_CARD (#808): its edge is a border inside its box, so its padding is 1 px less and what's inside
        // stays put (#800).
        .p(px(15.))
        .relative()
        .bg(th.c.card)
        .shadow(shadow)
        .border_1()
        .border_color(th.c.line)
        .text_color(th.c.ink)
        .font_family(faces::SANS)
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .children(parts.lead)
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .font_family(faces::SERIF_LG)
                        .font_weight(FontWeight::NORMAL)
                        .text_size(px(21.))
                        .line_height(relative(1.2))
                        .child(parts.title),
                )
                .when(closable, |d| d.child(ui::icon_button("sheet-close", "x", Size::Md, false, false, move |_, w, cx| close_button(w, cx), cx))),
        )
        .when_some(parts.description, |d, desc| {
            d.child(div().mt(px(-6.)).text_color(th.c.ink2).text_size(px(13.)).child(desc))
        })
        .children(parts.body)
        .when(!parts.foot.is_empty(), |d| {
            d.child(div().mt(px(4.)).flex().flex_wrap().items_center().justify_end().gap(px(8.)).children(parts.foot))
        });
    div()
            .id("sheet-scrim")
            .absolute()
            .top_0()
            .left_0()
            .w(vp.width)
            .h(vp.height)
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .on_key_down(move |ev: &KeyDownEvent, w, cx| {
                if ev.keystroke.key == "escape" {
                    close_key(w, cx);
                }
            })
            .when(parts.close_outside, |d| d.on_click(move |_, w, cx| close_scrim(w, cx)))
            // The scrim and the card come and go each as its own (SCRIM's scrim-in and scrim-out, the card's sheet-in
            // and sheet-out), side by side as the source's overlay and content are: the scrim's fade isn't the card's.
            .child(surface(Surface::Scrim, "sheet-scrim-shade", div().absolute().top_0().left_0().size_full().bg(th.c.scrim)))
            .child(surface(Surface::Sheet, "sheet-card", card))
}

pub fn sheet_text(text: impl Into<SharedString>, cx: &App) -> Div {
    let th = theme(cx);
    div().text_color(th.c.ink2).font_family(faces::CONTENT).pb(px(4.)).text_size(px(14.)).line_height(relative(1.5)).child(text.into())
}
