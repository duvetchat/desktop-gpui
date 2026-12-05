//! A hover's text colour and underline, which reach the text (#257, #278). GPUI lays text out, in the style it inherits,
//! before it knows whether the pointer is on the element, and a hover's style comes at paint: a `.hover` lit the fill,
//! never the text. A `Lit` keeps whether the pointer is on it from frame to frame, and lays its text out in the hover's
//! text style while it is; a `lit_part` inside it (an icon, a line in colours of its own) shows its lit look then.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, DispatchPhase, Div, Element, ElementId, GlobalElementId, Hitbox, InspectorElementId,
    InteractiveElement, Interactivity, IntoElement, LayoutId, MouseMoveEvent, ParentElement, Pixels, Refineable, Stateful,
    StatefulInteractiveElement, StyleRefinement, Styled, TextStyleRefinement, Window,
};

/// A `Stateful<Div>` whose hover reaches its text, and the `lit_part`s inside it.
pub struct Lit {
    inner: Stateful<Div>,
    /// The hover's text style, which the text is laid out in while the pointer is on the element.
    text: Option<TextStyleRefinement>,
}

/// Whether the pointer is on the element, kept across frames: the move that changes it draws the view again.
#[derive(Default)]
struct Pointer(Rc<Cell<bool>>);

thread_local! {
    /// Whether the pointer is on each Lit whose children are being laid out, the innermost last.
    static LAID_OUT: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
}

/// A Lit with no hover of its own, for its `lit_part`s.
pub fn lit(inner: Stateful<Div>) -> Lit {
    Lit { inner, text: None }
}

impl Lit {
    /// `.hover`, whose text style the text also takes.
    pub fn lit_hover(mut self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        let style = f(StyleRefinement::default());
        self.text = style.text.clone();
        self.inner = self.inner.hover(move |_| style);
        self
    }
}

/// `lit_hover` on an element with an id, which makes it a Lit.
pub trait LitHover {
    fn lit_hover(self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Lit;
}

impl LitHover for Stateful<Div> {
    fn lit_hover(self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Lit {
        lit(self).lit_hover(f)
    }
}

fn pointer(id: &GlobalElementId, window: &mut Window) -> Rc<Cell<bool>> {
    window.with_element_state(id, |state: Option<Pointer>, _| {
        let state = state.unwrap_or_default();
        (state.0.clone(), state)
    })
}

impl Element for Lit {
    type RequestLayoutState = <Stateful<Div> as Element>::RequestLayoutState;
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        Element::id(&self.inner)
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        Element::source_location(&self.inner)
    }

    fn request_layout(&mut self, id: Option<&GlobalElementId>, inspector_id: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, Self::RequestLayoutState) {
        let on = id.is_some_and(|id| pointer(id, window).get());
        if let Some(text) = self.text.as_ref().filter(|_| on) {
            Styled::text_style(&mut self.inner).get_or_insert_with(Default::default).refine(text);
        }
        LAID_OUT.with_borrow_mut(|laid| laid.push(on));
        let layout = Element::request_layout(&mut self.inner, id, inspector_id, window, cx);
        LAID_OUT.with_borrow_mut(|laid| laid.pop());
        layout
    }

    fn prepaint(&mut self, id: Option<&GlobalElementId>, inspector_id: Option<&InspectorElementId>, bounds: Bounds<Pixels>, request_layout: &mut Self::RequestLayoutState, window: &mut Window, cx: &mut App) -> Self::PrepaintState {
        Element::prepaint(&mut self.inner, id, inspector_id, bounds, request_layout, window, cx)
    }

    fn paint(&mut self, id: Option<&GlobalElementId>, inspector_id: Option<&InspectorElementId>, bounds: Bounds<Pixels>, request_layout: &mut Self::RequestLayoutState, prepaint: &mut Self::PrepaintState, window: &mut Window, cx: &mut App) {
        if let (Some(id), Some(hitbox)) = (id, prepaint.clone()) {
            let on = pointer(id, window);
            // Laid out for a pointer that has moved since, or with the element moved under it: the next frame is right.
            if hitbox.is_hovered(window) != on.get() {
                on.set(!on.get());
                window.request_animation_frame();
            }
            let view = window.current_view();
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && hitbox.is_hovered(window) != on.get() {
                    on.set(!on.get());
                    cx.notify(view);
                }
            });
        }
        Element::paint(&mut self.inner, id, inspector_id, bounds, request_layout, prepaint, window, cx);
    }
}

impl IntoElement for Lit {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Styled for Lit {
    fn style(&mut self) -> &mut StyleRefinement {
        Styled::style(&mut self.inner)
    }
}

impl InteractiveElement for Lit {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.inner.interactivity()
    }
}

impl StatefulInteractiveElement for Lit {}

impl ParentElement for Lit {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        ParentElement::extend(&mut self.inner, elements);
    }
}

/// One of two looks, by the pointer on the nearest Lit around it: `lit` while it's there, `rest` otherwise.
pub struct LitPart {
    rest: AnyElement,
    lit: AnyElement,
    lit_now: bool,
}

pub fn lit_part(rest: impl IntoElement, lit: impl IntoElement) -> LitPart {
    LitPart { rest: rest.into_any_element(), lit: lit.into_any_element(), lit_now: false }
}

impl LitPart {
    fn shown(&mut self) -> &mut AnyElement {
        if self.lit_now { &mut self.lit } else { &mut self.rest }
    }
}

impl IntoElement for LitPart {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for LitPart {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        self.lit_now = LAID_OUT.with_borrow(|laid| laid.last().copied().unwrap_or(false));
        (self.shown().request_layout(window, cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        self.shown().prepaint(window, cx);
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        self.shown().paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::LitHover;
    use crate::ui::menu::tests::{call_at, sources};
    use gpui::{InteractiveElement, Styled, div};
    use std::path::Path;

    /// A hover's text colour reaches the text: `lit_hover` keeps the hover's text style for the layout, and no `.hover`
    /// or `.group_hover` anywhere colours text, which it can't reach, but the link card's buttons' (EmbedCard), on the
    /// glyph itself, a picture that takes the colour as it paints. A reply's quote is drawn in both looks, under the Lit
    /// its click makes.
    #[test]
    fn a_hovers_text_colour_reaches_the_text() {
        let lit = div().id("lit").lit_hover(|s| s.bg(gpui::red()).text_color(gpui::blue()));
        assert_eq!(lit.text.as_ref().and_then(|t| t.color), Some(gpui::blue()));
        assert!(div().id("veil").lit_hover(|s| s.opacity(0.94)).text.is_none(), "a hover without a text colour lays nothing out");
        let mut files = vec![];
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let mut card = 0;
        for (path, text) in &files {
            if path.ends_with(Path::new("ui").join("lit.rs")) {
                continue;
            }
            for name in [".hover(", ".group_hover("] {
                for (at, _) in text.match_indices(name) {
                    let call = call_at(text, at + name.len() - 1);
                    if !call.contains("text_color") {
                        continue;
                    }
                    assert!(path.ends_with(Path::new("chat").join("embeds.rs")) && text[..at].ends_with("ui::lucide(icon, 14., ink)"), "{}: a hover's text colour never reaches the text: {call}", path.display());
                    card += 1;
                }
            }
        }
        assert_eq!(card, 1, "the link card's buttons light their glyphs as they paint");
        let view = include_str!("../chat/view.rs").replace("\r\n", "\n");
        assert!(view.contains("ui::lit_part(quote(r, names, tone, th, th.c.ink2), quote(r, names, tone, th, th.c.ink))"));
        assert!(view.contains("ui::lit(wrap.id(SharedString::from(format!(\"quote-{}\", m.id))))"));
    }

    /// A hover's underline reaches the text as its colour does (hover:underline, #278): `lit_hover` keeps it for the
    /// layout, and no `.hover` or `.group_hover` anywhere underlines, which it can't reach. A group's underline is the
    /// file component's name, drawn in both looks under the card's Lit.
    #[test]
    fn a_hovers_underline_reaches_the_text() {
        let lit = div().id("lit").lit_hover(|s| s.underline());
        assert!(lit.text.as_ref().and_then(|t| t.underline.as_ref()).is_some());
        let mut files = vec![];
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        for (path, text) in &files {
            if path.ends_with(Path::new("ui").join("lit.rs")) {
                continue;
            }
            for name in [".hover(", ".group_hover("] {
                for (at, _) in text.match_indices(name) {
                    let call = call_at(text, at + name.len() - 1);
                    assert!(!call.contains("underline"), "{}: a hover's underline never reaches the text: {call}", path.display());
                }
            }
        }
        let embeds = include_str!("../chat/embeds.rs").replace("\r\n", "\n");
        assert!(embeds.contains("ui::lit(div().id(SharedString::from(format!(\"cfile-{}-{key}\", place.message))))"));
        assert!(embeds.contains(".child(ui::lit_part(name_line(false), name_line(true)))"));
    }
}
