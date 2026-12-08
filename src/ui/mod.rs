//! The design system's primitives (lib/components/ui and recipes.ts): the one text field, buttons, icon buttons,
//! links, overlines and badges, drawn with the theme's tokens.
pub mod avatar;
pub mod clipboard_image;
pub mod color_picker;
pub mod picture;
pub mod picture_disk;
pub mod sheet;
pub mod svg_image;
pub mod text_input;
pub mod message_box;
pub mod edit_history;
pub mod floating;
pub mod focus;
pub mod menu;
pub mod select;
pub mod toast;
pub mod tooltip;
pub mod slider;
pub mod twemoji;
pub mod volume;
mod lit;

pub use lit::{Lit, LitHover, LitPart, lit, lit_part};

use gpui::{Focusable,
    AnyElement, App, BoxShadow, ClickEvent, Div, ElementId, Entity, FontWeight, Hsla, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, point, prelude::*, px, svg,
};

use crate::assets::icon;
use crate::theme::{faces, mix_alpha, radius, theme};
use focus::FocusStop;
use text_input::TextInput;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    Primary,
    Secondary,
    Danger,
    Warn,
    Quiet,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Md,
    Sm,
}

/// A `0 0 0 <width> <color>` ring. GPUI draws a box shadow with no blur as nothing (its Gaussian has no width), so
/// the ring is a bordered overlay just outside its element, which must be `relative`; `radius` is the element's. An
/// absolute child is placed inside its element's border, so round an element with a border it goes that much further
/// out. A 1 px line round an element, or along one of its sides, is the element's own border, not a ring (#800).
pub fn ring(width: f32, color: Hsla, radius: gpui::Pixels) -> Div {
    div()
        .absolute()
        .top(px(-width))
        .left(px(-width))
        .right(px(-width))
        .bottom(px(-width))
        .rounded(radius + px(width))
        .border(px(width))
        .border_color(color)
}

/// `bg-clip-padding`: an element's fill that stops at its border, so a line of a see-through colour lies over what's
/// behind the element, as the source's does. GPUI paints a background under the whole box, border included, so the
/// fill is the element's first child instead: an absolute child is placed inside the border, and `radius` is the
/// element's less the border's width, as the padding box's corners are.
pub fn padding_fill(color: Hsla, radius: gpui::Pixels) -> Div {
    div().absolute().inset_0().rounded(radius).bg(color)
}

/// :focus-visible's ring (app.css): the accent's 2 px outline, 2 px out of an element of corner radius `radius`, which
/// must be `relative`; square round a square element, as an outline is.
pub fn focus_ring(radius: gpui::Pixels, color: Hsla) -> Div {
    let round = if radius > px(0.) { radius + px(4.) } else { px(0.) };
    div().absolute().top(px(-4.)).left(px(-4.)).right(px(-4.)).bottom(px(-4.)).rounded(round).border(px(2.)).border_color(color)
}

/// FOCUS_RING_INSET (recipes.ts): the same ring inside an element's edge (an outline 2 px in), for a row or a tab whose
/// neighbours would cover one outside it. An absolute child is placed inside its element's border, so it goes out by
/// `border`, the border's width, to lie over it; `radius` is the element's.
pub fn focus_ring_inside(radius: gpui::Pixels, border: gpui::Pixels, color: Hsla) -> Div {
    div().absolute().inset(-border).rounded(radius).border(px(2.)).border_color(color)
}

/// fieldClass("line", size): the card's fill inside a hairline border, the accent's border in a 3 px tint while
/// focused, the danger's while wrong. The border is inside the field's box and its fill stops at it, so each padding
/// is 1 px less than the text's inset and the line lies over what's behind the field (#800). `trailing` sits 4 px in
/// from its right edge (an eye), 44 px of padding kept for it.
pub fn field(
    input: &Entity<TextInput>,
    large: bool,
    invalid: bool,
    trailing: Option<AnyElement>,
    window: &Window,
    cx: &App,
) -> Div {
    let t = theme(cx);
    let focused = input.read(cx).is_focused(window);
    let line = if focused {
        t.c.accent
    } else if invalid {
        t.c.danger
    } else {
        t.c.line
    };
    let handle = input.read(cx).focus_handle(cx);
    div()
        .relative()
        .w_full()
        .h(px(if large { 44. } else { 38. }))
        .flex()
        .items_center()
        .px(px(if large { 13. } else { 11. }))
        .when(trailing.is_some(), |d| d.pr(px(44.)))
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(line)
        .child(padding_fill(t.c.card, radius::CONTROL - px(1.)))
        // The tint round the border: 3 px out of the box, so 4 out of the border's inside, where the ring is placed.
        .when(focused, |d| d.child(ring(3., t.c.accent_tint, radius::CONTROL).inset(px(-4.))))
        .text_size(px(if large { 14.5 } else { 13.5 }))
        .line_height(px(20.))
        .text_color(t.c.ink)
        .font_family(faces::SANS)
        .on_mouse_down(gpui::MouseButton::Left, move |_, window, _| window.focus(&handle))
        .child(input.clone())
        // right-1 of the field's wrapper in the source: 4 px from the box's edge, 3 from the border's inside.
        .when_some(trailing, |d, el| d.child(div().absolute().top_0().bottom_0().right(px(3.)).flex().items_center().child(el)))
}

/// buttonClass(variant, size).
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    variant: Variant,
    size: Size,
    disabled: bool,
    cx: &App,
) -> focus::Stop<Lit> {
    button_with(id, None, label, variant, size, disabled, cx)
}

/// buttonClass(variant, size) with a 16 px lucide icon before its label, in its ink.
pub fn icon_label_button(
    id: impl Into<ElementId>,
    icon: &str,
    label: impl Into<SharedString>,
    variant: Variant,
    size: Size,
    disabled: bool,
    cx: &App,
) -> focus::Stop<Lit> {
    button_with(id, Some(icon), label, variant, size, disabled, cx)
}

fn button_with(
    id: impl Into<ElementId>,
    icon: Option<&str>,
    label: impl Into<SharedString>,
    variant: Variant,
    size: Size,
    disabled: bool,
    cx: &App,
) -> focus::Stop<Lit> {
    let t = theme(cx);
    let (bg, ink, shadow) = match variant {
        Variant::Primary => (Some(t.c.accent), t.c.on_accent, t.shadow.control.clone()),
        Variant::Secondary => (Some(t.c.secondary_fill), t.c.accent_text, vec![]),
        Variant::Danger => (Some(t.c.danger), t.c.on_danger, t.shadow.control.clone()),
        Variant::Warn => (Some(t.c.warn), t.c.bg, t.shadow.control.clone()),
        Variant::Quiet => (None, t.c.ink2, vec![]),
    };
    let hover = t.c.hover;
    let ink_hover = t.c.ink;
    // A quiet button's icon lights with its words.
    let icon_lit = if variant == Variant::Quiet && !disabled { ink_hover } else { ink };
    let mut b = lit(div().id(id))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .font_weight(FontWeight::MEDIUM)
        .font_family(faces::SANS)
        .text_color(ink)
        .when(!disabled, |d| d.shadow(shadow))
        .when_some(icon, |d, name| d.child(lit_lucide(name, 16., ink, icon_lit)))
        .child(label.into());
    b = match size {
        Size::Md => b.h(px(34.)).rounded(radius::CONTROL).px(px(14.)).text_size(px(13.)),
        Size::Sm => b.h(px(28.)).rounded(radius::TILE).px(px(10.)).text_size(px(12.5)),
    };
    if let Some(bg) = bg {
        b = b.bg(bg);
    }
    if disabled {
        b = b.opacity(0.45);
    } else {
        b = b.cursor_pointer().lit_hover(move |s| match variant {
            Variant::Quiet => s.bg(hover).text_color(ink_hover),
            // brightness(1.06), as a light veil over the fill.
            _ => s.opacity(0.94),
        });
    }
    // A tab stop, as a <button> is, but while it's disabled.
    b.focus_stop(if size == Size::Md { radius::CONTROL } else { radius::TILE }, None).skip(disabled)
}

/// iconButtonClass: 30 px (26 small), idle in the second ink, the hover's fill under it.
pub fn icon_button(
    id: impl Into<ElementId>,
    name: &str,
    size: Size,
    active: bool,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> focus::Stop<Lit> {
    icon_button_in(id, name, size, active, disabled, None, on_click, cx)
}

/// `icon_button` with its glyph in `ink`, when given, at rest and under the pointer: a caller's `text-…!`, which wins
/// over the button's own ink and its hover's. The glyph is an `svg`, which paints in its own colour: a `.text_color`
/// on the button never reaches it.
#[allow(clippy::too_many_arguments)]
pub fn icon_button_in(
    id: impl Into<ElementId>,
    name: &str,
    size: Size,
    active: bool,
    disabled: bool,
    ink: Option<Hsla>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> focus::Stop<Lit> {
    let t = theme(cx);
    let (bx, r, glyph) = match size {
        Size::Md => (30., radius::TILE, 16.),
        Size::Sm => (26., px(8.), 14.),
    };
    let (ink, hover, hover_ink) = icon_button_inks(active, ink, &t.c);
    lit(div().id(id))
        .size(px(bx))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(r)
        .when(active, |d| d.bg(t.c.accent_tint))
        .text_color(ink)
        .when(disabled, |d| d.opacity(0.45))
        .when(!disabled, |d| {
            d.cursor_pointer().lit_hover(move |s| s.bg(hover).text_color(hover_ink)).on_click(on_click)
        })
        .child(lit_lucide(name, glyph, ink, if disabled { ink } else { hover_ink }))
        .focus_stop(r, None)
        .skip(disabled)
}

/// An icon button's glyph at rest, then its fill and its glyph under the pointer. The picked look (`active`) is the
/// same under the pointer: the source's recipe gives it no hover of its own, so the accent's tint and ink stay. A
/// caller's ink wins over the button's own at rest and under the pointer.
pub fn icon_button_inks(active: bool, ink: Option<Hsla>, c: &crate::theme::Palette) -> (Hsla, Hsla, Hsla) {
    let rest = ink.unwrap_or(if active { c.accent_text } else { c.ink2 });
    if active { (rest, c.accent_tint, rest) } else { (rest, c.hover, ink.unwrap_or(c.ink)) }
}

/// MediaButton's held mute or deafen (its `pressedTone` danger, desktop#807): its fill, its glyph, then its fill under
/// the pointer. A tint of the destructive colour under that colour, deeper under the pointer. The call stage is dark in
/// either theme, where the destructive colour, dark in the light theme, would be dim: there it's the call red's tint
/// behind its light ink, and the call red at 35 % under the pointer.
pub fn held_red(stage: bool, c: &crate::theme::Palette) -> (Hsla, Hsla, Hsla) {
    if stage {
        (c.call_red_tint, c.call_red_ink, crate::theme::mix_alpha(c.call_red, 0.35))
    } else {
        (crate::theme::mix_alpha(c.danger, 0.15), c.danger, crate::theme::mix_alpha(c.danger, 0.25))
    }
}

/// A Lucide icon at `size`, in `color`.
pub fn lucide(name: &str, size: f32, color: Hsla) -> gpui::Svg {
    svg().path(icon(name)).size(px(size)).flex_none().text_color(color)
}

/// A Lucide icon in `rest`, and in `lit` while the pointer is on the Lit around it: the colour its hover gives the text.
pub fn lit_lucide(name: &str, size: f32, rest: Hsla, lit: Hsla) -> LitPart {
    lit_part(lucide(name, size, rest), lucide(name, size, lit))
}

/// `.auth-link`: the accent's text, bold and underlined (an `<a>`'s own line, which the class leaves). A tab stop, as a
/// link is, its ring square (:focus-visible's accent outline wins over the class's own, by its weight).
pub fn link(id: impl Into<ElementId>, label: impl Into<SharedString>, cx: &App) -> focus::Stop<gpui::Stateful<Div>> {
    let t = theme(cx);
    div()
        .id(id)
        .text_color(t.c.accent_text)
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .underline()
        .child(label.into())
        .focus_stop(px(0.), None)
}

/// OVERLINE: the small uppercase label over a group.
pub fn overline(text: impl Into<SharedString>, cx: &App) -> Div {
    let t = theme(cx);
    div()
        .text_color(t.c.ink2)
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into().to_uppercase())
}

/// A spinner (`animate-spin`, a turn a second): its ring in `track`, a quarter of it lit in `lit`.
pub fn spinner(id: impl Into<ElementId>, size: f32, track: Hsla, lit: Hsla) -> impl IntoElement {
    div()
        .relative()
        .size(px(size))
        .flex_none()
        .child(svg().path(icon("duvet-ring")).absolute().inset_0().size(px(size)).text_color(track))
        .child(turning(id, svg().path(icon("duvet-arc")).absolute().inset_0().size(px(size)).text_color(lit)))
}

/// `animate-spin`: a turn a second, whatever motion the system asks for, as the source's spinners turn.
fn turning(id: impl Into<ElementId>, glyph: gpui::Svg) -> impl IntoElement {
    use gpui::{Animation, AnimationExt, Transformation, percentage};
    glyph.with_animation(id, Animation::new(std::time::Duration::from_secs(1)).repeat(), |s, delta| s.with_transformation(Transformation::rotate(percentage(delta))))
}

/// Lucide's LoaderCircle turning a turn a second (`<SpinnerIcon class="… animate-spin" />`).
pub fn loader_circle(id: impl Into<ElementId>, size: f32, color: Hsla) -> impl IntoElement {
    turning(id, lucide("loader-circle", size, color))
}

/// The busy button's spinner: its ink at 30% with its ink lit (`border-current/30 border-t-current`).
pub fn button_spinner(color: Hsla) -> impl IntoElement {
    spinner("button-spinner", 16., mix_alpha(color, 0.3), color)
}

/// Checkbox.Root: a 20 px well; checked, the accent's fill with its check. Its hairline is a border round those 20
/// px: the box is 22, pulled back by as much (-m-px), its corners 1 px rounder and its fill inside the border, so the
/// line lies where its ring did; checked, the border is transparent round the accent's 20 px (#800). A tab stop, as a
/// checkbox is: :focus-visible's ring goes round its border, 2 px out, as an outline goes round an input's border box
/// (an absolute child is placed inside the border, so 5 px out of it). A checkbox inside a row that toggles it (a
/// `<label>`) runs the row's toggle on its own keyboard click, which GPUI gives the focused element alone.
pub fn checkbox(id: impl Into<ElementId>, checked: bool, cx: &App) -> focus::Stop<gpui::Stateful<Div>> {
    let t = theme(cx);
    div()
        .id(id)
        .relative()
        .m(px(-1.))
        .size(px(22.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .border_1()
        .border_color(if checked { gpui::transparent_black() } else { t.c.line })
        .child(padding_fill(if checked { t.c.accent } else { t.c.card }, px(6.)))
        .cursor_pointer()
        .when(checked, |d| d.child(lucide("check", 14., t.c.on_accent)))
        .focus_stop(px(7.), None)
        .mark(focus_ring(px(7.), t.c.accent).inset(px(-5.)))
}

/// The click of a checkbox inside a row that toggles it (a `<label>`): `toggle`, the row's own, for its keyboard click
/// alone, as the pointer's press reaches the row. GPUI runs Enter and Space on the focused element's own click, never on
/// its row's.
pub fn keyed_click(toggle: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
    move |ev, window, cx| {
        if ev.is_keyboard() {
            toggle(ev, window, cx);
        }
    }
}

/// ui/Toggle: a 40 × 24 switch, the accent when on, its thumb sliding to the right. A tab stop, as Switch.Root's button
/// is, but a disabled one.
pub fn toggle(id: impl Into<ElementId>, on: bool, disabled: bool, cx: &App) -> focus::Stop<gpui::Stateful<Div>> {
    let t = theme(cx);
    div()
        .id(id)
        .relative()
        .w(px(40.))
        .h(px(24.))
        .flex_none()
        .rounded(px(12.))
        .bg(if on { t.c.accent } else { t.c.toggle_off })
        .when(disabled, |d| d.opacity(0.5))
        .when(!disabled, |d| d.cursor_pointer())
        .child(
            div()
                .absolute()
                .top(px(3.))
                .left(px(if on { 19. } else { 3. }))
                .size(px(18.))
                .rounded(px(10.))
                .bg(gpui::white())
                .shadow(vec![gpui::BoxShadow { color: gpui::hsla(0., 0., 0., 0.22), offset: gpui::point(px(0.), px(1.)), blur_radius: px(3.), spread_radius: px(0.) }]),
        )
        .focus_stop(px(12.), None)
        .skip(disabled)
}

/// CSS's `truncate`: one line, in the text style the box inherits, that ends in «…» where the box leaves it no more
/// room. The box takes the whole line's width, which a flex row can shrink, as `min-w-0 truncate` lets it.
///
/// GPUI's own `truncate` cuts nothing in a box sized by its text: a flex row measures an item's text at its widest
/// first, a text that doesn't wrap keeps that first measure whatever width it gets after, and the box only clips it.
/// Its cut also sums each character's width alone, without the kerning the line is drawn with, so a name that just
/// fits its box would lose its end. Here the whole line, never painted, sizes the box, and the line is drawn cut at
/// the width the box gets, where its shaped glyphs fall.
pub fn ellipsis(text: impl Into<SharedString>) -> Div {
    use unicode_segmentation::UnicodeSegmentation;
    let text: SharedString = text.into();
    // One line, a line break read as a space, as CSS's nowrap collapses it.
    let text: SharedString = if text.contains(['\n', '\r']) { text.replace(['\n', '\r'], " ").into() } else { text };
    div().relative().overflow_hidden().child(div().invisible().whitespace_nowrap().child(text.clone())).child(
        gpui::canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let style = window.text_style();
                let font_size = style.font_size.to_pixels(window.rem_size());
                let line_height = style.line_height.to_pixels(font_size.into(), window.rem_size());
                let shape = |text: SharedString, window: &mut Window| {
                    let runs = [style.to_run(text.len())];
                    window.text_system().shape_line(text, font_size, &runs, None)
                };
                let mut line = shape(text.clone(), window);
                let suffix = shape(SharedString::new_static("…"), window).width;
                if let Some(cut) = ellipsis_cut(text.grapheme_indices(true).map(|(at, _)| (at, line.x_for_index(at))), line.width, bounds.size.width, suffix) {
                    line = shape(format!("{}…", &text[..cut]).into(), window);
                }
                if let Err(err) = line.paint(bounds.origin, line_height, window, cx) {
                    eprintln!("ellipsis: {err:#}");
                }
            },
        )
        .absolute()
        .inset_0(),
    )
}

/// Where a line too long for `width` is cut to end in a `suffix` wide «…»: after the last of its points (a character's
/// byte index, with the x the shaped line reaches there) that leaves the «…» room, or at its start when none does.
/// None when the whole line fits.
fn ellipsis_cut(points: impl IntoIterator<Item = (usize, gpui::Pixels)>, line_width: gpui::Pixels, width: gpui::Pixels, suffix: gpui::Pixels) -> Option<usize> {
    if line_width <= width {
        return None;
    }
    Some(points.into_iter().take_while(|&(_, x)| x + suffix <= width).last().map_or(0, |(at, _)| at))
}

#[cfg(test)]
mod tests {
    use crate::ui::menu::tests::{call_at, sources};
    use std::path::Path;

    // MessageList's authorName (#303): a name too long for its row ends in «…», cut after the last character whose
    // start, where the shaped line puts it (its kerning in), leaves the «…» room; a name that fits, even to the pixel,
    // is drawn whole, and a box too narrow for the «…» keeps the «…» alone.
    #[test]
    fn a_line_too_long_for_its_box_ends_in_an_ellipsis() {
        use super::ellipsis_cut;
        use gpui::px;
        // "Tony Wayfarer", 91 px: where each character starts.
        let starts = [0., 8., 16., 24., 31., 35., 47., 54., 61., 66., 73., 80., 85.];
        let name = || starts.iter().enumerate().map(|(at, x)| (at, px(*x)));
        let (line, suffix) = (px(91.), px(10.));
        assert_eq!(ellipsis_cut(name(), line, px(91.), suffix), None);
        assert_eq!(ellipsis_cut(name(), line, px(120.), suffix), None);
        assert_eq!(ellipsis_cut(name(), line, px(90.), suffix), Some(11));
        assert_eq!(ellipsis_cut(name(), line, px(40.), suffix), Some(3));
        assert_eq!(ellipsis_cut(name(), line, px(5.), suffix), Some(0));
    }

    /// An icon button's glyph is an `svg`, which paints in its own colour: no `.text_color` on an icon button, which
    /// reaches no glyph, and a caller's ink goes in by `icon_button_in`, at rest and under the pointer (#279). A
    /// webhook's rename, and an emoji's or a sticker's, save with the alive green, as the source's
    /// `text-duvet-alive-text!`.
    #[test]
    fn a_callers_ink_reaches_an_icon_buttons_glyph() {
        let mut files = vec![];
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let mut green = vec![];
        for (path, text) in &files {
            if path.ends_with(Path::new("ui").join("mod.rs")) {
                continue;
            }
            for name in ["icon_button(", "icon_button_in("] {
                for (at, _) in text.match_indices(name) {
                    let call = call_at(text, at + name.len() - 1);
                    let after = text[at + name.len() - 1 + call.len()..].trim_start();
                    assert!(!after.starts_with(".text_color("), "{}: an icon button's .text_color never reaches its glyph: {call}", path.display());
                    if call.contains("Some(th.c.alive_text)") && call.contains("\"check\"") {
                        green.push(path.file_name().unwrap().to_string_lossy().into_owned());
                    }
                }
            }
        }
        green.sort();
        assert_eq!(green, ["emojis.rs", "webhooks.rs"]);
    }

    /// #800: a line round an element, or along one of its sides, is the element's own border, inside its box, where the
    /// layout sees it, as the source's borders.test.ts has it: no ring of 1 px or less draws one, neither `ring` nor the
    /// tabs' `inset_ring`, whose width is their call's first argument. Wider rings (the focus halos and tints, the
    /// voice, speaking and avatar rings) stay. The few 1 px rings left are below, each with why, and none of them may go
    /// unnoticed either.
    #[test]
    fn a_line_round_an_element_is_its_border_not_a_ring() {
        let kept: [(&str, &str, &str); 4] = [
            (
                "shell/panes.rs",
                "(1., crate::theme::mix_alpha(th.c.accent, 0.4), px(0.))",
                "A split's focused pane (PaneView's ring-1, which #800 keeps): its line, inside its edge, is a focus mark, as a \
                 focus halo is. As a border it would move the whole pane's content 1 px in each time the focus moves to it.",
            ),
            (
                "chat/view.rs",
                "(1., crate::theme::mix_alpha(th.c.mention_lit, 0.55), crate::theme::radius::CARD)",
                "A lit bubble's rim (PRISM_RIM): a masked span over the bubble's edge in the source, not a border, a ring or a \
                 shadow, which #800 leaves as it was; GPUI draws no gradient border, so it's one colour.",
            ),
            (
                "chat/profile.rs",
                "(1., th.c.line, radius::CARD_LG - px(1.))",
                "A profile card's edge, where its border would lie: its banner covers it on three sides, as the source's \
                 banner covers the card's border, and GPUI paints an element's border over its children. It's drawn \
                 again over the veil that dims the card while its status pill is open, as the dimming leaves the border.",
            ),
            ("settings/account.rs", "(1., th.c.line, radius::CARD - px(1.))", "The same card, Settings' preview of one's own profile."),
        ];
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![];
        sources(&src, &mut files);
        let mut found = vec![];
        for (path, text) in &files {
            let file = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
            // This file's own tests name the rings they look for.
            let text = if file == "ui/mod.rs" { &text[..text.find("#[cfg(test)]").unwrap()] } else { text.as_str() };
            for (at, _) in text.match_indices("ring(") {
                let before = text[..at].strip_suffix("inset_").unwrap_or(&text[..at]);
                if before.ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let call = call_at(text, at + "ring".len());
                let width = call[1..].split(',').next().unwrap_or("").trim();
                if width.parse::<f32>().is_ok_and(|w| w <= 1.) {
                    found.push((file.clone(), call.to_string()));
                }
            }
        }
        let allowed = |(file, call): &(String, String)| kept.iter().any(|(f, c, _)| f == file && c == call);
        let drawn: Vec<_> = found.iter().filter(|each| !allowed(*each)).collect();
        assert!(drawn.is_empty(), "a 1 px line drawn as a ring, where a border would be: {drawn:?}");
        // And nothing kept is gone.
        for (file, call, why) in kept {
            assert!(found.iter().any(|(f, c)| f == file && c == call), "{file} {call}: {why}");
        }
    }

    /// #808: nothing the port draws is glass, as the source's glass.test.ts has it. What floats over the page is the
    /// card, opaque (FLOATING_CARD: the card's fill, the float shadow, its edge a border in the line's colour): no
    /// file's code reads a glass token, declares or sets one, or fills with the glass, comments left out, which may
    /// name what was drawn before. And the pop ring, the colour of what floats for what cuts into a floating surface or
    /// heads its list, is the card's in both themes.
    #[test]
    fn what_floats_is_the_card_and_nothing_is_glass() {
        // A glass token read (th.c.glass, its strong one, its edge), declared or set (tokens.rs), the glass's fill, or
        // a GLASS recipe.
        let glass = regex::Regex::new(r"\.glass(?:_strong|_edge)?\b|\bglass(?:_strong|_edge)?:\s*(?:Hsla\b|rgba_u\()|\bglass_fill\b|\bGLASS(?:_STRONG)?\b").unwrap();
        for read in [
            ".bg(th.c.glass)",
            ".bg(ui::glass_fill(th.c.glass_strong, &th.c))",
            ".border_color(th.c.glass_edge)",
            "pub glass: Hsla,",
            "glass_strong: rgba_u(0x111116, 0.92),",
            "pub fn glass_fill(tint: Hsla, c: &Palette) -> Hsla {",
            "const GLASS: &str = \"\";",
            "GLASS_STRONG",
        ] {
            assert!(glass.is_match(read), "reads as glass: {read}");
        }
        for other in [
            ".bg(th.c.card)",
            ".border_color(th.c.line)",
            ".shadow(th.shadow.float.clone())",
            ".bg(th.c.pop_ring)",
            ".bg(th.c.media_scrim)",
            "ui::lucide(\"glasses\", 16., ink)",
            "\"a magnifying glass\"",
            "glass: true",
        ] {
            assert!(!glass.is_match(other), "isn't glass: {other}");
        }
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![];
        sources(&src, &mut files);
        let mut found = vec![];
        for (path, text) in &files {
            let file = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
            // This file's own tests name what they look for.
            let text = if file == "ui/mod.rs" { &text[..text.find("#[cfg(test)]").unwrap()] } else { text.as_str() };
            for line in text.lines().filter(|line| !line.trim_start().starts_with("//")) {
                found.extend(glass.find_iter(line).map(|m| format!("{file}: {}", m.as_str())));
            }
        }
        assert!(found.is_empty(), "glass, where what floats is the card: {found:?}");
        for mode in [crate::theme::Mode::Dark, crate::theme::Mode::Light] {
            let c = crate::theme::Theme::new(mode).c;
            assert_eq!(c.pop_ring, c.card, "{mode:?}: the pop ring is the card's colour");
        }
    }

    /// The picked look is the same under the pointer: an active icon button keeps the accent's tint and ink there, as
    /// the source's recipe gives it no hover of its own (#307). Another lights to the hover's fill and the first ink,
    /// and a caller's ink holds at rest and under the pointer in both.
    #[test]
    fn an_active_icon_button_keeps_its_accent_under_the_pointer() {
        let c = crate::theme::Theme::new(crate::theme::Mode::Dark).c;
        assert_eq!(super::icon_button_inks(true, None, &c), (c.accent_text, c.accent_tint, c.accent_text));
        assert_eq!(super::icon_button_inks(false, None, &c), (c.ink2, c.hover, c.ink));
        assert_eq!(super::icon_button_inks(true, Some(c.alive_text), &c), (c.alive_text, c.accent_tint, c.alive_text));
        assert_eq!(super::icon_button_inks(false, Some(c.alive_text), &c), (c.alive_text, c.hover, c.alive_text));
    }

    /// A held mute or deafen is no longer the solid call red under white (desktop#807): on the app's surfaces it's the
    /// destructive colour at 15 % under that colour, at 25 % under the pointer, in either theme, as that colour turns
    /// over with the theme; on the call stage, dark in both, the call red's tint behind its light ink, the red at 35 %
    /// under the pointer.
    #[test]
    fn a_held_mute_or_deafen_is_a_tint_of_the_red_under_its_red_glyph() {
        for mode in [crate::theme::Mode::Dark, crate::theme::Mode::Light] {
            let c = crate::theme::Theme::new(mode).c;
            let danger = |a: f32| gpui::Hsla { a, ..c.danger };
            assert_eq!(super::held_red(false, &c), (danger(0.15), c.danger, danger(0.25)));
            assert_eq!(super::held_red(true, &c), (c.call_red_tint, c.call_red_ink, gpui::Hsla { a: 0.35, ..c.call_red }));
        }
    }

    /// MediaButton's four places (the sidebar's foot, the call panel, a voice room's bar, the call stage) take their
    /// held mute and deafen from `held_red`, the stage its own, and deepen it under the pointer only while they aren't
    /// disabled, as a moderator's mute or deafen holds them, faded. Only the stage's Leave keeps the solid call red.
    #[test]
    fn every_media_button_holds_its_mute_and_deafen_the_same_way() {
        let body = |text: &str, name: &str| {
            let text = text.replace("\r\n", "\n");
            let at = text.find(&format!("fn {name}(")).unwrap();
            let end = at + text[at..].find("\n}\n").unwrap();
            text[at..end].to_string()
        };
        let quiet = body(include_str!("../shell/sidebar.rs"), "quiet_square");
        let panel = body(include_str!("../shell/voice_panel.rs"), "panel_button");
        let bar = body(include_str!("../chat/voice_room.rs"), "media_button");
        let stage = body(include_str!("../chat/voice_room.rs"), "stage_button");
        assert!(quiet.contains("ui::held_red(false, &th.c)"));
        assert!(quiet.contains(".when(!disabled, |d| d.hover(move |s| s.bg(hover)))"));
        assert!(panel.contains("ui::held_red(false, &th.c)"));
        assert!(panel.contains(".when(!disabled && pressed && danger, |d| d.hover(move |s| s.bg(deeper)))"));
        assert!(bar.contains("ui::held_red(false, &th.c)"));
        assert!(stage.contains("ui::held_red(true, &th.c)"));
        for held in [&bar, &stage] {
            assert!(held.contains("let held = pressed && danger && !leave;"));
            assert!(held.contains(".when(!disabled && held, |d| d.hover(move |s| s.bg(deeper)))"));
        }
        for drawn in [&quiet, &panel, &bar, &stage] {
            assert!(drawn.contains(".when(disabled, |d| d.opacity(0.45).cursor_not_allowed())"));
        }
        for held in [&quiet, &panel, &bar] {
            assert!(!held.contains("call_red"));
        }
        assert_eq!(stage.matches("(th.c.call_red, gpui::white())").count(), 1);
        assert!(stage.contains("if leave {\n        (th.c.call_red, gpui::white())"));
    }
}
