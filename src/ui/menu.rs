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
    // Above sheets (900): a select's options open from inside one.
    .with_priority(1000)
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
        .children(icon.map(|i| icon_slot(i, if danger { ink } else { th.c.ink2 })))
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
        .children(keys.map(|k| div().pl(px(12.)).text_size(px(11.5)).font_weight(FontWeight::NORMAL).text_color(th.c.ink2).child(k.to_string())))
        .into_any_element()
}

/// MenuItem's icon slot: 18 px wide, the glyph 16 px, in ink2 (a danger item's in its own colour).
fn icon_slot(icon: &str, ink: gpui::Hsla) -> gpui::Div {
    div().w(px(18.)).flex_none().flex().justify_center().child(super::lucide(icon, 16., ink))
}

/// MenuItem with `checked`: a checkbox item, its tick (15 px, accent text) in the icon's place, or after the label when
/// it has an icon. `on_click` runs without closing the menu when the caller keeps it open (closeOnSelect false).
pub fn check_item(
    id: impl Into<ElementId>,
    icon: Option<&str>,
    label: impl Into<SharedString>,
    checked: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let th = theme(cx);
    let tint = th.c.accent_tint;
    let tick = th.c.accent_text;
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
        .text_color(th.c.ink)
        .cursor_pointer()
        .hover(move |s| s.bg(tint))
        .on_click(on_click)
        .map(|d| match icon {
            Some(i) => d.child(icon_slot(i, th.c.ink2)),
            None => d.child(div().w(px(18.)).flex_none().flex().justify_center().when(checked, |d| d.child(super::lucide("check", 15., tick)))),
        })
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
        .when(icon.is_some() && checked, |d| d.child(super::lucide("check", 15., tick).flex_none()))
        .into_any_element()
}

/// A checkbox item with a hint under its label (MenuItem's `hint`), its tick in the icon's place.
pub fn check_item_hint(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    checked: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let th = theme(cx);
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
        .text_color(th.c.ink)
        .cursor_pointer()
        .hover(move |s| s.bg(tint))
        .on_click(on_click)
        .child(div().w(px(18.)).flex_none().flex().justify_center().when(checked, |d| d.child(super::lucide("check", 15., th.c.accent_text))))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(div().truncate().child(label.into()))
                .child(div().text_size(px(11.)).line_height(relative(1.2)).font_weight(FontWeight::NORMAL).text_color(th.c.ink2).child(hint.into())),
        )
        .into_any_element()
}

/// MenuSub's trigger: an item with a chevron, lit while its panel is open; the panel (`panel`, its items) opens beside
/// the menu, 2 px away, its first item level with this one: to the right, or to the left (`left`) at the window's
/// edge. Hovering it opens it (`on_open`), as hovering another item of the menu closes it, which the caller does.
#[allow(clippy::too_many_arguments)]
pub fn sub_trigger(
    id: impl Into<ElementId>,
    icon: Option<&str>,
    label: impl Into<SharedString>,
    open: bool,
    left: bool,
    panel: Vec<AnyElement>,
    on_open: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let th = theme(cx);
    let tint = th.c.accent_tint;
    let on_open = std::rc::Rc::new(on_open);
    let hover_open = on_open.clone();
    let mut item = div()
        .id(id)
        .relative()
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
        .text_color(th.c.ink)
        .cursor_pointer()
        .hover(move |s| s.bg(tint))
        .when(open, |d| d.bg(tint))
        .on_hover(move |on, window, cx| {
            if *on {
                hover_open(window, cx);
            }
        })
        .on_click(move |_, window, cx| on_open(window, cx))
        .children(icon.map(|i| icon_slot(i, th.c.ink2)))
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
        .child(super::lucide("chevron-right", 14., th.c.ink2).flex_none());
    if open {
        // Beside the menu: the item sits 6 px inside its panel, so the panel goes 6 + 2 px past the item's side and 6 px
        // up, for its own padding. A press inside it stops there, so the menu's click-outside doesn't close it.
        let sub = div()
            .id("menu-sub")
            .occlude()
            .relative()
            .min_w(px(224.))
            .max_w(px(320.))
            .p(px(6.))
            .rounded(radius::PANEL)
            .bg(th.c.bg)
            .child(div().absolute().inset_0().rounded(radius::PANEL).bg(th.c.glass_strong))
            .shadow(th.shadow.float.clone())
            .child(super::ring(1., th.c.glass_edge, radius::PANEL).top_0().left_0().right_0().bottom_0())
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .children(panel);
        // Anchored at the item's side, and kept 10 px inside the window as bits-ui's collision padding keeps it: near the
        // window's bottom the panel moves up rather than run past it.
        let sub = div()
            .absolute()
            .top(px(-6.))
            .when(!left, |d| d.left(gpui::relative(1.)))
            .when(left, |d| d.right(gpui::relative(1.)))
            // No deferred of its own: the menu is deferred already, and GPUI can't defer within a deferred draw.
            .child(
                anchored()
                    .anchor(if left { Corner::TopRight } else { Corner::TopLeft })
                    .snap_to_window_with_margin(px(10.))
                    .child(div().when(!left, |d| d.pl(px(8.))).when(left, |d| d.pr(px(8.))).child(sub)),
            );
        item = item.child(sub);
    }
    item.into_any_element()
}

/// MenuSeparator: a hairline with room above and below.
pub fn menu_separator(cx: &App) -> AnyElement {
    div().my(px(6.)).mx(px(8.)).h(px(1.)).bg(theme(cx).c.line).into_any_element()
}
