//! StatusMenu: the user panel's menu of the statuses the user can choose (lib/status.ts's STATUS_CHOICES), above its
//! trigger (side top, align start, 6 px away), 288 px wide. The chosen one carries the check, and choosing it again
//! does nothing; every item is disabled while a choice is on its way. Every session hears of a change
//! (USER_STATUS_UPDATE), this one too; the menu shows it at once. Its right-click has the user's own menu (#753), the
//! same statuses as a choice among its items (sidebar_menus.rs: MenuOf::Me).
use std::cell::Cell;
use std::rc::Rc;

use gpui::{AnyElement, App, AppContext, Bounds, ClickEvent, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled, Window, div, point, prelude::FluentBuilder, px, relative};

use crate::i18n::t;
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{Theme, radius, theme};
use crate::ui::floating::{Align, Anchor, Side};
use crate::ui::{self, menu, toast::Kind};

/// STATUS_CHOICES: online and do not disturb, each with its note.
pub const STATUS_CHOICES: [(u8, &str, &str); 2] = [(1, "status_online", "status_online_note"), (2, "status_dnd", "status_dnd_note")];

/// The menu, open: where its trigger is.
pub struct StatusMenuOpen {
    pub trigger: Bounds<Pixels>,
}

/// chosenStatus: do not disturb, or else online.
pub fn chosen_status(status: Option<u8>) -> u8 {
    if status == Some(2) { 2 } else { 1 }
}

/// A status as a menu's choice (statusLine): its dot, its name over its note, and the check on the chosen one; disabled
/// while a choice is on its way (`saving`).
#[allow(clippy::too_many_arguments)]
pub fn status_choice(id: SharedString, status: u8, label: &str, note: &str, chosen: bool, saving: bool, on_pick: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static, th: &Theme) -> gpui::Stateful<gpui::Div> {
    let tint = th.c.accent_tint;
    div()
        .id(id)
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
        .when(!saving, |d| d.cursor_pointer().hover(move |s| s.bg(tint)).on_click(on_pick))
        // The menu's dot, alone (14 px, #773), centred on the status's name and the line under it, do not disturb's bar
        // in the menu's colour, the pop ring's, the card's (#808).
        .child(div().w(px(18.)).flex_none().flex().justify_center().child(crate::shell::sidebar::status_dot(status, false, crate::shell::sidebar::Dot::Menu, th.c.pop_ring, th)))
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
}

impl AppView {
    /// Opens (or closes) the menu above the trigger whose box `trigger` holds.
    pub(crate) fn toggle_status_menu(&mut self, trigger: &Rc<Cell<Bounds<Pixels>>>, cx: &mut Context<Self>) {
        self.status_menu = match self.status_menu {
            Some(_) => None,
            None => Some(StatusMenuOpen { trigger: trigger.get() }),
        };
        cx.notify();
    }

    /// choose: a status chosen from the menu or from the user's own right-click menu, once at a time.
    pub(crate) fn choose_status(&mut self, status: u8, cx: &mut Context<Self>) {
        let current = chosen_status(store(cx).read(cx).state.current_user.as_ref().and_then(|u| u.status));
        if self.status_saving || status == current {
            return;
        }
        self.status_saving = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let body = serde_json::json!({ "status": status });
            let res = cx.background_spawn(async move { crate::api::request("PUT", "/api/users/@me/status", Some(&body), crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                this.status_saving = false;
                match res {
                    Ok(saved) => {
                        let id = saved["id"].as_str().unwrap_or("").to_string();
                        let status = chosen_status(saved["status"].as_u64().map(|s| s as u8));
                        store(cx).update(cx, |s, cx| {
                            if let Some(u) = s.state_mut().current_user.as_mut().filter(|u| u.id == id) {
                                u.status = Some(status);
                            }
                            cx.notify();
                        });
                        this.status_menu = None;
                    }
                    Err(e) => this.toast(crate::api::api_error(&e, &t("status_change_failed")), Kind::Error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn status_menu_view(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let trigger = self.status_menu.as_ref()?.trigger;
        let saving = self.status_saving;
        let th = theme(cx).clone();
        let current = chosen_status(store(cx).read(cx).state.current_user.as_ref().and_then(|u| u.status));
        let mut items: Vec<AnyElement> = vec![];
        for (status, label, note) in STATUS_CHOICES {
            let pick = cx.listener(move |this, _, _, cx| this.choose_status(status, cx));
            items.push(status_choice(SharedString::from(format!("status-{status}")), status, label, note, status == current, saving, pick, &th).w(px(276.)).into_any_element());
        }
        // What sets the custom status (CustomStatusDialog): Set a custom status, or Edit once one is set.
        let set = store(cx).read(cx).state.current_user.as_ref().is_some_and(|u| u.status_text.is_some() || u.status_emoji.is_some());
        items.push(menu::menu_separator(cx));
        items.push(
            div()
                .w(px(276.))
                .child(menu::menu_item("status-custom", Some("smile-plus"), crate::i18n::tv("status_custom_menu", &[("state", if set { "set" } else { "unset" }.into())]), None, false, false, cx.listener(|this, _, window, cx| {
                    this.status_menu = None;
                    this.open_custom_status(window, cx);
                }), cx))
                .into_any_element(),
        );
        let view = cx.entity().downgrade();
        Some(
            menu::menu_panel(Anchor::new(trigger, Side::Top, Align::Start, px(6.)), items, move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.status_menu = None;
                    cx.notify();
                });
            }, cx)
            .into_any_element(),
        )
    }
}

/// STATUS_TEXT_MAX_LENGTH: how many characters a custom status's text holds, once trimmed, each code point one.
pub const STATUS_TEXT_MAX: usize = 128;

/// The custom status's length as the API counts it: trimmed, each code point one.
pub fn status_text_length(text: &str) -> usize {
    text.trim().chars().count()
}

/// pickedStatusEmoji: the picker's emoji as the API takes it for a status, a custom one by its ID (the picker gives
/// `<:id:>`), a Unicode one as it is.
pub fn picked_status_emoji(picked: &str) -> String {
    picked.strip_prefix("<:").and_then(|r| r.strip_suffix(":>")).filter(|id| crate::common::is_uuid(id)).unwrap_or(picked).to_string()
}

/// CustomStatusDialog's state: an emoji from the picker and a line of text, and what's on its way.
pub struct CustomStatusAsk {
    pub text: gpui::Entity<crate::ui::text_input::TextInput>,
    pub emoji: Option<String>,
    /// "save" or "clear" while the change is on its way.
    pub saving: Option<&'static str>,
    pub refused: Option<String>,
    pub emoji_button: Rc<Cell<Bounds<Pixels>>>,
}

impl AppView {
    /// customStatusRequest: the dialog, with the status the user has.
    pub(crate) fn open_custom_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let me = store(cx).read(cx).state.current_user.clone();
        let text = cx.new(|cx| {
            let mut i = crate::ui::text_input::TextInput::new(cx, t("status_custom_text_placeholder"));
            i.set_text(me.as_ref().and_then(|u| u.status_text.clone()).unwrap_or_default(), cx);
            i
        });
        cx.subscribe(&text, |this, _, ev: &crate::ui::text_input::InputEvent, cx| match ev {
            crate::ui::text_input::InputEvent::Submitted => this.save_custom_status("save", cx),
            _ => cx.notify(),
        })
        .detach();
        window.focus(&gpui::Focusable::focus_handle(text.read(cx), cx));
        self.custom_status = Some(CustomStatusAsk { text, emoji: me.and_then(|u| u.status_emoji), saving: None, refused: None, emoji_button: Default::default() });
        cx.notify();
    }

    fn close_custom_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.custom_status.as_ref().is_some_and(|c| c.saving.is_none()) {
            self.custom_status = None;
            if self.picker.as_ref().is_some_and(|p| p.target == crate::chat::picker::Target::Status) {
                self.close_picker(window, cx);
            }
        }
        cx.notify();
    }

    /// The picker's emoji, as the status's; the text takes the keyboard back.
    pub(crate) fn status_emoji_picked(&mut self, code: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.custom_status.as_mut() else { return };
        c.emoji = Some(picked_status_emoji(code));
        window.focus(&gpui::Focusable::focus_handle(c.text.read(cx), cx));
        cx.notify();
    }

    /// Saves the status given (or clears it), and shows it at once wherever the user shows: every session hears of it
    /// too (USER_UPDATE). A refusal shows the API's reason under the field, and the dialog stays with what was given.
    fn save_custom_status(&mut self, how: &'static str, cx: &mut Context<Self>) {
        let Some(c) = self.custom_status.as_mut() else { return };
        let text = c.text.read(cx).text().trim().to_string();
        if c.saving.is_some() || (how == "save" && status_text_length(&text) > STATUS_TEXT_MAX) {
            return;
        }
        c.saving = Some(how);
        c.refused = None;
        let body = if how == "save" { serde_json::json!({ "status_text": text, "status_emoji": c.emoji }) } else { serde_json::json!({ "status_text": null, "status_emoji": null }) };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::request("PATCH", "/api/users/@me", Some(&body), crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(saved) => {
                        store(cx).update(cx, |s, cx| s.apply_local("USER_UPDATE", &saved, cx));
                        this.custom_status = None;
                    }
                    Err(e) => {
                        if let Some(c) = this.custom_status.as_mut() {
                            c.saving = None;
                            c.refused = Some(crate::api::api_error(&e, &t("status_custom_failed")));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// CustomStatusDialog: the emoji's button (the picker opens beside it, its × takes it away) and the text with its
    /// count, then Clear while one is set, Cancel and Save.
    pub(crate) fn custom_status_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.custom_status.as_ref()?;
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let (saving, emoji, input, button) = (c.saving, c.emoji.clone(), c.text.clone(), c.emoji_button.clone());
        let length = status_text_length(input.read(cx).text());
        let too_long = length > STATUS_TEXT_MAX;
        let picking = self.picker.as_ref().is_some_and(|p| p.target == crate::chat::picker::Target::Status);
        let names = crate::chat::emoji_data::emoji_names(&st);
        let label = div()
            .flex()
            .items_baseline()
            .justify_between()
            .gap(px(8.))
            .child(crate::settings::recipes::label(t("status_custom_text_label"), cx))
            .child(div().text_size(px(12.)).text_color(if too_long { th.c.danger } else { th.c.ink2 }).child(crate::i18n::tv("status_custom_text_count", &[("count", length.into()), ("max", STATUS_TEXT_MAX.into())])));
        let face: AnyElement = match crate::chat::markdown::custom_status(None, emoji.as_deref(), &names, 17., th.c.ink, &th, 0, true) {
            Some(e) => e,
            None => ui::lucide("smile-plus", 18., if picking { th.c.accent_text } else { th.c.ink2 }).into_any_element(),
        };
        let emoji_box = div()
            .relative()
            .flex_none()
            .child({
                let b = button.clone();
                gpui::canvas(move |at, _, _| b.set(at), |_, _, _, _| {}).absolute().size_full()
            })
            .child(
                div()
                    .id("status-emoji")
                    .size(px(38.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(12.))
                    .bg(th.c.sunk)
                    .when(saving.is_none(), |d| {
                        d.cursor_pointer().on_click(cx.listener(move |this, _, window, cx| {
                            let at = button.get();
                            this.open_picker(crate::chat::picker::Target::Status, crate::chat::picker::Tab::Emoji, point(at.origin.x - px(8.), at.origin.y + px(440.)), window, cx);
                        }))
                    })
                    .tooltip(ui::tooltip::tip(t("status_custom_emoji_pick"), None))
                    .child(face),
            )
            .when(emoji.is_some() && saving.is_none(), |d| {
                d.child(
                    div()
                        .id("status-emoji-remove")
                        .absolute()
                        .top(px(-6.))
                        .right(px(-6.))
                        .size(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(th.c.card)
                        .shadow(th.shadow.raised.clone())
                        .cursor_pointer()
                        .tooltip(ui::tooltip::tip(t("status_custom_emoji_remove"), None))
                        .child(ui::lucide("x", 11., th.c.ink2))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(c) = this.custom_status.as_mut() {
                                c.emoji = None;
                                window.focus(&gpui::Focusable::focus_handle(c.text.read(cx), cx));
                            }
                            cx.notify();
                        })),
                )
            });
        let row = div().flex().items_center().gap(px(8.)).child(emoji_box).child(div().min_w_0().flex_1().child(ui::field(&input, false, too_long, None, window, cx)));
        let mut field = div().flex().flex_col().gap(px(6.)).child(label).child(row);
        let note = if too_long { Some(crate::i18n::tv("dialog_field_too_long", &[("max", STATUS_TEXT_MAX.into())])) } else { c.refused.clone() };
        if let Some(note) = note {
            field = field.child(div().text_size(px(13.)).line_height(relative(1.4)).text_color(th.c.danger).child(note));
        }
        let set = st.current_user.as_ref().is_some_and(|u| u.status_text.is_some() || u.status_emoji.is_some());
        let busy = saving.is_some();
        let lead: AnyElement = if set {
            let mut clear = ui::button("status-clear", "", ui::Variant::Quiet, ui::Size::Md, busy, cx);
            if saving == Some("clear") {
                clear = clear.child(ui::button_spinner(th.c.ink)).child(format!("{}…", t("status_custom_clear")));
            } else {
                clear = clear.child(t("status_custom_clear"));
            }
            clear.on_click(cx.listener(|this, _, _, cx| this.save_custom_status("clear", cx))).into_any_element()
        } else {
            div().into_any_element()
        };
        let cancel = ui::button("status-cancel", t("dialog_cancel"), ui::Variant::Quiet, ui::Size::Md, busy, cx).on_click(cx.listener(|this, _, window, cx| this.close_custom_status(window, cx)));
        let mut save = ui::button("status-save", "", ui::Variant::Primary, ui::Size::Md, busy || too_long, cx).min_w(px(80.));
        if saving == Some("save") {
            save = save.child(ui::button_spinner(th.c.on_accent)).child(t("dialog_saving"));
        } else {
            save = save.child(t("dialog_save"));
        }
        let save = save.on_click(cx.listener(|this, _, _, cx| this.save_custom_status("save", cx)));
        let view = cx.entity().downgrade();
        let sheet = ui::sheet::sheet_in_place(
            ui::sheet::SheetParts {
                title: t("status_custom_title").into(),
                description: None,
                body: vec![field.into_any_element()],
                foot: vec![lead, div().flex_1().into_any_element(), cancel.into_any_element(), save.into_any_element()],
                width: 440.,
                lead: None,
                close_outside: !busy,
            },
            // While its picker is open, a click outside the dialog is the picker's (in it, or what closes it).
            move |window, cx| {
                let _ = view.update(cx, |this, cx| {
                    if !this.picker.as_ref().is_some_and(|p| p.target == crate::chat::picker::Target::Status) {
                        this.close_custom_status(window, cx);
                    }
                });
            },
            window,
            cx,
        );
        Some(div().absolute().inset_0().child(sheet).children(self.picker_panel(window, cx).filter(|_| picking)).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picked_custom_emoji_goes_by_its_id_and_the_text_counts_code_points_trimmed() {
        assert_eq!(picked_status_emoji("<:01920000-0000-7000-8000-00000000e0e0:>"), "01920000-0000-7000-8000-00000000e0e0");
        assert_eq!(picked_status_emoji("🎉"), "🎉");
        assert_eq!(status_text_length("  héllo 🎉  "), 7);
    }

    #[test]
    fn a_status_from_before_choices_reads_as_online() {
        assert_eq!(chosen_status(None), 1);
        assert_eq!(chosen_status(Some(0)), 1);
        assert_eq!(chosen_status(Some(2)), 2);
    }
}
