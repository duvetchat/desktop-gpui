//! StatusMenu: the user panel's menu of the statuses the user can choose (lib/status.ts's STATUS_CHOICES), above its
//! trigger (side top, align start, 6 px away), 288 px wide. The chosen one carries the check, and choosing it again
//! does nothing; every item is disabled while a choice is on its way. Every session hears of a change
//! (USER_STATUS_UPDATE), this one too; the menu shows it at once. Below the statuses and Set a custom status, the
//! accounts saved on this device, to switch to, then Add account (#809). Its right-click has the user's own menu
//! (#753), the same statuses as a choice among its items (sidebar_menus.rs: MenuOf::Me), and no accounts.
use std::cell::Cell;
use std::rc::Rc;

use gpui::{AnyElement, App, AppContext, Bounds, ClickEvent, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled, Window, div, point, prelude::FluentBuilder, px, relative};

use crate::accounts::{self, AccountSwitcherRow, StoredAccount};
use crate::i18n::t;
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{Theme, radius, theme};
use crate::ui::floating::{Align, Anchor, Side};
use crate::ui::{self, focus::FocusStop, menu, toast::Kind};

/// STATUS_CHOICES: online, do not disturb, away and invisible, each with its note, in the order of the profile's status
/// pill (desktop#775). Others see the one chosen while the user is connected, but invisible, which they see as offline.
pub const STATUS_CHOICES: [(u8, &str, &str); 4] = [
    (1, "status_online", "status_online_note"),
    (2, "status_dnd", "status_dnd_note"),
    (3, "status_idle", "status_idle_note"),
    (4, "status_invisible", "status_invisible_note"),
];

/// The menu, open: where its trigger is, and the accounts saved on this device, as it opened (#809).
pub struct StatusMenuOpen {
    pub trigger: Bounds<Pixels>,
    pub accounts: Vec<StoredAccount>,
}

/// chosenStatus: the status the user chose, from what their READY or /users/@me says: do not disturb, away or
/// invisible, or else online (a gateway from before there were statuses to choose says nothing).
pub fn chosen_status(status: Option<u8>) -> u8 {
    match status {
        Some(s @ 2..=4) => s,
        _ => 1,
    }
}

/// ownStatus: the status the user chose, from a USER_STATUS_UPDATE about them while this client is connected: everyone
/// sees an invisible user offline, the user too, so offline there says they chose to be invisible (desktop#775).
pub fn own_status(status: u8) -> u8 {
    if status == 0 { 4 } else { status }
}

/// A status's name, the menu's (statusLine), which the profile row shows when there's no custom status: one of the
/// choices', or online's for any other.
pub fn status_label(status: u8) -> String {
    let label = STATUS_CHOICES.iter().find(|(s, ..)| *s == status).map_or("status_online", |(_, label, _)| *label);
    t(label)
}

/// A status as a menu's choice (statusLine): its dot, its name over its note, and the check on the chosen one; disabled
/// while a choice is on its way (`saving`).
#[allow(clippy::too_many_arguments)]
pub fn status_choice(id: SharedString, status: u8, label: &str, note: &str, chosen: bool, saving: bool, on_pick: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static, th: &Theme) -> menu::Entry<gpui::Stateful<gpui::Div>> {
    let row = div()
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
        .when(!saving, |d| d.cursor_pointer().on_click(on_pick))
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
        .when(chosen, |d| d.child(ui::lucide("check", 15., th.c.accent_text).flex_none()));
    menu::entry(row, t(label), th.c.accent_tint).skip(saving)
}

impl AppView {
    /// Opens (or closes) the menu above the trigger whose box `trigger` holds. The accounts saved on this device are
    /// read as it opens, as Settings lists them, the one in use saved first as it is now (listAccounts, #809).
    pub(crate) fn toggle_status_menu(&mut self, trigger: &Rc<Cell<Bounds<Pixels>>>, cx: &mut Context<Self>) {
        self.status_menu = match self.status_menu {
            Some(_) => None,
            None => {
                let me = store(cx).read(cx).state.current_user.clone();
                Some(StatusMenuOpen { trigger: trigger.get(), accounts: me.as_ref().map(accounts::remember_current).unwrap_or_default() })
            }
        };
        cx.notify();
    }

    /// choose: a status chosen from the menu, from the user's own right-click menu or from their profile's status pill
    /// (chooseMyStatus), once at a time.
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
                // The user's own profile's statuses go once their choice is saved or refused (desktop#844).
                if let Some(p) = this.profile.as_mut() {
                    p.picking = false;
                }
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
        let open = self.status_menu.as_ref()?;
        let (trigger, saved) = (open.trigger, open.accounts.clone());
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
        // The accounts saved on this device (#809), the one in use with the check: a press on another switches to it as
        // Settings' list does. Then Add account, alone while there's only the one, which opens Settings' own form for it.
        items.push(menu::menu_separator(cx));
        let me = store(cx).read(cx).state.me().map(str::to_string);
        for row in accounts::account_switcher(&saved, me.as_deref()) {
            let item = match row {
                AccountSwitcherRow::Account { account, current: in_use } => {
                    let face = ui::avatar::avatar(SharedString::from(format!("status-account-av-{}", account.id)), crate::common::avatar_url(account.avatar.as_deref()), &account.name, 18.);
                    let (id, name) = (SharedString::from(format!("status-account-{}", account.id)), account.name.clone());
                    menu::face_item(id, face, name, in_use, cx.listener(move |this, _, _, cx| {
                        this.status_menu = None;
                        let user = store(cx).read(cx).state.current_user.clone();
                        accounts::switch_to_account(&account, user.as_ref(), || this.switch_account(cx));
                        cx.notify();
                    }), cx)
                }
                AccountSwitcherRow::Add => menu::menu_item("status-add-account", Some("plus"), t("status_add_account"), None, false, false, cx.listener(|this, _, _, cx| {
                    this.status_menu = None;
                    this.open_settings_to_add_account(cx);
                }), cx),
            };
            items.push(div().w(px(276.)).child(item).into_any_element());
        }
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
                    .child(face)
                    // The picker's trigger, a button (the app's default ring, rounded-xl), disabled while it saves.
                    .focus_stop(px(12.), None)
                    .skip(saving.is_some()),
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
                        }))
                        // A button, round.
                        .focus_stop(px(9.), None),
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
        // desktop#775: away and invisible are choices too.
        assert_eq!(chosen_status(Some(3)), 3);
        assert_eq!(chosen_status(Some(4)), 4);
        assert_eq!(chosen_status(Some(5)), 1);
    }

    // desktop#775: in the order of the profile's status pill, as its frame has them, each with its name and its note.
    #[test]
    fn the_choices_are_online_do_not_disturb_away_and_invisible() {
        assert_eq!(STATUS_CHOICES.map(|(s, ..)| s), [1, 2, 3, 4]);
        assert_eq!(STATUS_CHOICES.map(|(_, label, _)| label), ["status_online", "status_dnd", "status_idle", "status_invisible"]);
        assert_eq!(STATUS_CHOICES.map(|(_, _, note)| note), ["status_online_note", "status_dnd_note", "status_idle_note", "status_invisible_note"]);
        assert_eq!([1, 2, 3, 4, 0].map(status_label), [t("status_online"), t("status_dnd"), t("status_idle"), t("status_invisible"), t("status_online")]);
    }

    // desktop#775: everyone sees an invisible user offline, the user too, so offline about them, while they're
    // connected, says they chose to be invisible.
    #[test]
    fn offline_about_oneself_reads_as_invisible() {
        assert_eq!(own_status(0), 4);
        for status in [1, 2, 3, 4] {
            assert_eq!(own_status(status), status);
        }
    }

    // desktop#775: Away and Invisible, with their notes, in every language the app has, from the source's own files.
    #[test]
    fn away_and_invisible_are_in_every_language() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("messages");
        let mut languages = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let table: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            for key in ["status_idle", "status_idle_note", "status_invisible", "status_invisible_note"] {
                assert!(!table.get(key).and_then(|w| w.as_str()).unwrap_or_default().is_empty(), "{} {key}", path.display());
            }
            if path.ends_with("en.json") {
                assert_eq!(table["status_idle"], "Away");
                assert_eq!(table["status_invisible"], "Invisible");
                assert_eq!(table["status_idle_note"], "Shown as away, with sounds and calls as usual");
                assert_eq!(table["status_invisible_note"], "Shown as offline, with sounds and calls as usual");
            }
            if path.ends_with("uk.json") {
                assert_eq!(table["status_idle"], "Не на місці");
            }
            languages += 1;
        }
        assert_eq!(languages, 18);
    }

    // #809: the menu the profile row opens has the account switcher right below its status section (the statuses, then
    // Set a custom status), after a separator, as the panel's last part: each saved account with its face and name, the
    // one in use checked, then Add account, which accounts::account_switcher lists. The right-click menu has none.
    #[test]
    fn the_account_switcher_is_right_below_the_status_section() {
        // The code before these tests, which name what they look for.
        let src = include_str!("status_menu.rs").replace("\r\n", "\n");
        let src = &src[..src.find("mod tests {").unwrap()];
        let view = &src[src.find("pub(crate) fn status_menu_view(").unwrap()..];
        let view = &view[..view.find("\n    }\n").unwrap()];
        let statuses = view.find("for (status, label, note) in STATUS_CHOICES {").unwrap();
        let custom = view.find("this.open_custom_status(window, cx);").unwrap();
        let switcher = view.find("for row in accounts::account_switcher(&saved, me.as_deref()) {").unwrap();
        assert!(statuses < custom && custom < switcher);
        // Between Set a custom status and the accounts, the hairline alone; after them, nothing more.
        let between = &view[custom..switcher];
        assert_eq!(between.matches("items.push(").count(), 1);
        assert!(between.contains("items.push(menu::menu_separator(cx));"));
        let rows = &view[switcher..];
        assert_eq!(rows.matches("items.push(").count(), 1);
        // Each as wide as the statuses, so a long name doesn't widen the menu.
        assert!(rows.contains("items.push(div().w(px(276.)).child(item).into_any_element());"));
        assert!(rows.contains("ui::avatar::avatar(SharedString::from(format!(\"status-account-av-{}\", account.id)), crate::common::avatar_url(account.avatar.as_deref()), &account.name, 18.)"));
        assert!(rows.contains("menu::face_item(id, face, name, in_use, "));
        assert!(rows.contains("AccountSwitcherRow::Add => menu::menu_item(\"status-add-account\", Some(\"plus\"), t(\"status_add_account\"), None, false, false, "));
        // The face in the icon's slot, the tick after the name.
        let menu = include_str!("../ui/menu.rs").replace("\r\n", "\n");
        let item = &menu[menu.find("pub fn face_item(").unwrap()..menu.find("pub fn sub_trigger(").unwrap()];
        assert!(item.contains(".child(div().w(px(18.)).flex_none().flex().justify_center().child(face))\n        .child(div().flex_1().min_w_0().truncate().child(label.clone()))\n        .when(checked, |d| d.child(super::lucide(\"check\", 15., th.c.accent_text).flex_none()))"));
        // The accounts are read as the menu opens, the one in use saved first as it is now.
        assert!(src.contains("Some(StatusMenuOpen { trigger: trigger.get(), accounts: me.as_ref().map(accounts::remember_current).unwrap_or_default() })"));
        assert!(!include_str!("sidebar_menus.rs").contains("account_switcher"));
    }

    // A press on another account switches as Settings' list does: both go through accounts::switch_to_account, the only
    // way the app takes a saved account's session, which saves the one in use first and loads the app again as the
    // other. Add account opens Settings on My account with its form for another account shown. Both close the menu.
    #[test]
    fn the_switcher_switches_as_settings_does_and_add_account_opens_its_form() {
        let menu = include_str!("status_menu.rs").replace("\r\n", "\n");
        let menu = &menu[..menu.find("mod tests {").unwrap()];
        let settings = include_str!("../settings/account.rs").replace("\r\n", "\n");
        assert!(menu.contains("this.status_menu = None;\n                        let user = store(cx).read(cx).state.current_user.clone();\n                        accounts::switch_to_account(&account, user.as_ref(), || this.switch_account(cx));"));
        assert!(settings.contains("let user = store(cx).read(cx).state.current_user.clone();\n                        accounts::switch_to_account(&a1, user.as_ref(), || this.switch_account(cx));"));
        let mut files = vec![];
        crate::ui::menu::tests::sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let mut takes = vec![];
        for (path, text) in &files {
            let code = text.split("mod tests {").next().unwrap_or_default();
            for name in ["activate_account(", ".switch_account(cx)"] {
                takes.extend(code.match_indices(name).filter(|(at, _)| !code[..*at].ends_with("fn ")).map(|_| (path.file_name().unwrap().to_string_lossy().to_string(), name)));
            }
        }
        takes.sort();
        assert_eq!(takes, [("account.rs".to_string(), ".switch_account(cx)"), ("accounts.rs".to_string(), "activate_account("), ("status_menu.rs".to_string(), ".switch_account(cx)")]);
        assert!(menu.contains("this.status_menu = None;\n                    this.open_settings_to_add_account(cx);"));
        let open = &settings[settings.find("pub(crate) fn open_settings_to_add_account(").unwrap()..];
        let open = &open[..open.find("\n    }\n").unwrap()];
        assert!(open.contains("if self.settings.is_none() {\n            self.open_settings(cx);\n        }\n        self.settings_section = super::Section::Account;\n        if self.form().is_some_and(|f| f.add.is_none()) {\n            self.show_add_account(cx);\n        }"));
    }

    // Add account says what Settings' button says, in every language the app has, from the source's own files.
    #[test]
    fn add_account_is_in_every_language() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("messages");
        let mut languages = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let table: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let word = table.get("status_add_account").and_then(|w| w.as_str()).unwrap_or_default();
            assert!(!word.is_empty(), "{}", path.display());
            if path.ends_with("en.json") {
                assert_eq!(word, "Add account");
            }
            languages += 1;
        }
        assert_eq!(languages, 18);
    }
}
