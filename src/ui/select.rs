//! settings/recipes.ts's SELECT and recipes.ts's pillClass. A native `<select>`, which the source draws as a 36 px
//! field on the secondary fill with the system's chevron, is here a field that opens a menu of its options under it,
//! the chosen one ticked; a pill is a chip for one choice of several.
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, KeyboardButton,
    KeyboardClickEvent, Keystroke, ParentElement, Pixels, ScrollHandle, SharedString, Stateful, StatefulInteractiveElement,
    Styled, Window, canvas, div, prelude::FluentBuilder, px,
};

use super::focus::{FocusStop, Stop};
use crate::theme::{radius, theme};

/// Whether `k` opens a closed select's list, besides Enter and Space (its click): Alt+↓, Alt+↑, and F4 without Alt or
/// Ctrl, as Chromium's own select (ShouldOpenPopupForKeyDownEvent); ↓ and ↑ for bits-ui's Select (`arrows`,
/// SelectTrigger's keys).
pub fn opens_on(k: &Keystroke, arrows: bool) -> bool {
    let m = &k.modifiers;
    match (k.key.as_str(), arrows) {
        ("down" | "up", true) => true,
        ("down" | "up", false) => m.alt,
        ("f4", false) => !m.alt && !m.control,
        _ => false,
    }
}

/// SELECT: the field, its box kept in `bounds` for the menu that opens under it, which `open` opens: on a press, Enter
/// and Space (its click), and the other keys that open a select (`opens_on`, with ↓ and ↑ for bits-ui's Select's).
pub fn select_field(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    arrows: bool,
    open: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Stop<Stateful<gpui::Div>> {
    let th = theme(cx);
    let open = Rc::new(open);
    let (clicked, keyed, at) = (open.clone(), open, bounds.clone());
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
        .on_click(move |ev, window, cx| clicked(ev, window, cx))
        .on_key_down(move |ev: &KeyDownEvent, window: &mut Window, cx: &mut App| {
            if opens_on(&ev.keystroke, arrows) {
                cx.stop_propagation();
                keyed(&ClickEvent::Keyboard(KeyboardClickEvent { button: KeyboardButton::Enter, bounds: at.get() }), window, cx);
            }
        })
        // A tab stop, as a select is, marked by SELECT's own ring for the keyboard (ring-2 in the accent, right round it).
        .focus_stop(radius::TILE, None)
        .mark(super::ring(2., th.c.accent, radius::TILE))
}

/// The options' menu under the field, or over it where there's no room below, as Chromium opens a select's popup: each a
/// check item, the chosen one ticked (`Entry::chosen`), which it opens on; a press outside closes it. Its keys are a
/// select's list's (`Keys::List`), scrolling `scroll`'s list where its options scroll.
pub fn select_menu(
    field: Bounds<Pixels>,
    options: Vec<AnyElement>,
    moves: Option<crate::motion::Surface>,
    scroll: Option<ScrollHandle>,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    // As wide as its field, as a native select's list is: a strut inside the panel's 6 px padding.
    let mut items = vec![div().w(field.size.width - px(12.)).h(px(0.)).into_any_element()];
    items.extend(options);
    let under = super::floating::Anchor::new(field, super::floating::Side::Bottom, super::floating::Align::Start, px(4.));
    super::menu::popover_panel(super::menu::Place::Beside(under), items, moves, super::menu::Keys::List(scroll), on_dismiss, cx).into_any_element()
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

#[cfg(test)]
mod tests {
    use super::opens_on;
    use crate::ui::menu::tests::{call_at, sources};
    use gpui::Keystroke;
    use std::path::Path;

    // #338's step 6: a closed select opens on Enter and Space (its click), and on Alt+↓, Alt+↑ and F4 without Alt or
    // Ctrl as Chromium's own select, or on ↓ and ↑ as bits-ui's Select (the language's). Every field hands
    // `select_field` what opens it, the language's taking the arrows.
    #[test]
    fn a_closed_select_opens_on_the_keys_its_kind_takes() {
        let key = |k: &str| Keystroke::parse(k).unwrap();
        for k in ["alt-down", "alt-up", "f4", "shift-f4"] {
            assert!(opens_on(&key(k), false), "{k}");
        }
        for k in ["down", "up", "alt-f4", "ctrl-f4", "enter", "space", "a"] {
            assert!(!opens_on(&key(k), false), "{k}");
        }
        for k in ["down", "up", "alt-down", "shift-up"] {
            assert!(opens_on(&key(k), true), "bits-ui's {k}");
        }
        for k in ["f4", "left", "enter"] {
            assert!(!opens_on(&key(k), true), "bits-ui's {k}");
        }
        let me = include_str!("select.rs").replace("\r\n", "\n");
        assert!(me.contains(".on_click(move |ev, window, cx| clicked(ev, window, cx))"));
        assert!(me.contains("keyed(&ClickEvent::Keyboard(KeyboardClickEvent { button: KeyboardButton::Enter, bounds: at.get() }), window, cx);"));
        let mut files = vec![];
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let mut fields = 0;
        for (path, text) in &files {
            let code = &text[..text.find("#[cfg(test)]").unwrap_or(text.len())];
            for (at, _) in code.match_indices("select::select_field(") {
                let call = call_at(code, at + "select::select_field".len());
                let arrows = call.contains("\"app-language\"");
                assert!(call.contains(if arrows { ", true, " } else { ", false, " }), "{}: {call}", path.display());
                fields += 1;
            }
        }
        assert_eq!(fields, 12, "every select's field");
    }
}
