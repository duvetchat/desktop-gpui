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
//! order as tabindex -1 does (a tree's or a tab list's other rows), `ring_inside` draws a row's ring within it, and
//! `mark` shows another mark in the ring's place, where the source draws its own (a select's ring-2, focus-override).
//!
//! A dialog's or a menu's content keeps the focus as bits-ui's FocusScope does (#267): the focus goes into it as it
//! opens (`Opens`), a dialog's Tab and Shift+Tab walk its own stops alone, going round (`tab`), and the focus goes back
//! as it closes to what had it before it opened (`lost`). The root notes what has the focus as each frame starts
//! (`frame_starts`), and whether the keys are in use, which a menu opens on its first item for (`using_keys`).
//!
//! A radio group is one stop, its checked option, whose arrows move the focus and the check among its options
//! (`radio_keys`), and a list's arrows move the focus among its options (`list_keys`): its options are listed as they're
//! laid out (`Stop::listed`), for the group's keys to walk.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, DispatchPhase, Element, ElementId, FocusHandle, GlobalElementId, InspectorElementId,
    InteractiveElement, Interactivity, IntoElement, KeyDownEvent, Keystroke, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement, Pixels, Point, Size, StatefulInteractiveElement, StyleRefinement, Styled,
    WeakFocusHandle, Window, WindowId, canvas,
};

use crate::theme::theme;

thread_local! {
    /// Whether the keyboard moved the focus last: the root's note, which :focus-visible's ring goes by.
    static KEYED: Cell<bool> = const { Cell::new(false) };
    /// How many of the stops being painted have the keyboard's focus.
    static KEYED_IN: Cell<u32> = const { Cell::new(0) };
    /// IsUsingKeyboard (bits-ui): a key sets it, and a press or a move of the pointer clears it.
    static KEYS: Cell<bool> = const { Cell::new(false) };
    /// Where the pointer was last: a move that leaves it there isn't one.
    static POINTER: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
    /// The dialogs and menus open, the newest last (FocusScopeManager's stack).
    static OPEN: RefCell<Vec<Open>> = const { RefCell::new(Vec::new()) };
    /// What had the focus as the root's frames started (`frame_starts`).
    static STARTS: RefCell<Starts> = const { RefCell::new(Starts { window: None, before: None, last: None }) };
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
/// keyboard's, whose ring shows where it lands. While a dialog is open, the newest's own stops alone, going round them
/// past the window's stops round it (FocusScope's trap and loop); the dialog itself while it has none.
pub fn tab(back: bool, window: &mut Window, cx: &App) {
    note(true, window);
    step(back, window);
    let id = window.window_handle().window_id();
    let Some(trap) = OPEN.with(|o| o.borrow().iter().rev().filter(|o| o.window == id && o.trap).find_map(|o| o.scope.upgrade())) else {
        return;
    };
    let Some(at) = window.focused(cx) else { return };
    let next = |window: &mut Window| {
        step(back, window);
        window.focused(cx)
    };
    if land(window, at, next, |window: &Window, stop: &FocusHandle| trap.contains(stop, window)).is_none() {
        trap.focus(window);
    }
}

/// Tab in a menu (MenuContent's handleTabKeyDown): as the menu closes, the stop after what had the focus before the
/// menu `content` opened, or with Shift (`back`) the one before.
pub fn tab_from(content: &FocusHandle, back: bool, window: &mut Window, cx: &App) {
    let content = content.downgrade();
    let from = OPEN.with(|o| o.borrow().iter().find(|o| o.scope == content).and_then(|o| o.backs.iter().find_map(WeakFocusHandle::upgrade)));
    if let Some(from) = from {
        window.focus(&from);
    }
    tab(back, window, cx);
}

/// The window's own step: to its next tab stop, or the one before (`back`), going round.
fn step(back: bool, window: &mut Window) {
    if back {
        window.focus_prev();
    } else {
        window.focus_next();
    }
}

/// Where Tab lands in an open dialog: from where the window's own step put the focus (`at`), on through `step` while
/// it's outside the dialog (`inside`), the window's stops round it passed by. None once the steps come round to `at`
/// again, the dialog having no stop.
fn land<W, H: PartialEq + Clone>(w: &mut W, at: H, step: impl Fn(&mut W) -> Option<H>, inside: impl Fn(&W, &H) -> bool) -> Option<H> {
    let mut now = at.clone();
    while !inside(w, &now) {
        now = step(w)?;
        if now == at {
            return None;
        }
    }
    Some(now)
}

/// IsUsingKeyboard (bits-ui): whether a key came after the pointer's last press or move, as a menu opens on its first
/// item then.
pub fn using_keys() -> bool {
    KEYS.with(Cell::get)
}

/// A key came: the root hears each one first (its capture phase).
pub fn keys_used() {
    KEYS.with(|k| k.set(true));
}

/// What a dialog or a menu does with the focus as it opens (FocusScope's onOpenAutoFocus), unless what opened it put
/// the focus inside already (a field of its own, as the source's own onOpenAutoFocus does).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    /// Its first stop, else itself: a Dialog's or a Popover's content.
    First,
    /// Itself: an AlertDialog's content.
    Itself,
    /// Itself, or its first item while the keys are in use: a menu's content.
    Menu,
    /// Its first item while the keys are in use, else nothing: a submenu's content.
    Sub,
    /// Its first item, which `first` gives: a select's list on its chosen option, as Select.Content highlights it and
    /// Chromium's list shows it, and the media menu on its first item (SelectFirstItem).
    List,
}

/// A dialog or a menu open: its content's focus handle, which only its element keeps, so that it's gone once the
/// content isn't drawn; whether Tab stays inside it; and what had the focus before it opened, where the focus goes back
/// to as it closes, the first of them still drawn.
struct Open {
    window: WindowId,
    scope: WeakFocusHandle,
    trap: bool,
    backs: Vec<WeakFocusHandle>,
}

/// What had the focus as the root's frames started, in its window: as the last one did, and before it last moved.
struct Starts {
    window: Option<WindowId>,
    before: Option<WeakFocusHandle>,
    last: Option<WeakFocusHandle>,
}

/// As the root's frame starts: what has the focus is kept, with what had it before it last moved, for a dialog that
/// opens to hand it back to (`placed`); and the dialogs and menus that closed since with the focus elsewhere are let go,
/// those of the voice controls' window too, which hands the focus back to nothing.
pub fn frame_starts(window: &Window, cx: &App) {
    let id = window.window_handle().window_id();
    OPEN.with(|o| take_dead(&mut o.borrow_mut(), |o| o.scope.upgrade().is_none()));
    let now = window.focused(cx).map(|f| f.downgrade());
    STARTS.with(|s| {
        let mut s = s.borrow_mut();
        if s.window != Some(id) {
            *s = Starts { window: Some(id), before: None, last: None };
        }
        if s.last != now {
            s.before = s.last.take();
            s.last = now;
        }
    });
}

/// What a menu's content gives as its first item, once it's laid out.
pub type First = Box<dyn Fn() -> Option<FocusHandle>>;

/// A dialog or a menu drawn for the first time (`content`, its content's focus handle, which its element alone keeps):
/// the newest open, Tab staying inside it while `trap`. Once the frame is drawn, the focus goes into it as `opens` says,
/// a menu's `first` item being its first, and what had it before is kept to go back to while it `returns` (`placed`).
pub fn opened(content: &FocusHandle, opens: Opens, trap: bool, returns: bool, first: Option<First>, window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let scope = content.downgrade();
    OPEN.with(|o| o.borrow_mut().push(Open { window: id, scope: scope.clone(), trap, backs: Vec::new() }));
    window.defer(cx, move |window, cx| placed(scope, opens, returns, first, window, cx));
}

/// After a dialog's or a menu's first frame: what had the focus before it opened is kept, the first not inside it of
/// the focus now (where a menu it was opened from handed it back), what had it as the frame started, and what had it
/// before it last moved there (an opener that put it on a field of its own); then what had it before the dialogs and
/// menus that closed as it opened. None is kept unless it `returns`. The focus then goes into it as `opens` says,
/// unless it's inside already: a menu's items aren't tab stops (tabindex -1), so its first is the one `first` gives, a
/// dialog's the window's next stop.
fn placed(scope: WeakFocusHandle, opens: Opens, returns: bool, first: Option<First>, window: &mut Window, cx: &mut App) {
    let Some(content) = scope.upgrade() else { return };
    let id = window.window_handle().window_id();
    let (last, before) = STARTS.with(|s| {
        let s = s.borrow();
        if s.window == Some(id) { (s.last.clone(), s.before.clone()) } else { (None, None) }
    });
    let mut backs: Vec<WeakFocusHandle> = [window.focused(cx).map(|f| f.downgrade()), last, before]
        .into_iter()
        .flatten()
        .filter(|b| b.upgrade().is_some_and(|b| !content.contains(&b, window)))
        .take(1)
        .collect();
    backs.extend(gone(id));
    if !returns {
        backs.clear();
    }
    OPEN.with(|o| {
        if let Some(open) = o.borrow_mut().iter_mut().find(|o| o.scope == scope) {
            open.backs = backs;
        }
    });
    if content.contains_focused(window, cx) {
        return;
    }
    match opens {
        Opens::Itself => content.focus(window),
        Opens::Menu if !using_keys() => content.focus(window),
        Opens::Sub if !using_keys() => {}
        Opens::Menu | Opens::Sub | Opens::List => first.and_then(|first| first()).unwrap_or(content).focus(window),
        Opens::First => {
            // Its first stop: the window's next one after the content, which comes before all it holds.
            content.focus(window);
            window.focus_next();
            if !content.contains_focused(window, cx) {
                content.focus(window);
            }
        }
    }
}

/// This window's dialogs and menus that closed (their content's handle gone with it), let go: what each had the focus
/// before, the newest's first.
fn gone(id: WindowId) -> Vec<WeakFocusHandle> {
    OPEN.with(|o| take_dead(&mut o.borrow_mut(), |o| o.window == id && o.scope.upgrade().is_none())).into_iter().flat_map(|o| o.backs).collect()
}

/// The entries `dead` takes off `open`, the newest first; the others stay in their order.
fn take_dead<E>(open: &mut Vec<E>, dead: impl Fn(&E) -> bool) -> Vec<E> {
    let (mut gone, kept): (Vec<E>, Vec<E>) = open.drain(..).partition(|e| dead(e));
    *open = kept;
    gone.reverse();
    gone
}

/// The focus a dialog or a menu had as it closed goes back (FocusScope's onCloseAutoFocus): to what had it before it
/// opened, the first of its backs still drawn under `root` (the app's view), the newest's first when several closed at
/// once. The app's view asks as the focus goes from everything (GPUI's focus lost); false when none closed with it, or
/// none of their backs is drawn, for the root to take it.
pub fn lost(root: &FocusHandle, window: &mut Window, cx: &mut App) -> bool {
    let Some(back) = gone(window.window_handle().window_id()).iter().filter_map(WeakFocusHandle::upgrade).find(|b| root.contains(b, window)) else {
        return false;
    };
    window.focus(&back);
    // Moved as the frame is drawn, which draws none again by itself.
    window.defer(cx, |window, _| window.refresh());
    true
}

/// A dialog's content as bits-ui's Dialog and Popover keep theirs (`scope`).
pub struct Scope<E> {
    element: Option<E>,
    opens: Opens,
    returns: bool,
}

/// `content`, which has an id, as bits-ui's Dialog and Popover keep theirs (FocusScope, with its trap and loop): the
/// focus goes into it as it opens (`opens`), Tab and Shift+Tab walk its own stops alone while it's the newest open,
/// going round (`tab`), and the focus goes back as it closes to what had it before (`lost`). A press on it outside its
/// stops gives it the focus, as one on a dialog's content does (tabindex -1).
pub fn scope<E: Element + InteractiveElement>(content: E, opens: Opens) -> Scope<E> {
    Scope { element: Some(content), opens, returns: true }
}

impl<E> Scope<E> {
    /// Whether the focus goes back as it closes: not for a popover beside an anchor (MemberProfilePopover's
    /// onCloseAutoFocus), where the focus would act on what it was opened from (a message's text edits on Enter). The
    /// root takes it then, as the page's body has it.
    pub fn returns(mut self, returns: bool) -> Self {
        self.returns = returns;
        self
    }
}

/// What a dialog's content keeps from frame to frame, in its element's state: its focus handle, which goes with it.
struct Scoped(FocusHandle);

impl<E: Element + InteractiveElement> Element for Scope<E> {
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
        if let Some(id) = id {
            let (content, fresh) = window.with_element_state(id, |kept: Option<Scoped>, _| {
                let fresh = kept.is_none();
                let Scoped(content) = kept.unwrap_or_else(|| Scoped(cx.focus_handle()));
                ((content.clone(), fresh), Scoped(content))
            });
            if fresh {
                opened(&content, self.opens, true, self.returns, None, window, cx);
            }
            element = element.track_focus(&content);
        }
        Element::request_layout(self.element.insert(element), id, inspector_id, window, cx)
    }

    fn prepaint(&mut self, id: Option<&GlobalElementId>, inspector_id: Option<&InspectorElementId>, bounds: Bounds<Pixels>, request_layout: &mut Self::RequestLayoutState, window: &mut Window, cx: &mut App) -> Self::PrepaintState {
        Element::prepaint(self.element.as_mut().expect("laid out"), id, inspector_id, bounds, request_layout, window, cx)
    }

    fn paint(&mut self, id: Option<&GlobalElementId>, inspector_id: Option<&InspectorElementId>, bounds: Bounds<Pixels>, request_layout: &mut Self::RequestLayoutState, prepaint: &mut Self::PrepaintState, window: &mut Window, cx: &mut App) {
        Element::paint(self.element.as_mut().expect("laid out"), id, inspector_id, bounds, request_layout, prepaint, window, cx);
    }
}

impl<E: Element + InteractiveElement> IntoElement for Scope<E> {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

/// Whether the keyboard moved the focus last, which a focused stop shows its ring for.
pub fn keyed() -> bool {
    KEYED.with(Cell::get)
}

/// group-focus-within for the keyboard's focus: a focus handle, no tab stop, kept for `key` while it's drawn, for a
/// group's element to track, and whether the keys put the focus in it, which shows what the group's hover shows (a
/// row's or a picture's tools) round the stop Tab took there. A press keeps them as the pointer has them.
pub fn keyed_within(key: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> (FocusHandle, bool) {
    let handle = window.use_keyed_state(key, cx, |_, cx| cx.focus_handle()).read(cx).clone();
    let within = keyed() && handle.contains_focused(window, cx);
    (handle, within)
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
/// capture phase, first of all its listeners), wherever it lands, a menu or a dialog that keeps it included. A press,
/// or a move of the pointer, also ends the keys' use (`using_keys`).
pub fn presses() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |_, _, window, _| {
            window.on_mouse_event(|_: &MouseDownEvent, phase, window, _| {
                if phase == DispatchPhase::Capture {
                    KEYS.with(|k| k.set(false));
                    note(false, window);
                }
            });
            window.on_mouse_event(|ev: &MouseMoveEvent, phase, _, _| {
                if phase == DispatchPhase::Capture && POINTER.with(|p| p.replace(Some(ev.position))) != Some(ev.position) {
                    KEYS.with(|k| k.set(false));
                }
            });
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

/// A group's stops as they're laid out (`Stop::listed`), for the group's keys: each one's place among the group's
/// options, and its focus handle. The group's maker makes a new list each time it draws the group, which its stops fill
/// and its keys read.
pub type Stops = Rc<RefCell<Vec<(usize, FocusHandle)>>>;

/// The option a radio group's keys move the focus to among `count`, from the focused one (`at`): ↓ and → to the next,
/// ↑ and ← to the one before, going round whatever the group's orientation, and Home and End to the ends, as
/// RadioGroup.Item's keys walk its RovingFocusGroup (`both`, `loop`). A native radio's (`native`) take no Home nor End,
/// and no arrow with Ctrl, Alt or the platform's key (Chromium's RadioInputType). None for any other key.
pub fn radio_step(count: usize, at: usize, k: &Keystroke, native: bool) -> Option<usize> {
    let m = &k.modifiers;
    if native && (m.control || m.alt || m.platform || matches!(k.key.as_str(), "home" | "end")) {
        return None;
    }
    let key = match k.key.as_str() {
        "right" => "down",
        "left" => "up",
        key => key,
    };
    super::menu::menu_step(count, Some(at), key)
}

/// A radio group's keys, on the group, heard from its focused option: the arrows, Home and End (`radio_step`) check
/// another option (`pick`, given its place among the options) and give it the focus, the keyboard's, as RadioGroup.Item's
/// focus checks it and a native radio's simulated click does.
pub fn radio_keys(stops: &Stops, native: bool, pick: impl Fn(usize, &mut Window, &mut App) + 'static) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
    let stops = stops.clone();
    move |ev: &KeyDownEvent, window: &mut Window, cx: &mut App| {
        let step = {
            let stops = stops.borrow();
            let at = stops.iter().position(|(_, h)| h.is_focused(window));
            at.and_then(|at| radio_step(stops.len(), at, &ev.keystroke, native).map(|to| (to != at).then(|| stops[to].clone())))
        };
        let Some(moved) = step else { return };
        cx.stop_propagation();
        // A key to the focused option itself (Home on the first) moves nothing, as focus() on it fires nothing.
        let Some((option, handle)) = moved else { return };
        pick(option, window, cx);
        // The option keeps the focus whatever its check moved, as the source's never moves it (a picker's tab, whose
        // switch focuses its search here).
        focus_by_keys(&handle, window);
    }
}

/// A list's keys, on the list, heard from its focused option (ComponentSelect's optionKeys): the arrows, Home and End
/// give the focus to another option, the keyboard's, stopping at the ends (`list_step`).
pub fn list_keys(stops: &Stops) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
    let stops = stops.clone();
    move |ev: &KeyDownEvent, window: &mut Window, cx: &mut App| {
        let to = {
            let stops = stops.borrow();
            let at = stops.iter().position(|(_, h)| h.is_focused(window));
            at.and_then(|at| crate::shell::create_chooser::list_step(stops.len(), at, &ev.keystroke.key)).map(|to| stops[to].1.clone())
        };
        if let Some(to) = to {
            cx.stop_propagation();
            focus_by_keys(&to, window);
        }
    }
}

/// The focus to `handle`, moved by a key: its ring shows, as :focus-visible's does for a focus a key's handler moves.
pub fn focus_by_keys(handle: &FocusHandle, window: &mut Window) {
    handle.focus(window);
    note(true, window);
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
    /// What shows in the ring's place for the keyboard's focus (`mark`).
    mark: Option<AnyElement>,
    /// The group's stops it joins as it's laid out, and its place among the group's options (`listed`).
    listed: Option<(Stops, usize)>,
}

/// One small way to make an interactive element, one with an id, a tab stop.
pub trait FocusStop: Element + StatefulInteractiveElement + ParentElement {
    /// This element as a tab stop: Tab and Shift+Tab reach it in the window's order, and a press on it gives it the
    /// focus, as a press on a button does in a browser. While it has the focus, Enter and Space run its click, GPUI's
    /// own for a focused element with an id (on their release); the menu key and Shift+F10 open `menu`, its right-click
    /// menu, at its bottom left (`menu_press`); and :focus-visible's ring goes round its corners of `radius` while the
    /// keyboard put the focus there. An element that clips what overflows it clips its ring.
    fn focus_stop(self, radius: Pixels, menu: Option<OpenMenu>) -> Stop<Self> {
        Stop { element: Some(self), radius, menu, at: None, skipped: false, tab: true, inside: None, keyed: false, mark: None, listed: None }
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

    /// `mark` for the keyboard's focus in place of the ring, for an element the source marks its own way (focus-override):
    /// a select's ring-2 right round it, the sign-up's box. An absolute child, placed inside the element's border.
    pub fn mark(mut self, mark: impl IntoElement) -> Self {
        self.mark = Some(mark.into_any_element());
        self
    }

    /// The `index`th of a group's options: listed in `stops` as it's laid out, for the group's keys (`radio_keys`,
    /// `list_keys`), unless it's left out (`skip`), as a disabled option is none of theirs.
    pub fn listed(mut self, stops: &Stops, index: usize) -> Self {
        self.listed = Some((stops.clone(), index));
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
            if let Some((stops, index)) = &self.listed {
                stops.borrow_mut().push((*index, kept.handle.clone()));
            }
            self.keyed = kept.handle.is_focused(window) && keyed();
            if self.keyed {
                let accent = theme(cx).c.accent;
                element.extend([match (self.mark.take(), self.inside) {
                    (Some(mark), _) => mark,
                    (None, Some(border)) => super::focus_ring_inside(self.radius, border, accent).into_any_element(),
                    (None, None) => super::focus_ring(self.radius, accent).into_any_element(),
                }]);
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
    // 2 and 3), the dialogs keep Tab inside them and the menus take their keys (step 4, below and ui::menu), and mute's
    // and deafen's menus open from the menu key through `focus_stop`'s menu (step 5, #267). Tab and Shift+Tab walk the
    // stops, from the root on every page once nothing under the focus took them; Ctrl+Tab and Ctrl+Shift+Tab stay the
    // tabs' own. They put the ring on the stop they land on, a press takes it off, and only a change draws the window
    // again. A text field and a message box are stops (a disabled field isn't one, as a disabled <input> isn't), the
    // box's Shift+Tab its own as its Tab is; and a stop's Enter and Space are GPUI's own, which runs a focused element's
    // click as they're released. The root hears every key first, as the keys are in use from then on, and notes what has
    // the focus as each frame starts, for a dialog or a menu opening to hand it back to.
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
        keys_used();
        assert!(using_keys());
        KEYS.with(|k| k.set(false));
        let me = source(include_str!("focus.rs"));
        assert!(me.contains("pub fn tab(back: bool, window: &mut Window, cx: &App) {\n    note(true, window);\n    step(back, window);"));
        assert!(!source(include_str!("../shell/keyboard.rs")).contains("focus::hold("));
        let app = source(include_str!("../app.rs"));
        assert!(app.contains("crate::ui::focus::frame_starts(window, cx);\n        div()"));
        assert!(app.contains(".capture_key_down(|_: &gpui::KeyDownEvent, _, _| crate::ui::focus::keys_used())"));
        assert!(app.contains("if let Some(back) = crate::ui::focus::tab_key(&ev.keystroke) {\n                    cx.stop_propagation();\n                    crate::ui::focus::tab(back, window, cx);"));
        assert!(app.contains(".child(crate::ui::focus::presses())\n            .child(self.page.clone())"));
        let input = source(include_str!("text_input.rs"));
        assert!(input.contains("focus_handle: cx.focus_handle().tab_stop(true),"));
        assert!(input.contains("self.focus_handle = self.focus_handle.clone().tab_stop(!disabled);"));
        let message_box = source(include_str!("message_box.rs"));
        assert!(message_box.contains("focus_handle: cx.focus_handle().tab_stop(true),"));
        assert!(message_box.contains("KeyBinding::new(\"shift-tab\", ShiftTab, ctx),"));
        assert!(message_box.contains("crate::ui::focus::tab(false, window, cx);") && message_box.contains("crate::ui::focus::tab(true, window, cx);"));
        let div = source(include_str!("../../vendor/gpui/src/elements/div.rs"));
        let keys = &div[div.find("// Press enter, space to trigger click, when the element is focused.").unwrap()..];
        assert!(keys.contains("stroke.key.eq(\"enter\")") && keys.contains("stroke.key.eq(\"space\")") && keys.contains("!stroke.modifiers.modified()"));
    }

    // FocusScope's trap and loop (#267): Tab in an open dialog goes on from where the window's own step put the focus,
    // past the window's stops round the dialog, to the dialog's own, going round them both ways; a dialog with no stop
    // has none (it takes the focus itself).
    #[test]
    fn tab_in_a_dialog_lands_on_its_own_stops_going_round() {
        // The window's six stops in its order, going round; the dialog holds 3 and 4.
        let next = |at: &mut usize| {
            *at = (*at + 1) % 6;
            Some(*at)
        };
        let back = |at: &mut usize| {
            *at = (*at + 5) % 6;
            Some(*at)
        };
        let inside = |_: &usize, stop: &usize| (3..=4).contains(stop);
        let mut at = 5;
        assert_eq!(land(&mut at, 5, next, inside), Some(3), "Tab from its last stop goes round to its first");
        let mut at = 4;
        assert_eq!(land(&mut at, 4, next, inside), Some(4), "a step that lands inside it stays");
        let mut at = 2;
        assert_eq!(land(&mut at, 2, back, inside), Some(4), "Shift+Tab from its first stop goes round to its last");
        let mut at = 0;
        assert_eq!(land(&mut at, 0, next, |_: &usize, _: &usize| false), None, "no stop of its own");
        let mut at = 0;
        assert_eq!(land(&mut at, 0, |_: &mut usize| None, inside), None, "nothing has the focus");
    }

    // The dialogs and menus that closed are let go, the newest first, which a focus lost goes back from; the others stay
    // open in their order.
    #[test]
    fn closed_dialogs_are_let_go_the_newest_first() {
        let mut open = vec![1, 2, 3, 4, 5];
        assert_eq!(take_dead(&mut open, |e| e % 2 == 0), vec![4, 2]);
        assert_eq!(open, vec![1, 3, 5]);
        assert!(take_dead(&mut open, |_| false).is_empty());
        assert_eq!(open, vec![1, 3, 5]);
    }

    // bits-ui's Dialog, AlertDialog and Popover keep the focus (#267): a sheet's card, the settings' card, the switcher,
    // a picture's and a stream's viewer, and the popovers (the picker, the pins, a profile, the members, the calls) go
    // through `scope`. A Dialog's content takes its first stop as it opens, an AlertDialog's itself (Dialog.svelte, which
    // ConfirmDialog, Sign out, a device's removal, the account's deletion, a bucket's files and the recovery key draw as
    // the sheet), and a profile beside an anchor hands the focus back to nothing. The app's view hands the focus back as
    // it goes from everything (`lost`), before taking it itself; a menu's content keeps no trap.
    #[test]
    fn dialogs_and_popovers_keep_the_focus_and_hand_it_back() {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{p}: {e}")).replace("\r\n", "\n");
        let sheet = read("src/ui/sheet.rs");
        for (f, opens) in [("pub fn sheet(", "Opens::First"), ("pub fn dialog(", "Opens::Itself"), ("pub fn alert(", "Opens::Itself"), ("pub fn sheet_in_place(", "Opens::First")] {
            let body = &sheet[sheet.find(f).unwrap()..];
            assert!(body[..body.find("\n}\n").unwrap()].contains(opens), "{f}");
        }
        assert!(sheet.contains(".child(surface(Surface::Sheet, \"sheet-card\", scope(card, opens)))"));
        for (path, scoped) in [
            ("src/settings/frame.rs", "crate::ui::focus::scope(card, crate::ui::focus::Opens::First)"),
            ("src/shell/switcher.rs", "crate::ui::focus::scope(panel, crate::ui::focus::Opens::First)"),
            ("src/chat/image_preview.rs", "crate::ui::focus::scope(scope, crate::ui::focus::Opens::First)"),
            ("src/shell/stream_window.rs", "crate::ui::focus::scope(div().id(\"stream-full-screen-scope\").absolute().inset_0().child(viewer), crate::ui::focus::Opens::First)"),
            ("src/chat/picker.rs", "crate::ui::focus::scope(picker, crate::ui::focus::Opens::First)"),
            ("src/chat/pins.rs", "crate::ui::focus::scope(panel, crate::ui::focus::Opens::First)"),
            ("src/chat/profile.rs", "crate::ui::focus::scope(card, crate::ui::focus::Opens::First).returns(!anchored)"),
            ("src/chat/members.rs", "crate::ui::focus::scope(popover, crate::ui::focus::Opens::First)"),
            ("src/chat/calls.rs", "crate::ui::focus::scope(panel, crate::ui::focus::Opens::First)"),
        ] {
            assert!(read(path).contains(scoped), "{path}");
        }
        for path in ["src/chat/actions.rs", "src/settings/mod.rs", "src/settings/devices.rs", "src/settings/delete_account.rs", "src/settings/files.rs", "src/shell/e2e_gate.rs"] {
            assert!(read(path).contains("ui::sheet::dialog("), "{path}");
        }
        let profile = read("src/chat/profile.rs");
        assert_eq!(profile.matches("anchored: true").count(), 1, "open_profile: beside an anchor");
        assert!(profile.contains("for_request: None, anchored: false });"), "open_profile_below: a friend's row");
        assert!(read("src/chat/members.rs").contains("if let Some(p) = this.profile.as_mut() {\n                                    p.anchored = false;"), "a member's row");
        let me = read("src/ui/focus.rs");
        let code = &me[..me.find("#[cfg(test)]").unwrap()];
        assert!(code.contains("opened(&content, self.opens, true, self.returns, None, window, cx);"));
        assert!(code.contains("if !returns {\n        backs.clear();\n    }"));
        assert!(read("src/ui/menu.rs").contains("focus::opened(&kept.handle, opens, false, true, "));
        assert!(read("src/shell/mod.rs").contains("if !crate::ui::focus::lost(&this.focus, window, cx) {\n                this.focus.focus(window);\n            }"));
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
    // list's other rows out of Tab's order (tabindex -1), `menu` is its right-click and the menu key's, a row's ring
    // goes inside its edge (FOCUS_RING_INSET: 2 px over its border, round its corners), and step 3's `mark` shows in the
    // ring's place where the source draws its own mark (a select's ring-2).
    #[test]
    fn a_stop_is_its_element_with_its_kind_of_stop() {
        use gpui::{Length, div, px};
        let mut row = div().id("row").focus_stop(px(10.), None);
        assert!(!row.skipped && row.tab && row.inside.is_none() && row.mark.is_none() && row.menu.is_none() && row.listed.is_none() && row.radius == px(10.));
        row = row.listed(&Stops::default(), 3);
        assert!(row.listed.as_ref().is_some_and(|(_, index)| *index == 3), "one of a group's options (step 6)");
        row = row.skip(true).tab_stop(false).ring_inside(px(1.)).ring_radius(px(12.)).w(px(40.)).child(div());
        assert!(row.skipped && !row.tab && row.inside == Some(px(1.)) && row.radius == px(12.));
        assert_eq!(Styled::style(&mut row).size.width, Some(px(40.).into()));
        row = row.mark(crate::ui::ring(2., gpui::black(), px(9.)));
        assert!(row.mark.is_some());
        assert!(row.menu(|_, _, _| {}).menu.is_some());
        let mut ring = crate::ui::focus_ring_inside(px(10.), px(1.), gpui::black());
        let style = Styled::style(&mut ring);
        let over: Option<Length> = Some(px(-1.).into());
        assert_eq!([style.inset.top, style.inset.right, style.inset.bottom, style.inset.left], [over; 4]);
        assert_eq!(style.corner_radii.top_left, Some(px(10.).into()));
        assert_eq!(style.border_widths.top, Some(px(2.).into()));
    }

    // #338's step 3 (#267): the rest of what the source can focus is a stop too, with the source's own mark. A link (an
    // `<a>`, or an auth-link button) rings square. A checkbox (a native one, or Checkbox.Root) rings round its border, 2
    // px out; one inside a row that toggles it (a `<label>`) runs the row's toggle on its own keyboard click alone, as
    // the pointer's press reaches the row and GPUI gives Enter and Space to the focused element alone. A switch
    // (Switch.Root's button) and a quiet danger button are left out while disabled. A select rings itself with SELECT's
    // ring-2, right round it; a pill (Toggle.Root) and a settings nav item are plain stops; the settings' slider (a range
    // input) takes its own keys, its ring round its 4 px track, while the deafen menu's bar takes them through its menu;
    // and a toast's buttons and a licence's row are stops.
    #[test]
    fn links_checkboxes_switches_selects_and_sliders_are_stops_with_the_sources_marks() {
        fn body<'a>(src: &'a str, head: &str) -> &'a str {
            let from = src.find(head).unwrap_or_else(|| panic!("{head}"));
            &src[from..from + src[from..].find("\n}\n").unwrap()]
        }
        let ui = source(include_str!("mod.rs"));
        assert!(body(&ui, "pub fn link(").ends_with(".focus_stop(px(0.), None)"));
        assert!(body(&ui, "pub fn checkbox(").ends_with(".focus_stop(px(7.), None)\n        .mark(focus_ring(px(7.), t.c.accent).inset(px(-5.)))"));
        assert!(body(&ui, "pub fn toggle(").ends_with(".focus_stop(px(12.), None)\n        .skip(disabled)"));
        assert!(body(&ui, "pub fn keyed_click(").contains("if ev.is_keyboard() {\n            toggle(ev, window, cx);"));
        let select = source(include_str!("select.rs"));
        assert!(body(&select, "pub fn select_field(").ends_with(".focus_stop(radius::TILE, None)\n        .mark(super::ring(2., th.c.accent, radius::TILE))"));
        assert!(body(&select, "pub fn pill(").ends_with(".focus_stop(radius::TILE, None)"));
        let slider = source(include_str!("slider.rs"));
        let stop = body(&slider, "pub fn slider(");
        assert!(stop.contains(".focus_stop(px(2.), None)") && stop.contains("if let Some(v) = key_value(ev.keystroke.key.as_str(), value, min, max, 1.) {"));
        assert!(!body(&slider, "pub fn slider_wide(").contains("focus_stop"), "the deafen menu's bar");
        let recipes = source(include_str!("../settings/recipes.rs"));
        assert!(body(&recipes, "pub fn nav_item(").ends_with(".focus_stop(radius::TILE, None)"));
        assert!(body(&recipes, "pub fn danger_quiet_button(").ends_with(".focus_stop(radius::TILE, None)\n        .skip(disabled)"));
        let toast = source(include_str!("toast.rs"));
        assert_eq!(toast.matches(".focus_stop(px(6.), None)").count(), 2, "a toast's action and its ×");
        let licenses = source(include_str!("../licenses.rs"));
        assert_eq!(licenses.matches(".focus_stop(px(0.), None)").count(), 2, "a licence's row and the page's way back");
        // Each labelled checkbox (and a role's colour well) runs its row's toggle on its keyboard click; the move dialog's,
        // the device's and the file list's select all are left out while their source's are disabled.
        for (file, src, labelled) in [
            ("reset_password.rs", source(include_str!("../auth/reset_password.rs")), 1),
            ("e2e_gate.rs", source(include_str!("../shell/e2e_gate.rs")), 1),
            ("devices.rs", source(include_str!("../settings/devices.rs")), 1),
            ("transfers.rs", source(include_str!("../settings/transfers.rs")), 2),
            ("settings/files.rs", source(include_str!("../settings/files.rs")), 1),
            ("space_settings/files.rs", source(include_str!("../space_settings/files.rs")), 1),
            ("roles.rs", source(include_str!("../space_settings/roles.rs")), 2),
            ("interaction_modal.rs", source(include_str!("../chat/interaction_modal.rs")), 3),
        ] {
            assert_eq!(src.matches("ui::keyed_click(").count(), labelled, "{file}");
        }
        assert!(source(include_str!("../settings/devices.rs")).contains("ui::checkbox(\"device-lost-box\", lost, cx).skip(busy)"));
        let transfers = source(include_str!("../settings/transfers.rs"));
        assert!(transfers.contains("ui::checkbox(\"pick-all-box\", all, cx).when(disabled, |d| d.opacity(0.45)).skip(disabled)"));
        assert!(transfers.contains("on, cx).skip(starting).on_click(ui::keyed_click(") && transfers.contains(".h(px(38.)).w_full().skip(starting)"));
    }

    // Step 3 across the window: each control keeps the source's place in Tab's order. The message box's + comes before
    // the box, the picker's button and send after it, and a suggestion's row picks it on its keyboard click; the call
    // panel's controls go as the source's MediaPanel draws them, mute and deafen among them (MediaButton's Tooltip
    // trigger keeps tabindex 0, a held one too). The separators take the source's keys: the sidebar's edge and the
    // stream window's corner move 16 px on the arrows (keySidebarResize, keyResize: left and up make the window wider),
    // the call stage's edge on up and down (keyStageResize). A tile, a stream window and a notice are stops with their
    // menus, the window opening its place on Enter and Space alone (a press is its drag's), the folded notices reached
    // from the newest, their first, which fans them out for the others in their order, and what shows while the
    // focus is in them (group-focus-within) shows for the keys too: a pin's Jump and Unpin, the window's bar, the stack,
    // and a picture's tools in the settings (`keyed_within`).
    #[test]
    fn the_rest_of_the_windows_controls_are_stops_in_the_sources_order() {
        let composer = source(include_str!("../chat/composer.rs"));
        let field = &composer[composer.find("pub fn field(").unwrap()..composer.find("impl AppView").unwrap()];
        assert_eq!(field.matches(".focus_stop(").count(), 4, "voice note, send, the picker's button and +");
        let order: Vec<usize> = [".child(plus)", ".child(input.clone())", ".child(smile)", ".child(last)"].iter().map(|c| field.find(c).unwrap()).collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
        let menu = &composer[composer.find("pub fn menu(").unwrap()..composer.find("pub fn field(").unwrap()];
        assert!(menu.contains("row.on_click(ui::keyed_click(") && menu.contains(".focus_stop(radius::TILE, None)"));
        let panel = source(include_str!("../shell/voice_panel.rs"));
        let at: Vec<usize> = ["vp-signal", "vp-place", "vp-pop-out", "vp-leave", "vp-mic", "vp-mic-pick", "vp-deafen", "vp-noise", "vp-camera", "vp-screen"]
            .iter()
            .map(|id| panel.find(&format!("\"{id}\"")).unwrap_or_else(|| panic!("{id}")))
            .collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}");
        for part in [
            ".focus_stop(px(10.), None)\n                    .mark(ui::focus_ring(px(10.), th.c.accent).rounded_r(px(7.)))\n                    .menu(cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {",
            "crate::voice::toggle_deafen()).focus_stop(px(10.), None))",
        ] {
            assert!(panel.contains(part), "panel: {part}");
        }
        let shell = source(include_str!("../shell/mod.rs"));
        for part in [
            "\"left\" => -16.,",
            "\"right\" => 16.,",
            "this.sidebar_prefs.width = prefs::clamp_sidebar(this.sidebar_prefs.width + by);",
            ".focus_stop(px(0.), None)\n                            .mark(div().absolute().inset_0().bg(th.c.accent))",
        ] {
            assert!(shell.contains(part), "shell: {part}");
        }
        let stream = source(include_str!("../shell/stream_window.rs"));
        for part in [
            "\"left\" | \"up\" => true,",
            "\"right\" | \"down\" => false,",
            "stream_window_size(width + if wider { SIZE_STEP } else { -SIZE_STEP }, f32::from(vp.width), f32::from(vp.height));",
            "if !ev.is_keyboard() {\n                                return;\n                            }",
            ".focus_stop(px(16.), None)\n                        .mark(ui::focus_ring(px(16.), th.c.accent).inset(px(-5.)))",
            ".when(self.streams.eye.as_ref().is_some_and(|e| e.key == \"stream-window\") || focus_in, |d| d.visible())",
        ] {
            assert!(stream.contains(part), "stream: {part}");
        }
        let room = source(include_str!("../chat/voice_room.rs"));
        for part in [
            "\"up\" => -crate::shell::stream_window::SIZE_STEP,",
            "\"down\" => crate::shell::stream_window::SIZE_STEP,",
            "crate::shell::stream_window::clamp_call_stage_height(STAGE_DRAWN.with(|c| c.get()) + step)",
        ] {
            assert!(room.contains(part), "room: {part}");
        }
        let tiles = source(include_str!("../chat/voice_tiles.rs"));
        for part in [
            ".child(el)\n        .focus_stop(radius, None)",
            ".menu(tile_menu(scope, tile, person, call, connected, tiles, cx.entity().downgrade()))\n        .into_any_element()",
        ] {
            assert!(tiles.contains(part), "tiles: {part}");
        }
        let notices = source(include_str!("../shell/notices.rs"));
        for part in [
            ".focus_stop(px(17.), None)\n                    .mark(ui::ring(2., th.c.accent, px(17.)))",
            "let stack = if self.notices.hovered || focus.contains_focused(window, cx) {",
            "let card = self.notice_card(notice, i, i > 0, &st, &th, cx);",
        ] {
            assert!(notices.contains(part), "notices: {part}");
        }
        assert_eq!(notices.matches(".skip(behind)").count(), 2, "a folded notice behind the newest");
        let pins = source(include_str!("../chat/pins.rs"));
        for part in [
            "let (row_focus, focus_in) = ui::focus::keyed_within(SharedString::from(format!(\"pin-focus-{}\", m.id)), window, cx);",
            ".track_focus(&row_focus)",
            ".group_hover(group.clone(), |s| s.visible())\n                            .when(focus_in, |d| d.visible())",
        ] {
            assert!(pins.contains(part), "pins: {part}");
        }
        // A picture's tools in the settings, under the pointer alone before, show for the keys' focus in them too.
        for (file, src, groups, tools) in [
            ("developer.rs", source(include_str!("../settings/developer.rs")), 1, 1),
            ("webhooks.rs", source(include_str!("../space_settings/webhooks.rs")), 2, 2),
            ("overview.rs", source(include_str!("../space_settings/overview.rs")), 1, 2),
        ] {
            assert_eq!(src.matches("ui::focus::keyed_within(").count(), groups, "{file}");
            assert_eq!(src.matches(".when(within, |d| d.opacity(1.))").count(), tools, "{file}");
        }
        let me = source(include_str!("focus.rs"));
        let code = &me[..me.find("#[cfg(test)]").unwrap()];
        assert!(code.contains("let within = keyed() && handle.contains_focused(window, cx);"));
    }

    // Step 6: a radio group's arrows, Home and End move the focus and the check among its options, going round either
    // way whatever its orientation, with any modifier (RadioGroup.Item's RovingFocusGroup, `both` and its loop); a native
    // radio's arrows alone, with neither Ctrl, Alt nor the platform's key (RadioInputType). Each group's options join its
    // stops as they're laid out, a disabled one left out, and its keys check an option before they give it the focus,
    // which stays there whatever the check moved: the Segmented tracks, the theme's and the layout's cards, the sidebar's
    // switch, the picker's tabs and the share-history ranges as bits-ui's, a modal's radios as a browser's.
    #[test]
    fn a_radio_groups_arrows_move_the_focus_and_the_check_among_its_options() {
        for (k, at, to) in [
            ("down", 0, 1),
            ("right", 0, 1),
            ("up", 1, 0),
            ("left", 1, 0),
            ("down", 3, 0),
            ("right", 3, 0),
            ("up", 0, 3),
            ("left", 0, 3),
            ("home", 2, 0),
            ("end", 1, 3),
            ("shift-down", 0, 1),
            ("ctrl-right", 0, 1),
        ] {
            assert_eq!(radio_step(4, at, &key(k), false), Some(to), "{k} from {at}");
        }
        for k in ["pageup", "pagedown", "tab", "enter", "space", "a"] {
            assert_eq!(radio_step(4, 1, &key(k), false), None, "{k}");
        }
        assert_eq!(radio_step(1, 0, &key("down"), false), Some(0), "the only option");
        for (k, at, to) in [("down", 3, 0), ("right", 1, 2), ("up", 0, 3), ("left", 2, 1), ("shift-up", 2, 1)] {
            assert_eq!(radio_step(4, at, &key(k), true), Some(to), "a native radio's {k} from {at}");
        }
        for k in ["home", "end", "ctrl-down", "alt-up", "cmd-right", "pagedown"] {
            assert_eq!(radio_step(4, 1, &key(k), true), None, "a native radio's {k}");
        }
        let me = source(include_str!("focus.rs"));
        let code = &me[..me.find("#[cfg(test)]").unwrap()];
        assert!(code.contains("if let Some((stops, index)) = &self.listed {\n                stops.borrow_mut().push((*index, kept.handle.clone()));"));
        let keys = &code[code.find("pub fn radio_keys(").unwrap()..code.find("pub fn list_keys(").unwrap()];
        assert!(keys.find("pick(option, window, cx);").unwrap() < keys.find("focus_by_keys(&handle, window);").unwrap());
        assert!(code.contains("pub fn focus_by_keys(handle: &FocusHandle, window: &mut Window) {\n    handle.focus(window);\n    note(true, window);"));
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{p}: {e}")).replace("\r\n", "\n");
        for (path, native, listed, groups) in [
            ("src/settings/app_media.rs", false, ".listed(&stops, i),", 2),
            ("src/shell/sidebar.rs", false, ".listed(&stops, i),", 1),
            ("src/chat/picker.rs", false, ".listed(&stops, i),", 1),
            ("src/chat/conversation.rs", false, ".listed(&stops, i),", 1),
            ("src/chat/interaction_modal.rs", true, ".listed(&stops, j)", 1),
        ] {
            let src = read(path);
            // Its code: conversation.rs has a test module of its own before it.
            let code = &src[..src.find("mod tests {").unwrap_or(src.len())];
            assert_eq!(code.matches(&format!("ui::focus::radio_keys(&stops, {native}, ")).count(), groups, "{path}");
            assert_eq!(code.matches(listed).count(), groups, "{path}");
        }
    }

    // Step 6: a list's arrows, Home and End move the focus among its options, stopping at its ends (optionKeys): a
    // message's select (ComponentSelect, a Popover that keeps the focus, whose search's ↓ goes to its first option) and
    // a command's options, which are one. A select's list and the media menu take theirs as a menu's do (ui::menu).
    #[test]
    fn a_lists_arrows_move_the_focus_among_its_options() {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{p}: {e}")).replace("\r\n", "\n");
        let select = read("src/chat/component_select.rs");
        for part in [
            ".on_key_down(ui::focus::list_keys(&stops));",
            ".skip(disabled)\n                    .listed(&stops, i)",
            "if let Some(first) = first.filter(|_| ev.keystroke.key == \"down\") {",
            "let panel = ui::focus::scope(panel, ui::focus::Opens::First);",
        ] {
            assert!(select.contains(part), "component_select: {part}");
        }
        let command = read("src/chat/command_mode.rs");
        assert!(command.contains("menu::option_button(SharedString::from(format!(\"cmd-choice-{i}\")), label, &stops, i,"));
        assert!(command.contains("menu::Keys::Popover(stops)"));
        let menu = read("src/ui/menu.rs");
        assert!(menu.contains("let panel = panel.on_key_down(focus::list_keys(&stops)).on_key_down("));
        assert!(menu.contains("focus::scope(panel, Opens::First).into_any_element()"));
        let me = source(include_str!("focus.rs"));
        assert!(me.contains("Opens::Menu | Opens::Sub | Opens::List => first.and_then(|first| first()).unwrap_or(content).focus(window),"));
    }
}
