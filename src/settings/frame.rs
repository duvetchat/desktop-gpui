//! SettingsFrame.svelte: the chassis both settings screens share (the user's and a Space's). A sheet over the app,
//! its side panel holding a head of its own, the search over the sections' names, the sections in their groups and
//! an optional foot, and the page of the section picked: its toolbar with its name and Close, its content (760 wide,
//! 940 when `wide`), and the bars under it.
use std::rc::Rc;

use gpui::{
    AnyElement, Context, Entity, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, deferred, div, prelude::FluentBuilder, px, relative,
};

use super::recipes;
use crate::i18n::t;
use crate::motion::{Surface, surface};
use crate::shell::AppView;
use crate::theme::{radius, theme};
use crate::ui::{self, Size, text_input::TextInput};

pub type Act = Rc<dyn Fn(&mut AppView, &mut Context<AppView>)>;

/// A section's place in the side panel.
pub struct NavEntry {
    pub key: String,
    pub label: String,
    pub icon: &'static str,
    pub tile: u32,
    pub picked: bool,
    /// A count on its row (the team invites waiting), none at 0.
    pub count: usize,
    pub pick: Act,
}

pub struct Frame {
    /// Ids of this screen's own, so two screens never share an element's state.
    pub id: &'static str,
    pub head: AnyElement,
    pub query: Entity<TextInput>,
    /// The groups as the search leaves them: a title and its entries.
    pub groups: Vec<(String, Vec<NavEntry>)>,
    pub foot: Option<AnyElement>,
    pub title: String,
    /// The page's key, so each section scrolls from its top.
    pub page_key: String,
    pub wide: bool,
    pub content: Vec<AnyElement>,
    pub bars: Vec<AnyElement>,
    pub close: Act,
    /// Whether Escape closes it now (not while a dialog of its own is open).
    pub escape_closes: Rc<dyn Fn(&AppView) -> bool>,
}

/// filterNav: only the sections whose label has what's typed (any case); a group left empty goes.
pub fn filter_nav<T: Copy>(groups: Vec<(&'static str, Vec<T>)>, query: &str, label: impl Fn(T) -> String) -> Vec<(&'static str, Vec<T>)> {
    let wanted = query.trim().to_lowercase();
    groups
        .into_iter()
        .map(|(title, items)| (title, if wanted.is_empty() { items } else { items.into_iter().filter(|s| label(*s).to_lowercase().contains(&wanted)).collect() }))
        .filter(|(_, items)| !items.is_empty())
        .collect()
}

impl AppView {
    pub(crate) fn settings_frame(&mut self, f: Frame, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let vp = window.viewport_size();
        let width = (f32::from(vp.width) - 48.).min(1040.);
        let height = (f32::from(vp.height) - 48.).min(760.);

        // The search, on the side panel's field. Its hairline is a border inside its box, its fill within it and its
        // padding 0.5 px less; focused, the fill reaches the edge again, under the border gone clear, inside the
        // accent's ring (#800).
        let focused = f.query.read(cx).is_focused(window);
        let qhandle = gpui::Focusable::focus_handle(f.query.read(cx), cx);
        let search = div()
            .relative()
            .mt(px(12.))
            .h(px(36.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(9.5))
            .rounded(radius::TILE)
            .border(px(0.5))
            .when(focused, |d| d.border_color(gpui::transparent_black()).bg(th.c.sb_field).child(ui::ring(2., th.c.accent, radius::TILE).inset(px(-2.5))))
            .when(!focused, |d| d.border_color(th.c.sb_edge).child(ui::padding_fill(th.c.sb_field, radius::TILE - px(0.5))))
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, _| window.focus(&qhandle))
            .child(ui::lucide("search", 15., th.c.ink2))
            .child(div().min_w_0().flex_1().text_size(px(13.5)).text_color(th.c.ink).child(f.query.clone()));

        let mut nav = div().id(SharedString::from(format!("{}-nav", f.id))).mt(px(12.)).min_h_0().flex_1().overflow_y_scroll().flex().flex_col().gap(px(16.));
        if f.groups.is_empty() {
            nav = nav.child(div().px(px(10.)).py(px(8.)).text_size(px(13.)).text_color(th.c.ink2).child(t("settings_search_empty")));
        }
        for (title, items) in f.groups {
            // A group without a title (a room's settings) has its items alone.
            let mut group = div().flex().flex_col().gap(px(4.)).when(!title.is_empty(), |d| d.child(div().px(px(10.)).pt(px(12.)).pb(px(8.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(title)));
            for e in items {
                let pick = e.pick.clone();
                group = group.child(
                    recipes::nav_item(SharedString::from(format!("{}-nav-{}", f.id, e.key)), e.picked, false, cx)
                        .on_click(cx.listener(move |this, _, _, cx| pick(this, cx)))
                        .child(div().size(px(28.)).flex_none().rounded(radius::TILE).bg(gpui::rgb(e.tile)).flex().items_center().justify_center().child(ui::lucide(e.icon, 16., gpui::white())))
                        .child(div().min_w_0().flex_1().truncate().child(e.label))
                        .when(e.count > 0, |d| d.child(recipes::count_badge(e.count, cx))),
                );
            }
            nav = nav.child(group);
        }
        let side = div()
            .w(px(272.))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .px(px(12.))
            .pt(px(14.))
            .pb(px(16.))
            .rounded_l(px(24.))
            .bg(th.c.sb_bg)
            .border_r_1()
            .border_color(th.c.sb_edge)
            .child(f.head)
            .child(search)
            .child(nav)
            .children(f.foot.map(|foot| div().mt(px(12.)).flex_none().child(foot)));

        // The page: its toolbar, its content, and the bars under it.
        let close = f.close.clone();
        let toolbar = div()
            .h(px(60.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(32.))
            .pr(px(20.))
            .border_b_1()
            .border_color(th.c.line)
            .child(div().min_w_0().flex_1().truncate().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(f.title))
            .child(ui::icon_button(SharedString::from(format!("{}-close", f.id)), "x", Size::Md, false, false, cx.listener(move |this, _, _, cx| close(this, cx)), cx).tooltip(ui::tooltip::tip(t("settings_close"), None)));
        let bars = f.bars;
        let page = div()
            .min_w_0()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .rounded_r(px(24.))
            .bg(th.c.bg)
            .child(toolbar)
            .child(
                div()
                    .id(SharedString::from(format!("{}-page-{}", f.id, f.page_key)))
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .px(px(32.))
                    .pt(px(28.))
                    .pb(px(48.))
                    .child(div().mx_auto().w_full().max_w(px(if f.wide { 940. } else { 760. })).flex().flex_col().gap(px(28.)).children(f.content)),
            )
            .when(!bars.is_empty(), |d| d.child(div().flex_none().flex().flex_col().gap(px(8.)).children(bars)));

        let card = div()
            .id(SharedString::from(f.id))
            .occlude()
            .w(px(width))
            .h(px(height))
            .flex()
            .rounded(px(24.))
            .overflow_hidden()
            .shadow(th.shadow.float.clone())
            .text_color(th.c.ink)
            .font_family(crate::theme::faces::SANS)
            .line_height(relative(1.5))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(side)
            .child(page);
        let view = cx.entity().downgrade();
        let close_key = view.clone();
        let (close_esc, close_scrim, escape_closes) = (f.close.clone(), f.close, f.escape_closes);
        deferred(
            div()
                .id(SharedString::from(format!("{}-scrim", f.id)))
                .absolute()
                .top_0()
                .left_0()
                .w(vp.width)
                .h(vp.height)
                .flex()
                .items_center()
                .justify_center()
                .occlude()
                .on_key_down(move |ev: &KeyDownEvent, _, cx| {
                    if ev.keystroke.key == "escape" {
                        let _ = close_key.update(cx, |this, cx| {
                            if escape_closes(this) {
                                close_esc(this, cx);
                            }
                        });
                    }
                })
                .on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| close_scrim(this, cx));
                })
                // The scrim's scrim-in and scrim-out, and the card's sheet-in and sheet-out, each its own (#400). The card
                // keeps the focus as a Dialog's content does (#267).
                .child(surface(Surface::Scrim, "settings-scrim-shade", div().absolute().top_0().left_0().size_full().bg(th.c.scrim)))
                .child(surface(Surface::Sheet, "settings-card", crate::ui::focus::scope(card, crate::ui::focus::Opens::First))),
        )
        // Under the dialogs, menus and toasts it opens (900 and up).
        .with_priority(800)
        .into_any_element()
    }
}
