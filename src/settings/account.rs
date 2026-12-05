//! Settings → My account and Security: the accounts signed in on this device, the profile's preview
//! (MemberProfileCard) and its fields with their save bar, then the email's verification, the password's reset link and
//! a new email's.
use std::time::Duration;

use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, img, prelude::FluentBuilder, px, relative,
};

use super::recipes::{self, Tone};
use crate::accounts::{self, StoredAccount};
use crate::i18n::{t, tv};
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{faces, radius, theme};
use crate::ui::{self, Size, Variant, avatar::avatar, focus::FocusStop, message_box::{MessageBox, MessageBoxEvent}, text_input::{InputEvent, TextInput}, toast::Kind};

/// BIO_MAX_LENGTH: the API's 190 code points.
pub const BIO_MAX: usize = 190;

/// An avatar or banner picked to save: removed, or a new picture.
#[derive(Clone)]
pub enum Staged {
    Remove,
    Picture { bytes: Vec<u8>, filename: String, content_type: String, preview: std::sync::Arc<gpui::Image> },
}

pub struct AddAccount {
    pub email: Entity<TextInput>,
    pub password: Entity<TextInput>,
    pub error: Option<String>,
    pub busy: bool,
}

pub struct AccountForm {
    pub accounts: Vec<StoredAccount>,
    pub add: Option<AddAccount>,
    pub alias: Entity<TextInput>,
    pub username: Entity<TextInput>,
    pub bio: Entity<MessageBox>,
    pub new_email: Entity<TextInput>,
    pub avatar: Option<Staged>,
    pub banner: Option<Staged>,
    pub banner_hovered: bool,
    pub saving: bool,
    pub save_error: Option<String>,
    pub save_success: bool,
    pub sending_verification: bool,
    pub sending_reset: bool,
    pub sending_change: bool,
}

/// The bio's length as the API counts it: code points, once trimmed.
pub fn bio_length(bio: &str) -> usize {
    bio.trim().chars().count()
}

impl AccountForm {
    /// The form as the account has it; the account in use joins the device's list with its current tokens.
    pub fn new(cx: &mut Context<AppView>) -> Self {
        let me = store(cx).read(cx).state.current_user.clone();
        let accounts = me.as_ref().map_or_else(accounts::read_accounts, accounts::remember_current);
        let field = |cx: &mut Context<AppView>, placeholder: String, text: String, max: Option<usize>| {
            let input = cx.new(|cx| {
                let mut i = TextInput::new(cx, placeholder);
                if let Some(m) = max {
                    i.set_max_len(m);
                }
                i.set_text(text, cx);
                i
            });
            cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify()).detach();
            input
        };
        let alias = field(cx, me.as_ref().map(|u| u.username.clone()).unwrap_or_default(), me.as_ref().and_then(|u| u.alias.clone()).unwrap_or_default(), Some(32));
        let username = field(cx, t("settings_username_placeholder"), me.as_ref().map(|u| u.username.clone()).unwrap_or_default(), Some(32));
        let new_email = cx.new(|cx| TextInput::new(cx, t("settings_email_new_placeholder")));
        cx.subscribe(&new_email, |this, _, ev: &InputEvent, cx| match ev {
            InputEvent::Submitted => this.send_change_email(cx),
            _ => cx.notify(),
        })
        .detach();
        let bio_text = me.as_ref().and_then(|u| u.bio.clone()).unwrap_or_default();
        let bio = cx.new(|cx| {
            let mut b = MessageBox::new(cx, t("settings_bio_placeholder"));
            b.area = true;
            b.set_text(bio_text, cx);
            b
        });
        cx.subscribe(&bio, |_, _, _: &MessageBoxEvent, cx| cx.notify()).detach();
        AccountForm {
            accounts,
            add: None,
            alias,
            username,
            bio,
            new_email,
            avatar: None,
            banner: None,
            banner_hovered: false,
            saving: false,
            save_error: None,
            save_success: false,
            sending_verification: false,
            sending_reset: false,
            sending_change: false,
        }
    }
}

impl AppView {
    fn form(&self) -> Option<&AccountForm> {
        self.settings.as_ref().map(|s| &s.account)
    }

    fn form_mut(&mut self) -> Option<&mut AccountForm> {
        self.settings.as_mut().map(|s| &mut s.account)
    }

    /// hasChanges: the fields, or a picture picked, differ from the account's.
    fn profile_changed(&self, cx: &gpui::App) -> bool {
        let (Some(f), Some(me)) = (self.form(), store(cx).read(cx).state.current_user.clone()) else { return false };
        f.username.read(cx).text() != me.username
            || f.alias.read(cx).text() != me.alias.clone().unwrap_or_default()
            || f.bio.read(cx).text().trim() != me.bio.as_deref().unwrap_or("")
            || f.avatar.is_some()
            || f.banner.is_some()
    }

    /// The form as the account has it now: after a save, as the source's effect on the current user does.
    fn reset_profile_form(&mut self, cx: &mut Context<Self>) {
        let Some(me) = store(cx).read(cx).state.current_user.clone() else { return };
        let Some(f) = self.form_mut() else { return };
        f.avatar = None;
        f.banner = None;
        f.save_error = None;
        let (alias, username, bio) = (f.alias.clone(), f.username.clone(), f.bio.clone());
        alias.update(cx, |i, cx| i.set_text(me.alias.clone().unwrap_or_default(), cx));
        username.update(cx, |i, cx| i.set_text(me.username.clone(), cx));
        bio.update(cx, |b, cx| b.set_text(me.bio.clone().unwrap_or_default(), cx));
        cx.notify();
    }

    /// handleSave: the fields as JSON, or as a form once a picture goes with them.
    fn save_profile(&mut self, cx: &mut Context<Self>) {
        let Some(me) = store(cx).read(cx).state.current_user.clone() else { return };
        let Some(f) = self.form() else { return };
        if f.saving || bio_length(f.bio.read(cx).text()) > BIO_MAX {
            return;
        }
        let username = Some(f.username.read(cx).text().trim().to_string()).filter(|u| !u.is_empty()).unwrap_or(me.username.clone());
        let alias = f.alias.read(cx).text().trim().to_string();
        let bio = f.bio.read(cx).text().trim().to_string();
        let (avatar, banner) = (f.avatar.clone(), f.banner.clone());
        if let Some(f) = self.form_mut() {
            f.saving = true;
            f.save_error = None;
            f.save_success = false;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    if avatar.is_none() && banner.is_none() {
                        let body = serde_json::json!({ "username": username, "alias": if alias.is_empty() { serde_json::Value::Null } else { alias.into() }, "bio": if bio.is_empty() { serde_json::Value::Null } else { bio.into() } });
                        return crate::api::request("PATCH", "/api/users/@me", Some(&body), crate::api::ANSWER_MS);
                    }
                    use crate::api::Part;
                    let mut parts = vec![Part::Text("username".into(), username), Part::Text("alias".into(), alias), Part::Text("bio".into(), bio)];
                    for (name, staged) in [("avatar", avatar), ("banner", banner)] {
                        match staged {
                            Some(Staged::Remove) => parts.push(Part::Text(format!("remove_{name}"), "true".into())),
                            Some(Staged::Picture { bytes, filename, content_type, .. }) => parts.push(Part::File { name: name.into(), filename, content_type, bytes }),
                            None => {}
                        }
                    }
                    crate::api::send_form("PATCH", "/api/users/@me", &parts)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(saved) => {
                        // applyOwnProfile: the new name and picture show everywhere at once.
                        store(cx).update(cx, |s, cx| {
                            s.state_mut().apply("USER_UPDATE", &saved);
                            cx.notify();
                        });
                        this.reset_profile_form(cx);
                        if let Some(f) = this.form_mut() {
                            f.save_success = true;
                        }
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(Duration::from_secs(2)).await;
                            let _ = this.update(cx, |this, cx| {
                                if let Some(f) = this.form_mut() {
                                    f.save_success = false;
                                }
                                cx.notify();
                            });
                        })
                        .detach();
                    }
                    Err(e) => {
                        if let Some(f) = this.form_mut() {
                            f.save_error = Some(crate::api::api_error(&e, &t("settings_profile_save_failed")));
                        }
                    }
                }
                if let Some(f) = this.form_mut() {
                    f.saving = false;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The save bar, under every section while the profile differs from the account's or its save failed.
    pub(crate) fn settings_bars(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let mut bars: Vec<AnyElement> = self.move_bar(&super::files::Owner::Me, cx).into_iter().collect();
        let changed = self.profile_changed(cx);
        let Some(f) = self.form() else { return bars };
        if !changed && f.save_error.is_none() {
            return bars;
        }
        let too_long = bio_length(f.bio.read(cx).text()) > BIO_MAX;
        let left = match &f.save_error {
            Some(e) => div().min_w_0().truncate().text_color(th.c.danger).child(e.clone()),
            None => div().text_color(th.c.ink2).child(t("settings_unsaved")),
        };
        let label = if f.save_success {
            t("settings_saved")
        } else if f.saving {
            t("settings_saving")
        } else {
            t("settings_save_changes")
        };
        let saving = f.saving;
        let mut save = ui::button("settings-save", label, Variant::Primary, Size::Md, saving || too_long, cx);
        if f.save_success {
            save = save.flex_row_reverse().child(ui::lucide("check", 15., th.c.on_accent));
        }
        if !saving && !too_long {
            save = save.on_click(cx.listener(|this, _, _, cx| this.save_profile(cx)));
        }
        let mut reset = ui::button("settings-reset", t("settings_profile_reset"), Variant::Quiet, Size::Md, saving, cx);
        if !saving {
            reset = reset.on_click(cx.listener(|this, _, _, cx| this.reset_profile_form(cx)));
        }
        bars.push(recipes::action_bar(cx).child(div().min_w_0().flex().items_center().gap(px(8.)).child(left)).child(div().flex_none().flex().items_center().gap(px(8.)).child(reset).child(save)).into_any_element());
        bars
    }

    /// pageSettingsHost.switchAccount: the app again, as the account whose tokens are now the session's (Settings' list
    /// and the status menu's accounts switch through accounts::switch_to_account, #809).
    pub(crate) fn switch_account(&mut self, cx: &mut Context<Self>) {
        self.settings = None;
        super::reset_store(cx);
        cx.emit(crate::app::Navigate(crate::app::Route::App));
    }

    fn remove_saved_account(&mut self, account: StoredAccount, cx: &mut Context<Self>) {
        let id = account.id.clone();
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || {
            accounts::forget_account(&id);
            Ok(None)
        });
        self.confirm_action(tv("settings_accounts_remove_confirm", &[("name", account.name.clone().into())]), t("settings_accounts_remove"), t("settings_accounts_remove"), run, cx);
    }

    fn toggle_add_account(&mut self, cx: &mut Context<Self>) {
        let open = self.form().is_some_and(|f| f.add.is_some());
        if open {
            if let Some(f) = self.form_mut() {
                f.add = None;
            }
            cx.notify();
            return;
        }
        self.show_add_account(cx);
    }

    /// The status menu's Add account (#809): Settings on My account, with its form for signing in to another account
    /// shown, as the screen takes a section asked of it (settingsRequest).
    pub(crate) fn open_settings_to_add_account(&mut self, cx: &mut Context<Self>) {
        if self.settings.is_none() {
            self.open_settings(cx);
        }
        self.settings_section = super::Section::Account;
        if self.form().is_some_and(|f| f.add.is_none()) {
            self.show_add_account(cx);
        }
        cx.notify();
    }

    /// The form for signing in to another account, shown.
    fn show_add_account(&mut self, cx: &mut Context<Self>) {
        let email = cx.new(|cx| TextInput::new(cx, t("auth_email_placeholder")));
        let password = cx.new(|cx| {
            let mut i = TextInput::new(cx, t("auth_sign_in_password_placeholder"));
            i.set_masked(true, cx);
            i
        });
        for input in [&email, &password] {
            cx.subscribe(input, |this, _, ev: &InputEvent, cx| match ev {
                InputEvent::Submitted => this.add_account(cx),
                _ => cx.notify(),
            })
            .detach();
        }
        if let Some(f) = self.form_mut() {
            f.add = Some(AddAccount { email, password, error: None, busy: false });
        }
        cx.notify();
    }

    /// addAccount: signs the account in beside the one in use, and keeps it in the list.
    fn add_account(&mut self, cx: &mut Context<Self>) {
        let Some(add) = self.form().and_then(|f| f.add.as_ref()) else { return };
        let email = add.email.read(cx).text().trim().to_string();
        let password = add.password.read(cx).text().to_string();
        if add.busy || email.is_empty() || password.is_empty() {
            return;
        }
        let (email_input, password_input) = (add.email.clone(), add.password.clone());
        if let Some(a) = self.form_mut().and_then(|f| f.add.as_mut()) {
            a.busy = true;
            a.error = None;
        }
        email_input.update(cx, |i, cx| i.set_disabled(true, cx));
        password_input.update(cx, |i, cx| i.set_disabled(true, cx));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::auth::log_in_for_account(&email, &password) }).await;
            let _ = this.update(cx, |this, cx| {
                email_input.update(cx, |i, cx| i.set_disabled(false, cx));
                password_input.update(cx, |i, cx| i.set_disabled(false, cx));
                match res {
                    Ok((token, session, user)) => {
                        let list = accounts::remember_account(StoredAccount {
                            id: user.id,
                            name: user.alias.clone().unwrap_or_else(|| user.username.clone()),
                            username: user.username,
                            avatar: user.avatar,
                            access_token: token,
                            refresh_token: session,
                        });
                        if let Some(f) = this.form_mut() {
                            f.accounts = list;
                            f.add = None;
                        }
                        this.toast(t("settings_accounts_added"), Kind::Success, cx);
                    }
                    Err(e) => {
                        if let Some(a) = this.form_mut().and_then(|f| f.add.as_mut()) {
                            a.busy = false;
                            a.error = Some(e.to_string());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A Security button's email: sent, then said in a toast either way.
    fn send_email(&mut self, which: &'static str, cx: &mut Context<Self>) {
        let email = self.form().map(|f| f.new_email.read(cx).text().trim().to_string()).unwrap_or_default();
        let Some(f) = self.form_mut() else { return };
        let flag = match which {
            "verify" => &mut f.sending_verification,
            "reset" => &mut f.sending_reset,
            _ => &mut f.sending_change,
        };
        if *flag || (which == "change" && email.is_empty()) {
            return;
        }
        *flag = true;
        cx.notify();
        let new_email = f.new_email.clone();
        cx.spawn(async move |this, cx| {
            let sent = email.clone();
            let res = cx
                .background_spawn(async move {
                    match which {
                        "verify" => crate::api::auth::send_verification_email(),
                        "reset" => crate::api::auth::send_reset_password_email(),
                        _ => crate::api::auth::send_change_email(&sent),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let (ok, failed) = match which {
                    "verify" => ("settings_email_verification_sent", "settings_email_verification_failed"),
                    "reset" => ("settings_password_reset_sent", "settings_password_reset_failed"),
                    _ => ("settings_email_change_sent", "settings_email_change_failed"),
                };
                match res {
                    Ok(()) => {
                        this.toast(t(ok), Kind::Success, cx);
                        if which == "change" {
                            new_email.update(cx, |i, cx| i.set_text("", cx));
                        }
                    }
                    Err(e) => this.toast(crate::api::api_error(&e, &t(failed)), Kind::Error, cx),
                }
                if let Some(f) = this.form_mut() {
                    match which {
                        "verify" => f.sending_verification = false,
                        "reset" => f.sending_reset = false,
                        _ => f.sending_change = false,
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn send_change_email(&mut self, cx: &mut Context<Self>) {
        self.send_email("change", cx);
    }

    pub(crate) fn account_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let Some(f) = self.form() else { return vec![] };
        let me_id = st.me().map(str::to_string);
        let mut out = vec![];

        // The accounts signed in on this device.
        let mut rows: Vec<AnyElement> = vec![];
        for acc in f.accounts.clone() {
            let current = Some(acc.id.as_str()) == me_id.as_deref();
            let mut r = div()
                .min_h(px(60.))
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(16.))
                .py(px(12.))
                .child(avatar(SharedString::from(format!("acc-av-{}", acc.id)), crate::common::avatar_url(acc.avatar.as_deref()), &acc.name, 34.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(div().truncate().text_size(px(14.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(acc.name.clone()))
                        .child(div().truncate().text_size(px(13.)).text_color(th.c.ink2).child(format!("@{}", acc.username))),
                );
            if current {
                r = r.child(recipes::tag(t("settings_accounts_current"), crate::theme::mix_alpha(th.c.alive, 0.2), th.c.alive_text));
            } else {
                let (a1, a2) = (acc.clone(), acc.clone());
                r = r
                    .child(ui::button(SharedString::from(format!("acc-switch-{}", acc.id)), t("settings_accounts_switch"), Variant::Secondary, Size::Sm, false, cx).on_click(cx.listener(move |this, _, _, cx| {
                        let user = store(cx).read(cx).state.current_user.clone();
                        accounts::switch_to_account(&a1, user.as_ref(), || this.switch_account(cx));
                    })))
                    .child(
                        recipes::danger_icon_button(SharedString::from(format!("acc-remove-{}", acc.id)), "trash-2", cx)
                            .tooltip(ui::tooltip::tip(t("settings_accounts_remove"), None))
                            .on_click(cx.listener(move |this, _, _, cx| this.remove_saved_account(a2.clone(), cx))),
                    );
            }
            rows.push(r.into_any_element());
        }
        rows.push(
            div()
                .flex()
                .items_center()
                .justify_end()
                .px(px(16.))
                .py(px(12.))
                .child(ui::button("acc-add", t("settings_accounts_add"), Variant::Secondary, Size::Sm, false, cx).flex_row_reverse().child(ui::lucide("plus", 14., th.c.accent_text)).on_click(cx.listener(|this, _, _, cx| this.toggle_add_account(cx))))
                .into_any_element(),
        );
        out.push(recipes::group(Some(t("settings_accounts_title")), Some(t("settings_accounts_note")), false, rows, cx));

        if let Some(add) = f.add.as_ref() {
            let ready = !add.busy && !add.email.read(cx).text().trim().is_empty() && !add.password.read(cx).text().is_empty();
            let mut form = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(div().child(recipes::label(t("auth_email_label"), cx)).child(ui::field(&add.email, true, false, None, window, cx).when(add.busy, |d| d.opacity(0.5))))
                .child(div().child(recipes::label(t("auth_password_label"), cx)).child(ui::field(&add.password, true, false, None, window, cx).when(add.busy, |d| d.opacity(0.5))));
            if let Some(err) = &add.error {
                form = form.child(recipes::callout(Tone::Danger, cx).0.child(err.clone()));
            }
            let mut sign_in = ui::button("acc-sign-in", if add.busy { t("auth_sign_in_busy") } else { t("auth_sign_in") }, Variant::Primary, Size::Md, !ready, cx);
            if ready {
                sign_in = sign_in.on_click(cx.listener(|this, _, _, cx| this.add_account(cx)));
            }
            form = form.child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(ui::button("acc-cancel", t("settings_cancel"), Variant::Quiet, Size::Md, false, cx).on_click(cx.listener(|this, _, _, cx| {
                        if let Some(f) = this.form_mut() {
                            f.add = None;
                        }
                        cx.notify();
                    })))
                    .child(sign_in),
            );
            out.push(recipes::group(Some(t("settings_accounts_add_title")), Some(t("settings_accounts_add_note")), true, vec![form.into_any_element()], cx));
        }

        out.push(self.profile_card(cx));

        // The profile's fields.
        let Some(f) = self.form() else { return out };
        let bio_len = bio_length(f.bio.read(cx).text());
        let too_long = bio_len > BIO_MAX;
        let focused = f.bio.read(cx).is_focused(window);
        let bio_handle = gpui::Focusable::focus_handle(f.bio.read(cx), cx);
        // FIELD_AREA: its hairline a border inside its box, its fill within it, its padding 1 px less; focused, the
        // accent's border inside a 3 px tint. FIELD_WRONG: the border clear, the fill under it, the danger's 2 px ring
        // round the box (#800). Rings go round the border, so 1 px further out than they're placed.
        let (line, clear) = if focused {
            (th.c.accent, false)
        } else if too_long {
            (gpui::transparent_black(), true)
        } else {
            (th.c.line, false)
        };
        let ring = if focused {
            Some(ui::ring(3., th.c.accent_tint, radius::CONTROL).inset(px(-4.)))
        } else if too_long {
            Some(ui::ring(2., th.c.danger, radius::CONTROL).inset(px(-3.)))
        } else {
            None
        };
        let area = div()
            .relative()
            .w_full()
            .min_h(px(110.))
            .px(px(11.))
            .py(px(7.))
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(line)
            .when(clear, |d| d.bg(th.c.card))
            .when(!clear, |d| d.child(ui::padding_fill(th.c.card, radius::CONTROL - px(1.))))
            .children(ring)
            .font_family(faces::CONTENT)
            .text_size(px(14.5))
            .line_height(relative(1.5))
            .text_color(th.c.ink)
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, _| window.focus(&bio_handle))
            .child(f.bio.clone());
        let fields = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .child(recipes::label(t("settings_display_name"), cx))
                    .child(ui::field(&f.alias, true, false, None, window, cx))
                    .child(div().mt(px(6.)).text_size(px(13.)).text_color(th.c.ink2).child(t("settings_display_name_note"))),
            )
            .child(
                div().child(recipes::label(t("settings_bio_label"), cx)).child(area).child(
                    div()
                        .mt(px(4.))
                        .flex()
                        .justify_between()
                        .gap(px(8.))
                        .text_size(px(13.))
                        .text_color(th.c.ink2)
                        .child(t("settings_bio_note"))
                        .child(div().when(too_long, |d| d.text_color(th.c.danger)).child(tv("settings_bio_count", &[("count", bio_len.into()), ("max", BIO_MAX.into())]))),
                ),
            )
            .child(div().child(recipes::label(t("settings_username_label"), cx)).child(ui::field(&f.username, true, false, None, window, cx)));
        out.push(recipes::group(Some(t("settings_profile_title")), None, true, vec![fields.into_any_element()], cx));
        // Delete: it signs this device's leave statements, which the engine does.
        out.push(self.delete_account_box(cx));
        out
    }

    /// MemberProfileCard, the preview of the profile as it would save: the picture and banner picked, the name typed,
    /// with Change and Remove over each on its hover.
    fn profile_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let me = st.current_user.clone().unwrap_or_default();
        let Some(f) = self.form() else { return div().into_any_element() };
        let username = Some(f.username.read(cx).text().to_string()).filter(|u| !u.is_empty()).unwrap_or(me.username.clone());
        let name = Some(f.alias.read(cx).text().trim().to_string()).filter(|a| !a.is_empty()).unwrap_or(username.clone());
        let bio = f.bio.read(cx).text().trim().to_string();
        // What each slot shows: the picture picked, or the one saved, shrunk to its box (ui::picture).
        let shown = |staged: &Option<Staged>, saved: Option<&str>, w: f32, h: f32| -> Option<crate::ui::picture::Picture> {
            match staged {
                Some(Staged::Remove) => None,
                Some(Staged::Picture { preview, .. }) => Some(crate::ui::picture::picture_bytes(preview.clone(), w, h, ObjectFit::Cover)),
                None => crate::common::avatar_url(saved).map(|u| crate::ui::picture::picture(u, w, h, ObjectFit::Cover)),
            }
        };
        let avatar_src = shown(&f.avatar, me.avatar.as_deref(), 80., 80.);
        // The card's banner: the page's 760 px at most, by 128.
        let banner_src = shown(&f.banner, me.banner.as_deref(), 760., 128.);
        let hovered = f.banner_hovered;
        let round = |id: &str, icon: &str, ink: gpui::Hsla, size: f32, glyph: f32, group: &'static str| {
            div()
                .id(SharedString::from(id.to_string()))
                .size(px(size))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(gpui::black().opacity(0.6))
                .opacity(0.)
                .group_hover(group, |s| s.opacity(1.))
                .hover(|s| s.bg(gpui::black().opacity(0.8)))
                .cursor_pointer()
                .child(ui::lucide(icon, glyph, ink))
                // A tab stop, as its button is; unseen until hovered, its ring too, as the source's.
                .focus_stop(px(size / 2.), None)
        };
        let has_banner = banner_src.is_some();
        let mut banner = div()
            .id("pc-banner")
            .group("pc-banner")
            .relative()
            .w_full()
            .h(px(128.))
            .overflow_hidden()
            .rounded_t(px(15.))
            .on_hover(cx.listener(|this, on: &bool, _, cx| {
                if let Some(f) = this.form_mut() {
                    f.banner_hovered = *on;
                }
                cx.notify();
            }));
        banner = match banner_src {
            Some(pic) => banner.child(pic.size_full()),
            None => banner.bg(crate::theme::mix(th.c.ink2, th.c.card, 0.5)),
        };
        let mut over = div().absolute().inset_0().flex().items_center().justify_center().gap(px(8.)).group_hover("pc-banner", |s| s.bg(gpui::black().opacity(0.4)));
        over = over.child(round("pc-banner-change", "camera", gpui::white(), 32., 16., "pc-banner").tooltip(ui::tooltip::tip(t("people_profile_change_banner"), None)).on_click(cx.listener(|this, _, window, cx| this.pick_profile_picture(false, window, cx))));
        if has_banner {
            over = over.child(round("pc-banner-remove", "trash-2", th.c.danger, 32., 16., "pc-banner").tooltip(ui::tooltip::tip(t("people_profile_remove_banner"), None)).on_click(cx.listener(|this, _, _, cx| {
                if let Some(f) = this.form_mut() {
                    f.banner = Some(Staged::Remove);
                }
                cx.notify();
            })));
        }
        banner = banner.child(over);

        let has_avatar = avatar_src.is_some();
        let face: AnyElement = match avatar_src {
            Some(pic) => pic.size(px(80.)).rounded_full().into_any_element(),
            None => avatar("pc-face", None, &name, 80.),
        };
        let mut av_over = div().absolute().inset_0().rounded_full().flex().items_center().justify_center().gap(px(4.)).group_hover("pc-avatar", |s| s.bg(gpui::black().opacity(0.4)));
        av_over = av_over.child(round("pc-avatar-change", "camera", gpui::white(), 28., 14., "pc-avatar").tooltip(ui::tooltip::tip(t("people_profile_change_avatar"), None)).on_click(cx.listener(|this, _, window, cx| this.pick_profile_picture(true, window, cx))));
        if has_avatar {
            av_over = av_over.child(round("pc-avatar-remove", "trash-2", th.c.danger, 28., 14., "pc-avatar").tooltip(ui::tooltip::tip(t("people_profile_remove_avatar"), None)).on_click(cx.listener(|this, _, _, cx| {
                if let Some(f) = this.form_mut() {
                    f.avatar = Some(Staged::Remove);
                }
                cx.notify();
            })));
        }
        let choice = me.status.unwrap_or(1);
        let avatar_box = div()
            .absolute()
            .top(px(-48.))
            .left(px(16.))
            .rounded_full()
            .p(px(4.))
            .bg(th.c.pop_ring)
            // It fades out while the banner is hovered, which it covers the lower left of.
            .when(hovered, |d| d.opacity(0.))
            .child(div().id("pc-avatar").group("pc-avatar").relative().size(px(80.)).rounded_full().overflow_hidden().child(face).child(av_over))
            // At the avatar's lower right, inside the ring's padding, as inside the source's border, ringed in the card's
            // colour as the frame is (desktop#773).
            .child(crate::shell::sidebar::status_dot(choice, st.mobile_only(&me.id), crate::shell::sidebar::Dot::Avatar(80.), th.c.pop_ring, &th).absolute().right(px(4.)).bottom(px(4.)));
        let mut sunk = div()
            .mt(px(16.))
            .rounded(px(14.))
            .overflow_hidden()
            .bg(th.c.sunk)
            .p(px(12.))
            .child(div().text_size(px(16.)).line_height(relative(1.15)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(name))
            .child(div().mt(px(2.)).text_size(px(12.5)).text_color(th.c.ink2).child(format!("@{username}")))
            // The custom status under the @username, wrapping (desktop#694).
            .children(crate::chat::markdown::custom_status(me.status_text.as_deref(), me.status_emoji.as_deref(), &crate::chat::emoji_data::emoji_names(&st), 13., th.c.ink, &th, 0, false).map(|s| div().mt(px(6.)).line_height(relative(1.4)).child(s)));
        if me.badges & 1 != 0 {
            sunk = sunk.child(div().mt(px(8.)).flex().gap(px(4.)).child(img("badges/silly.webp").size(px(24.)).rounded(px(6.)).id("pc-badge").tooltip(ui::tooltip::tip(t("shell_badge_silly"), None))));
        }
        if !bio.is_empty() {
            let md = crate::chat::markdown::Names::default();
            sunk = sunk
                .child(div().my(px(12.)).h(px(1.)).w_full().bg(th.c.line))
                .child(div().mb(px(6.)).text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(t("people_profile_about").to_uppercase()))
                .child(div().font_family(faces::CONTENT).text_size(px(13.5)).line_height(relative(1.4)).child(crate::chat::markdown::render_at(&bio, &md, 13.5, th.c.ink, crate::chat::markdown::Tone::Page, &th)));
        }
        div()
            .w(px(320.))
            .relative()
            .rounded(radius::CARD)
            .bg(th.c.card)
            .shadow(th.shadow.float.clone())
            // FLOATING_CARD's edge (#808), the card's outer pixel, under the banner, which covers it on three sides as
            // the source's banner covers the card's border (#800): GPUI paints an element's border over its children,
            // so the edge is a line of its own, drawn before them where the border would lie, its corners the card's (a
            // ring rounds its width more than the radius it's given). The card's paddings stay as they are: with the
            // source's border, its 15 px and its banner's -mx-px -mt-px are the same places.
            .child(ui::ring(1., th.c.line, radius::CARD - px(1.)).inset_0())
            .child(banner)
            .child(div().relative().px(px(16.)).pb(px(16.)).child(avatar_box).child(div().h(px(56.))).child(sunk))
            .into_any_element()
    }

    /// The avatar's or banner's Change: ImageCropModal, 256 px round or 600 × 240.
    fn pick_profile_picture(&mut self, avatar: bool, _window: &mut Window, cx: &mut Context<Self>) {
        self.open_crop(if avatar { super::image_crop::CropTarget::Avatar } else { super::image_crop::CropTarget::Banner }, cx);
    }

    pub(crate) fn security_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let st = store(cx).read(cx).state.clone();
        let Some(f) = self.form() else { return vec![] };
        let mut out = vec![];
        if let Some(me) = st.current_user.as_ref() {
            if !me.email_verified {
                let (c, ink) = recipes::callout(Tone::Warn, cx);
                let busy = f.sending_verification;
                let mut send = ui::button("sec-verify", if busy { t("settings_sending") } else { t("settings_email_send_verification") }, Variant::Secondary, Size::Sm, busy, cx);
                if !busy {
                    send = send.on_click(cx.listener(|this, _, _, cx| this.send_email("verify", cx)));
                }
                out.push(
                    c.items_center()
                        .child(ui::lucide("mail", 18., ink))
                        .child(div().min_w_0().flex_1().child(div().font_weight(FontWeight::SEMIBOLD).child(t("settings_email_unverified"))).child(div().opacity(0.8).child(t("settings_email_unverified_note"))))
                        .child(send)
                        .into_any_element(),
                );
            } else {
                let (c, ink) = recipes::callout(Tone::Good, cx);
                out.push(c.items_center().child(ui::lucide("mail", 18., ink)).child(div().font_weight(FontWeight::SEMIBOLD).child(t("settings_email_verified"))).into_any_element());
            }
        }
        let busy_reset = f.sending_reset;
        let mut reset = ui::button("sec-reset", if busy_reset { t("settings_sending") } else { t("settings_password_reset") }, Variant::Secondary, Size::Sm, busy_reset, cx);
        if !busy_reset {
            reset = reset.on_click(cx.listener(|this, _, _, cx| this.send_email("reset", cx)));
        }
        let busy_change = f.sending_change;
        let can_change = !busy_change && !f.new_email.read(cx).text().trim().is_empty();
        let mut change = ui::button("sec-change", if busy_change { t("settings_sending") } else { t("settings_email_send_verification") }, Variant::Secondary, Size::Md, !can_change, cx).h(px(44.));
        if can_change {
            change = change.on_click(cx.listener(|this, _, _, cx| this.send_change_email(cx)));
        }
        let rows = vec![
            recipes::row(Some("key-round"), t("settings_password_label"), Some(t("settings_password_line")), false, vec![reset.into_any_element()], cx),
            recipes::row(Some("mail"), t("settings_email_label"), None, true, vec![div().min_w_0().flex_1().child(ui::field(&f.new_email, true, false, None, window, cx)).into_any_element(), change.into_any_element()], cx),
        ];
        out.push(recipes::group(Some(t("settings_sign_in_title")), None, false, rows, cx));
        out.push(recipes::note(t("settings_email_change_note"), cx).into_any_element());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bio_counts_code_points_once_trimmed() {
        assert_eq!(bio_length("  hola  "), 4);
        assert_eq!(bio_length("👋🏽 hi"), 5);
        assert_eq!(bio_length(&"a".repeat(191)), 191);
    }
}
