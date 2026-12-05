//! bits-ui's floating layer (use-floating-layer.svelte.js, on floating-ui), which places the source's menus, popovers
//! and hover cards beside what opens them: on their side, lined up by their alignment, slid along that side to stay
//! 10 px inside the window but never past the far end of what they're beside (offset, then shift with limitShift), and
//! on the opposite side when their own has no room (flip, with its bestFit fallback). GPUI's `anchored` only moves a
//! panel back inside the window, over what opened it (#330).
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, Display, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement, LayoutId,
    ParentElement, Pixels, Point, Position, Size, Style, Window, point, px,
};

/// collisionPadding={10}, which every menu and popover of the source's sets: how far inside the window a panel keeps.
const PADDING: Pixels = px(10.);

/// Which side of what it's beside a panel opens on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    fn opposite(self) -> Side {
        match self {
            Side::Top => Side::Bottom,
            Side::Bottom => Side::Top,
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }

    /// Above or below, where a panel lines up along x; beside, along y.
    fn vertical(self) -> bool {
        matches!(self, Side::Top | Side::Bottom)
    }
}

/// How a panel lines up along that side: its start with the reference's start, centred on it, or its end with the
/// reference's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

impl Align {
    fn opposite(self) -> Align {
        match self {
            Align::Start => Align::End,
            Align::End => Align::Start,
            Align::Center => Align::Center,
        }
    }
}

/// Where a panel opens: beside `reference` (window coordinates) on `side`, `offset` away (sideOffset), lined up by
/// `align` and `align_offset` further along (alignOffset, which a centred panel doesn't take).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub reference: Bounds<Pixels>,
    pub side: Side,
    pub align: Align,
    pub offset: Pixels,
    pub align_offset: Pixels,
}

impl Anchor {
    pub fn new(reference: Bounds<Pixels>, side: Side, align: Align, offset: Pixels) -> Anchor {
        Anchor { reference, side, align, offset, align_offset: Pixels::ZERO }
    }

    /// ContextMenu's: beside a point of no size at the pointer, to its right, the panel's top level with it, 2 px off.
    pub fn pointer(at: Point<Pixels>) -> Anchor {
        Anchor::new(Bounds::new(at, Size::default()), Side::Right, Align::Start, px(2.))
    }
}

/// Where a panel of `size` goes for `at` inside `clip` (the window): its origin. floating-ui's flip tries the panel's
/// own side and alignment, then the other alignment, then the opposite side with each, and takes the first it fits at
/// whole, each tried after its slide along its side.
fn place(at: &Anchor, size: Size<Pixels>, clip: Bounds<Pixels>) -> Point<Pixels> {
    let (side, align) = (at.side, at.align);
    let tries = if align == Align::Center {
        vec![(side, align), (side.opposite(), align)]
    } else {
        vec![(side, align), (side, align.opposite()), (side.opposite(), align), (side.opposite(), align.opposite())]
    };
    let mut tried = Vec::with_capacity(tries.len());
    for (side, align) in tries {
        let origin = shifted(at, side, align, size, clip);
        let past = overflows(at, side, align, origin, size, clip);
        if past.iter().all(|p| *p <= Pixels::ZERO) {
            return origin;
        }
        tried.push((origin, past));
    }
    // None fits whole: the first whose own side has room, by the least it runs past the edge it lines up toward; else,
    // bestFit, the first that runs past the window the least in all.
    tried
        .into_iter()
        .min_by_key(|(_, past)| if past[0] <= Pixels::ZERO { (false, past[1]) } else { (true, past.iter().fold(Pixels::ZERO, |sum, p| sum + (*p).max(Pixels::ZERO))) })
        .map_or(at.reference.origin, |(origin, _)| origin)
}

/// The panel's origin on `side`, lined up by `align`, then slid along that side to keep inside `clip` less the padding
/// (shift, its start first where it can't fit), but never so far that it stops touching the reference (limitShift): a
/// context menu near the window's bottom moves up, never past the pointer.
fn shifted(at: &Anchor, side: Side, align: Align, size: Size<Pixels>, clip: Bounds<Pixels>) -> Point<Pixels> {
    let r = at.reference;
    // Along the side: the reference's start and length, the panel's length, and the window's edges.
    let (start, len, panel, (lo, hi)) = if side.vertical() {
        (r.left(), r.size.width, size.width, (clip.left(), clip.right()))
    } else {
        (r.top(), r.size.height, size.height, (clip.top(), clip.bottom()))
    };
    let along = match align {
        Align::Start => start + at.align_offset,
        Align::Center => start + (len - panel) / 2.,
        Align::End => start + len - panel - at.align_offset,
    };
    let along = along.min(hi - PADDING - panel).max(lo + PADDING).max(start - panel).min(start + len);
    let across = match side {
        Side::Top => r.top() - at.offset - size.height,
        Side::Bottom => r.bottom() + at.offset,
        Side::Left => r.left() - at.offset - size.width,
        Side::Right => r.right() + at.offset,
    };
    if side.vertical() { point(along, across) } else { point(across, along) }
}

/// How far the panel at `origin` runs past `clip` less the padding (positive) or has room left (negative): past its
/// side, then past the two edges along it, first the one it lines up toward (floating-ui's getAlignmentSides: the far
/// edge for a start alignment, the near one otherwise, and the other way round when the reference is the longer).
fn overflows(at: &Anchor, side: Side, align: Align, origin: Point<Pixels>, size: Size<Pixels>, clip: Bounds<Pixels>) -> [Pixels; 3] {
    let panel = Bounds::new(origin, size);
    let past = |edge: Side| match edge {
        Side::Top => clip.top() + PADDING - panel.top(),
        Side::Bottom => panel.bottom() - (clip.bottom() - PADDING),
        Side::Left => clip.left() + PADDING - panel.left(),
        Side::Right => panel.right() - (clip.right() - PADDING),
    };
    let (toward, longer) = if side.vertical() {
        (if align == Align::Start { Side::Right } else { Side::Left }, at.reference.size.width > size.width)
    } else {
        (if align == Align::Start { Side::Bottom } else { Side::Top }, at.reference.size.height > size.height)
    };
    let toward = if longer { toward.opposite() } else { toward };
    [past(side), past(toward), past(toward.opposite())]
}

/// Its children, laid out as `anchored` lays them out (an absolute box of their size), and placed by `place` once
/// their size is known.
pub struct Floating {
    anchor: Anchor,
    /// Where a canvas drawn before the panel in this frame noted the reference, in place of the anchor's own.
    drawn: Option<Rc<Cell<Bounds<Pixels>>>>,
    children: Vec<AnyElement>,
}

pub fn floating(anchor: Anchor) -> Floating {
    Floating { anchor, drawn: None, children: Vec::new() }
}

impl Floating {
    /// Beside what's noted in `drawn` as it's drawn: a submenu's item, which isn't laid out yet as its panel is made.
    pub fn beside_drawn(mut self, drawn: Rc<Cell<Bounds<Pixels>>>) -> Self {
        self.drawn = Some(drawn);
        self
    }
}

impl ParentElement for Floating {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}

impl Element for Floating {
    type RequestLayoutState = Vec<LayoutId>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _id: Option<&GlobalElementId>, _inspector_id: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, Self::RequestLayoutState) {
        let children: Vec<LayoutId> = self.children.iter_mut().map(|child| child.request_layout(window, cx)).collect();
        let style = Style { position: Position::Absolute, display: Display::Flex, ..Style::default() };
        let layout_id = window.request_layout(style, children.iter().copied(), cx);
        (layout_id, children)
    }

    fn prepaint(&mut self, _id: Option<&GlobalElementId>, _inspector_id: Option<&InspectorElementId>, bounds: Bounds<Pixels>, children: &mut Self::RequestLayoutState, window: &mut Window, cx: &mut App) {
        let Some(panel) = children.iter().map(|child| window.layout_bounds(*child)).reduce(|a, b| a.union(&b)) else { return };
        let mut anchor = self.anchor;
        if let Some(drawn) = &self.drawn {
            anchor.reference = drawn.get();
        }
        let origin = place(&anchor, panel.size, Bounds::new(Point::default(), window.viewport_size()));
        let offset = origin - bounds.origin;
        window.with_element_offset(point(offset.x.round(), offset.y.round()), |window| {
            for child in &mut self.children {
                child.prepaint(window, cx);
            }
        });
    }

    fn paint(&mut self, _id: Option<&GlobalElementId>, _inspector_id: Option<&InspectorElementId>, _bounds: Bounds<Pixels>, _request_layout: &mut Self::RequestLayoutState, _prepaint: &mut Self::PrepaintState, window: &mut Window, cx: &mut App) {
        for child in &mut self.children {
            child.paint(window, cx);
        }
    }
}

impl IntoElement for Floating {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{bounds, size};

    // floating-ui's offset, shift (crossAxis false, limitShift) and flip, as bits-ui's floating layer runs them with
    // collisionPadding={10}, in a window of 1000 × 800 unless said: a panel opens on the side with room, against the
    // reference's edge there, and only ever slides along that edge (#330).
    #[test]
    fn a_panel_opens_on_the_side_with_room_and_slides_only_along_it() {
        let window = bounds(point(px(0.), px(0.)), size(px(1000.), px(800.)));
        let menu = size(px(224.), px(300.));
        let button = |x: f32, y: f32| bounds(point(px(x), px(y)), size(px(26.), px(26.)));
        let under = |b| Anchor::new(b, Side::Bottom, Align::Start, px(6.));
        // Room below: under the button, its start at the button's, 6 px down.
        assert_eq!(place(&under(button(400., 100.)), menu, window), point(px(400.), px(132.)));
        // None below: above it, 6 px over its top, its start still at the button's.
        assert_eq!(place(&under(button(400., 600.)), menu, window), point(px(400.), px(294.)));
        // Near the right edge: still under it, slid left to 10 px inside the window, never up over it.
        assert_eq!(place(&under(button(950., 100.)), menu, window), point(px(766.), px(132.)));
        // In the bottom right corner: above it, slid left the same.
        assert_eq!(place(&under(button(950., 600.)), menu, window), point(px(766.), px(294.)));
        // A menu that lines up by its end under the button (one's own message's More is by its start): its end at the
        // button's, and above it near the bottom.
        let end = |b| Anchor::new(b, Side::Bottom, Align::End, px(6.));
        assert_eq!(place(&end(button(400., 100.)), menu, window), point(px(202.), px(132.)));
        assert_eq!(place(&end(button(400., 600.)), menu, window), point(px(202.), px(294.)));
        // Above a button by the window's top (StatusMenu's side): under it instead.
        assert_eq!(place(&Anchor::new(button(400., 100.), Side::Top, Align::Start, px(6.)), menu, window), point(px(400.), px(132.)));

        // A right-click: 2 px right of the pointer, its top level with it.
        assert_eq!(place(&Anchor::pointer(point(px(300.), px(200.))), menu, window), point(px(302.), px(200.)));
        // No room on the right: to the pointer's left, 2 px off.
        assert_eq!(place(&Anchor::pointer(point(px(900.), px(200.))), menu, window), point(px(674.), px(200.)));
        // Near the bottom: slid up to 10 px inside the window, its bottom edge still below the pointer.
        assert_eq!(place(&Anchor::pointer(point(px(300.), px(700.))), menu, window), point(px(302.), px(490.)));
        // In the window's last 10 px it can't keep inside without leaving the pointer: its bottom stays at the pointer.
        assert_eq!(place(&Anchor::pointer(point(px(300.), px(795.))), menu, window), point(px(302.), px(495.)));

        // A submenu (MenuSub: 8 px off its item, 6 px up) with no room on the right: on the item's left.
        let item = bounds(point(px(800.), px(300.)), size(px(212.), px(32.)));
        let sub = Anchor { align_offset: px(-6.), ..Anchor::new(item, Side::Right, Align::Start, px(8.)) };
        assert_eq!(place(&sub, size(px(224.), px(200.)), window), point(px(568.), px(294.)));
        // A centred panel (VolumeControl's, above its speaker) by the window's top: under it, still centred on it.
        let speaker = bounds(point(px(500.), px(20.)), size(px(30.), px(30.)));
        assert_eq!(place(&Anchor::new(speaker, Side::Top, Align::Center, px(4.)), size(px(44.), px(160.)), window), point(px(493.), px(54.)));

        // A window too short for it on either side (bestFit): where it runs past the window the least, below...
        let short = bounds(point(px(0.), px(0.)), size(px(1000.), px(400.)));
        assert_eq!(place(&under(button(400., 150.)), menu, short), point(px(400.), px(182.)));
        // ... or above.
        assert_eq!(place(&under(button(400., 300.)), menu, short), point(px(400.), px(-6.)));
    }
}
