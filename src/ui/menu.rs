//! ui/Menu.svelte and recipes.ts's MENU_PANEL and menuItemClass: a glass panel, 224 to 320 wide, of 32 px items that
//! take the accent's tint under the pointer. GPUI has no backdrop blur: the glass is its fill alone, with its 1 px edge.
use gpui::{
    AnyElement, App, ClickEvent, Corner, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    Point, SharedString, StatefulInteractiveElement, Styled, Window, anchored, deferred, div, prelude::*, px, relative,
};

use crate::theme::{radius, theme};

/// MENU_PANEL, at `position` (window coordinates), its `corner` there; a click outside it runs `on_dismiss`.
pub fn menu_panel(
    position: Point<Pixels>,
    corner: Corner,
    items: Vec<AnyElement>,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let th = theme(cx);
    deferred(
        anchored().position(position).anchor(corner).snap_to_window_with_margin(px(10.)).child(
            div()
                .id("menu")
                .occlude()
                .relative()
                .min_w(px(224.))
                .max_w(px(320.))
                .p(px(6.))
                .rounded(radius::PANEL)
                // No backdrop blur in GPUI: the glass lies over the page's colour, as blurred content reads.
                .bg(th.c.bg)
                .child(div().absolute().inset_0().rounded(radius::PANEL).bg(th.c.glass_strong))
                .shadow(th.shadow.float.clone())
                .child(super::ring(1., th.c.glass_edge, radius::PANEL).top_0().left_0().right_0().bottom_0())
                .on_mouse_down_out(move |_, window, cx| on_dismiss(window, cx))
                .flex()
                .flex_col()
                .children(items),
        ),
    )
    .with_priority(1)
}

/// menuItemClass: an icon (16 px), its label, the keys after it.
#[allow(clippy::too_many_arguments)]
pub fn menu_item(
    id: impl Into<ElementId>,
    icon: Option<&str>,
    label: impl Into<SharedString>,
    keys: Option<&str>,
    danger: bool,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let th = theme(cx);
    let ink = if danger { th.c.danger } else { th.c.ink };
    let tint = th.c.accent_tint;
    div()
        .id(id)
        .min_h(px(32.))
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.))
        .py(px(6.))
        .pl(px(8.))
        .pr(px(10.))
        .rounded(radius::TILE)
        .text_size(px(13.))
        .line_height(relative(1.2))
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink)
        .when(disabled, |d| d.opacity(0.45))
        .when(!disabled, |d| d.cursor_pointer().hover(move |s| s.bg(tint)).on_click(on_click))
        .children(icon.map(|i| super::lucide(i, 16., ink)))
        .child(div().flex_1().min_w_0().child(label.into()))
        .children(keys.map(|k| div().text_size(px(11.5)).text_color(th.c.ink2).child(k.to_string())))
        .into_any_element()
}

/// MenuSeparator: a hairline with room above and below.
pub fn menu_separator(cx: &App) -> AnyElement {
    div().my(px(6.)).mx(px(8.)).h(px(1.)).bg(theme(cx).c.line).into_any_element()
}
