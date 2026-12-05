//! settings/recipes.ts's SELECT and recipes.ts's pillClass. A native `<select>`, which the source draws as a 36 px
//! field on the secondary fill with the system's chevron, is here a field that opens a menu of its options under it,
//! the chosen one ticked; a pill is a chip for one choice of several.
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, SharedString,
    Stateful, StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder, px,
};

use super::focus::{FocusStop, Stop};
use crate::theme::{radius, theme};

/// SELECT: the field, its box kept in `bounds` for the menu that opens under it.
pub fn select_field(id: impl Into<ElementId>, text: impl Into<SharedString>, bounds: Rc<Cell<Bounds<Pixels>>>, cx: &App) -> Stop<Stateful<gpui::Div>> {
    let th = theme(cx);
    div()
        .id(id)
        .relative()
        .h(px(36.))
        .flex()
        .items_center()
        .pl(px(12.))
        .pr(px(32.))
        .rounded(radius::TILE)
        .bg(th.c.secondary_fill)
        .text_size(px(13.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(th.c.ink)
        .cursor_pointer()
        .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().size_full())
        .child(div().min_w_0().truncate().child(text.into()))
        .child(div().absolute().right(px(10.)).top_0().bottom_0().flex().items_center().child(super::lucide("chevron-down", 14., th.c.ink2)))
        // A tab stop, as a select is, marked by SELECT's own ring for the keyboard (ring-2 in the accent, right round it).
        .focus_stop(radius::TILE, None)
        .mark(super::ring(2., th.c.accent, radius::TILE))
}

/// The options' menu under the field, or over it where there's no room below, as Chromium opens a select's popup: each a
/// check item, the chosen one ticked; a press outside closes it.
pub fn select_menu(field: Bounds<Pixels>, options: Vec<AnyElement>, moves: Option<crate::motion::Surface>, on_dismiss: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> AnyElement {
    // As wide as its field, as a native select's list is: a strut inside the panel's 6 px padding.
    let mut items = vec![div().w(field.size.width - px(12.)).h(px(0.)).into_any_element()];
    items.extend(options);
    let under = super::floating::Anchor::new(field, super::floating::Side::Bottom, super::floating::Align::Start, px(4.));
    super::menu::popover_panel(super::menu::Place::Beside(under), items, moves, on_dismiss, cx).into_any_element()
}

/// pillClass: a 28 px chip, the chosen one in the chosen fill and its ink, the others raised.
pub fn pill(id: impl Into<ElementId>, label: impl Into<SharedString>, picked: bool, cx: &App) -> Stop<Stateful<gpui::Div>> {
    let th = theme(cx);
    div()
        .id(id)
        .h(px(28.))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(5.))
        .px(px(11.))
        .rounded(radius::TILE)
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .when(picked, |d| d.bg(th.c.chosen).text_color(th.c.chosen_ink))
        .when(!picked, |d| d.bg(th.c.pill).text_color(th.c.ink).shadow(th.shadow.raised.clone()))
        .child(label.into())
        // A tab stop, as Toggle.Root's button is.
        .focus_stop(radius::TILE, None)
}
