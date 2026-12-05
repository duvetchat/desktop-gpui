//! Settings → Devices (components/settings/DevicesSettings.svelte; Task 24, decisions 13 and 52): the user's devices as
//! the API lists them, each one's client and when it was last seen, this one, those not set up and those not seen in 45
//! days marked. On a device that's ready, another one can be taken off the account, with new keys for one that was lost,
//! and the keys changed; this one's data can be deleted wherever it has some. Each act asks first, naming what a list
//! would leave out beside what's asked (#575).
use gpui::{AnyElement, AppContext as _, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative};
use serde_json::Value;

use super::recipes::{self, Tone};
use crate::e2e::engine::EngineState;
use crate::e2e::engine::devices::{Drops, KnownDevice, has_device_data, inactive_device, only_device};
use crate::i18n::{t, tv};
use crate::shell::AppView;
use crate::store::store;
use crate::theme::theme;
use crate::ui::{self, Size, Variant};

/// The page's state: the devices once read, and the removal being asked.
#[derive(Default)]
pub struct DevicesForm {
    /// The user's devices, None until they're read.
    pub devices: Option<Vec<Value>>,
    pub failed: bool,
    pub removing: Option<Value>,
    pub drops: Drops,
    pub lost: bool,
    pub busy: bool,
    pub failure: Option<String>,
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or_default()
}

fn flag(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}

fn medium_date(iso: &str) -> String {
    crate::i18n::parse_rfc3339(iso).map(|secs| crate::i18n::format_date_medium(crate::i18n::local_date(secs))).unwrap_or_default()
}

/// A device by its name, its client and when it was added.
fn known_words(name: &str, client: &str, created_at: &str) -> String {
    tv("e2e_device_known", &[("name", name.into()), ("client", client.into()), ("date", medium_date(created_at).into())])
}

/// A device a list leaves out, by what's known of it (N-M7): as listed now or as this device last saw it, and as it
/// first saw it too when the API named it otherwise since; by the start of its ID only when nothing else is.
fn device_words(id: &str, devices: Option<&[Value]>, known: &std::collections::HashMap<String, KnownDevice>) -> String {
    let listed = devices.and_then(|d| d.iter().find(|x| s(x, "id") == id)).map(|d| known_words(s(d, "name"), s(d, "client"), s(d, "created_at")));
    let kept = known.get(id);
    let Some(last) = listed.or_else(|| kept.map(|k| known_words(&k.words.name, &k.words.client, &k.words.created_at))) else {
        return tv("e2e_device_by_id", &[("id", id.chars().take(8).collect::<String>().into())]);
    };
    match kept.and_then(|k| k.first.as_ref()) {
        Some(first) => tv("e2e_device_renamed", &[("first", known_words(&first.name, &first.client, &first.created_at).into()), ("last", last.into())]),
        None => last,
    }
}

/// The sentences naming what a list leaves out beside what's asked: the devices an earlier removal takes along (M3), and
/// each the API no longer lists (#575).
fn drop_lines(drops: &Drops, devices: Option<&[Value]>) -> Vec<String> {
    let mut out = vec![];
    if !drops.along.is_empty() {
        let names: Vec<String> = drops.along.iter().map(|id| device_words(id, devices, &drops.known)).collect();
        out.push(tv("e2e_device_remove_along", &[("names", crate::i18n::format_conjunction(&names).into())]));
    }
    for id in &drops.away {
        out.push(tv("e2e_device_remove_away", &[("device", device_words(id, devices, &drops.known).into())]));
    }
    out
}

/// What the removal of a device says beside its question: the start of its ID, and what the list leaves out beside it.
fn removal_notes(device: &Value, drops: &Drops, devices: Option<&[Value]>) -> Vec<String> {
    let id = s(device, "id");
    let beside = Drops { along: drops.along.iter().filter(|x| *x != id).cloned().collect(), away: drops.away.iter().filter(|x| *x != id).cloned().collect(), known: drops.known.clone() };
    let mut out = vec![tv("e2e_device_id_start", &[("id", id.chars().take(8).collect::<String>().into())])];
    out.extend(drop_lines(&beside, devices));
    out
}

/// What a change of keys that can't finish says (stuckText).
pub fn stuck_text(rotation: &Value) -> String {
    if rotation.get("relisted").is_some() {
        return t("e2e_rotation_relisted");
    }
    let gone: Vec<String> = rotation.get("gone").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.chars().take(8).collect())).collect()).unwrap_or_default();
    if gone.is_empty() {
        return t("e2e_rotation_stuck");
    }
    tv("e2e_rotation_gone", &[("devices", crate::i18n::format_conjunction(&gone).into())])
}

/// Finish of a change of keys that waits, or going on without the devices gone.
#[derive(Clone, Copy)]
pub enum DeviceAct {
    Finish,
    FinishWithout,
}

impl AppView {
    fn devices_form(&mut self) -> Option<&mut DevicesForm> {
        self.settings.as_mut().map(|s| &mut s.devices)
    }

    /// The devices, read as the page opens and as the engine's state changes.
    pub(crate) fn load_devices(&mut self, cx: &mut Context<Self>) {
        if let Some(f) = self.devices_form() {
            f.failed = false;
        }
        let me = store(cx).read(cx).state.me().map(str::to_string);
        cx.spawn(async move |this, cx| {
            let read = cx.background_spawn(async move { crate::e2e::api::devices() }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(f) = this.devices_form() {
                    match read {
                        Ok(list) => {
                            let list = list.as_array().cloned().unwrap_or_default();
                            if let Some(me) = &me {
                                crate::e2e::engine::devices::know_devices(&crate::e2e::store::PageStore::new(me), &list);
                            }
                            f.devices = Some(list);
                        }
                        Err(e) => {
                            log::error!("[e2e] The devices weren't read: {e}");
                            f.failed = true;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn ask_to_remove(&mut self, device: Value, cx: &mut Context<Self>) {
        let Some(f) = self.devices_form() else { return };
        f.removing = Some(device.clone());
        f.drops = Drops::default();
        f.lost = false;
        f.failure = None;
        cx.notify();
        self.read_drops(device, cx);
    }

    /// What the next list leaves out beside what's asked, into the removal being asked.
    fn read_drops(&mut self, device: Value, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let read = cx.background_spawn(async move { crate::e2e::app::also_removed() }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(f) = this.devices_form() {
                    if f.removing.as_ref().is_some_and(|d| s(d, "id") == s(&device, "id")) {
                        f.drops = read;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn remove_asked(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.devices_form() else { return };
        let Some(device) = f.removing.clone() else { return };
        if f.busy {
            return;
        }
        f.busy = true;
        f.failure = None;
        let id = s(&device, "id").to_string();
        let keys = f.lost && flag(&device, "listed");
        let named = f.drops.dropped(Some(&id));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::e2e::app::remove_device(&id, keys, named) }).await;
            let _ = this.update(cx, |this, cx| {
                let changed = matches!(&res, Err(w) if w.starts_with("devices_changed:"));
                if let Some(f) = this.devices_form() {
                    f.busy = false;
                    match res {
                        Ok(()) => f.removing = None,
                        Err(words) => f.failure = Some(words.trim_start_matches("devices_changed:").to_string()),
                    }
                }
                // What changed is read again, and named, for the person's next yes.
                if changed {
                    this.read_drops(device.clone(), cx);
                }
                this.load_devices(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks before changing the keys, naming what the new list leaves out, which alone goes on the yes.
    pub(crate) fn ask_to_change_keys(&mut self, cx: &mut Context<Self>) {
        let devices = self.settings.as_ref().and_then(|s| s.devices.devices.clone());
        cx.spawn(async move |this, cx| {
            let drops = cx.background_spawn(async move { crate::e2e::app::also_removed() }).await;
            let _ = this.update(cx, |this, cx| {
                let mut lines = vec![t("e2e_change_keys_confirm")];
                lines.extend(drop_lines(&drops, devices.as_deref()));
                let named = drops.dropped(None);
                let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || crate::e2e::app::change_keys(named.clone()).map(|_| None).map_err(|w| w.trim_start_matches("devices_changed:").to_string()));
                this.confirm_action(lines.join(" "), t("e2e_change_keys"), t("e2e_change_keys"), run, cx);
            });
        })
        .detach();
    }

    /// Asks before this device's data goes (decision 13), saying what's lost; done, the app signs out.
    pub(crate) fn ask_to_delete_this_device(&mut self, cx: &mut Context<Self>) {
        let devices = self.settings.as_ref().and_then(|s| s.devices.devices.clone());
        let own = devices.as_ref().and_then(|d| d.iter().find(|x| flag(x, "current")).cloned());
        let key = match &devices {
            None => "e2e_delete_only_device_confirm",
            Some(d) if only_device(d) => "e2e_delete_only_device_confirm",
            _ if own.as_ref().is_some_and(|o| flag(o, "listed")) => "e2e_delete_listed_device_confirm",
            _ => "e2e_delete_device_confirm",
        };
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(|| crate::e2e::app::remove_this_device().map(|_| None).map_err(|w| w.trim_start_matches("devices_changed:").to_string()));
        let then: crate::chat::actions::ConfirmThen = std::rc::Rc::new(|this, ok, cx| {
            if !ok {
                return;
            }
            if let Some(me) = store(cx).read(cx).state.me().map(str::to_string) {
                crate::e2e::store::forget_device(&me);
            }
            this.sign_out(cx);
        });
        if let Some(s) = self.settings.as_mut() {
            s.sign_out_open = false;
        }
        self.confirm_action(t(key), t("e2e_delete_device"), t("e2e_delete_device"), run, cx);
        if let Some(c) = self.confirm.as_mut() {
            c.then = Some(then);
        }
    }

    pub(crate) fn devices_section(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let shown = crate::e2e::app::shown();
        let state = shown.state.clone();
        if matches!(state, EngineState::Unsupported) {
            let (c, _) = recipes::callout(Tone::Info, cx);
            return vec![c.child(t("e2e_no_e2e_here")).into_any_element()];
        }
        let Some(f) = self.settings.as_ref().map(|s| &s.devices) else { return vec![] };
        let (rotation, approving) = match &state {
            EngineState::Ready { rotation, approval, .. } => (rotation.clone(), approval.as_ref().and_then(|a| a.get("step")).and_then(Value::as_str) == Some("confirmed")),
            _ => (None, false),
        };
        let is_ready = matches!(state, EngineState::Ready { .. });
        // A list, or new keys, only from a device with the user's identity, and not while new keys wait to be saved,
        // nor while a device it approved sets up.
        let ready = is_ready && rotation.is_none() && !approving;
        let has_data = has_device_data(&state);
        let waiting = rotation.clone().filter(|r| r.get("recoveryKey").is_none_or(Value::is_null));
        let keys_again = matches!(state, EngineState::Ready { keys_again: true, .. });
        let now = crate::common::now_ms() as i64;
        let mut out = vec![recipes::note(t("e2e_devices_lead"), cx).into_any_element()];
        if shown.key_storage.as_deref() == Some("file") {
            let (c, _) = recipes::callout(Tone::Info, cx);
            out.push(c.child(t("e2e_key_in_file")).into_any_element());
        }
        let mut rows: Vec<AnyElement> = vec![];
        match &f.devices {
            Some(devices) => {
                for d in devices {
                    let current = flag(d, "current");
                    let mut tags = div().flex().flex_wrap().items_center().gap(px(6.)).text_size(px(14.5)).line_height(relative(1.35)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(div().min_w_0().truncate().child(s(d, "name").to_string()));
                    if current {
                        tags = tags.child(recipes::tag(t("e2e_this_device"), th.c.accent_tint, th.c.ink));
                    }
                    if !flag(d, "listed") {
                        tags = tags.child(recipes::tag(t("e2e_device_not_set_up"), th.c.secondary_fill, th.c.ink2));
                    }
                    if !current && inactive_device(d, now) {
                        tags = tags.child(recipes::tag(t("e2e_inactive_device"), crate::theme::mix_alpha(th.c.warn, 0.1), th.c.warn));
                    }
                    let line = tv("e2e_device_seen", &[("client", s(d, "client").into()), ("date", medium_date(s(d, "last_seen_at")).into())]);
                    let mut row = div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(16.))
                        .py(px(12.))
                        .child(recipes::row_tile("monitor-smartphone", cx))
                        .child(div().min_w_0().flex_1().child(tags).child(div().mt(px(4.)).text_size(px(13.)).line_height(relative(1.45)).text_color(th.c.ink2).child(line)));
                    if ready && !current {
                        let device = d.clone();
                        row = row.child(ui::button(SharedString::from(format!("device-remove-{}", s(d, "id"))), t("e2e_device_remove"), Variant::Secondary, Size::Sm, false, cx).on_click(cx.listener(move |this, _, _, cx| this.ask_to_remove(device.clone(), cx))));
                    }
                    rows.push(row.into_any_element());
                }
            }
            None if f.failed => rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(16.))
                    .py(px(12.))
                    .child(div().min_w_0().flex_1().text_size(px(13.5)).text_color(th.c.ink2).child(t("e2e_devices_failed")))
                    .child(ui::button("devices-again", t("e2e_try_again"), Variant::Secondary, Size::Sm, false, cx).on_click(cx.listener(|this, _, _, cx| this.load_devices(cx))))
                    .into_any_element(),
            ),
            None => rows.push(div().px(px(16.)).py(px(12.)).text_size(px(13.5)).text_color(th.c.ink2).child(t("e2e_devices_loading")).into_any_element()),
        }
        out.push(recipes::group(Some(t("e2e_devices")), None, false, rows, cx));
        if approving {
            out.push(recipes::note(t("e2e_approval_waits"), cx).into_any_element());
        }
        // A ready device says how its encrypted backup is (Task 32): up to date, going up, restoring, or paused and why.
        if is_ready {
            let line = backup_line(&crate::e2e::app::shown().backup);
            out.push(recipes::group(None, None, false, vec![recipes::row(Some("archive-restore"), t("e2e_backup"), Some(line), false, vec![], cx)], cx));
        }
        if ready || has_data || waiting.is_some() {
            let mut rows: Vec<AnyElement> = vec![];
            if let Some(w) = &waiting {
                if w.get("stuck").is_some() {
                    let mut controls = vec![];
                    if w.get("gone").and_then(Value::as_array).is_some_and(|g| !g.is_empty()) && w.get("relisted").is_none() {
                        controls.push(ui::button("keys-without", t("e2e_finish_without"), Variant::Primary, Size::Sm, false, cx).on_click(cx.listener(|this, _, _, cx| this.run_device_act(DeviceAct::FinishWithout, cx))).into_any_element());
                    }
                    rows.push(recipes::row(Some("key-round"), t("e2e_change_keys"), Some(stuck_text(w)), false, controls, cx));
                } else {
                    let finish = ui::button("keys-finish", t("e2e_finish"), Variant::Primary, Size::Sm, false, cx).on_click(cx.listener(|this, _, _, cx| this.run_device_act(DeviceAct::Finish, cx)));
                    rows.push(recipes::row(Some("key-round"), t("e2e_finish_keys"), None, false, vec![finish.into_any_element()], cx));
                }
            }
            if ready {
                let change = ui::button("keys-change", t("e2e_change_keys"), Variant::Secondary, Size::Sm, false, cx).on_click(cx.listener(|this, _, _, cx| this.ask_to_change_keys(cx)));
                rows.push(recipes::row(Some("key-round"), t("e2e_change_keys"), Some(if keys_again { t("e2e_keys_again") } else { t("e2e_change_keys_line") }), false, vec![change.into_any_element()], cx));
            }
            if has_data {
                let delete = ui::button("device-delete", t("e2e_delete_device"), Variant::Danger, Size::Sm, false, cx).on_click(cx.listener(|this, _, _, cx| this.ask_to_delete_this_device(cx)));
                rows.push(recipes::row(Some("trash-2"), t("e2e_delete_device"), Some(t("e2e_delete_device_line")), false, vec![delete.into_any_element()], cx));
            }
            out.push(recipes::group(None, None, false, rows, cx));
        }
        out
    }

    /// Finish of a change of keys that waits, or going on without the devices gone: its failure is a toast.
    pub(crate) fn run_device_act(&mut self, act: DeviceAct, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    match act {
                        DeviceAct::Finish => crate::e2e::app::change_keys(vec![]),
                        DeviceAct::FinishWithout => crate::e2e::app::finish_keys_without(),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Err(words) = res {
                    this.toast(words.trim_start_matches("devices_changed:").to_string(), crate::ui::toast::Kind::Error, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The removal's dialog: its question, what else the list leaves out, «It was lost» for a listed device, and why it
    /// failed.
    pub(crate) fn device_removal_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.settings.as_ref().map(|s| &s.devices)?;
        let device = f.removing.clone()?;
        let th = theme(cx).clone();
        let busy = f.busy;
        let mut body: Vec<AnyElement> = vec![ui::sheet::sheet_text(t("e2e_device_remove_text"), cx).into_any_element()];
        for note in removal_notes(&device, &f.drops, f.devices.as_deref()) {
            body.push(div().font_family(crate::theme::faces::CONTENT).text_size(px(13.5)).line_height(relative(1.4)).text_color(th.c.ink2).child(note).into_any_element());
        }
        if flag(&device, "listed") {
            let lost = f.lost;
            body.push(
                div()
                    .id("device-lost")
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .text_size(px(13.5))
                    .line_height(relative(1.45))
                    .text_color(th.c.ink)
                    .when(!busy, |d| {
                        d.cursor_pointer().on_click(cx.listener(|this, _, _, cx| {
                            if let Some(f) = this.devices_form() {
                                f.lost = !f.lost;
                            }
                            cx.notify();
                        }))
                    })
                    .child(div().mt(px(2.)).child(ui::checkbox("device-lost-box", lost, cx).skip(busy).on_click(ui::keyed_click(cx.listener(|this, _, _, cx| {
                        if let Some(f) = this.devices_form() {
                            f.lost = !f.lost;
                        }
                        cx.notify();
                    })))))
                    .child(div().min_w_0().flex_1().child(t("e2e_device_lost")).child(div().text_color(th.c.ink2).child(t("e2e_device_lost_note"))))
                    .into_any_element(),
            );
        }
        if let Some(failure) = &f.failure {
            body.push(div().text_size(px(13.)).text_color(th.c.danger).child(failure.clone()).into_any_element());
        }
        let cancel = ui::button("device-remove-cancel", t("e2e_cancel"), Variant::Quiet, Size::Md, busy, cx).when(!busy, |b| {
            b.on_click(cx.listener(|this, _, _, cx| {
                if let Some(f) = this.devices_form() {
                    f.removing = None;
                }
                cx.notify();
            }))
        });
        let go = ui::button("device-remove-go", t("e2e_device_remove"), Variant::Danger, Size::Md, busy, cx).when(!busy, |b| b.on_click(cx.listener(|this, _, _, cx| this.remove_asked(cx))));
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::dialog(
                ui::sheet::SheetParts {
                    title: tv("e2e_device_remove_title", &[("name", s(&device, "name").into())]).into(),
                    description: None,
                    body,
                    foot: vec![div().flex_1().into_any_element(), cancel.into_any_element(), go.into_any_element()],
                    width: 440.,
                    lead: None,
                    close_outside: !busy,
                },
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if let Some(f) = this.devices_form().filter(|f| !f.busy) {
                            f.removing = None;
                        }
                        cx.notify();
                    });
                },
                window,
                cx,
            )
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_that_cant_finish_says_why() {
        assert_eq!(stuck_text(&serde_json::json!({ "relisted": true })), t("e2e_rotation_relisted"));
        assert_eq!(stuck_text(&serde_json::json!({ "stuck": true })), t("e2e_rotation_stuck"));
        assert!(stuck_text(&serde_json::json!({ "gone": ["0123456789"] })).contains("01234567"));
    }
}

/// What Settings says of the encrypted backup (backupLine): how far a new device's restore went, a pause and why, that
/// it's up to date, or else that it's backing up.
pub fn backup_line(backup: &crate::e2e::engine::backup::BackupShown) -> String {
    use crate::e2e::engine::backup::BackupShown;
    match backup {
        BackupShown::Restoring { done, total } => crate::i18n::tv("e2e_backup_restoring", &[("done", crate::i18n::format_number(*done).into()), ("total", crate::i18n::format_number(*total).into())]),
        BackupShown::PausedFull => t("e2e_backup_paused"),
        BackupShown::PausedTooLarge => t("e2e_backup_too_large"),
        BackupShown::UpToDate => t("e2e_backup_up_to_date"),
        BackupShown::Uploading => t("e2e_backup_uploading"),
    }
}
