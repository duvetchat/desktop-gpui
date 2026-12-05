//! ui/Menu.svelte and recipes.ts's MENU_PANEL and menuItemClass: the floating card, 224 to 320 wide, of 32 px items
//! that take the accent's tint under the pointer.
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Corner, DispatchPhase, ElementId, FontWeight, HitboxBehavior, InteractiveElement,
    IntoElement, MouseDownEvent, ParentElement, Pixels, Point, SharedString, StatefulInteractiveElement, Styled, Window,
    anchored, canvas, deferred, div, prelude::*, px, relative,
};

use super::floating::{Align, Anchor, Side, floating};
use crate::motion::{Surface, surface};
use super::focus::FocusStop;
use crate::theme::{radius, theme};

/// MENU_PANEL, beside what opens it (`at`): on the other side where its own has no room, as bits-ui places it. bits-ui's
/// ContextMenu and DropdownMenu (ui/ContextMenu.svelte, ui/Menu.svelte) lock the page's pointer events while open, so a
/// press outside one closes it and reaches nothing under it: not a dialog's scrim, a popover, a field, a button. Here a
/// layer of the window's size under the panel takes that press, runs `on_dismiss` and stops it there. The panel and a
/// submenu (sub_trigger's, inside the panel's tree) are drawn over the layer, so a press on them isn't one outside.
pub fn menu_panel(
    at: Anchor,
    items: Vec<AnyElement>,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    // A hitbox that blocks nothing: what's under the menu keeps its hover, as it did.
    let outside = canvas(
        |_, window, _| window.insert_hitbox(Bounds::new(Point::default(), window.viewport_size()), HitboxBehavior::Normal),
        move |_, layer, window, _| {
            window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && layer.is_hovered(window) {
                    on_dismiss(window, cx);
                    cx.stop_propagation();
                }
            })
        },
    )
    .absolute()
    .size_0();
    deferred(div().absolute().child(outside).child(floating(at).child(surface(Surface::Float, "menu-panel", panel(items, cx)))))
        // Above sheets (900): a menu opens from inside one (a thread's, Who reacted's).
        .with_priority(1000)
}

/// Where a popover's panel goes: beside what opens it, as bits-ui places a panel (`Beside`), or with its `corner` at a
/// point and kept 10 px inside the window (`At`), as Chromium places its media menu, which never changes sides.
pub enum Place {
    Beside(Anchor),
    At(Point<Pixels>, Corner),
}

/// MENU_PANEL's look for what isn't a bits-ui menu and locks nothing: a Popover (ComponentSelect's, the Audio output
/// popover), a select's list (Chromium's own popup, which a press outside closes and goes on, and which opens above
/// its field where there's no room below), Chromium's media menu. A press outside it runs `on_dismiss` and goes on to
/// what's under it. It comes and goes as `moves` says (#400).
pub fn popover_panel(
    at: Place,
    items: Vec<AnyElement>,
    moves: Option<Surface>,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let popover = panel(items, cx).on_mouse_down_out(move |_, window, cx| on_dismiss(window, cx));
    // A Popover's and a bits-ui Select's come and go as `moves` says; Chromium's own popups, a native select's list and
    // the media menu, neither.
    let popover = match moves {
        Some(kind) => surface(kind, "popover-panel", popover),
        None => popover.into_any_element(),
    };
    let placed = match at {
        Place::Beside(anchor) => floating(anchor).child(popover).into_any_element(),
        Place::At(position, corner) => anchored().position(position).anchor(corner).snap_to_window_with_margin(px(10.)).child(popover).into_any_element(),
    };
    // Above sheets (900): a select's options open from inside one.
    deferred(placed).with_priority(1000)
}

/// MENU_PANEL: the floating card (#808), 224 to 320 wide, of its items: its edge a border inside its box, its padding
/// 1 px less (#800).
fn panel(items: Vec<AnyElement>, cx: &App) -> gpui::Stateful<gpui::Div> {
    let th = theme(cx);
    div()
        .id("menu")
        .occlude()
        .relative()
        .min_w(px(224.))
        .max_w(px(320.))
        .p(px(5.))
        .rounded(radius::PANEL)
        .bg(th.c.card)
        .shadow(th.shadow.float.clone())
        .border_1()
        .border_color(th.c.line)
        .flex()
        .flex_col()
        .children(items)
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
    item(id, icon, label, keys, danger, disabled, on_click, cx).into_any_element()
}

/// A `<button>` in a menu item's look outside a menu (a profile's Kick and Ban): a tab stop, but while disabled, with no
/// ring, as menuItemClass's `outline-none` leaves none.
#[allow(clippy::too_many_arguments)]
pub fn menu_item_button(
    id: impl Into<ElementId>,
    icon: Option<&str>,
    label: impl Into<SharedString>,
    danger: bool,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    item(id, icon, label, None, danger, disabled, on_click, cx).focus_stop(radius::TILE, None).mark(div()).skip(disabled).into_any_element()
}

/// A menu item's element.
#[allow(clippy::too_many_arguments)]
fn item(
    id: impl Into<ElementId>,
    icon: Option<&str>,
    label: impl Into<SharedString>,
    keys: Option<&str>,
    danger: bool,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> gpui::Stateful<gpui::Div> {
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

/// An item with a face (an 18 px avatar) in its icon's slot, then its label, and the tick (15 px, accent text) after the
/// label while `checked`: StatusMenu's saved accounts, the one in use checked (#809).
pub fn face_item(
    id: impl Into<ElementId>,
    face: AnyElement,
    label: impl Into<SharedString>,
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
        .child(div().w(px(18.)).flex_none().flex().justify_center().child(face))
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
        .when(checked, |d| d.child(super::lucide("check", 15., th.c.accent_text).flex_none()))
        .into_any_element()
}

/// MenuSub's trigger: an item with a chevron, lit while its panel is open; the panel (`panel`, its items) opens beside
/// the menu, 2 px away, its first item level with this one: to the right, or to the left where the right has no room.
/// Hovering it opens it (`on_open`), as hovering another item of the menu closes it, which the caller does.
pub fn sub_trigger(
    id: impl Into<ElementId>,
    icon: Option<&str>,
    label: impl Into<SharedString>,
    open: bool,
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
        // A press inside it stops there, so the menu's click-outside doesn't close it.
        let sub = div()
            .id("menu-sub")
            .occlude()
            .relative()
            .min_w(px(224.))
            .max_w(px(320.))
            .p(px(5.))
            .rounded(radius::PANEL)
            .bg(th.c.card)
            .shadow(th.shadow.float.clone())
            .border_1()
            .border_color(th.c.line)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .children(panel);
        // MenuSub's place: beside the item, 8 px off (the item sits 6 px inside its panel, so 2 px past the menu's
        // side), its top 6 px over the item's for its own padding; on the item's left where its right has no room, and
        // kept 10 px inside the window. The item isn't laid out yet: a canvas notes where it's drawn, before the panel
        // is placed.
        let drawn = std::rc::Rc::new(std::cell::Cell::new(Bounds::default()));
        let noted = drawn.clone();
        let beside = Anchor { align_offset: px(-6.), ..Anchor::new(Bounds::default(), Side::Right, Align::Start, px(8.)) };
        item = item
            .child(canvas(move |b, _, _| noted.set(b), |_, _, _, _| {}).absolute().size_full())
            // No deferred of its own: the menu is deferred already, and GPUI can't defer within a deferred draw.
            .child(div().absolute().child(floating(beside).beside_drawn(drawn).child(surface(Surface::Float, "menu-sub-panel", sub))));
    }
    item.into_any_element()
}

/// MenuSeparator: a hairline with room above and below.
pub fn menu_separator(cx: &App) -> AnyElement {
    div().my(px(6.)).mx(px(8.)).h(px(1.)).bg(theme(cx).c.line).into_any_element()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::{Path, PathBuf};

    /// Every .rs file under `dir`, its text with LF line endings (a Windows checkout has CRLF).
    pub(crate) fn sources(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
                out.push((path, text));
            }
        }
    }

    /// The arguments of the call whose `(` is at `open`, to the `)` that closes it.
    pub(crate) fn call_at(text: &str, open: usize) -> &str {
        let mut depth = 0;
        for (i, c) in text[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        return &text[open..=open + i];
                    }
                }
                _ => {}
            }
        }
        &text[open..]
    }

    /// A press outside an open menu closes the menu alone, as bits-ui's lock of the page has it. menu_panel's layer
    /// takes the press after every other listener's capture phase and stops it, so no dialog's scrim, field or button
    /// under the menu takes it; it isn't a listener for a press outside the panel, which would run first and close
    /// the menu under a press on its submenu. And every popover's listener for a press outside it, which GPUI runs
    /// first (the capture phase, back to front, under the menu's), leaves that press to an open menu.
    #[test]
    fn a_press_outside_a_menu_closes_it_alone() {
        let menu = include_str!("menu.rs").replace("\r\n", "\n");
        let panel = &menu[menu.find("pub fn menu_panel(").unwrap()..menu.find("pub fn popover_panel(").unwrap()];
        assert!(panel.contains("cx.stop_propagation()"), "a press outside a menu goes on to what's under it");
        assert!(!panel.contains("on_mouse_down_out"), "a press on a menu's submenu closes the menu");
        let mut files = vec![];
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let mut listeners = 0;
        for (path, text) in &files {
            // popover_panel's own: what it draws isn't a bits-ui menu, and no menu opens over it.
            if path.ends_with(Path::new("ui").join("menu.rs")) {
                continue;
            }
            for (at, _) in text.match_indices(".on_mouse_down_out(") {
                let call = call_at(text, at + ".on_mouse_down_out".len());
                assert!(call.contains("a_menu_is_open()"), "{}: a press outside a menu over it closes it too: {call}", path.display());
                listeners += 1;
            }
        }
        assert!(listeners > 0, "no listener for a press outside a popover was found");
    }
}
