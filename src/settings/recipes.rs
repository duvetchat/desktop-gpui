//! settings/recipes.ts, SettingsGroup.svelte and SettingsRow.svelte: the pieces every settings page is made of.
use gpui::{AnyElement, App, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, Stateful, Styled, div, prelude::FluentBuilder, px, relative};

use crate::theme::{radius, theme};
use crate::ui::{self, LitHover, focus::FocusStop};

/// navItemClass: a side panel's item, at rest, picked, or dangerous (the way out). A tab stop, as its button is.
pub fn nav_item(id: impl Into<ElementId>, picked: bool, danger: bool, cx: &App) -> ui::focus::Stop<Stateful<gpui::Div>> {
    let th = theme(cx);
    let (sb_hover, danger_tint) = (th.c.sb_hover, crate::theme::mix_alpha(th.c.danger, 0.1));
    div()
        .id(id)
        .h(px(40.))
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(10.))
        .rounded(radius::TILE)
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .when(danger, |d| d.text_color(th.c.danger).hover(move |s| s.bg(danger_tint)))
        .when(!danger && picked, |d| d.bg(th.c.accent_tint).text_color(th.c.ink))
        .when(!danger && !picked, |d| d.text_color(th.c.ink).hover(move |s| s.bg(sb_hover)))
        .focus_stop(radius::TILE, None)
}

/// countBadgeClass("md"): the accent's round badge, its figures bold.
pub fn count_badge(count: usize, cx: &App) -> gpui::Div {
    let th = theme(cx);
    crate::shell::sidebar::chip(count.to_string(), th.c.accent, th.c.on_accent)
}

/// GROUP_TITLE.
pub fn group_title(text: impl Into<gpui::SharedString>, cx: &App) -> gpui::Div {
    let th = theme(cx);
    div().px(px(8.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(text.into().to_uppercase())
}

/// NOTE: a note under a card, or a section's opening line.
pub fn note(text: impl Into<gpui::SharedString>, cx: &App) -> gpui::Div {
    let th = theme(cx);
    div().px(px(8.)).text_size(px(13.)).line_height(relative(1.5)).text_color(th.c.ink2).child(text.into())
}

/// CARD: what a group's rows sit in.
pub fn card(cx: &App) -> gpui::Div {
    let th = theme(cx);
    div().bg(th.c.card).shadow(th.shadow.raised.clone()).overflow_hidden().rounded(radius::CARD)
}

/// SettingsGroup: its title (and a button of its own at its right), a card of rows split by hairlines, and a note
/// under it. `plain` cards hold the caller's own inside, padded.
pub fn group(title: Option<String>, note_text: Option<String>, plain: bool, rows: Vec<AnyElement>, cx: &App) -> AnyElement {
    let th = theme(cx);
    let mut inside = card(cx);
    if plain {
        inside = inside.p(px(20.)).children(rows);
    } else {
        for (i, row) in rows.into_iter().enumerate() {
            inside = inside.child(div().when(i > 0, |d| d.border_t_1().border_color(th.c.line)).child(row));
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .when_some(title, |d, title| d.child(div().min_h(px(24.)).flex().items_center().child(group_title(title, cx))))
        .child(inside)
        .when_some(note_text, |d, n| d.child(note(n, cx)))
        .into_any_element()
}

/// ROW_TILE: a row's 34 px tile, the secondary fill under the accent's glyph.
pub fn row_tile(icon: &str, cx: &App) -> gpui::Div {
    let th = theme(cx);
    div().size(px(34.)).flex_none().rounded(radius::TILE).bg(th.c.secondary_fill).flex().items_center().justify_center().child(ui::lucide(icon, 18., th.c.accent_text))
}

/// SettingsRow: an optional tile, a label with a line under it, and its control at the right; `stacked` puts the
/// control under the words.
pub fn row(icon: Option<&str>, label: impl Into<gpui::SharedString>, line: Option<String>, stacked: bool, controls: Vec<AnyElement>, cx: &App) -> AnyElement {
    let th = theme(cx);
    let words = div()
        .min_w_0()
        .flex_1()
        .flex()
        .items_center()
        .gap(px(12.))
        .children(icon.map(|i| row_tile(i, cx)))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(div().text_size(px(14.5)).line_height(relative(1.35)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(label.into()))
                .children(line.map(|l| div().mt(px(4.)).text_size(px(13.)).line_height(relative(1.45)).text_color(th.c.ink2).child(l))),
        );
    let mut r = div().min_h(px(60.)).flex().px(px(16.)).py(px(12.));
    r = if stacked { r.flex_col().justify_center().gap(px(10.)) } else { r.items_center().gap(px(16.)) };
    r.child(words)
        .when(!controls.is_empty(), |d| d.child(div().flex_none().flex().items_center().gap(px(8.)).when(stacked, |d| d.w_full()).children(controls)))
        .into_any_element()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    Warn,
    Good,
    Danger,
}

/// calloutClass: a line that needs seeing, tinted by what it says; its ink for the caller's icon.
pub fn callout(tone: Tone, cx: &App) -> (gpui::Div, Hsla) {
    let th = theme(cx);
    let (bg, ink) = match tone {
        Tone::Info => (th.c.secondary_fill, th.c.ink),
        Tone::Warn => (crate::theme::mix_alpha(th.c.warn, 0.1), th.c.warn),
        Tone::Good => (crate::theme::mix_alpha(th.c.alive, 0.1), th.c.alive_text),
        Tone::Danger => (crate::theme::mix_alpha(th.c.danger, 0.1), th.c.danger),
    };
    (div().flex().gap(px(12.)).rounded(radius::ROW).px(px(14.)).py(px(12.)).text_size(px(13.5)).line_height(relative(1.5)).bg(bg).text_color(ink), ink)
}

/// A callout of words alone, which wrap inside it: a flex row's text child keeps its one-line width, so they go in a box
/// that shrinks, as a callout with an icon puts its words (#431).
pub fn callout_text(tone: Tone, words: impl IntoElement, cx: &App) -> gpui::Div {
    callout(tone, cx).0.child(div().min_w_0().flex_1().child(words))
}

/// TAG: a tag on a row (Current, Admin), whole on one line.
pub fn tag(text: impl Into<gpui::SharedString>, bg: Hsla, ink: Hsla) -> gpui::Div {
    div().flex_none().rounded(px(6.)).px(px(8.)).py(px(4.)).text_size(px(11.)).line_height(px(11.)).font_weight(FontWeight::SEMIBOLD).bg(bg).text_color(ink).child(text.into())
}

/// LABEL: a field's label in a form.
pub fn label(text: impl Into<gpui::SharedString>, cx: &App) -> gpui::Div {
    let th = theme(cx);
    div().mb(px(8.)).text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(text.into())
}

/// ACTION_BAR: a bar over the page's foot while something waits (unsaved changes, files picked).
pub fn action_bar(cx: &App) -> gpui::Div {
    let th = theme(cx);
    div()
        .mx(px(32.))
        .mb(px(16.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .rounded(radius::CARD)
        .py(px(12.))
        .pr(px(12.))
        .pl(px(20.))
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .bg(th.c.card)
        .shadow(th.shadow.lifted.clone())
}

/// iconButtonClass with `danger`: the ink at rest, the destructive colour on its hover. The glyph is an `svg`, which
/// paints in its own colour, so it lights as a `lit_part` of the button's Lit: a `.hover` reaches the fill alone.
pub fn danger_icon_button(id: impl Into<ElementId>, icon: &str, cx: &App) -> ui::focus::Stop<ui::Lit> {
    let th = theme(cx);
    let (ink, tint, danger) = danger_icon_inks(&th.c);
    div()
        .id(id)
        .size(px(30.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::TILE)
        .cursor_pointer()
        .lit_hover(move |s| s.bg(tint))
        .child(ui::lit_lucide(icon, 16., ink, danger))
        .focus_stop(radius::TILE, None)
}

/// A removal's icon button: its glyph at rest, then its fill and its glyph under the pointer
/// (`hover:bg-duvet-danger/15! hover:text-duvet-danger!`).
pub fn danger_icon_inks(c: &crate::theme::Palette) -> (Hsla, Hsla, Hsla) {
    (c.ink, crate::theme::mix_alpha(c.danger, 0.15), c.danger)
}

/// A message's rich text (`<b>…</b>` and the like) as one run of text that wraps as a paragraph: its tagged pieces in
/// `tag_weight`, and in `tag_ink` when given.
pub fn rich_text(text: &str, tag_weight: FontWeight, tag_ink: Option<Hsla>) -> gpui::StyledText {
    let mut plain = String::new();
    let mut highlights = vec![];
    for piece in crate::i18n::rich(text) {
        match piece {
            crate::i18n::Piece::Plain(s) => plain.push_str(&s),
            crate::i18n::Piece::Tag(_, s) => {
                let start = plain.len();
                plain.push_str(&s);
                highlights.push((start..plain.len(), gpui::HighlightStyle { font_weight: Some(tag_weight), color: tag_ink, ..Default::default() }));
            }
        }
    }
    gpui::StyledText::new(plain).with_highlights(highlights)
}

/// A quiet small button in the danger's ink, the danger at 15% under the pointer (`text-duvet-danger!
/// hover:bg-duvet-danger/15!`), with an optional icon before its label. A tab stop, as its button is, but a disabled one.
pub fn danger_quiet_button(id: impl Into<ElementId>, label: impl Into<gpui::SharedString>, icon: Option<&str>, disabled: bool, cx: &App) -> ui::focus::Stop<Stateful<gpui::Div>> {
    let th = theme(cx);
    let danger = th.c.danger;
    div()
        .id(id)
        .h(px(28.))
        .px(px(10.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .rounded(radius::TILE)
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .font_family(crate::theme::faces::SANS)
        .text_color(danger)
        .when(disabled, |d| d.opacity(0.45))
        .when(!disabled, |d| d.cursor_pointer().hover(move |s| s.bg(crate::theme::mix_alpha(danger, 0.15))))
        .children(icon.map(|i| ui::lucide(i, 13., danger)))
        .child(label.into())
        .focus_stop(radius::TILE, None)
        .skip(disabled)
}

/// SKELETON: a row's place while it loads, the secondary fill pulsing.
pub fn skeleton(id: impl Into<ElementId>, height: f32, cx: &App) -> AnyElement {
    use crate::motion::Moving;
    use gpui::Animation;
    let th = theme(cx);
    div()
        .id(id)
        .w_full()
        .h(px(height))
        .rounded(radius::ROW)
        .bg(th.c.secondary_fill)
        // animate-pulse: half its opacity and back, every 2 s.
        .moving("pulse", Animation::new(std::time::Duration::from_secs(2)).repeat(), |d, delta| {
            let wave = (delta * std::f32::consts::TAU).cos() * 0.25 + 0.75;
            d.opacity(wave)
        })
}

#[cfg(test)]
mod tests {
    /// A removal's icon button lights its glyph with its fill: under the pointer the destructive colour's tint, and the
    /// glyph in that colour, the ink at rest (#304). The glyph is an `svg`, which a `.hover` never reaches: it lights
    /// as a `lit_part` under the button's `lit_hover`.
    #[test]
    fn a_removals_icon_button_lights_its_glyph_under_the_pointer() {
        let c = crate::theme::Theme::new(crate::theme::Mode::Dark).c;
        assert_eq!(super::danger_icon_inks(&c), (c.ink, crate::theme::mix_alpha(c.danger, 0.15), c.danger));
        let file = include_str!("recipes.rs").replace("\r\n", "\n");
        let button = &file[file.find("pub fn danger_icon_button(").unwrap()..];
        let button = &button[..button.find("\n}\n").unwrap()];
        assert!(button.contains(".lit_hover(move |s| s.bg(tint))") && button.contains(".child(ui::lit_lucide(icon, 16., ink, danger))"), "{button}");
    }

    /// A callout of words alone wraps them inside it (#431): a flex row's text child keeps its one-line width, which ran
    /// out of the callout, so its words go in a box that shrinks. No callout takes them straight.
    #[test]
    fn a_callouts_words_wrap_inside_it() {
        let src = |s: &str| s.replace("\r\n", "\n");
        assert!(src(include_str!("recipes.rs")).contains("callout(tone, cx).0.child(div().min_w_0().flex_1().child(words))"));
        for file in [include_str!("devices.rs"), include_str!("account.rs"), include_str!("files.rs"), include_str!("transfers.rs"), include_str!("../space_settings/files.rs"), include_str!("../licenses.rs")] {
            let file = src(file);
            let mut at = 0;
            while let Some(i) = file[at..].find("recipes::callout(") {
                at += i + 1;
                let made = &file[at..at + file[at..].find(';').unwrap()];
                assert!(!made.contains(").0.child("), "{made}");
            }
        }
        assert!(src(include_str!("devices.rs")).contains("recipes::callout_text(Tone::Info, t(\"e2e_key_in_file\"), cx)"));
        assert!(src(include_str!("../licenses.rs")).contains("recipes::callout_text(Tone::Warn, t(\"settings_licenses_core_missing\"), cx)"));
    }
}
