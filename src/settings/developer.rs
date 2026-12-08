//! Settings → Applications (SettingsScreen.svelte's developer section and lib/api/developer.ts): the team invites
//! waiting, the user's teams, and a team's page with its members (invited by email, removed by its owner) and its
//! applications, each with its visibility, its bot (created, its token reset or deleted, its username and display
//! name, its invite link) and, with an active bucket, the bot's avatar and banner.
use std::collections::HashMap;

use gpui::{
    AnyElement, AppContext, ClipboardItem, Context, Entity, FontWeight, Hsla, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div,  prelude::FluentBuilder,
    px,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::account::Staged;
use super::recipes::{self, Tone};
use crate::i18n::{t, tv};
use crate::shell::AppView;
use crate::theme::{Palette, faces, radius, theme};
use crate::ui::{self, LitHover, Size, Variant, focus::FocusStop, text_input::{InputEvent, TextInput}, toast::Kind};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Team {
    pub id: String,
    pub name: String,
    pub owner_id: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct TeamMember {
    pub user_id: String,
    /// 0 an admin, 1 a member.
    pub role: u8,
    pub username: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Application {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub public: bool,
    pub bot_user_id: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct BotUser {
    pub id: String,
    pub username: String,
    pub alias: Option<String>,
    pub avatar: Option<String>,
    pub banner: Option<String>,
    /// A bot invite's check (getBotUser's is_bot): a user who isn't a bot is no bot to add.
    pub is_bot: bool,
}

/// A bot's fields as they're being edited, and its pictures picked.
pub struct BotEdit {
    pub username: Entity<TextInput>,
    pub alias: Entity<TextInput>,
}

#[derive(Default)]
pub struct DevForm {
    pub teams: Vec<Team>,
    pub loading: bool,
    pub selected: Option<Team>,
    pub apps: Vec<Application>,
    pub members: Vec<TeamMember>,
    pub apps_loading: bool,
    pub bot_users: HashMap<String, BotUser>,
    pub new_team: Option<Entity<TextInput>>,
    pub creating_team: bool,
    pub edit_team: Option<Entity<TextInput>>,
    pub invite_email: Option<Entity<TextInput>>,
    pub inviting: bool,
    pub new_app: Option<Entity<TextInput>>,
    pub creating_app: bool,
    /// The application being renamed, with its name and description.
    pub editing_app: Option<(String, Entity<TextInput>, Entity<TextInput>)>,
    pub bot_token: Option<String>,
    pub show_token: bool,
    /// The app whose bot is being edited (botEditingAppId), its fields, and the pictures picked.
    pub bot_editing: Option<String>,
    pub bot_edits: HashMap<String, BotEdit>,
    pub bot_avatar: Option<Staged>,
    pub bot_banner: Option<Staged>,
    pub crop_app: Option<String>,
    pub saving_bot: bool,
    /// The team the account's deletion named, opened once the teams load.
    pub team_to_open: Option<String>,
}

/// An app's visibility button, an IconButton in the source: the globe in the alive green, which its
/// `text-duvet-alive-text!` keeps at rest and under the pointer, or the lock in the icon button's own inks. Its glyph,
/// the glyph's ink at rest, then its fill and its glyph's ink under the pointer.
fn visibility_look(public: bool, c: &Palette) -> (&'static str, Hsla, Hsla, Hsla) {
    let (ink, fill, lit) = ui::icon_button_inks(false, public.then_some(c.alive_text), c);
    (if public { "globe" } else { "lock" }, ink, fill, lit)
}

impl AppView {
    fn dev(&mut self) -> Option<&mut DevForm> {
        self.settings.as_mut().map(|s| &mut s.dev)
    }

    fn dev_input(&mut self, placeholder: String, submit: Option<fn(&mut AppView, &mut Context<AppView>)>, cx: &mut Context<Self>) -> Entity<TextInput> {
        let input = cx.new(|cx| TextInput::new(cx, placeholder));
        cx.subscribe(&input, move |this, _, ev: &InputEvent, cx| match (ev, submit) {
            (InputEvent::Submitted, Some(f)) => f(this, cx),
            _ => cx.notify(),
        })
        .detach();
        input
    }

    /// The section as it opens: the teams, and no team picked.
    pub(crate) fn load_dev_teams(&mut self, cx: &mut Context<Self>) {
        if self.dev().is_some_and(|d| d.new_team.is_none()) {
            let new_team = self.dev_input(t("settings_team_name"), Some(|this, cx| this.create_team(cx)), cx);
            if let Some(d) = self.dev() {
                d.new_team = Some(new_team);
            }
        }
        let Some(d) = self.dev() else { return };
        d.loading = true;
        d.selected = None;
        d.apps.clear();
        d.members.clear();
        d.bot_token = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async { crate::api::get::<Vec<Team>>("/api/users/@me/teams") }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(d) = this.dev() {
                    d.loading = false;
                }
                match res {
                    Ok(teams) => {
                        // The team the account's deletion named opens once the teams are in.
                        let opening = this.dev().and_then(|d| d.team_to_open.take());
                        let named = opening.and_then(|id| teams.iter().find(|k| k.id == id).cloned());
                        if let Some(d) = this.dev() {
                            d.teams = teams;
                        }
                        if let Some(team) = named {
                            this.select_team(team, cx);
                        }
                    }
                    Err(e) => this.toast(crate::api::api_error(&e, &t("settings_teams_load_failed")), Kind::Error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// selectTeam: its applications and members, then its bots' users.
    fn select_team(&mut self, team: Team, cx: &mut Context<Self>) {
        let invite = self.dev_input(t("settings_team_invite_email"), Some(|this, cx| this.invite_member(cx)), cx);
        let new_app = self.dev_input(t("settings_app_name"), Some(|this, cx| this.create_app(cx)), cx);
        let Some(d) = self.dev() else { return };
        d.selected = Some(team.clone());
        d.apps_loading = true;
        d.bot_token = None;
        d.bot_users.clear();
        d.bot_edits.clear();
        d.bot_editing = None;
        d.invite_email = Some(invite);
        d.new_app = Some(new_app);
        d.edit_team = None;
        d.editing_app = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let id = team.id.clone();
            let res = cx
                .background_spawn(async move {
                    let apps: Vec<Application> = crate::api::get(&format!("/api/users/@me/teams/{id}/applications"))?;
                    let members: Vec<TeamMember> = crate::api::get(&format!("/api/users/@me/teams/{id}/members"))?;
                    let bots: HashMap<String, BotUser> = apps.iter().filter_map(|a| a.bot_user_id.clone()).filter_map(|b| crate::api::get::<BotUser>(&format!("/api/users/{b}")).ok().map(|u| (b, u))).collect();
                    Ok::<_, anyhow::Error>((apps, members, bots))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok((apps, members, bots)) => {
                        let ids: Vec<(String, BotUser)> = apps.iter().filter_map(|a| a.bot_user_id.as_ref().and_then(|b| bots.get(b)).map(|u| (a.id.clone(), u.clone()))).collect();
                        for (app, user) in ids {
                            this.add_bot_edit(&app, &user, cx);
                        }
                        if let Some(d) = this.dev().filter(|d| d.selected.as_ref().is_some_and(|s| s.id == team.id)) {
                            d.apps = apps;
                            d.members = members;
                            d.bot_users = bots;
                        }
                    }
                    Err(e) => this.toast(crate::api::api_error(&e, &t("settings_team_load_failed")), Kind::Error, cx),
                }
                if let Some(d) = this.dev() {
                    d.apps_loading = false;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The fields a bot's username and display name are edited in, starting from what it has.
    fn add_bot_edit(&mut self, app: &str, user: &BotUser, cx: &mut Context<Self>) {
        let (name, alias) = (user.username.clone(), user.alias.clone().unwrap_or_default());
        let username = cx.new(|cx| {
            let mut i = TextInput::new(cx, t("settings_bot_username"));
            i.set_text(name, cx);
            i
        });
        let alias_input = cx.new(|cx| {
            let mut i = TextInput::new(cx, t("settings_bot_display_name"));
            i.set_text(alias, cx);
            i
        });
        for input in [&username, &alias_input] {
            let app = app.to_string();
            cx.subscribe(input, move |this, _, ev: &InputEvent, cx| {
                // startBotEdit: typing in a bot's fields makes it the one being edited.
                if matches!(ev, InputEvent::Changed | InputEvent::Focused) {
                    if let Some(d) = this.dev() {
                        d.bot_editing = Some(app.clone());
                    }
                }
                cx.notify();
            })
            .detach();
        }
        if let Some(d) = self.dev() {
            d.bot_edits.insert(app.to_string(), BotEdit { username, alias: alias_input });
        }
    }

    fn run_dev(&mut self, call: impl FnOnce() -> anyhow::Result<Value> + Send + 'static, failed: &'static str, then: impl FnOnce(&mut AppView, Value, &mut Context<AppView>) + 'static, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { call() }).await;
            let _ = this.update(cx, |this, cx| {
                // Whatever the answer, the create or invite it was is over.
                if let Some(d) = this.dev() {
                    d.creating_team = false;
                    d.creating_app = false;
                    d.inviting = false;
                }
                match res {
                    Ok(v) => then(this, v, cx),
                    Err(e) => this.toast(crate::api::api_error(&e, &t(failed)), Kind::Error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn create_team(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.dev() else { return };
        let name = d.new_team.as_ref().map(|i| i.read(cx).text().trim().to_string()).unwrap_or_default();
        if name.is_empty() || d.creating_team {
            return;
        }
        d.creating_team = true;
        let input = d.new_team.clone();
        self.run_dev(move || crate::api::request("POST", "/api/users/@me/teams", Some(&json!({ "name": name })), crate::api::ANSWER_MS), "settings_team_create_failed", move |this, v, cx| {
            if let Ok(team) = serde_json::from_value::<Team>(v) {
                if let Some(d) = this.dev() {
                    d.teams.push(team.clone());
                }
                if let Some(i) = &input {
                    i.update(cx, |i, cx| i.set_text("", cx));
                }
                this.select_team(team, cx);
            }
        }, cx);
    }

    fn delete_team(&mut self, team: Team, cx: &mut Context<Self>) {
        let id = team.id.clone();
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || crate::api::request("DELETE", &format!("/api/users/@me/teams/{id}"), None, crate::api::ANSWER_MS).map(|_| None).map_err(|e| crate::api::api_error(&e, &t("settings_load_failed"))));
        self.confirm_action(tv("settings_team_delete_confirm", &[("name", team.name.clone().into())]), t("settings_delete"), t("settings_delete_busy"), run, cx);
        if let Some(c) = self.confirm.as_mut() {
            c.then = Some(std::rc::Rc::new(move |this, ok, _| {
                if !ok {
                    return;
                }
                if let Some(d) = this.dev() {
                    d.teams.retain(|k| k.id != team.id);
                    if d.selected.as_ref().is_some_and(|s| s.id == team.id) {
                        d.selected = None;
                        d.apps.clear();
                        d.members.clear();
                    }
                }
            }));
        }
    }

    fn save_team_edit(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.dev() else { return };
        let (Some(team), Some(input)) = (d.selected.clone(), d.edit_team.clone()) else { return };
        let name = input.read(cx).text().trim().to_string();
        if name.is_empty() {
            return;
        }
        self.run_dev(move || crate::api::request("PATCH", &format!("/api/users/@me/teams/{}", team.id), Some(&json!({ "name": name })), crate::api::ANSWER_MS), "settings_team_save_failed", |this, v, _| {
            if let Ok(updated) = serde_json::from_value::<Team>(v) {
                this.team_changed(updated);
                if let Some(d) = this.dev() {
                    d.edit_team = None;
                }
            }
        }, cx);
    }

    /// teamChanged: a team as saved, renamed or handed on, here or from elsewhere (TEAM_UPDATE): where it's listed and
    /// open. Its new owner is an admin of it, as the API makes them.
    pub(crate) fn team_changed(&mut self, team: Team) {
        let Some(d) = self.dev() else { return };
        for k in d.teams.iter_mut().filter(|k| k.id == team.id) {
            *k = team.clone();
        }
        if d.selected.as_ref().is_none_or(|s| s.id != team.id) {
            return;
        }
        for m in d.members.iter_mut().filter(|m| m.user_id == team.owner_id) {
            m.role = 0;
        }
        d.selected = Some(team);
    }

    /// handleTransferTeam: asks, then hands the team to a member. A refusal (a member who hasn't verified their email,
    /// above all) stays in the question, as the API says it.
    fn transfer_team(&mut self, user: String, name: String, cx: &mut Context<Self>) {
        let Some(team) = self.dev().and_then(|d| d.selected.clone()) else { return };
        let saved: std::sync::Arc<std::sync::Mutex<Option<Team>>> = Default::default();
        let (path, slot) = (format!("/api/users/@me/teams/{}/owner", team.id), saved.clone());
        let done = tv("settings_team_transfer_done", &[("name", name.clone().into()), ("team", team.name.clone().into())]);
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || {
            let answer = crate::api::request("PUT", &path, Some(&json!({ "user_id": user })), crate::api::ANSWER_MS).map_err(|e| crate::api::api_error(&e, &t("dialog_error_fallback")))?;
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = serde_json::from_value::<Team>(answer).ok();
            Ok(Some((done.clone(), Kind::Success)))
        });
        self.confirm_action(
            tv("settings_team_transfer_confirm", &[("name", name.into()), ("team", team.name.clone().into())]),
            t("settings_team_transfer"),
            t("settings_team_transfer_busy"),
            run,
            cx,
        );
        if let Some(c) = self.confirm.as_mut() {
            c.then = Some(std::rc::Rc::new(move |this, _, _| {
                if let Some(team) = saved.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    this.team_changed(team);
                }
            }));
        }
    }

    fn invite_member(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.dev() else { return };
        let (Some(team), Some(input)) = (d.selected.clone(), d.invite_email.clone()) else { return };
        let email = input.read(cx).text().trim().to_string();
        if email.is_empty() || d.inviting {
            return;
        }
        d.inviting = true;
        self.run_dev(move || crate::api::request("POST", &format!("/api/users/@me/teams/{}/invites", team.id), Some(&json!({ "email": email })), crate::api::SLOW_ANSWER_MS), "settings_team_invite_failed", move |this, _, cx| {
            input.update(cx, |i, cx| i.set_text("", cx));
            this.toast(t("settings_team_invite_sent"), Kind::Success, cx);
        }, cx);
    }

    fn remove_member(&mut self, user: String, name: String, cx: &mut Context<Self>) {
        let Some(team) = self.dev().and_then(|d| d.selected.clone()) else { return };
        let u = user.clone();
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || crate::api::request("DELETE", &format!("/api/users/@me/teams/{}/members/{u}", team.id), None, crate::api::ANSWER_MS).map(|_| None).map_err(|e| crate::api::api_error(&e, &t("settings_load_failed"))));
        self.confirm_action(tv("settings_team_member_remove_confirm", &[("name", name.into())]), t("settings_team_member_remove"), t("settings_team_member_remove_busy"), run, cx);
        if let Some(c) = self.confirm.as_mut() {
            c.then = Some(std::rc::Rc::new(move |this, ok, _| {
                if let (true, Some(d)) = (ok, this.dev()) {
                    d.members.retain(|m| m.user_id != user);
                }
            }));
        }
    }

    fn create_app(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.dev() else { return };
        let (Some(team), Some(input)) = (d.selected.clone(), d.new_app.clone()) else { return };
        let name = input.read(cx).text().trim().to_string();
        if name.is_empty() || d.creating_app {
            return;
        }
        d.creating_app = true;
        self.run_dev(move || crate::api::request("POST", &format!("/api/users/@me/teams/{}/applications", team.id), Some(&json!({ "name": name })), crate::api::ANSWER_MS), "settings_app_create_failed", move |this, v, cx| {
            if let (Ok(app), Some(d)) = (serde_json::from_value::<Application>(v), this.dev()) {
                d.apps.push(app);
            }
            input.update(cx, |i, cx| i.set_text("", cx));
        }, cx);
    }

    fn patch_app(&mut self, app: &str, body: Value, failed: &'static str, cx: &mut Context<Self>) {
        let Some(team) = self.dev().and_then(|d| d.selected.clone()) else { return };
        let path = format!("/api/users/@me/teams/{}/applications/{app}", team.id);
        self.run_dev(move || crate::api::request("PATCH", &path, Some(&body), crate::api::ANSWER_MS), failed, |this, v, _| {
            if let (Ok(updated), Some(d)) = (serde_json::from_value::<Application>(v), this.dev()) {
                for a in d.apps.iter_mut().filter(|a| a.id == updated.id) {
                    *a = updated.clone();
                }
                d.editing_app = None;
            }
        }, cx);
    }

    fn delete_app(&mut self, app: Application, cx: &mut Context<Self>) {
        let Some(team) = self.dev().and_then(|d| d.selected.clone()) else { return };
        let id = app.id.clone();
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || crate::api::request("DELETE", &format!("/api/users/@me/teams/{}/applications/{id}", team.id), None, crate::api::ANSWER_MS).map(|_| None).map_err(|e| crate::api::api_error(&e, &t("settings_load_failed"))));
        self.confirm_action(tv("settings_app_delete_confirm", &[("name", app.name.clone().into())]), t("settings_delete"), t("settings_delete_busy"), run, cx);
        if let Some(c) = self.confirm.as_mut() {
            c.then = Some(std::rc::Rc::new(move |this, ok, _| {
                if let (true, Some(d)) = (ok, this.dev()) {
                    d.apps.retain(|a| a.id != app.id);
                }
            }));
        }
    }

    /// handleCreateBot: its token shown once, then the app read again for its bot's ID, then the bot.
    fn create_bot(&mut self, app: Application, cx: &mut Context<Self>) {
        let Some(team) = self.dev().and_then(|d| d.selected.clone()) else { return };
        cx.spawn(async move |this, cx| {
            let (tid, aid) = (team.id.clone(), app.id.clone());
            let res = cx
                .background_spawn(async move {
                    let made = crate::api::request("POST", &format!("/api/users/@me/teams/{tid}/applications/{aid}/bot"), None, crate::api::ANSWER_MS)?;
                    let apps = crate::api::get::<Vec<Application>>(&format!("/api/users/@me/teams/{tid}/applications")).ok();
                    let fresh = apps.and_then(|l| l.into_iter().find(|a| a.id == aid));
                    let bot = fresh.as_ref().and_then(|a| a.bot_user_id.clone()).and_then(|b| crate::api::get::<BotUser>(&format!("/api/users/{b}")).ok());
                    Ok::<_, anyhow::Error>((made["token"].as_str().unwrap_or("").to_string(), fresh, bot))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok((token, fresh, bot)) => {
                        this.toast(t("settings_bot_created"), Kind::Success, cx);
                        if let Some(b) = &bot {
                            this.add_bot_edit(&app.id, b, cx);
                        }
                        if let Some(d) = this.dev().filter(|d| d.selected.as_ref().is_some_and(|s| s.id == team.id)) {
                            d.bot_token = Some(token);
                            d.show_token = true;
                            if let Some(f) = fresh {
                                for a in d.apps.iter_mut().filter(|a| a.id == f.id) {
                                    *a = f.clone();
                                }
                            }
                            if let Some(b) = bot {
                                d.bot_users.insert(b.id.clone(), b);
                            }
                        }
                    }
                    Err(e) => this.toast(crate::api::api_error(&e, &t("settings_bot_create_failed")), Kind::Error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reset_bot_token(&mut self, app: Application, cx: &mut Context<Self>) {
        let Some(team) = self.dev().and_then(|d| d.selected.clone()) else { return };
        let token = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
        let slot = token.clone();
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || {
            let v = crate::api::request("POST", &format!("/api/users/@me/teams/{}/applications/{}/bot/reset-token", team.id, app.id), None, crate::api::ANSWER_MS).map_err(|e| crate::api::api_error(&e, &t("settings_load_failed")))?;
            if let Ok(mut s) = slot.lock() {
                *s = v["token"].as_str().map(str::to_string);
            }
            Ok(Some((t("settings_bot_token_reset_done"), Kind::Success)))
        });
        self.confirm_action(t("settings_bot_token_reset_confirm"), t("settings_bot_token_reset_button"), t("settings_bot_token_reset_busy"), run, cx);
        if let Some(c) = self.confirm.as_mut() {
            c.then = Some(std::rc::Rc::new(move |this, _, _| {
                if let (Some(tok), Some(d)) = (token.lock().ok().and_then(|mut t| t.take()), this.dev()) {
                    d.bot_token = Some(tok);
                    d.show_token = true;
                }
            }));
        }
    }

    fn delete_bot(&mut self, app: Application, cx: &mut Context<Self>) {
        let Some(team) = self.dev().and_then(|d| d.selected.clone()) else { return };
        let id = app.id.clone();
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || crate::api::request("DELETE", &format!("/api/users/@me/teams/{}/applications/{id}/bot", team.id), None, crate::api::ANSWER_MS).map(|_| None).map_err(|e| crate::api::api_error(&e, &t("settings_load_failed"))));
        self.confirm_action(t("settings_bot_delete_confirm"), t("settings_delete"), t("settings_delete_busy"), run, cx);
        if let Some(c) = self.confirm.as_mut() {
            c.then = Some(std::rc::Rc::new(move |this, ok, _| {
                if let (true, Some(d)) = (ok, this.dev()) {
                    for a in d.apps.iter_mut().filter(|a| a.id == app.id) {
                        a.bot_user_id = None;
                    }
                    d.bot_token = None;
                }
            }));
        }
    }

    /// handleSaveBotProfile: the bot's username and display name as edited, and its pictures, in one form.
    fn save_bot_profile(&mut self, app: Application, cx: &mut Context<Self>) {
        let Some(d) = self.dev() else { return };
        let (Some(team), Some(bot)) = (d.selected.clone(), app.bot_user_id.clone()) else { return };
        if d.saving_bot {
            return;
        }
        let user = d.bot_users.get(&bot).cloned().unwrap_or_default();
        let edit = d.bot_edits.get(&app.id).map(|e| (e.username.clone(), e.alias.clone()));
        let editing_this = d.bot_editing.as_deref() == Some(app.id.as_str());
        let (avatar, banner) = (d.bot_avatar.clone(), d.bot_banner.clone());
        d.saving_bot = true;
        let (name, alias) = match (&edit, editing_this) {
            (Some((u, a)), true) => (u.read(cx).text().trim().to_string(), a.read(cx).text().trim().to_string()),
            _ => (user.username.clone(), user.alias.clone().unwrap_or_default()),
        };
        cx.notify();
        let path = format!("/api/users/@me/teams/{}/applications/{}/bot", team.id, app.id);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    use crate::api::Part;
                    let mut parts = vec![];
                    if !name.is_empty() && name != user.username {
                        parts.push(Part::Text("username".into(), name));
                    }
                    if !alias.is_empty() {
                        parts.push(Part::Text("alias".into(), alias));
                    } else if user.alias.is_some() {
                        parts.push(Part::Text("alias".into(), String::new()));
                    }
                    for (field, staged) in [("avatar", avatar), ("banner", banner)] {
                        match staged {
                            Some(Staged::Picture { bytes, filename, content_type, .. }) => parts.push(Part::File { name: field.into(), filename, content_type, bytes }),
                            Some(Staged::Remove) => parts.push(Part::Text(format!("remove_{field}"), "true".into())),
                            None => {}
                        }
                    }
                    crate::api::send_form("PATCH", &path, &parts)?;
                    Ok::<_, anyhow::Error>(crate::api::get::<BotUser>(&format!("/api/users/{bot}")).ok())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(fresh) => {
                        this.toast(t("settings_bot_profile_saved"), Kind::Success, cx);
                        if let Some(d) = this.dev() {
                            d.bot_avatar = None;
                            d.bot_banner = None;
                            d.bot_editing = None;
                            if let Some(u) = fresh.clone() {
                                d.bot_users.insert(u.id.clone(), u);
                            }
                        }
                        if let Some(u) = fresh {
                            this.add_bot_edit(&app.id, &u, cx);
                        }
                    }
                    Err(e) => this.toast(crate::api::api_error(&e, &t("settings_bot_profile_save_failed")), Kind::Error, cx),
                }
                if let Some(d) = this.dev() {
                    d.saving_bot = false;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn answer_team_invite_here(&mut self, id: String, accept: bool, cx: &mut Context<Self>) {
        let iid = id.clone();
        self.run_dev(move || crate::api::friends::answer_team_invite(&iid, accept).map(|_| Value::Null), if accept { "settings_team_invite_accept_failed" } else { "settings_team_invite_decline_failed" }, move |this, _, cx| {
            crate::store::store(cx).update(cx, |s, cx| {
                s.state_mut().team_invites.retain(|i| i.get("id").and_then(Value::as_str) != Some(id.as_str()));
                cx.notify();
            });
            this.toast(t(if accept { "settings_team_invite_accepted" } else { "settings_team_invite_declined" }), Kind::Success, cx);
            if accept {
                this.load_dev_teams(cx);
            }
        }, cx);
    }

    pub(crate) fn developer_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let st = crate::store::store(cx).read(cx).state.clone();
        let me = st.me().map(str::to_string).unwrap_or_default();
        let mut out = vec![];
        // The invites waiting.
        if !st.team_invites.is_empty() {
            let rows = st
                .team_invites
                .iter()
                .map(|inv| {
                    let id = inv["id"].as_str().unwrap_or("").to_string();
                    let (a, b) = (id.clone(), id.clone());
                    recipes::row(
                        Some("user-plus"),
                        inv["team_name"].as_str().unwrap_or("").to_string(),
                        Some(tv("settings_team_invited_by", &[("name", inv["invited_by_username"].as_str().unwrap_or("").into())])),
                        false,
                        vec![
                            ui::button(SharedString::from(format!("inv-ok-{id}")), t("settings_team_invite_accept"), Variant::Primary, Size::Sm, false, cx).on_click(cx.listener(move |this, _, _, cx| this.answer_team_invite_here(a.clone(), true, cx))).into_any_element(),
                            ui::button(SharedString::from(format!("inv-no-{id}")), t("settings_team_invite_decline"), Variant::Quiet, Size::Sm, false, cx).on_click(cx.listener(move |this, _, _, cx| this.answer_team_invite_here(b.clone(), false, cx))).into_any_element(),
                        ],
                        cx,
                    )
                })
                .collect();
            out.push(recipes::group(Some(t("settings_team_invites_title")), None, false, rows, cx));
        }
        let Some(d) = self.settings.as_ref().map(|s| &s.dev) else { return out };
        let Some(team) = d.selected.clone() else {
            // The teams.
            out.push(recipes::note(t("settings_teams_note"), cx).into_any_element());
            if let Some(input) = &d.new_team {
                let typed = !input.read(cx).text().trim().is_empty();
                let mut create = ui::button("team-create", t("settings_create"), Variant::Primary, Size::Md, d.creating_team || !typed, cx).h(px(44.)).flex_row_reverse().child(ui::lucide("plus", 15., th.c.on_accent));
                if typed && !d.creating_team {
                    create = create.on_click(cx.listener(|this, _, _, cx| this.create_team(cx)));
                }
                out.push(div().flex().gap(px(8.)).child(div().min_w_0().flex_1().child(ui::field(input, true, false, None, window, cx))).child(create).into_any_element());
            }
            if d.loading {
                out.push(div().px(px(6.)).text_size(px(14.5)).text_color(th.c.ink2).child(t("settings_loading")).into_any_element());
            } else if d.teams.is_empty() {
                out.push(div().px(px(6.)).text_size(px(14.5)).text_color(th.c.ink2).child(t("settings_teams_none")).into_any_element());
            } else {
                let hover = th.c.hover_soft;
                let rows = d
                    .teams
                    .clone()
                    .into_iter()
                    .map(|tm| {
                        let pick = tm.clone();
                        div()
                            .id(SharedString::from(format!("team-{}", tm.id)))
                            .min_h(px(60.))
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(16.))
                            .px(px(16.))
                            .py(px(12.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_click(cx.listener(move |this, _, _, cx| this.select_team(pick.clone(), cx)))
                            .focus_stop(px(0.), None)
                            .child(recipes::row_tile("users", cx))
                            .child(div().min_w_0().flex_1().child(div().truncate().text_size(px(14.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(tm.name.clone())).child(div().truncate().text_size(px(13.)).text_color(th.c.ink2).child(tv("settings_id", &[("id", tm.id.clone().into())]))))
                            .child(ui::lucide("chevron-right", 16., th.c.ink2))
                            .into_any_element()
                    })
                    .collect();
                out.push(recipes::group(Some(t("settings_teams_title")), None, false, rows, cx));
            }
            return out;
        };
        // A team's page.
        out.push(
            div()
                .flex()
                .child(
                    div()
                        .id("teams-back")
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.c.accent_text)
                        .cursor_pointer()
                        .lit_hover(|s| s.underline())
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(d) = this.dev() {
                                d.selected = None;
                                d.apps.clear();
                                d.members.clear();
                                d.bot_token = None;
                            }
                            cx.notify();
                        }))
                        .child(ui::lucide("chevron-left", 15., th.c.accent_text))
                        .child(t("settings_teams_back"))
                        .focus_stop(px(0.), None),
                )
                .into_any_element(),
        );
        let owner = team.owner_id == me;
        let head = match &d.edit_team {
            Some(input) => div()
                .flex_1()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().min_w_0().flex_1().child(ui::field(input, false, false, None, window, cx).h(px(32.))))
                .child(ui::button("team-save", t("settings_save"), Variant::Primary, Size::Sm, false, cx).on_click(cx.listener(|this, _, _, cx| this.save_team_edit(cx))))
                .child(ui::button("team-cancel", t("settings_cancel"), Variant::Quiet, Size::Sm, false, cx).on_click(cx.listener(|this, _, _, cx| {
                    if let Some(d) = this.dev() {
                        d.edit_team = None;
                    }
                    cx.notify();
                }))),
            None => {
                let (t1, t2) = (team.clone(), team.clone());
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(div().min_w_0().flex_1().truncate().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(team.name.clone()))
                    .when(owner, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .child(ui::icon_button("team-edit", "pencil", Size::Md, false, false, cx.listener(move |this, _, _, cx| {
                                    let input = this.dev_input(t("settings_team_name"), Some(|this, cx| this.save_team_edit(cx)), cx);
                                    let name = t1.name.clone();
                                    input.update(cx, |i, cx| i.set_text(name, cx));
                                    if let Some(d) = this.dev() {
                                        d.edit_team = Some(input);
                                    }
                                    cx.notify();
                                }), cx).tooltip(ui::tooltip::tip(t("settings_edit"), None)))
                                .child(recipes::danger_icon_button("team-delete", "trash-2", cx).tooltip(ui::tooltip::tip(t("settings_delete"), None)).on_click(cx.listener(move |this, _, _, cx| this.delete_team(t2.clone(), cx)))),
                        )
                    })
            }
        };
        out.push(recipes::card(cx).flex().items_center().justify_between().gap(px(12.)).px(px(14.)).py(px(12.)).child(head).into_any_element());
        // Members.
        let mut rows: Vec<AnyElement> = d
            .members
            .iter()
            .map(|m| {
                let (uid, name) = (m.user_id.clone(), m.username.clone());
                div()
                    .min_h(px(44.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(8.))
                    .child(div().min_w_0().flex().items_center().gap(px(8.)).child(div().truncate().text_size(px(14.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(m.username.clone())).when(m.role == 0, |d| d.child(recipes::tag(t("settings_team_admin"), th.c.secondary_fill, th.c.ink2))))
                    .when(owner && m.user_id != me, |d| {
                        let (uid2, name2) = (uid.clone(), name.clone());
                        d.child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap(px(4.))
                                .child(
                                    ui::icon_button(SharedString::from(format!("member-transfer-{}", m.user_id)), "crown", Size::Sm, false, false, cx.listener(move |this, _, _, cx| this.transfer_team(uid2.clone(), name2.clone(), cx)), cx)
                                        .tooltip(ui::tooltip::tip(t("settings_team_transfer"), None)),
                                )
                                .child(recipes::danger_icon_button(SharedString::from(format!("member-rm-{}", m.user_id)), "x", cx).size(px(26.)).tooltip(ui::tooltip::tip(t("settings_team_member_remove"), None)).on_click(cx.listener(move |this, _, _, cx| this.remove_member(uid.clone(), name.clone(), cx)))),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        if owner {
            if let Some(input) = &d.invite_email {
                let typed = !input.read(cx).text().trim().is_empty();
                let mut invite = ui::button("team-invite", t("settings_team_invite"), Variant::Primary, Size::Sm, d.inviting || !typed, cx).flex_row_reverse().child(ui::lucide("user-plus", 14., th.c.on_accent));
                if typed && !d.inviting {
                    invite = invite.on_click(cx.listener(|this, _, _, cx| this.invite_member(cx)));
                }
                rows.push(div().flex().items_center().gap(px(8.)).px(px(14.)).py(px(10.)).child(div().min_w_0().flex_1().child(ui::field(input, false, false, None, window, cx).h(px(32.)))).child(invite).into_any_element());
            }
        }
        out.push(recipes::group(Some(t("settings_team_members_title")), None, false, rows, cx));
        // Applications.
        let mut apps = div().flex().flex_col().gap(px(8.)).child(recipes::group_title(t("settings_apps_title"), cx));
        if d.apps_loading {
            apps = apps.child(div().px(px(6.)).text_size(px(14.5)).text_color(th.c.ink2).child(t("settings_loading")));
        } else {
            if let Some(input) = &d.new_app {
                let typed = !input.read(cx).text().trim().is_empty();
                let mut create = ui::button("app-create", t("settings_create"), Variant::Primary, Size::Md, d.creating_app || !typed, cx).h(px(44.)).flex_row_reverse().child(ui::lucide("plus", 15., th.c.on_accent));
                if typed && !d.creating_app {
                    create = create.on_click(cx.listener(|this, _, _, cx| this.create_app(cx)));
                }
                apps = apps.child(div().flex().gap(px(8.)).child(div().min_w_0().flex_1().child(ui::field(input, true, false, None, window, cx))).child(create));
            }
            if d.apps.is_empty() {
                apps = apps.child(div().px(px(6.)).text_size(px(14.5)).text_color(th.c.ink2).child(t("settings_apps_none")));
            } else {
                let mut list = div().flex().flex_col().gap(px(12.));
                let active_bucket = self.settings.as_ref().is_some_and(|s| s.files.buckets.iter().any(|b| b.is_active));
                for app in d.apps.clone() {
                    list = list.child(self.app_card(&app, active_bucket, window, cx));
                }
                apps = apps.child(list);
            }
            let Some(d) = self.settings.as_ref().map(|s| &s.dev) else { return out };
            if let Some(token) = d.bot_token.clone() {
                let shown = d.show_token;
                let (c, _) = recipes::callout(Tone::Warn, cx);
                let copy = token.clone();
                apps = apps.child(
                    c.flex_col()
                        .gap(px(8.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(t("settings_bot_token_warning")))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(div().min_w_0().flex_1().rounded(px(6.)).px(px(12.)).py(px(8.)).bg(th.c.code_bg).font_family(faces::MONO).text_size(px(13.)).text_color(th.c.ink).child(if shown { token.clone() } else { "•".repeat(40) }))
                                .child(ui::icon_button("token-eye", if shown { "eye-off" } else { "eye" }, Size::Md, false, false, cx.listener(|this, _, _, cx| {
                                    if let Some(d) = this.dev() {
                                        d.show_token = !d.show_token;
                                    }
                                    cx.notify();
                                }), cx).tooltip(ui::tooltip::tip(if shown { t("settings_bot_token_hide") } else { t("settings_bot_token_show") }, None)))
                                .child(ui::icon_button("token-copy", "copy", Size::Md, false, false, cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                                    this.toast(t("settings_bot_token_copied"), Kind::Success, cx);
                                }), cx).tooltip(ui::tooltip::tip(t("settings_copy"), None))),
                        ),
                );
            }
        }
        out.push(apps.into_any_element());
        out
    }

    /// An application's card: its name, description and ID with visibility, Edit and Delete; then its bot.
    fn app_card(&mut self, app: &Application, active_bucket: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let Some(d) = self.settings.as_ref().map(|s| &s.dev) else { return div().into_any_element() };
        let mut card = recipes::card(cx).p(px(14.));
        if let Some((_, name, desc)) = d.editing_app.as_ref().filter(|(id, _, _)| *id == app.id) {
            let id = app.id.clone();
            let (n, de) = (name.clone(), desc.clone());
            return card
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(ui::field(name, true, false, None, window, cx))
                        .child(ui::field(desc, true, false, None, window, cx))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(ui::button("app-save", t("settings_save"), Variant::Primary, Size::Sm, false, cx).on_click(cx.listener(move |this, _, _, cx| {
                                    let name = n.read(cx).text().trim().to_string();
                                    if name.is_empty() {
                                        return;
                                    }
                                    let desc = de.read(cx).text().trim().to_string();
                                    let body = if desc.is_empty() { json!({ "name": name }) } else { json!({ "name": name, "description": desc }) };
                                    this.patch_app(&id, body, "settings_app_save_failed", cx);
                                })))
                                .child(ui::button("app-cancel", t("settings_cancel"), Variant::Quiet, Size::Sm, false, cx).on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(d) = this.dev() {
                                        d.editing_app = None;
                                    }
                                    cx.notify();
                                }))),
                        ),
                )
                .into_any_element();
        }
        let (a1, a2, a3) = (app.clone(), app.clone(), app.clone());
        let public = app.public;
        let visibility = if public { t("settings_app_public") } else { t("settings_app_private") };
        let (glyph, ink, hover, hover_ink) = visibility_look(public, &th.c);
        card = card.child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap(px(12.))
                .child(
                    div()
                        .min_w_0()
                        .child(div().truncate().text_size(px(14.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(app.name.clone()))
                        .children(app.description.clone().filter(|s| !s.is_empty()).map(|s| div().text_size(px(13.)).text_color(th.c.ink2).child(s)))
                        .child(div().mt(px(4.)).text_size(px(12.)).text_color(th.c.ink2).child(tv("settings_id", &[("id", app.id.clone().into())]))),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            div()
                                .id(SharedString::from(format!("app-vis-{}", app.id)))
                                .size(px(30.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(radius::TILE)
                                .cursor_pointer()
                                .lit_hover(move |s| s.bg(hover))
                                .tooltip(ui::tooltip::tip(visibility, None))
                                .on_click(cx.listener(move |this, _, _, cx| this.patch_app(&a1.id, json!({ "public": !public }), "settings_app_visibility_failed", cx)))
                                .child(ui::lit_lucide(glyph, 15., ink, hover_ink))
                                .focus_stop(radius::TILE, None),
                        )
                        .child(ui::icon_button(SharedString::from(format!("app-edit-{}", app.id)), "pencil", Size::Md, false, false, cx.listener(move |this, _, _, cx| {
                            let name = this.dev_input(t("settings_app_name"), None, cx);
                            let desc = this.dev_input(t("settings_app_description"), None, cx);
                            let (n, de) = (a2.name.clone(), a2.description.clone().unwrap_or_default());
                            name.update(cx, |i, cx| i.set_text(n, cx));
                            desc.update(cx, |i, cx| i.set_text(de, cx));
                            if let Some(d) = this.dev() {
                                d.editing_app = Some((a2.id.clone(), name, desc));
                            }
                            cx.notify();
                        }), cx).tooltip(ui::tooltip::tip(t("settings_edit"), None)))
                        .child(recipes::danger_icon_button(SharedString::from(format!("app-del-{}", app.id)), "trash-2", cx).tooltip(ui::tooltip::tip(t("settings_delete"), None)).on_click(cx.listener(move |this, _, _, cx| this.delete_app(a3.clone(), cx)))),
                ),
        );
        // Its bot.
        let mut bot = div().mt(px(12.)).pt(px(12.)).border_t_1().border_color(th.c.line);
        match app.bot_user_id.clone() {
            None => {
                let a = app.clone();
                bot = bot.child(div().flex().child(ui::button(SharedString::from(format!("bot-create-{}", app.id)), t("settings_bot_create"), Variant::Primary, Size::Sm, false, cx).flex_row_reverse().child(ui::lucide("bot", 14., th.c.on_accent)).on_click(cx.listener(move |this, _, _, cx| this.create_bot(a.clone(), cx)))));
            }
            Some(bot_id) => {
                let (r, x) = (app.clone(), app.clone());
                bot = bot.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .child(div().flex().items_center().gap(px(8.)).child(ui::lucide("bot", 16., th.c.ink2)).child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(t("settings_bot_active"))))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .child(ui::button(SharedString::from(format!("bot-reset-{}", app.id)), t("settings_bot_token_reset"), Variant::Quiet, Size::Sm, false, cx).flex_row_reverse().child(ui::lucide("rotate-cw", 13., th.c.ink2)).on_click(cx.listener(move |this, _, _, cx| this.reset_bot_token(r.clone(), cx))))
                                .child(recipes::danger_quiet_button(SharedString::from(format!("bot-del-{}", app.id)), t("settings_bot_delete"), Some("trash-2"), false, cx).on_click(cx.listener(move |this, _, _, cx| this.delete_bot(x.clone(), cx)))),
                        ),
                );
                if let Some(e) = d.bot_edits.get(&app.id) {
                    bot = bot.child(div().mt(px(8.)).flex().flex_col().gap(px(8.)).child(ui::field(&e.username, false, false, None, window, cx).h(px(32.))).child(ui::field(&e.alias, false, false, None, window, cx).h(px(32.))));
                }
                let link = format!("{}/invite?bot={bot_id}", crate::common::DUVET_DOMAIN);
                let copy = link.clone();
                bot = bot.child(
                    div()
                        .mt(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_none().text_size(px(12.)).text_color(th.c.ink2).child(t("settings_bot_invite_link")))
                        .child(div().min_w_0().flex_1().truncate().rounded(px(6.)).px(px(8.)).py(px(4.)).bg(th.c.code_bg).font_family(faces::MONO).text_size(px(12.)).text_color(th.c.ink2).child(link))
                        .child(ui::icon_button(SharedString::from(format!("bot-link-{}", app.id)), "copy", Size::Sm, false, false, cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                            this.toast(t("settings_bot_link_copied"), Kind::Success, cx);
                        }), cx).tooltip(ui::tooltip::tip(t("settings_copy"), None))),
                );
                if active_bucket {
                    bot = bot.child(self.bot_appearance(app, &bot_id, window, cx));
                }
            }
        }
        card.child(bot).into_any_element()
    }

    /// The bot's avatar and banner (with an active bucket), and Save changes once anything changed.
    fn bot_appearance(&mut self, app: &Application, bot_id: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let Some(d) = self.settings.as_ref().map(|s| &s.dev) else { return div().into_any_element() };
        let user = d.bot_users.get(bot_id).cloned();
        let changed = d.bot_avatar.is_some() || d.bot_banner.is_some() || (d.bot_editing.as_deref() == Some(app.id.as_str()) && d.bot_edits.get(&app.id).is_some_and(|e| {
            let u = user.clone().unwrap_or_default();
            e.username.read(cx).text() != u.username || e.alias.read(cx).text() != u.alias.clone().unwrap_or_default()
        }));
        let tile = |id: String, round: bool, staged: &Option<Staged>, saved: Option<String>, set: &'static str, avatar: bool, window: &mut Window, cx: &mut Context<Self>| -> AnyElement {
            let (w, r) = if round { (48., px(13.4)) } else { (120., radius::TILE) };
            let app_id = app.id.clone();
            let group = SharedString::from(format!("{id}-g"));
            let scrim = crate::theme::mix_alpha(gpui::black(), 0.5);
            let undo = move |this: &mut AppView, cx: &mut Context<AppView>| {
                if let Some(d) = this.dev() {
                    if avatar {
                        d.bot_avatar = None;
                    } else {
                        d.bot_banner = None;
                    }
                }
                cx.notify();
            };
            let pick = move |this: &mut AppView, cx: &mut Context<AppView>| {
                if let Some(d) = this.dev() {
                    d.crop_app = Some(app_id.clone());
                }
                this.open_crop(if avatar { super::image_crop::CropTarget::BotAvatar } else { super::image_crop::CropTarget::BotBanner }, cx);
            };
            // Its parts round themselves rather than the tile clipping them, so its buttons' rings show, as the source's.
            let base = div().id(SharedString::from(id.clone())).group(group.clone()).relative().w(px(w)).h(px(48.)).rounded(r);
            match (staged, saved) {
                (Some(Staged::Picture { preview, .. }), _) => base
                    .child(crate::ui::picture::picture_bytes(preview.clone(), w, 48., ObjectFit::Cover).w(px(w)).h(px(48.)).rounded(r))
                    // focus-visible:opacity-100: shown for the keyboard's focus too.
                    .child(div().id(SharedString::from(format!("{id}-undo"))).absolute().inset_0().flex().items_center().justify_center().rounded(r).bg(scrim).opacity(0.).group_hover(group, |s| s.opacity(1.)).when(ui::focus::keyed(), |d| d.focus(|s| s.opacity(1.))).cursor_pointer().tooltip(ui::tooltip::tip(t("settings_bot_image_undo"), None)).on_click(cx.listener(move |this, _, _, cx| undo(this, cx))).child(ui::lucide("x", 16., gpui::white())).focus_stop(r, None))
                    .into_any_element(),
                (Some(Staged::Remove), _) => base
                    .bg(th.c.secondary_fill)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ui::lucide("x", 16., th.c.ink2))
                    .child(div().id(SharedString::from(format!("{id}-undo"))).absolute().inset_0().flex().items_center().justify_center().rounded(r).bg(scrim).opacity(0.).group_hover(group, |s| s.opacity(1.)).when(ui::focus::keyed(), |d| d.focus(|s| s.opacity(1.))).cursor_pointer().tooltip(ui::tooltip::tip(t("settings_bot_image_undo"), None)).on_click(cx.listener(move |this, _, _, cx| undo(this, cx))).child(ui::lucide("rotate-cw", 16., gpui::white())).focus_stop(r, None))
                    .into_any_element(),
                (None, Some(src)) => {
                    // Its tools show under the pointer, and while the keys put the focus in them (group-focus-within).
                    let (focus, within) = ui::focus::keyed_within(SharedString::from(format!("{id}-focus")), window, cx);
                    base.track_focus(&focus)
                        .child(crate::ui::picture::picture(src, w, 48., ObjectFit::Cover).w(px(w)).h(px(48.)).rounded(r))
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded(r)
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(4.))
                                .bg(scrim)
                                .opacity(0.)
                                .group_hover(group, |s| s.opacity(1.))
                                .when(within, |d| d.opacity(1.))
                                .child(div().id(SharedString::from(format!("{id}-change"))).p(px(2.)).rounded(px(4.)).cursor_pointer().tooltip(ui::tooltip::tip(t("settings_bot_image_change"), None)).on_click(cx.listener(move |this, _, _, cx| pick(this, cx))).child(ui::lucide("pencil", 14., gpui::white())).focus_stop(px(4.), None))
                                .child(div().id(SharedString::from(format!("{id}-remove"))).p(px(2.)).rounded(px(4.)).cursor_pointer().tooltip(ui::tooltip::tip(t("settings_bot_image_remove"), None)).on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(d) = this.dev() {
                                        if avatar {
                                            d.bot_avatar = Some(Staged::Remove);
                                        } else {
                                            d.bot_banner = Some(Staged::Remove);
                                        }
                                    }
                                    cx.notify();
                                })).child(ui::lucide("trash-2", 14., th.c.call_red_ink)).focus_stop(px(4.), None)),
                        )
                        .into_any_element()
                }
                (None, None) => {
                    let strong = th.c.hover_strong;
                    base.bg(th.c.secondary_fill).flex().items_center().justify_center().cursor_pointer().hover(move |s| s.bg(strong)).tooltip(ui::tooltip::tip(t(set), None)).on_click(cx.listener(move |this, _, _, cx| pick(this, cx))).child(ui::lucide("plus", 16., th.c.accent_text)).focus_stop(r, None).into_any_element()
                }
            }
        };
        let avatar_src = user.as_ref().and_then(|u| crate::common::avatar_url(u.avatar.as_deref()));
        let banner_src = user.as_ref().and_then(|u| crate::common::avatar_url(u.banner.as_deref()));
        let (sa, sb) = (d.bot_avatar.clone(), d.bot_banner.clone());
        let saving = d.saving_bot;
        let mut block = div()
            .mt(px(12.))
            .pt(px(12.))
            .border_t_1()
            .border_color(th.c.line)
            .child(div().mb(px(8.)).text_size(px(12.)).text_color(th.c.ink2).child(t("settings_bot_appearance")))
            .child(div().flex().items_center().gap(px(12.)).child(tile(format!("bot-av-{}", app.id), true, &sa, avatar_src, "settings_bot_avatar_set", true, window, cx)).child(tile(format!("bot-bn-{}", app.id), false, &sb, banner_src, "settings_bot_banner_set", false, window, cx)));
        if changed {
            let a = app.clone();
            let mut save = ui::button(SharedString::from(format!("bot-save-{}", app.id)), if saving { t("settings_saving") } else { t("settings_save_changes") }, Variant::Primary, Size::Sm, saving, cx).mt(px(8.));
            if !saving {
                save = save.on_click(cx.listener(move |this, _, _, cx| this.save_bot_profile(a.clone(), cx)));
            }
            block = block.child(div().flex().child(save));
        }
        block.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use crate::theme::{Mode, Theme};

    /// An app's visibility lights as the icon button it is in the source (#305): the lock in the second ink, and the
    /// first under the pointer; the globe in the alive green at rest and under the pointer, its caller's `!`; both on
    /// the hover's fill. The glyph is an `svg`, which a `.hover` never reaches: it lights as a `lit_part`.
    #[test]
    fn an_apps_visibility_lights_as_an_icon_button() {
        let c = Theme::new(Mode::Dark).c;
        assert_eq!(super::visibility_look(false, &c), ("lock", c.ink2, c.hover, c.ink));
        assert_eq!(super::visibility_look(true, &c), ("globe", c.alive_text, c.hover, c.alive_text));
        let file = include_str!("developer.rs").replace("\r\n", "\n");
        let code = &file[..file.find("#[cfg(test)]").unwrap()];
        let button = &code[code.find("\"app-vis-{}\"").unwrap()..];
        let button = &button[..button.find("\"app-edit-{}\"").unwrap()];
        assert!(button.contains(".lit_hover(move |s| s.bg(hover))") && button.contains(".child(ui::lit_lucide(glyph, 15., ink, hover_ink))"), "{button}");
    }
}
