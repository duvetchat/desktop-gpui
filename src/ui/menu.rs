//! ui/Menu.svelte and recipes.ts's MENU_PANEL and menuItemClass: the floating card, 224 to 320 wide, of 32 px items
//! that take the accent's tint while highlighted (`data-highlighted`), by the pointer or the keys (#329). A select's
//! list, the media menu and a Popover's options take their own keys (`Keys`, #338).
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Corner, DispatchPhase, Element, ElementId, FocusHandle, FontWeight, GlobalElementId,
    HitboxBehavior, Hsla, InspectorElementId, InteractiveElement, IntoElement, KeyDownEvent, KeyUpEvent, Keystroke, LayoutId,
    MouseDownEvent, ParentElement, Pixels, Point, ScrollHandle, SharedString, StatefulInteractiveElement, StyleRefinement,
    Styled, Window, anchored, canvas, deferred, div, prelude::*, px, relative,
};

use super::floating::{Align, Anchor, Side, floating};
use crate::motion::{Surface, surface};
use super::focus::{self, FocusStop, Opens};
use crate::theme::{radius, theme};

/// MENU_PANEL, beside what opens it (`at`): on the other side where its own has no room, as bits-ui places it. bits-ui's
/// ContextMenu and DropdownMenu (ui/ContextMenu.svelte, ui/Menu.svelte) lock the page's pointer events while open, so a
/// press outside one closes it and reaches nothing under it: not a dialog's scrim, a popover, a field, a button. Here a
/// layer of the window's size under the panel takes that press, runs `on_dismiss` and stops it there. The panel and a
/// submenu (sub_trigger's, inside the panel's tree) are drawn over the layer, so a press on them isn't one outside. Its
/// items take the keys (`Content`), and Esc and Tab close it with `on_dismiss` too.
pub fn menu_panel(
    at: Anchor,
    items: Vec<AnyElement>,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let on_dismiss: Act = Rc::new(on_dismiss);
    let content = Content { panel: Some(panel(items, cx)), kind: Kind::Menu, dismiss: Some(on_dismiss.clone()), close: None };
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
    deferred(div().absolute().child(outside).child(floating(at).child(surface(Surface::Float, "menu-panel", content))))
        // Above sheets (900): a menu opens from inside one (a thread's, Who reacted's).
        .with_priority(1000)
}

/// Where a popover's panel goes: beside what opens it, as bits-ui places a panel (`Beside`), or with its `corner` at a
/// point and kept 10 px inside the window (`At`), as Chromium places its media menu, which never changes sides.
pub enum Place {
    Beside(Anchor),
    At(Point<Pixels>, Corner),
}

/// What a popover's keys do (#338).
pub enum Keys {
    /// A select's list's (Select.Content's, Chromium's own select's): its options are a menu's items, the focus going to
    /// the chosen one as it opens (`Entry::chosen`), and the list scrolling to the option the keys move it to where it
    /// scrolls (`Some`, its scroll handle, its options its children).
    List(Option<ScrollHandle>),
    /// Chromium's media menu's (MediaControlPopupMenuElement): its items are a menu's, the focus going to its first.
    Media,
    /// A Popover's (ComponentSelect's, which a command's options open too): its options are stops, listed in the
    /// `Stops`, the focus going to its first as it opens and back as it closes, Tab going round them (FocusScope), the
    /// arrows, Home and End walking them (`focus::list_keys`), and Esc closing it.
    Popover(focus::Stops),
}

/// MENU_PANEL's look for what isn't a bits-ui menu and locks nothing: a Popover (ComponentSelect's, the Audio output
/// popover), a select's list (Chromium's own popup, which a press outside closes and goes on, and which opens above
/// its field where there's no room below), Chromium's media menu. A press outside it runs `on_dismiss` and goes on to
/// what's under it. It comes and goes as `moves` says (#400), and takes its keys as `keys` says.
pub fn popover_panel(
    at: Place,
    items: Vec<AnyElement>,
    moves: Option<Surface>,
    keys: Keys,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let on_dismiss: Act = Rc::new(on_dismiss);
    let outside = on_dismiss.clone();
    let panel = panel(items, cx).on_mouse_down_out(move |_, window, cx| outside(window, cx));
    let popover = match keys {
        Keys::List(scroll) => Content { panel: Some(panel), kind: Kind::List(scroll), dismiss: Some(on_dismiss), close: None }.into_any_element(),
        Keys::Media => Content { panel: Some(panel), kind: Kind::Media, dismiss: Some(on_dismiss), close: None }.into_any_element(),
        Keys::Popover(stops) => {
            let panel = panel.on_key_down(focus::list_keys(&stops)).on_key_down(move |ev: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    on_dismiss(window, cx);
                }
            });
            focus::scope(panel, Opens::First).into_any_element()
        }
    };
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
    let label: SharedString = label.into();
    entry(item(id, icon, label.clone(), keys, danger, disabled, on_click, cx), label, theme(cx).c.accent_tint).skip(disabled).into_any_element()
}

/// A `<button>` in a menu item's look outside a menu (a profile's Kick and Ban): a tab stop, but while disabled, with no
/// ring, as menuItemClass's `outline-none` leaves none, and the accent's tint under the pointer.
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
    let tint = theme(cx).c.accent_tint;
    item(id, icon, label, None, danger, disabled, on_click, cx)
        .when(!disabled, |d| d.hover(move |s| s.bg(tint)))
        .focus_stop(radius::TILE, None)
        .mark(div())
        .skip(disabled)
        .into_any_element()
}

/// ComponentSelect's option, a `<button role="option">`, in a menu item's look: a stop, the `index`th of its list's
/// `stops` (`Keys::Popover`), tinted under the pointer and while the keys put the focus there (focus-visible), its ring
/// inside its edge (-outline-offset-2).
pub fn option_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    stops: &focus::Stops,
    index: usize,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let tint = theme(cx).c.accent_tint;
    item(id, None, label, None, false, false, on_click, cx)
        .hover(move |s| s.bg(tint))
        .when(focus::keyed(), |d| d.focus(move |s| s.bg(tint)))
        .focus_stop(radius::TILE, None)
        .ring_inside(px(0.))
        .listed(stops, index)
        .into_any_element()
}

/// A menu item's element, which its maker tints.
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
        .when(!disabled, |d| d.cursor_pointer().on_click(on_click))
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
    let label: SharedString = label.into();
    let row = div()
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
        .on_click(on_click)
        .map(|d| match icon {
            Some(i) => d.child(icon_slot(i, th.c.ink2)),
            None => d.child(div().w(px(18.)).flex_none().flex().justify_center().when(checked, |d| d.child(super::lucide("check", 15., tick)))),
        })
        .child(div().flex_1().min_w_0().truncate().child(label.clone()))
        .when(icon.is_some() && checked, |d| d.child(super::lucide("check", 15., tick).flex_none()));
    // A select's chosen option, which its list opens on.
    entry(row, label, tint).chosen(checked).into_any_element()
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
    let label: SharedString = label.into();
    let row = div()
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
        .on_click(on_click)
        .child(div().w(px(18.)).flex_none().flex().justify_center().when(checked, |d| d.child(super::lucide("check", 15., th.c.accent_text))))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(div().truncate().child(label.clone()))
                .child(div().text_size(px(11.)).line_height(relative(1.2)).font_weight(FontWeight::NORMAL).text_color(th.c.ink2).child(hint.into())),
        );
    entry(row, label, tint).into_any_element()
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
    let label: SharedString = label.into();
    let row = div()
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
        .on_click(on_click)
        .child(div().w(px(18.)).flex_none().flex().justify_center().child(face))
        .child(div().flex_1().min_w_0().truncate().child(label.clone()))
        .when(checked, |d| d.child(super::lucide("check", 15., th.c.accent_text).flex_none()));
    entry(row, label, tint).into_any_element()
}

/// MenuSub's trigger: an item with a chevron, lit while its panel is open; the panel (`panel`, its items) opens beside
/// the menu, 2 px away, its first item level with this one: to the right, or to the left where the right has no room.
/// Hovering it opens it (`on_open`), as hovering another item of the menu closes it, which the caller does. From the
/// keys, →, Enter and Space open it, its first item taking the focus, and ← in it closes it (`on_close`), the focus
/// going back to the trigger (MenuSubTrigger's and MenuSubContent's keys, #329).
#[allow(clippy::too_many_arguments)]
pub fn sub_trigger(
    id: impl Into<ElementId>,
    icon: Option<&str>,
    label: impl Into<SharedString>,
    open: bool,
    panel: Vec<AnyElement>,
    on_open: impl Fn(&mut Window, &mut App) + 'static,
    on_close: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let th = theme(cx);
    let tint = th.c.accent_tint;
    let label: SharedString = label.into();
    let on_open: Act = Rc::new(on_open);
    let on_close: Act = Rc::new(on_close);
    let (hover_open, click_open) = (on_open.clone(), on_open.clone());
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
        .when(open, |d| d.bg(tint))
        .on_hover(move |on, window, cx| {
            if *on {
                hover_open(window, cx);
            }
        })
        .on_click(move |_, window, cx| click_open(window, cx))
        .children(icon.map(|i| icon_slot(i, th.c.ink2)))
        .child(div().flex_1().min_w_0().truncate().child(label.clone()))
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
        let sub = Content { panel: Some(sub), kind: Kind::Menu, dismiss: None, close: Some(on_close.clone()) };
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
    Entry { element: Some(item), label, tint, skipped: false, chosen: false, sub: Some((open, on_open, on_close)), handle: None }.into_any_element()
}

/// MenuSlider: a menu's slider, in percent, from 0 to `max` in steps of `step`: its name and value over its bar. The bar
/// is an item of the menu, so ↑ and ↓ reach it and leave it as any other, and the block is lit while it has the focus;
/// ←, →, Page Up and Page Down move it, and stop there, as ← would close a submenu. Nothing here closes the menu.
#[allow(clippy::too_many_arguments)]
pub fn menu_slider(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    value: f32,
    max: f32,
    step: f32,
    on_change: Rc<dyn Fn(f32, &mut Window, &mut App)>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id: ElementId = id.into();
    let handle = window.use_keyed_state((id.clone(), "focus"), cx, |_, cx| cx.focus_handle()).read(cx).clone();
    let (tint, ink2) = (theme(cx).c.accent_tint, theme(cx).c.ink2);
    let keys = on_change.clone();
    let bar = super::slider::slider_full(id, value, 0., max, step, on_change, window, cx).on_key_down(move |ev, window, cx| {
        if let Some(v) = slider_key(ev.keystroke.key.as_str(), value, max, step) {
            cx.stop_propagation();
            keys(v, window, cx);
        }
    });
    div()
        .rounded(radius::TILE)
        .when(handle.is_focused(window), |d| d.bg(tint))
        .flex()
        .flex_col()
        .gap(px(10.))
        .px(px(8.))
        .pt(px(8.))
        .pb(px(12.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(super::overline(label, cx).min_w_0().truncate())
                .child(div().flex_none().text_size(px(11.)).text_color(ink2).child(crate::i18n::format_percent(value as f64))),
        )
        // The range input is 4 px tall, its thumb past it. It has no words of its own, so typeahead never goes to it.
        .child(div().h(px(4.)).flex().items_center().child(entry(bar, "", gpui::transparent_black()).focused_by(handle)))
        .into_any_element()
}

/// The keys a menu's slider takes, and what each makes of its value: the range input's own, but those the menu has of its
/// items (↑, ↓, Home and End).
fn slider_key(key: &str, value: f32, max: f32, step: f32) -> Option<f32> {
    super::slider::key_value(key, value, 0., max, step).filter(|_| matches!(key, "left" | "right" | "pageup" | "pagedown"))
}

/// MenuSeparator: a hairline with room above and below.
pub fn menu_separator(cx: &App) -> AnyElement {
    div().my(px(6.)).mx(px(8.)).h(px(1.)).bg(theme(cx).c.line).into_any_element()
}

/// What a menu does on its own: a submenu's opening or closing, a menu's dismissal.
type Act = Rc<dyn Fn(&mut Window, &mut App)>;

/// A submenu's trigger as its menu's keys see it: whether its submenu is open, what opens it and what closes it.
type SubOpen = (bool, Act, Act);

/// A menu's items as its keys walk them, in the order they're drawn, listed anew as each frame lays them out.
type Items = Rc<RefCell<Vec<Listed>>>;

thread_local! {
    /// The menus being laid out, the innermost last: their content's focus handle, their items, which each `Entry`
    /// laid out inside one joins, and whether it's a bits-ui menu's (`Kind::Menu`).
    static LAYING_OUT: RefCell<Vec<(FocusHandle, Items, bool)>> = const { RefCell::new(Vec::new()) };
}

/// An item of a menu as its keys see it: its focus handle, its label, which typeahead reads, whether it's a select's
/// chosen option, and a submenu's trigger's submenu.
struct Listed {
    handle: FocusHandle,
    label: SharedString,
    chosen: bool,
    sub: Option<SubOpen>,
}

/// What a menu's typeahead has typed, and when it last typed (DOMTypeahead's search).
#[derive(Default)]
struct Typed {
    search: String,
    at: Option<Instant>,
}

/// How long typeahead keeps what was typed after the last key (DOMTypeahead's boxAutoReset).
const TYPEAHEAD_RESET: Duration = Duration::from_millis(1000);

/// What a menu's content is, which its keys go by (`menu_keys`).
#[derive(Clone)]
enum Kind {
    /// A bits-ui menu's or submenu's (MenuContent, MenuSubContent).
    Menu,
    /// A select's list (`Keys::List`).
    List(Option<ScrollHandle>),
    /// Chromium's media menu (`Keys::Media`).
    Media,
}

/// A menu's or a submenu's content (MenuContent, MenuSubContent), a select's list or the media menu (`kind`). The focus
/// goes into it as it opens: a menu's itself, or its first item while the keys are in use, a submenu's only then; a
/// select's list on its chosen option, the media menu on its first item (`focus::opened`); and back as it closes to what
/// had it before (`focus::lost`). Its keys are `menu_keys`: Esc closes it (`dismiss`), from a submenu too, and ←
/// closes a submenu (`close`).
struct Content<E> {
    panel: Option<E>,
    kind: Kind,
    dismiss: Option<Act>,
    close: Option<Act>,
}

/// What a menu's content keeps from frame to frame, in its element's state: its focus handle, which goes with it, its
/// items as last laid out, and its typeahead.
#[derive(Clone)]
struct ContentKept {
    handle: FocusHandle,
    items: Items,
    typed: Rc<RefCell<Typed>>,
}

impl<E: Element + InteractiveElement> Element for Content<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.panel.as_ref().and_then(Element::id)
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.panel.as_ref().and_then(Element::source_location)
    }

    fn request_layout(&mut self, id: Option<&GlobalElementId>, inspector_id: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, Self::RequestLayoutState) {
        let mut panel = self.panel.take().expect("an element is laid out once a frame");
        let Some(id) = id else {
            return Element::request_layout(self.panel.insert(panel), id, inspector_id, window, cx);
        };
        let (kept, fresh) = window.with_element_state(id, |kept: Option<ContentKept>, _| {
            let fresh = kept.is_none();
            let kept = kept.unwrap_or_else(|| ContentKept { handle: cx.focus_handle(), items: Rc::default(), typed: Rc::default() });
            ((kept.clone(), fresh), kept)
        });
        if fresh {
            let opens = match (&self.kind, self.dismiss.is_some()) {
                (Kind::Menu, true) => Opens::Menu,
                (Kind::Menu, false) => Opens::Sub,
                _ => Opens::List,
            };
            let (items, kind) = (kept.items.clone(), self.kind.clone());
            let first: focus::First = Box::new(move || {
                let items = items.borrow();
                // A select's list opens on its chosen option, scrolled to; the rest on their first item.
                let at = items.iter().position(|l| l.chosen && matches!(kind, Kind::List(_))).or((!items.is_empty()).then_some(0))?;
                if let Kind::List(Some(scroll)) = &kind {
                    scroll.scroll_to_item(at);
                }
                Some(items[at].handle.clone())
            });
            focus::opened(&kept.handle, opens, false, true, Some(first), window, cx);
        }
        kept.items.borrow_mut().clear();
        let typed = kept.typed.clone();
        panel = panel
            .track_focus(&kept.handle)
            .on_key_down(menu_keys(&kept, self.kind.clone(), self.dismiss.clone(), self.close.clone()))
            // MenuItem's Space picks nothing while a typeahead goes on: GPUI's click on its release waits on none.
            .capture_key_up(move |ev: &KeyUpEvent, window: &mut Window, _: &mut App| {
                if ev.keystroke.key == "space" && typing_ahead(&typed.borrow(), Instant::now()) {
                    window.prevent_default();
                }
            });
        LAYING_OUT.with(|o| o.borrow_mut().push((kept.handle, kept.items, matches!(self.kind, Kind::Menu))));
        let laid = Element::request_layout(self.panel.insert(panel), Some(id), inspector_id, window, cx);
        LAYING_OUT.with(|o| o.borrow_mut().pop());
        laid
    }

    fn prepaint(&mut self, id: Option<&GlobalElementId>, inspector_id: Option<&InspectorElementId>, bounds: Bounds<Pixels>, request_layout: &mut Self::RequestLayoutState, window: &mut Window, cx: &mut App) -> Self::PrepaintState {
        Element::prepaint(self.panel.as_mut().expect("laid out"), id, inspector_id, bounds, request_layout, window, cx)
    }

    fn paint(&mut self, id: Option<&GlobalElementId>, inspector_id: Option<&InspectorElementId>, bounds: Bounds<Pixels>, request_layout: &mut Self::RequestLayoutState, prepaint: &mut Self::PrepaintState, window: &mut Window, cx: &mut App) {
        Element::paint(self.panel.as_mut().expect("laid out"), id, inspector_id, bounds, request_layout, prepaint, window, cx);
    }
}

impl<E: Element + InteractiveElement> IntoElement for Content<E> {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

/// A menu's keys, heard from its focused item or itself (MenuContent's onkeydown, with MenuItem's, MenuSubTrigger's and
/// MenuSubContent's): Esc closes the menu; Tab and Shift+Tab close it too, and go on from what had the focus before it
/// opened (handleTabKeyDown); the arrows, Home, End, Page Up and Page Down move the focus among its items (`menu_step`);
/// → opens a submenu's trigger's submenu, and ← closes the submenu it's in; and a typed character goes to the next item
/// whose label starts with what's been typed (`next_match`), Space never. Enter and Space pick the focused item: GPUI's
/// click as they're released. A select's list (`Kind::List`, Select.Content's keys) steps between its ends, ten options
/// at a time on Page Up and Page Down (`select_step`), scrolling to the option, and Alt+↑ and Alt+↓ close it too; the
/// media menu (`Kind::Media`) steps between its ends on ↓ and ↑, and on Tab and Shift+Tab, which don't close it
/// (`media_step`), and has no typeahead.
fn menu_keys(kept: &ContentKept, kind: Kind, dismiss: Option<Act>, close: Option<Act>) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
    let (content, items, typed) = (kept.handle.clone(), kept.items.clone(), kept.typed.clone());
    move |ev: &KeyDownEvent, window: &mut Window, cx: &mut App| {
        let ks = &ev.keystroke;
        let (list, media) = (matches!(kind, Kind::List(_)), matches!(kind, Kind::Media));
        if let Some(dismiss) = &dismiss {
            if ks.key == "escape" || (list && ks.modifiers.alt && matches!(ks.key.as_str(), "up" | "down")) {
                cx.stop_propagation();
                dismiss(window, cx);
                return;
            }
            if let Some(back) = focus::tab_key(ks).filter(|_| !media) {
                cx.stop_propagation();
                dismiss(window, cx);
                focus::tab_from(&content, back, window, cx);
                return;
            }
        }
        let at = items.borrow().iter().position(|l| l.handle.is_focused(window));
        // Its own keys: its items' and its own, not those of what has the focus inside it (deafen's bar).
        if at.is_none() && !content.is_focused(window) {
            return;
        }
        let count = items.borrow().len();
        let step = match &kind {
            Kind::Menu => menu_step(count, at, &ks.key),
            Kind::List(_) => at.and_then(|at| select_step(count, at, &ks.key)),
            Kind::Media => at.and_then(|at| media_step(count, at, ks)),
        };
        if let Some(to) = step {
            cx.stop_propagation();
            move_to(&items, to, window, cx);
            if let Kind::List(Some(scroll)) = &kind {
                scroll.scroll_to_item(to);
            }
            return;
        }
        if media {
            return;
        }
        let sub = at.and_then(|i| items.borrow()[i].sub.clone());
        if let Some((open, on_open, _)) = sub.filter(|_| ks.key == "right") {
            cx.stop_propagation();
            if !open {
                on_open(window, cx);
            }
            return;
        }
        if ks.key == "left"
            && let Some(close) = &close
        {
            cx.stop_propagation();
            close(window, cx);
            return;
        }
        let m = &ks.modifiers;
        let Some(c) = ks.key_char.as_deref().filter(|c| !m.control && !m.alt && !m.platform && is_typed(c)) else { return };
        cx.stop_propagation();
        let search = type_ahead(&mut typed.borrow_mut(), c, Instant::now());
        let to = {
            let items = items.borrow();
            let labels: Vec<&str> = items.iter().map(|l| l.label.trim()).collect();
            next_match(&labels, &search, at.map(|i| labels[i]))
        };
        if let Some(to) = to {
            move_to(&items, to, window, cx);
        }
    }
}

/// The focus to a menu's item `to`, any other trigger's submenu closing, as bits-ui's closes once the focus is outside
/// it (onFocusOutside).
fn move_to(items: &Items, to: usize, window: &mut Window, cx: &mut App) {
    let (handle, open): (FocusHandle, Vec<Act>) = {
        let items = items.borrow();
        let open = items.iter().enumerate().filter(|(i, _)| *i != to).filter_map(|(_, l)| l.sub.as_ref().filter(|s| s.0).map(|s| s.2.clone())).collect();
        (items[to].handle.clone(), open)
    };
    handle.focus(window);
    for close in open {
        close(window, cx);
    }
}

/// The item the arrows, Home, End, Page Up and Page Down move a menu's focus to among `count`, from the focused one
/// (`at`), or from the menu itself (None): ↓ and ↑ step, going round, and Home and End go to the ends (RovingFocusGroup,
/// the Create chooser's `list_step` between the ends); from the menu itself, ↓, Page Up and Home go to the first, and
/// ↑, Page Down and End to the last (FIRST_KEYS, LAST_KEYS). None for any other key, or a menu without items.
pub fn menu_step(count: usize, at: Option<usize>, key: &str) -> Option<usize> {
    let last = count.checked_sub(1)?;
    match (at, key) {
        (Some(i), "down") if i == last => Some(0),
        (Some(0), "up") => Some(last),
        (Some(i), _) => crate::shell::create_chooser::list_step(count, i, key),
        (None, "down" | "pageup" | "home") => Some(0),
        (None, "up" | "pagedown" | "end") => Some(last),
        (None, _) => None,
    }
}

/// The option a select's list's keys move the focus to among `count`, from the focused one (`at`): ↓ and ↑ step, Page
/// Down and Page Up ten at a time, stopping at the ends, and Home and End go to them (Select.Content's keys, its loop
/// off; Chromium's list doesn't go round either). None for any other key.
pub fn select_step(count: usize, at: usize, key: &str) -> Option<usize> {
    let last = count.checked_sub(1)?;
    match key {
        "pagedown" => Some((at + 10).min(last)),
        "pageup" => Some(at.saturating_sub(10)),
        key => crate::shell::create_chooser::list_step(count, at, key),
    }
}

/// The item the media menu's keys move the focus to among `count`, from the focused one (`at`): ↓ and Tab to the
/// next, ↑ and Shift+Tab to the one before, stopping at the ends (MediaControlPopupMenuElement's SelectNextItem and
/// SelectPreviousItem). None for any other key.
pub fn media_step(count: usize, at: usize, k: &Keystroke) -> Option<usize> {
    let key = match (focus::tab_key(k), k.key.as_str()) {
        (Some(back), _) => if back { "up" } else { "down" },
        (None, key @ ("down" | "up")) => key,
        _ => return None,
    };
    crate::shell::create_chooser::list_step(count, at, key)
}

/// getNextMatch (bits-ui's typeahead): the item whose label starts with what's typed (`search`, in any case), from the
/// focused one (`current`, its label) on, going round. A letter typed again and again steps through the labels it
/// starts, and one letter never stays on the focused item; None when only the focused item matches, or none does.
pub fn next_match(labels: &[&str], search: &str, current: Option<&str>) -> Option<usize> {
    let first = search.chars().next()?;
    let repeated = search.chars().count() > 1 && search.chars().all(|c| c == first);
    let search = if repeated { first.to_lowercase().collect::<String>() } else { search.to_lowercase() };
    let one = search.chars().count() == 1;
    let current = current.unwrap_or("");
    let from = if current.is_empty() { 0 } else { labels.iter().position(|l| *l == current).unwrap_or(0) };
    let found = labels[from..].iter().chain(&labels[..from]).copied().filter(|l| !one || *l != current).find(|l| l.to_lowercase().starts_with(&search))?;
    (found != current).then(|| labels.iter().position(|l| *l == found)).flatten()
}

/// `c` typed into a menu's typeahead at `now`: what it has typed, after what was typed within the last second.
fn type_ahead(typed: &mut Typed, c: &str, now: Instant) -> String {
    if !typing_ahead(typed, now) {
        typed.search.clear();
    }
    typed.search.push_str(c);
    typed.at = Some(now);
    typed.search.clone()
}

/// Whether a menu's typeahead is still going on at `now`: something was typed within the last second.
fn typing_ahead(typed: &Typed, now: Instant) -> bool {
    !typed.search.is_empty() && typed.at.is_some_and(|at| now.duration_since(at) < TYPEAHEAD_RESET)
}

/// A character typeahead takes (a key whose name is one character): one, not a space (Space never searches) nor a
/// control character.
fn is_typed(c: &str) -> bool {
    let mut chars = c.chars();
    chars.next().is_some_and(|c| !c.is_whitespace() && !c.is_control()) && chars.next().is_none()
}

/// A menu's item (MenuItem): its element, highlighted with `tint` (menuItemClass's data-highlighted) while it has the
/// focus, which the pointer moving over it gives it, as bits-ui's; its label, which typeahead reads; and a submenu's
/// trigger's submenu. Outside a menu, the pointer's highlight alone.
pub struct Entry<E> {
    element: Option<E>,
    label: SharedString,
    tint: Hsla,
    skipped: bool,
    chosen: bool,
    sub: Option<SubOpen>,
    handle: Option<FocusHandle>,
}

/// `element` as a menu's item, labelled `label`, highlighted with `tint`.
pub fn entry<E>(element: E, label: impl Into<SharedString>, tint: Hsla) -> Entry<E> {
    Entry { element: Some(element), label: label.into(), tint, skipped: false, chosen: false, sub: None, handle: None }
}

impl<E> Entry<E> {
    /// Left out while `skip` (a disabled item, data-disabled): the keys pass it by, and nothing highlights it.
    pub fn skip(mut self, skip: bool) -> Self {
        self.skipped = skip;
        self
    }

    /// A select's chosen option while `chosen`, which its list opens on (`Keys::List`).
    pub fn chosen(mut self, chosen: bool) -> Self {
        self.chosen = chosen;
        self
    }

    /// Its focus `handle`, its maker's own, which lights more than the item with it (a menu's slider's block).
    fn focused_by(mut self, handle: FocusHandle) -> Self {
        self.handle = Some(handle);
        self
    }
}

/// What a menu's item keeps from frame to frame, in its element's state: its focus handle, which goes with it.
struct EntryKept(FocusHandle);

impl<E: Element + StatefulInteractiveElement> Element for Entry<E> {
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
        let tint = self.tint;
        let menu = LAYING_OUT.with(|o| o.borrow().last().cloned());
        match (menu, id) {
            _ if self.skipped => {}
            (Some((content, items, menu)), Some(id)) => {
                let own = self.handle.take();
                let handle = window.with_element_state(id, |kept: Option<EntryKept>, _| {
                    let EntryKept(handle) = own.map(EntryKept).or(kept).unwrap_or_else(|| EntryKept(cx.focus_handle()));
                    (handle.clone(), EntryKept(handle))
                });
                items.borrow_mut().push(Listed { handle: handle.clone(), label: self.label.clone(), chosen: self.chosen, sub: self.sub.clone() });
                let pointed = handle.clone();
                element = element
                    .track_focus(&handle)
                    .focus(move |s| s.bg(tint))
                    // MenuItem's pointermove: the item under the pointer takes the focus, unless the keys are in use.
                    .on_mouse_move(move |_, window, _| {
                        if !focus::using_keys() && !pointed.is_focused(window) {
                            pointed.focus(window);
                        }
                    });
                // onItemLeave: the pointer leaving an item gives the menu itself the focus, unless the keys are in use;
                // a submenu's trigger keeps it, and a select's list and the media menu keep theirs where it is.
                if self.sub.is_none() && menu {
                    element = element.on_hover(move |on, window, _| {
                        if !*on && !focus::using_keys() && handle.is_focused(window) {
                            content.focus(window);
                        }
                    });
                }
            }
            _ => element = element.hover(move |s| s.bg(tint)),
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

impl<E: Element + StatefulInteractiveElement> IntoElement for Entry<E> {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

// The item's own styles, as its maker's callers give them, before it's laid out.
impl<E: Styled> Styled for Entry<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        Styled::style(self.element.as_mut().expect("styled before it's laid out"))
    }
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

    /// A menu's arrows, Home and End (#329, RovingFocusGroup with its loop): ↓ and ↑ step and go round, Home and End go
    /// to the ends, Page Up and Page Down do nothing from an item; from the menu itself ↓, Page Up and Home take its
    /// first item and ↑, Page Down and End its last. No other key moves it, nor any in a menu without items.
    #[test]
    fn the_arrows_home_and_end_walk_a_menus_items_going_round() {
        use super::menu_step;
        assert_eq!(menu_step(4, Some(0), "down"), Some(1));
        assert_eq!(menu_step(4, Some(3), "down"), Some(0));
        assert_eq!(menu_step(4, Some(2), "up"), Some(1));
        assert_eq!(menu_step(4, Some(0), "up"), Some(3));
        assert_eq!(menu_step(4, Some(2), "home"), Some(0));
        assert_eq!(menu_step(4, Some(1), "end"), Some(3));
        assert_eq!(menu_step(1, Some(0), "down"), Some(0));
        for k in ["pageup", "pagedown", "left", "right", "enter", "space", "a"] {
            assert_eq!(menu_step(4, Some(1), k), None, "{k}");
        }
        for k in ["down", "pageup", "home"] {
            assert_eq!(menu_step(4, None, k), Some(0), "{k}");
        }
        for k in ["up", "pagedown", "end"] {
            assert_eq!(menu_step(4, None, k), Some(3), "{k}");
        }
        assert_eq!(menu_step(4, None, "right"), None);
        assert_eq!(menu_step(0, None, "down"), None);
    }

    /// getNextMatch (bits-ui's typeahead): what's typed, in any case, finds the next item whose label starts with it,
    /// from the focused one on and going round; one letter never stays on the focused item, a letter typed again and
    /// again steps through those it starts, and nothing moves when only the focused item matches or none does.
    #[test]
    fn typeahead_goes_to_the_next_item_its_text_starts() {
        use super::next_match;
        let labels = ["Copy", "Cut", "Paste", "Close", "Delete", ""];
        assert_eq!(next_match(&labels, "c", None), Some(0));
        assert_eq!(next_match(&labels, "c", Some("Copy")), Some(1));
        assert_eq!(next_match(&labels, "c", Some("Close")), Some(0), "going round");
        assert_eq!(next_match(&labels, "cc", Some("Copy")), Some(1), "a letter again");
        assert_eq!(next_match(&labels, "ccc", Some("Cut")), Some(3));
        assert_eq!(next_match(&labels, "cl", Some("Copy")), Some(3));
        assert_eq!(next_match(&labels, "CO", None), Some(0));
        assert_eq!(next_match(&labels, "co", Some("Copy")), None, "only the focused item");
        assert_eq!(next_match(&labels, "d", Some("Delete")), None);
        assert_eq!(next_match(&labels, "x", None), None);
        assert_eq!(next_match(&labels, "", None), None);
    }

    /// DOMTypeahead's search: what's typed within a second of the last key adds to the search, and a key after that
    /// starts it over; Space, a control character and a key whose name is longer than a character search nothing.
    #[test]
    fn typeahead_keeps_what_was_typed_for_a_second() {
        use super::{Typed, is_typed, type_ahead, typing_ahead};
        use std::time::{Duration, Instant};
        let mut typed = Typed::default();
        let start = Instant::now();
        assert!(!typing_ahead(&typed, start));
        assert_eq!(type_ahead(&mut typed, "c", start), "c");
        assert!(typing_ahead(&typed, start + Duration::from_millis(999)));
        assert_eq!(type_ahead(&mut typed, "l", start + Duration::from_millis(500)), "cl");
        assert!(!typing_ahead(&typed, start + Duration::from_millis(1500)));
        assert_eq!(type_ahead(&mut typed, "x", start + Duration::from_millis(1500)), "x");
        for c in ["a", "Z", "7", "ñ", "?"] {
            assert!(is_typed(c), "{c}");
        }
        for c in [" ", "\t", "ab", ""] {
            assert!(!is_typed(c), "{c:?}");
        }
    }

    /// A select's list (#338, Select.Content's keys and Chromium's list): ↓ and ↑ step and stop at its ends, Page Down
    /// and Page Up go ten options at a time, stopping at them, and Home and End go to them. The media menu's ↓ and Tab
    /// go on and its ↑ and Shift+Tab back, stopping at its ends (MediaControlPopupMenuElement), and nothing else moves
    /// it.
    #[test]
    fn a_selects_list_and_the_media_menu_step_between_their_ends() {
        use super::{media_step, select_step};
        for (k, at, to) in [
            ("down", 0, 1),
            ("down", 24, 24),
            ("up", 3, 2),
            ("up", 0, 0),
            ("pagedown", 3, 13),
            ("pagedown", 20, 24),
            ("pageup", 13, 3),
            ("pageup", 4, 0),
            ("home", 9, 0),
            ("end", 2, 24),
        ] {
            assert_eq!(select_step(25, at, k), Some(to), "{k} from {at}");
        }
        for k in ["left", "right", "tab", "enter", "a"] {
            assert_eq!(select_step(25, 3, k), None, "{k}");
        }
        assert_eq!(select_step(0, 0, "down"), None);
        let key = |k: &str| gpui::Keystroke::parse(k).unwrap();
        for (k, at, to) in [("down", 0, 1), ("tab", 0, 1), ("up", 2, 1), ("shift-tab", 2, 1), ("down", 9, 9), ("tab", 9, 9), ("up", 0, 0), ("shift-tab", 0, 0)] {
            assert_eq!(media_step(10, at, &key(k)), Some(to), "{k} from {at}");
        }
        for k in ["home", "end", "pagedown", "ctrl-tab", "left", "a", "escape"] {
            assert_eq!(media_step(10, 4, &key(k)), None, "{k}");
        }
    }

    /// The selects' lists and the media menu take their keys (#338): a select's list opens on its chosen option,
    /// scrolled to, Alt+↑ and Alt+↓ close it, and the pointer leaving an option leaves the focus there, as bits-ui's
    /// Select and Chromium's list highlight; the media menu's Tab walks it. Every select's options are entries, the
    /// chosen one marked: the check items, and the members', a webhook's room's, the default notifications' and the
    /// language's rows.
    #[test]
    fn a_selects_list_opens_on_its_chosen_option_and_takes_its_keys() {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{p}: {e}")).replace("\r\n", "\n");
        let menu = read("src/ui/menu.rs");
        let code = &menu[..menu.find("#[cfg(test)]").unwrap()];
        for part in [
            "Kind::List(_) => at.and_then(|at| select_step(count, at, &ks.key)),",
            "Kind::Media => at.and_then(|at| media_step(count, at, ks)),",
            "if ks.key == \"escape\" || (list && ks.modifiers.alt && matches!(ks.key.as_str(), \"up\" | \"down\")) {",
            "if let Some(back) = focus::tab_key(ks).filter(|_| !media) {",
            "let at = items.iter().position(|l| l.chosen && matches!(kind, Kind::List(_))).or((!items.is_empty()).then_some(0))?;",
            "if let Kind::List(Some(scroll)) = &kind {\n                scroll.scroll_to_item(to);",
            "if self.sub.is_none() && menu {",
            "entry(row, label, tint).chosen(checked).into_any_element()",
        ] {
            assert!(code.contains(part), "{part}");
        }
        assert!(read("src/ui/select.rs").contains("super::menu::Keys::List(scroll)"));
        assert!(read("src/media/element.rs").contains("ui::menu::Keys::Media,"));
        for (path, chosen) in [
            ("src/space_settings/members.rs", "ui::menu::entry(row, label, tint).chosen(picked).into_any_element()"),
            ("src/space_settings/webhooks.rs", "ui::menu::entry(row, format!(\"#{}\", r.name), tint).chosen(r.id == current).into_any_element()"),
            ("src/space_settings/overview.rs", "ui::menu::entry(row, label, tint).chosen(value == chosen).into_any_element()"),
            ("src/settings/app_media.rs", "options.push(ui::menu::entry(row, label, tint).chosen(picked).into_any_element());"),
        ] {
            let src = read(path);
            assert!(src.contains(chosen), "{path}");
            assert!(!src.contains(".hover(move |s| s.bg(tint))"), "{path}: an option's highlight is the entry's");
        }
        let language = read("src/settings/app_media.rs");
        assert!(language.contains(".overflow_y_scroll().track_scroll(&scroll)") && language.contains("Some(crate::motion::Surface::Float), Some(scroll), move |_, cx| {"));
    }

    /// The menus' keys and highlight (#329): menu_panel's content and a submenu's go through `Content`, whose keys are
    /// `menu_keys`, the focus going into a menu as it opens (itself, or its first item from the keys; a submenu's only
    /// from the keys) and back as it closes, with no trap: Tab closes it. Every item is an `Entry`, highlighted while it
    /// has the focus (data-highlighted), which the pointer moving over it gives it; outside a menu (a select's list),
    /// under the pointer as before. The message menu's quick reactions and the status menu's choices are items too.
    #[test]
    fn a_menu_takes_its_keys_and_highlights_its_focused_item() {
        let menu = include_str!("menu.rs").replace("\r\n", "\n");
        let code = &menu[..menu.find("#[cfg(test)]").unwrap()];
        assert!(code.contains("let content = Content { panel: Some(panel(items, cx)), kind: Kind::Menu, dismiss: Some(on_dismiss.clone()), close: None };"));
        assert!(code.contains("let sub = Content { panel: Some(sub), kind: Kind::Menu, dismiss: None, close: Some(on_close.clone()) };"));
        assert!(code.contains("(Kind::Menu, true) => Opens::Menu,\n                (Kind::Menu, false) => Opens::Sub,\n                _ => Opens::List,"));
        assert!(code.contains(".on_key_down(menu_keys(&kept, self.kind.clone(), self.dismiss.clone(), self.close.clone()))"));
        assert!(code.contains(".track_focus(&handle)\n                    .focus(move |s| s.bg(tint))"));
        assert!(code.contains("_ => element = element.hover(move |s| s.bg(tint)),"));
        for f in ["pub fn menu_item(", "pub fn check_item(", "pub fn check_item_hint(", "pub fn face_item(", "pub fn sub_trigger("] {
            let body = &code[code.find(f).unwrap()..];
            let body = &body[..body.find("\n}\n").unwrap()];
            assert!((body.contains("entry(") || body.contains("Entry {")) && !body.contains(".hover("), "{f}");
        }
        let actions = include_str!("../chat/actions.rs").replace("\r\n", "\n");
        assert!(actions.contains("row = row.child(menu::entry(react, \"\", hover));") && actions.contains("row = row.child(menu::entry(more, \"\", hover));"));
        let status = include_str!("../shell/status_menu.rs").replace("\r\n", "\n");
        assert!(status.contains("menu::entry(row, t(label), th.c.accent_tint).skip(saving)"));
    }

    // desktop#696: a menu's slider is an item of it, which ↑, ↓, Home and End walk as any other; ←, →, Page Up and Page
    // Down move it, and it keeps them from the menu, whose ← would close the submenu it's in.
    #[test]
    fn a_menus_slider_takes_the_keys_that_move_it_and_leaves_the_menu_its_own() {
        let key = |k: &str| super::slider_key(k, 100., 200., 5.);
        assert_eq!((key("left"), key("right")), (Some(95.), Some(105.)));
        assert_eq!((key("pagedown"), key("pageup")), (Some(80.), Some(120.)));
        for menus in ["up", "down", "home", "end", "escape", "tab", "enter", "space", "v"] {
            assert_eq!(key(menus), None, "{menus}");
        }
        let source = include_str!("menu.rs").replace("\r\n", "\n");
        let slider = &source[source.find("pub fn menu_slider(").unwrap()..source.find("fn slider_key(").unwrap()];
        assert!(slider.contains("cx.stop_propagation();\n            keys(v, window, cx);"));
        // Lit whole while its bar has the focus, and no typed letter goes to it.
        assert!(slider.contains(".when(handle.is_focused(window), |d| d.bg(tint))"));
        assert!(slider.contains("entry(bar, \"\", gpui::transparent_black()).focused_by(handle)"));
        assert_eq!(super::next_match(&["", "Mute for me"], "v", None), None);
    }
}
