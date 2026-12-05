//! Settings → My account's Delete account (desktop#379): DeleteAccountDialog. The person's password, then the deletion
//! (account_deletion.rs), which has this device sign its leave statements only once the API asks for them. The Spaces
//! and Teams they own are listed, each opening where it's handed on or deleted; any other refusal is said under the
//! field. Once the account is gone, this device's data goes, and the app lands on signing in.
use gpui::{AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, px, relative};

use crate::account_deletion::{OwnedPlace, Stop, delete_account, delete_account_with};
use crate::i18n::{t, tv};
use crate::settings::recipes;
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{faces, radius, theme};
use crate::ui::{self, Size, Variant, focus::FocusStop, text_input::{InputEvent, TextInput}};

/// The API's name for a deleted account (serializers.DeletedUsername): what everyone sees, in every language.
const DELETED_NAME: &str = "Deleted user";

/// Why the deletion stopped, as the dialog says it.
pub enum Stopped {
    Owned { spaces: Vec<OwnedPlace>, teams: Vec<OwnedPlace> },
    /// A group this device can't leave, by its conversation, named as the chats list names it.
    Group(String),
    /// Any other refusal, in the app's words.
    Refused(String),
}

pub struct DeleteAccount {
    pub password: Entity<TextInput>,
    pub deleting: bool,
    pub stop: Option<Stopped>,
}

impl AppView {
    /// The Delete account box at the end of My account.
    pub(crate) fn delete_account_box(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let danger = th.c.danger;
        // SettingsGroup plain with the danger's line at 40%: a border 1 px outside the card's box (-m-px), its corners 1 px
        // rounder and its fill inside the line (#800).
        recipes::card(cx)
            .m(px(-1.))
            .rounded(radius::CARD + px(1.))
            .p(px(20.))
            .border_1()
            .border_color(crate::theme::mix_alpha(danger, 0.4))
            .bg(gpui::transparent_black())
            .child(ui::padding_fill(th.c.card, radius::CARD))
            .child(div().text_size(px(14.5)).font_weight(FontWeight::MEDIUM).text_color(danger).child(t("settings_delete_account")))
            .child(div().mt(px(2.)).text_size(px(13.)).text_color(th.c.ink2).child(t("settings_delete_account_note")))
            .child(
                div().mt(px(12.)).flex().child(
                    ui::button("delete-account", t("settings_delete_account"), Variant::Danger, Size::Sm, false, cx).on_click(cx.listener(|this, _, window, cx| this.open_delete_account(window, cx))),
                ),
            )
            .into_any_element()
    }

    fn open_delete_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let password = cx.new(|cx| {
            let mut i = TextInput::new(cx, "");
            i.set_masked(true, cx);
            i
        });
        cx.subscribe(&password, |this, _, ev: &InputEvent, cx| match ev {
            InputEvent::Submitted => this.confirm_delete_account(cx),
            _ => cx.notify(),
        })
        .detach();
        window.focus(&gpui::Focusable::focus_handle(password.read(cx), cx));
        if let Some(s) = self.settings.as_mut() {
            s.delete_account = Some(DeleteAccount { password, deleting: false, stop: None });
        }
        cx.notify();
    }

    /// Closed, it keeps nothing: no password stays in memory, and the next opening starts over. While the deletion is
    /// on its way it can't be dismissed.
    fn close_delete_account(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.settings.as_mut() {
            if s.delete_account.as_ref().is_some_and(|d| !d.deleting) {
                s.delete_account = None;
            }
        }
        cx.notify();
    }

    fn confirm_delete_account(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.settings.as_mut().and_then(|s| s.delete_account.as_mut()) else { return };
        let password = d.password.read(cx).text().to_string();
        if d.deleting || password.is_empty() {
            return;
        }
        d.deleting = true;
        d.stop = None;
        let me = store(cx).read(cx).state.me().map(str::to_string).unwrap_or_default();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let ended = cx
                .background_spawn(async move {
                    delete_account_with(
                        |statements| delete_account(&password, statements),
                        |ids| crate::e2e::app::leave_statements(ids.to_vec()),
                        || crate::e2e::app::account_deleted(&me),
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Gone, the app goes to signing in: nothing is pressed again meanwhile.
                let Some(ended) = ended else {
                    this.sign_out(cx);
                    return;
                };
                let shown = match ended {
                    Stop::Owned { spaces, teams } => Stopped::Owned { spaces, teams },
                    Stop::Group(id) => Stopped::Group(id),
                    Stop::Refused(error) => Stopped::Refused(crate::e2e::app::refusal_words(&error, &t("settings_delete_account_failed"))),
                };
                if let Some(d) = this.settings.as_mut().and_then(|s| s.delete_account.as_mut()) {
                    d.deleting = false;
                    d.stop = Some(shown);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A Space or a Team the person owns, opened where it's handed on or deleted: the dialog makes way for it. A Space's
    /// settings open over these; a team in Applications.
    fn open_owned(&mut self, space: Option<String>, team: Option<String>, cx: &mut Context<Self>) {
        if let Some(s) = self.settings.as_mut() {
            s.delete_account = None;
        }
        if let Some(space) = space {
            self.open_space_settings_screen(&space, cx);
        }
        if let Some(team) = team {
            if let Some(s) = self.settings.as_mut() {
                s.dev.team_to_open = Some(team);
            }
            self.settings_section = super::Section::Developer;
        }
        cx.notify();
    }

    /// DeleteAccountDialog.
    pub(crate) fn delete_account_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.settings.as_ref()?.delete_account.as_ref()?;
        let th = theme(cx).clone();
        let (deleting, typed) = (d.deleting, !d.password.read(cx).text().is_empty());
        let password = d.password.clone();
        let st = store(cx).read(cx).state.clone();
        let mut body = vec![
            ui::sheet::sheet_text(tv("settings_delete_account_text", &[("name", DELETED_NAME.into())]), cx).into_any_element(),
            div().flex().flex_col().gap(px(6.)).child(recipes::label(t("auth_password_label"), cx)).child(ui::field(&password, false, false, None, window, cx)).into_any_element(),
        ];
        match &d.stop {
            Some(Stopped::Owned { spaces, teams }) => {
                let mut list = div().flex().flex_col().gap(px(8.)).child(div().text_size(px(13.5)).line_height(relative(1.4)).text_color(th.c.ink).child(t("settings_delete_account_owned")));
                for (heading, places, is_space) in [(t("shell_spaces"), spaces, true), (t("settings_teams_title"), teams, false)] {
                    if places.is_empty() {
                        continue;
                    }
                    let mut group = div().flex().flex_col().gap(px(4.)).child(recipes::label(heading, cx));
                    for place in places {
                        let id = place.id.clone();
                        let hover = th.c.hover;
                        group = group.child(
                            div()
                                .id(SharedString::from(format!("owned-{}", place.id)))
                                .min_h(px(40.))
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .px(px(12.))
                                .py(px(8.))
                                .rounded(radius::ROW)
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .text_size(px(14.))
                                .child(div().min_w_0().flex_1().truncate().font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(place.name.clone()))
                                .child(ui::lucide("chevron-right", 16., th.c.ink2))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let (space, team) = if is_space { (Some(id.clone()), None) } else { (None, Some(id.clone())) };
                                    this.open_owned(space, team, cx);
                                }))
                                .focus_stop(radius::ROW, None),
                        );
                    }
                    list = list.child(group);
                }
                body.push(list.into_any_element());
            }
            Some(Stopped::Group(id)) => {
                let name = st.conversations.iter().find(|c| &c.id == id).map(|c| crate::shell::pane::conversation_title(c, st.me())).unwrap_or_else(|| t("shell_chat_group_untitled"));
                body.push(error_note(tv("settings_delete_account_group", &[("name", name.into())]), cx));
            }
            Some(Stopped::Refused(words)) => body.push(error_note(words.clone(), cx)),
            None => {}
        }
        let cancel = ui::button("delete-account-cancel", t("settings_cancel"), Variant::Quiet, Size::Md, deleting, cx).on_click(cx.listener(|this, _, _, cx| this.close_delete_account(cx)));
        let label = if deleting { format!("{}…", t("settings_delete_account")) } else { t("settings_delete_account") };
        let mut go = ui::button("delete-account-go", "", Variant::Danger, Size::Md, deleting || !typed, cx).min_w(px(80.));
        if deleting {
            go = go.child(ui::button_spinner(th.c.on_accent));
        }
        let go = go.child(label).on_click(cx.listener(|this, _, _, cx| this.confirm_delete_account(cx)));
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::dialog(
                ui::sheet::SheetParts {
                    title: t("settings_delete_account_question").into(),
                    description: None,
                    body,
                    foot: vec![div().flex_1().into_any_element(), cancel.into_any_element(), go.into_any_element()],
                    width: 440.,
                    lead: None,
                    close_outside: !deleting,
                },
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| this.close_delete_account(cx));
                },
                window,
                cx,
            )
            .into_any_element(),
        )
    }
}

/// ERROR_NOTE: a refusal under the field.
fn error_note(text: String, cx: &gpui::App) -> AnyElement {
    let th = theme(cx);
    div().font_family(faces::CONTENT).text_size(px(13.)).line_height(relative(1.4)).text_color(th.c.danger).child(text).into_any_element()
}
