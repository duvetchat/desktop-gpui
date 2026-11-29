//! StatusMenu: the user panel's menu of the statuses the user can choose (lib/status.ts's STATUS_CHOICES), above its
//! trigger (side top, align start, 6 px away), 288 px wide. The chosen one carries the check, and choosing it again
//! does nothing; every item is disabled while a choice is on its way. Every session hears of a change
//! (USER_STATUS_UPDATE), this one too; the menu shows it at once.
use std::cell::Cell;
use std::rc::Rc;

use gpui::{AnyElement, AppContext, Bounds, Context, Corner, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, StatefulInteractiveElement, Styled, Window, div, point, prelude::FluentBuilder, px, relative};

use crate::i18n::t;
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{radius, theme};
use crate::ui::{self, menu, toast::Kind};

/// STATUS_CHOICES: online and do not disturb, each with its note.
pub const STATUS_CHOICES: [(u8, &str, &str); 2] = [(1, "status_online", "status_online_note"), (2, "status_dnd", "status_dnd_note")];

/// The menu, open: where its trigger is, and whether a choice is on its way.
pub struct StatusMenuOpen {
    pub trigger: Bounds<Pixels>,
    pub saving: bool,
}

/// chosenStatus: do not disturb, or else online.
pub fn chosen_status(status: Option<u8>) -> u8 {
    if status == Some(2) { 2 } else { 1 }
}

impl AppView {
    /// Opens (or closes) the menu above the trigger whose box `trigger` holds.
    pub(crate) fn toggle_status_menu(&mut self, trigger: &Rc<Cell<Bounds<Pixels>>>, cx: &mut Context<Self>) {
        self.status_menu = match self.status_menu {
            Some(_) => None,
            None => Some(StatusMenuOpen { trigger: trigger.get(), saving: false }),
        };
        cx.notify();
    }

    fn choose_status(&mut self, status: u8, cx: &mut Context<Self>) {
        let current = chosen_status(store(cx).read(cx).state.current_user.as_ref().and_then(|u| u.status));
        let Some(menu) = self.status_menu.as_mut() else { return };
        if menu.saving || status == current {
            return;
        }
        menu.saving = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let body = serde_json::json!({ "status": status });
            let res = cx.background_spawn(async move { crate::api::request("PUT", "/api/users/@me/status", Some(&body), crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(saved) => {
                        let id = saved["id"].as_str().unwrap_or("").to_string();
                        let status = chosen_status(saved["status"].as_u64().map(|s| s as u8));
                        store(cx).update(cx, |s, cx| {
                            if let Some(u) = s.state.current_user.as_mut().filter(|u| u.id == id) {
                                u.status = Some(status);
                            }
                            cx.notify();
                        });
                        this.status_menu = None;
                    }
                    Err(e) => {
                        if let Some(m) = this.status_menu.as_mut() {
                            m.saving = false;
                        }
                        this.toast(crate::api::api_error(&e, &t("status_change_failed")), Kind::Error, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn status_menu_view(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.status_menu.as_ref()?;
        let (trigger, saving) = (open.trigger, open.saving);
        let th = theme(cx).clone();
        let current = chosen_status(store(cx).read(cx).state.current_user.as_ref().and_then(|u| u.status));
        let mut items: Vec<AnyElement> = vec![];
        for (status, label, note) in STATUS_CHOICES {
            let chosen = status == current;
            let tint = th.c.accent_tint;
            items.push(
                div()
                    .id(gpui::SharedString::from(format!("status-{status}")))
                    .w(px(276.))
                    .min_h(px(32.))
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
                    .when(saving, |d| d.opacity(0.45))
                    .when(!saving, |d| d.cursor_pointer().hover(move |s| s.bg(tint)).on_click(cx.listener(move |this, _, _, cx| this.choose_status(status, cx))))
                    .child(div().w(px(18.)).flex_none().flex().justify_center().child(crate::shell::sidebar::status_dot(status, false, 10., 0., th.c.bg, &th)))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(div().truncate().child(t(label)))
                            .child(div().text_size(px(11.)).line_height(relative(1.2)).font_weight(FontWeight::NORMAL).text_color(th.c.ink2).child(t(note))),
                    )
                    .when(chosen, |d| d.child(ui::lucide("check", 15., th.c.accent_text).flex_none()))
                    .into_any_element(),
            );
        }
        let view = cx.entity().downgrade();
        Some(
            menu::menu_panel(point(trigger.origin.x, trigger.origin.y - px(6.)), Corner::BottomLeft, items, move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.status_menu = None;
                    cx.notify();
                });
            }, cx)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_from_before_choices_reads_as_online() {
        assert_eq!(chosen_status(None), 1);
        assert_eq!(chosen_status(Some(0)), 1);
        assert_eq!(chosen_status(Some(2)), 2);
    }
}
