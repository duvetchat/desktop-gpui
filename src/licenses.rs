//! Licenses.svelte and lib/licenses.ts: the notices of what the app ships (assets/licenses.json, which
//! tools/third-party-notices.py writes), in Settings → Licenses and on /licenses. Each is a row that opens its notice:
//! the crates linked into the app, then the fonts, emoji and icons, then the encryption core's, which this build
//! doesn't carry.
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::OnceLock;

use gpui::{
    AnyElement, App, AppContext, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative,
};
use serde::Deserialize;

use crate::app::{Navigate, Route};
use crate::i18n::t;
use crate::settings::recipes::{self, Tone};
use crate::theme::{faces, radius, theme};
use crate::ui::{self, focus::FocusStop};

#[derive(Clone, Debug, Deserialize)]
pub struct Notice {
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    /// As an SPDX expression.
    pub license: String,
    pub text: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct Licenses {
    pub page: Vec<Notice>,
    pub bun: Vec<Notice>,
    pub runtime: Vec<Notice>,
    pub assets: Vec<Notice>,
    pub core: Option<serde_json::Value>,
}

/// The notices, read once from the build.
pub fn licenses() -> &'static Licenses {
    static L: OnceLock<Licenses> = OnceLock::new();
    L.get_or_init(|| match serde_json::from_str(include_str!("../assets/licenses.json")) {
        Ok(l) => l,
        Err(e) => {
            log::error!("[licenses] The notices didn't read: {e}");
            Licenses::default()
        }
    })
}

/// GROUPS: each list with its title.
const GROUPS: [&str; 4] = ["settings_licenses_page", "settings_licenses_bun", "settings_licenses_runtime", "settings_licenses_assets"];

/// A notice's row and, while open, its text.
fn notice_row(n: &Notice, open: bool, on_toggle: Rc<dyn Fn(String, &mut Window, &mut App)>, cx: &App) -> AnyElement {
    let th = theme(cx);
    let key = format!("{}@{}", n.name, n.version.clone().unwrap_or_default());
    let hover = crate::theme::mix_alpha(th.c.ink, 0.05);
    let tag_bg = crate::theme::mix_alpha(th.c.ink, 0.1);
    let toggle_key = key.clone();
    let header = div()
        .id(SharedString::from(format!("lic-{key}")))
        .min_h(px(52.))
        .w_full()
        .flex()
        .items_center()
        .gap(px(12.))
        .px(px(16.))
        .py(px(10.))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(move |_, w, cx| on_toggle(toggle_key.clone(), w, cx))
        // Disclosure's button: a tab stop, its ring square.
        .focus_stop(px(0.), None)
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_wrap()
                .items_baseline()
                .child(div().text_size(px(14.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(n.name.clone()))
                .children(n.version.clone().map(|v| div().ml(px(6.)).text_size(px(13.)).text_color(th.c.ink2).child(v))),
        )
        .when(!n.license.is_empty(), |d| d.child(div().max_w(relative(0.4)).child(recipes::tag(n.license.clone(), tag_bg, th.c.ink2).truncate())))
        // Disclosure's arrow: right while folded, down while open.
        .child(ui::lucide(if open { "chevron-down" } else { "chevron-right" }, 16., th.c.ink2));
    let mut out = div().flex().flex_col().child(header);
    if open {
        out = out.child(
            div().px(px(16.)).pb(px(16.)).child(
                div()
                    .id(SharedString::from(format!("lic-text-{key}")))
                    .max_h(px(420.))
                    .overflow_y_scroll()
                    .rounded(radius::ROW)
                    .bg(th.c.sunk)
                    .p(px(12.))
                    .font_family(faces::MONO)
                    .text_size(px(12.))
                    .line_height(relative(1.55))
                    .text_color(th.c.ink2)
                    .child(n.text.clone()),
            ),
        );
    }
    out.into_any_element()
}

/// The lead, each group of notices, and the encryption core's.
pub fn licenses_content(open: &HashSet<String>, on_toggle: Rc<dyn Fn(String, &mut Window, &mut App)>, cx: &App) -> Vec<AnyElement> {
    let l = licenses();
    let mut out = vec![recipes::note(t("settings_licenses_lead"), cx).into_any_element()];
    for (title, list) in GROUPS.iter().zip([&l.page, &l.bun, &l.runtime, &l.assets]) {
        if list.is_empty() {
            continue;
        }
        let rows = list
            .iter()
            .map(|n| notice_row(n, open.contains(&format!("{}@{}", n.name, n.version.clone().unwrap_or_default())), on_toggle.clone(), cx))
            .collect();
        out.push(recipes::group(Some(t(title)), None, false, rows, cx));
    }
    // The core's notices, of the commit the build pins; none in this build.
    let (callout, _) = recipes::callout(Tone::Warn, cx);
    out.push(recipes::group(Some(t("settings_licenses_core")), None, false, vec![div().m(px(12.)).child(callout.child(t("settings_licenses_core_missing"))).into_any_element()], cx));
    out
}

impl crate::shell::AppView {
    pub(crate) fn licenses_section(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let view = cx.entity().downgrade();
        let toggle: Rc<dyn Fn(String, &mut Window, &mut App)> = Rc::new(move |key, _, cx| {
            let _ = view.update(cx, |this, cx| {
                if !this.licenses_open.remove(&key) {
                    this.licenses_open.insert(key);
                }
                cx.notify();
            });
        });
        let open = self.licenses_open.clone();
        licenses_content(&open, toggle, cx)
    }
}

/// routes/licenses: the notices on a page of their own, from the sign-in pages' foot, with Go back.
pub struct LicensesPage {
    open: HashSet<String>,
    back: Route,
}

impl LicensesPage {
    pub fn new(back: Route) -> Self {
        LicensesPage { open: HashSet::new(), back }
    }
}

impl gpui::EventEmitter<Navigate> for LicensesPage {}

impl Render for LicensesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = theme(cx).clone();
        window.set_window_title(&t("public_licenses_page_title"));
        let view = cx.entity().downgrade();
        let toggle: Rc<dyn Fn(String, &mut Window, &mut App)> = Rc::new(move |key, _, cx| {
            let _ = view.update(cx, |this, cx| {
                if !this.open.remove(&key) {
                    this.open.insert(key);
                }
                cx.notify();
            });
        });
        let back = self.back.clone();
        div()
            .id("licenses-page")
            .size_full()
            .overflow_y_scroll()
            .bg(th.c.bg)
            .text_color(th.c.ink)
            .font_family(faces::SANS)
            .line_height(relative(1.5))
            .child(
                div()
                    .mx_auto()
                    .w_full()
                    .max_w(px(760.))
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .px(px(32.))
                    .py(px(32.))
                    .child(
                        div().flex().child(
                            div()
                                .id("licenses-back")
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_size(px(13.))
                                .text_color(th.c.accent_text)
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .child(ui::lucide("arrow-left", 14., th.c.accent_text))
                                .child(div().underline().child(t("public_licenses_back")))
                                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Navigate(back.clone()))))
                                .focus_stop(px(0.), None),
                        ),
                    )
                    .child(div().text_size(px(32.)).line_height(relative(1.1)).font_weight(FontWeight::BOLD).child(t("public_licenses_title")))
                    .children(licenses_content(&self.open, toggle, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_carries_every_crate_and_asset_with_its_text() {
        let l = licenses();
        assert!(l.page.len() > 100);
        assert!(l.page.iter().all(|n| !n.text.trim().is_empty() && !n.license.is_empty()));
        assert!(l.page.iter().any(|n| n.name == "gpui"));
        let assets: Vec<&str> = l.assets.iter().map(|n| n.name.as_str()).collect();
        for name in ["Inter", "Roboto", "Fraunces", "Fira Mono", "Twemoji", "Lucide", "emoji-datasource"] {
            assert!(assets.contains(&name), "{name}");
        }
        assert!(l.core.is_none());
    }
}
