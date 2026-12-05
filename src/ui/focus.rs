//! The keyboard's focus (#338): Tab and Shift+Tab walk the window's tab stops in the order the window draws them
//! (GPUI's tab order), going round at the ends, as a page's Tab walks its focusable elements in the document's order.
//! The window's root takes them on every page (app.rs) once nothing under the focus has: the message list walks its own
//! rows and bars first (#316), and the message box picks a suggestion with them.
//!
//! A focused element shows :focus-visible's ring (app.css: the accent's 2 px outline, 2 px out) only where the keyboard
//! put the focus. GPUI doesn't say how the focus came, so the root notes it as Chromium's heuristic does: Tab and
//! Shift+Tab set the note, and any press clears it, a focus moved after either keeping it.
//!
//! `focus_stop` makes an element one of the stops, as a button is one in a browser: its focus handle is kept by the
//! window from frame to frame, in the element's state under its whole id (an element's own id repeats across the panes,
//! which its whole id tells apart), and goes with it; its ring shows for the keyboard's focus; Enter and Space run its
//! click; and the menu key opens its right-click menu at it. The stop is still the element for its maker's callers,
//! who style it and add to it as before. `skip` leaves out a disabled one, `tab_stop(false)` keeps one out of Tab's
//! order as tabindex -1 does (a tree's or a tab list's other rows), and `ring_inside` draws a row's ring within it.
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, DispatchPhase, Element, ElementId, FocusHandle, GlobalElementId, InspectorElementId,
    InteractiveElement, Interactivity, IntoElement, Keystroke, LayoutId, MouseButton, MouseDownEvent, ParentElement, Pixels,
    Size, StatefulInteractiveElement, StyleRefinement, Styled, Window, canvas,
};

use crate::theme::theme;

thread_local! {
    /// Whether the keyboard moved the focus last: the root's note, which :focus-visible's ring goes by.
    static KEYED: Cell<bool> = const { Cell::new(false) };
    /// Whether a dialog or a menu holds Tab: the app's view notes it as each key comes (layer_key), and the root clears
    /// it as each frame starts, which a page with no dialogs (signing in) keeps.
    static HELD: Cell<bool> = const { Cell::new(false) };
    /// How many of the stops being painted have the keyboard's focus.
    static KEYED_IN: Cell<u32> = const { Cell::new(0) };
}

/// Whether what's being painted is inside a stop the keyboard put the focus on (:focus-visible), where a picture moves
/// while motion is reduced, as under the pointer (ui::picture's `Picture`, #399).
pub fn keyed_focus_in() -> bool {
    KEYED_IN.with(Cell::get) > 0
}

/// Tab (`Some(false)`) or Shift+Tab (`Some(true)`), with neither Ctrl, Alt nor the platform's key: Ctrl+Tab and
/// Ctrl+Shift+Tab step through the tabs, and the system has the others.
pub fn tab_key(k: &Keystroke) -> Option<bool> {
    let m = &k.modifiers;
    (k.key == "tab" && !m.control && !m.alt && !m.platform).then_some(m.shift)
}

/// Tab's move: the focus to the window's next tab stop, or with Shift (`back`) to the one before, going round, as the
/// keyboard's, whose ring shows where it lands. None while a dialog or a menu holds Tab (`hold`).
pub fn tab(back: bool, window: &mut Window) {
    if HELD.with(Cell::get) {
        return;
    }
    note(true, window);
    if back {
        window.focus_prev();
    } else {
        window.focus_next();
    }
}

/// Tab and Shift+Tab move the focus nowhere while `held`, a dialog or a menu open, as before the window had tab stops:
/// a Tab there would leave it for the stops behind. A box's Tab still picks the suggestion its menu has. Until step 4
/// keeps the focus inside them.
pub fn hold(held: bool) {
    HELD.with(|h| h.set(held));
}

/// Whether the keyboard moved the focus last, which a focused stop shows its ring for.
pub fn keyed() -> bool {
    KEYED.with(Cell::get)
}

/// The root's note that the keyboard moved the focus, or that a press came: a change draws the window again, its cached
/// parts too, so that the ring shows or goes where the focus stayed.
fn note(keyboard: bool, window: &mut Window) {
    if noted(keyboard) {
        window.refresh();
    }
}

/// The note set as `keyboard` says; whether it changed.
fn noted(keyboard: bool) -> bool {
    KEYED.with(|k| k.replace(keyboard) != keyboard)
}

/// The root's ear for presses: any press in the window clears the keyboard's note, before anything can stop it (the
/// capture phase, first of all its listeners), wherever it lands, a menu or a dialog that keeps it included.
pub fn presses() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |_, _, window, _| {
            window.on_mouse_event(|_: &MouseDownEvent, phase, window, _| {
                if phase == DispatchPhase::Capture {
                    note(false, window);
                }
            })
        },
    )
    .absolute()
    .size_0()
}

/// What opens a stop's right-click menu: the handler its right-click runs, given the press.
pub type OpenMenu = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;

/// The menu key's press on a stop that has the focus: Shift+F10 or the context-menu key (default_menu's detector) is a
/// press of the right button at the stop's bottom left, kept inside the window, where Chromium's keyboard `contextmenu`
/// event puts it; the menu's handler opens it there, as it opens a right-click's at the pointer (floating's pointer
/// anchor). None for any other key.
pub fn menu_press(k: &Keystroke, at: Bounds<Pixels>, view: Size<Pixels>) -> Option<MouseDownEvent> {
    use crate::chat::default_menu::{is_menu_key, key_menu_point};
    is_menu_key(k).then(|| MouseDownEvent { button: MouseButton::Right, position: key_menu_point(at, view), click_count: 1, ..Default::default() })
}

/// What a stop keeps from frame to frame, in the window's state of its element: its focus handle, and where it was laid
/// out last, which its menu opens at.
#[derive(Clone)]
struct Kept {
    handle: FocusHandle,
    at: Rc<Cell<Bounds<Pixels>>>,
}

/// An element made a tab stop (`FocusStop::focus_stop`).
pub struct Stop<E> {
    element: Option<E>,
    radius: Pixels,
    menu: Option<OpenMenu>,
    at: Option<Rc<Cell<Bounds<Pixels>>>>,
    /// Left out (`skip`): the element alone, which nothing focuses.
    skipped: bool,
    /// Whether Tab reaches it (`tab_stop`).
    tab: bool,
    /// Its border, while its ring goes inside its edge (`ring_inside`).
    inside: Option<Pixels>,
    /// Whether the keyboard put the focus on it, as it was laid out: the pictures inside it move then (`keyed_focus_in`).
    keyed: bool,
}

/// One small way to make an interactive element, one with an id, a tab stop.
pub trait FocusStop: Element + StatefulInteractiveElement + ParentElement {
    /// This element as a tab stop: Tab and Shift+Tab reach it in the window's order, and a press on it gives it the
    /// focus, as a press on a button does in a browser. While it has the focus, Enter and Space run its click, GPUI's
    /// own for a focused element with an id (on their release); the menu key and Shift+F10 open `menu`, its right-click
    /// menu, at its bottom left (`menu_press`); and :focus-visible's ring goes round its corners of `radius` while the
    /// keyboard put the focus there. An element that clips what overflows it clips its ring.
    fn focus_stop(self, radius: Pixels, menu: Option<OpenMenu>) -> Stop<Self> {
        Stop { element: Some(self), radius, menu, at: None, skipped: false, tab: true, inside: None, keyed: false }
    }
}

impl<E: Element + StatefulInteractiveElement + ParentElement> FocusStop for E {}

impl<E: InteractiveElement> Stop<E> {
    /// No stop while `skip`: neither Tab nor a press gives it the focus, as none gives it to a disabled button, nor to
    /// what a list walks with keys of its own (a message's bar, #316).
    pub fn skip(mut self, skip: bool) -> Self {
        self.skipped = skip;
        self
    }

    /// FOCUS_RING_INSET (recipes.ts): its ring inside its edge, a row's or a tab's, whose neighbours would cover one
    /// outside it. `border` is the width of its border, inside which an absolute child is placed.
    pub fn ring_inside(mut self, border: Pixels) -> Self {
        self.inside = Some(border);
        self
    }

    /// Its ring round corners of `radius`, for a caller that rounds the element otherwise than its maker did
    /// (AuthSubmit's 12 px).
    pub fn ring_radius(mut self, radius: Pixels) -> Self {
        self.radius = radius;
        self
    }

    /// Its right-click menu: `open`, its right-click's handler, which the menu key and Shift+F10 also run while it has
    /// the focus, at its bottom left (`menu_press`).
    pub fn menu(mut self, open: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static) -> Self {
        let open: OpenMenu = Rc::new(open);
        self.menu = Some(open.clone());
        self.on_mouse_down(MouseButton::Right, move |ev, window, cx| open(ev, window, cx))
    }
}

impl<E: Element + StatefulInteractiveElement + ParentElement> Element for Stop<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.element.as_ref().and_then(Element::id)
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.element.as_ref().and_then(Element::source_location)
    }

    fn request_layout(&mut self, id: Option<&GlobalElementId>, inspector_id: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, Self::RequestLayoutState) {
        let mut element = self.element.take().expect("an element is laid out once a frame");
        if let Some(id) = id.filter(|_| !self.skipped) {
            let kept = window.with_element_state(id, |kept: Option<Kept>, _| {
                let kept = kept.unwrap_or_else(|| Kept { handle: cx.focus_handle().tab_stop(true), at: Rc::default() });
                (kept.clone(), kept)
            });
            element = element.track_focus(&kept.handle.clone().tab_stop(self.tab));
            self.keyed = kept.handle.is_focused(window) && keyed();
            if self.keyed {
                let accent = theme(cx).c.accent;
                element.extend([match self.inside {
                    Some(border) => super::focus_ring_inside(self.radius, border, accent),
                    None => super::focus_ring(self.radius, accent),
                }
                .into_any_element()]);
            }
            if let Some(open) = self.menu.clone() {
                let (handle, at) = (kept.handle.clone(), kept.at.clone());
                element = element.on_key_down(move |ev, window, cx| {
                    // The stop's own key: what has the focus inside it has its own.
                    if !handle.is_focused(window) {
                        return;
                    }
                    if let Some(press) = menu_press(&ev.keystroke, at.get(), window.viewport_size()) {
                        cx.stop_propagation();
                        open(&press, window, cx);
                    }
                });
            }
            self.at = Some(kept.at);
        }
        Element::request_layout(self.element.insert(element), id, inspector_id, window, cx)
    }

    fn prepaint(&mut self, id: Option<&GlobalElementId>, inspector_id: Option<&InspectorElementId>, bounds: Bounds<Pixels>, request_layout: &mut Self::RequestLayoutState, window: &mut Window, cx: &mut App) -> Self::PrepaintState {
        if let Some(at) = &self.at {
            at.set(bounds);
        }
        Element::prepaint(self.element.as_mut().expect("laid out"), id, inspector_id, bounds, request_layout, window, cx)
    }

    fn paint(&mut self, id: Option<&GlobalElementId>, inspector_id: Option<&InspectorElementId>, bounds: Bounds<Pixels>, request_layout: &mut Self::RequestLayoutState, prepaint: &mut Self::PrepaintState, window: &mut Window, cx: &mut App) {
        KEYED_IN.with(|n| n.set(n.get() + u32::from(self.keyed)));
        Element::paint(self.element.as_mut().expect("laid out"), id, inspector_id, bounds, request_layout, prepaint, window, cx);
        KEYED_IN.with(|n| n.set(n.get() - u32::from(self.keyed)));
    }
}

impl<E: Element + StatefulInteractiveElement + ParentElement> IntoElement for Stop<E> {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

// The element's own styles, listeners and children, as its maker's callers give them, before it's laid out.
impl<E: Styled> Styled for Stop<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        Styled::style(self.element.as_mut().expect("styled before it's laid out"))
    }
}

impl<E: InteractiveElement> InteractiveElement for Stop<E> {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.element.as_mut().expect("built before it's laid out").interactivity()
    }

    /// tabindex -1 while not `tab_stop`: Tab passes it by, and a press still gives it the focus, as one of a tree's
    /// rows or a tab list's tabs, which are one stop between them.
    fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab = tab_stop;
        self
    }
}

impl<E: StatefulInteractiveElement> StatefulInteractiveElement for Stop<E> {}

impl<E: ParentElement> ParentElement for Stop<E> {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        ParentElement::extend(self.element.as_mut().expect("built before it's laid out"), elements);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(k: &str) -> Keystroke {
        Keystroke::parse(k).expect("a keystroke")
    }

    fn source(s: &str) -> String {
        s.replace("\r\n", "\n")
    }

    // #338's basics, which the next steps build on: the window's buttons and rows become stops with `focus_stop` (steps
    // 2 and 3), the dialogs keep Tab inside them and the menus take the arrows (step 4), and mute's and deafen's menus
    // open from the menu key through `focus_stop`'s menu (step 5, #267). Tab and Shift+Tab walk the stops, from the
    // root on every page once nothing under the focus took them; Ctrl+Tab and Ctrl+Shift+Tab stay the tabs' own. They
    // put the ring on the stop they land on, a press takes it off, and only a change draws the window again. A text
    // field and a message box are stops (a disabled field isn't one, as a disabled <input> isn't), the box's Shift+Tab
    // its own as its Tab is; and a stop's Enter and Space are GPUI's own, which runs a focused element's click as
    // they're released. While a dialog, a sheet, a picker or a menu is open, Tab and Shift+Tab move the focus nowhere,
    // as before the window had stops, a box's Tab still picking its menu's suggestion: the app's view notes it with
    // each key, before anything hears the key, and the root clears it with each frame, so a page with no dialogs
    // (signing in) is never held. Step 4 replaces this with keeping the focus inside them.
    #[test]
    fn tab_walks_the_stops_and_the_keyboards_focus_shows_the_ring() {
        assert_eq!(tab_key(&key("tab")), Some(false));
        assert_eq!(tab_key(&key("shift-tab")), Some(true));
        for k in ["ctrl-tab", "ctrl-shift-tab", "alt-tab", "cmd-tab", "enter", "t"] {
            assert_eq!(tab_key(&key(k)), None, "{k}");
        }
        noted(false);
        assert!(noted(true), "Tab");
        assert!(keyed() && !noted(true), "Tab again changes nothing");
        assert!(noted(false), "a press");
        assert!(!keyed() && !noted(false));
        hold(true);
        assert!(HELD.with(Cell::get), "a dialog or a menu open");
        hold(false);
        assert!(!HELD.with(Cell::get));
        let me = source(include_str!("focus.rs"));
        assert!(me.contains("pub fn tab(back: bool, window: &mut Window) {\n    if HELD.with(Cell::get) {\n        return;\n    }\n    note(true, window);"));
        let keyboard = source(include_str!("../shell/keyboard.rs"));
        let layer = &keyboard[keyboard.find("fn layer_key(").unwrap()..];
        let held = layer.find("crate::ui::focus::hold(self.dialog_or_menu_open(cx));").unwrap();
        assert!(layer.find("self.close_message_menu(window, cx);").unwrap() < held);
        assert!(held < layer.find("if !self.layout.keyboard_navigation || typing(context) || self.dialog_or_menu_open(cx) {").unwrap());
        let app = source(include_str!("../app.rs"));
        assert!(app.contains("crate::ui::focus::hold(false);\n        div()"));
        assert!(app.contains("if let Some(back) = crate::ui::focus::tab_key(&ev.keystroke) {\n                    cx.stop_propagation();\n                    crate::ui::focus::tab(back, window);"));
        assert!(app.contains(".child(crate::ui::focus::presses())\n            .child(self.page.clone())"));
        let input = source(include_str!("text_input.rs"));
        assert!(input.contains("focus_handle: cx.focus_handle().tab_stop(true),"));
        assert!(input.contains("self.focus_handle = self.focus_handle.clone().tab_stop(!disabled);"));
        let message_box = source(include_str!("message_box.rs"));
        assert!(message_box.contains("focus_handle: cx.focus_handle().tab_stop(true),"));
        assert!(message_box.contains("KeyBinding::new(\"shift-tab\", ShiftTab, ctx),"));
        assert!(message_box.contains("crate::ui::focus::tab(false, window);") && message_box.contains("crate::ui::focus::tab(true, window);"));
        let div = source(include_str!("../../vendor/gpui/src/elements/div.rs"));
        let keys = &div[div.find("// Press enter, space to trigger click, when the element is focused.").unwrap()..];
        assert!(keys.contains("stroke.key.eq(\"enter\")") && keys.contains("stroke.key.eq(\"space\")") && keys.contains("!stroke.modifiers.modified()"));
    }

    // The menu key and Shift+F10 on a stop open its right-click menu as a press of the right button at its bottom left,
    // inside the window, which the menu's handler opens it at as it opens a right-click's at the pointer; no other key,
    // nor one with Ctrl or Alt, opens it. A stop keeps its handle and its place in its element's state, its ring shows
    // while it has the keyboard's focus, and its menu key is its own, not what has the focus inside it.
    #[test]
    fn the_menu_key_opens_a_stops_right_click_menu_at_its_bottom_left() {
        use gpui::{bounds, point, px, size};
        let view = size(px(800.), px(600.));
        let at = bounds(point(px(100.), px(100.)), size(px(50.), px(40.)));
        for k in ["menu", "shift-f10"] {
            let press = menu_press(&key(k), at, view).expect(k);
            assert_eq!((press.button, press.position, press.click_count), (MouseButton::Right, point(px(100.), px(140.)), 1), "{k}");
        }
        let corner = bounds(point(px(780.), px(590.)), size(px(50.), px(40.)));
        assert_eq!(menu_press(&key("menu"), corner, view).map(|p| p.position), Some(point(px(780.), px(599.))));
        for k in ["f10", "ctrl-menu", "alt-shift-f10", "enter", "space"] {
            assert!(menu_press(&key(k), at, view).is_none(), "{k}");
        }
        let me = source(include_str!("focus.rs"));
        let code = &me[..me.find("#[cfg(test)]").unwrap()];
        assert!(code.contains("let kept = window.with_element_state(id, |kept: Option<Kept>, _| {"));
        assert!(code.contains("element = element.track_focus(&kept.handle.clone().tab_stop(self.tab));"));
        assert!(code.contains("self.keyed = kept.handle.is_focused(window) && keyed();\n            if self.keyed {\n                let accent = theme(cx).c.accent;"));
        assert!(code.contains("if !handle.is_focused(window) {\n                        return;"));
    }

    // Step 2 (#267): a stop is still its element, which its maker's callers style, fill and listen on as before. `skip`
    // leaves out a disabled button and what a list walks with its own keys, `tab_stop(false)` keeps a tree's or a tab
    // list's other rows out of Tab's order (tabindex -1), `menu` is its right-click and the menu key's, and a row's ring
    // goes inside its edge (FOCUS_RING_INSET: 2 px over its border, round its corners).
    #[test]
    fn a_stop_is_its_element_with_its_kind_of_stop() {
        use gpui::{Length, div, px};
        let mut row = div().id("row").focus_stop(px(10.), None);
        assert!(!row.skipped && row.tab && row.inside.is_none() && row.menu.is_none() && row.radius == px(10.));
        row = row.skip(true).tab_stop(false).ring_inside(px(1.)).ring_radius(px(12.)).w(px(40.)).child(div());
        assert!(row.skipped && !row.tab && row.inside == Some(px(1.)) && row.radius == px(12.));
        assert_eq!(Styled::style(&mut row).size.width, Some(px(40.).into()));
        assert!(row.menu(|_, _, _| {}).menu.is_some());
        let mut ring = crate::ui::focus_ring_inside(px(10.), px(1.), gpui::black());
        let style = Styled::style(&mut ring);
        let over: Option<Length> = Some(px(-1.).into());
        assert_eq!([style.inset.top, style.inset.right, style.inset.bottom, style.inset.left], [over; 4]);
        assert_eq!(style.corner_radii.top_left, Some(px(10.).into()));
        assert_eq!(style.border_widths.top, Some(px(2.).into()));
    }
}
