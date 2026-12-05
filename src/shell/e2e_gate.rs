//! EncryptionGate.svelte, RecoveryKeySheet.svelte and UpdateNotice.svelte: what the app says of its encrypted
//! conversations by the engine's state. Nothing while it starts or once it's ready (but a server key that changed); a
//! first device's recovery key, once made, is a dialog only "I saved it" and its upload close (decision 23); every
//! other state is a bar at the bottom centre with what the person can do, which its × hides until the state changes.
//! What deletes the device's data asks first.
use gpui::{AnyElement, AppContext, ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative};

use super::AppView;
use crate::e2e::engine::EngineState;
use crate::i18n::{t, tv};
use crate::ui::text_input::{InputEvent, TextInput};
use crate::theme::{faces, theme};
use crate::ui::{self, Size, Variant};

/// What the gate keeps between frames.
#[derive(Default)]
pub struct GateState {
    /// The state whose bar the person's × hid.
    hidden_for: Option<String>,
    busy: bool,
    /// The key's sheet: its "I saved it", its failure, its Copied.
    saved: bool,
    failed: bool,
    copied: bool,
    /// The new device's setup sheet, its recovery key's field, what a recovery said, and whether one runs.
    setup_open: bool,
    key_input: Option<gpui::Entity<TextInput>>,
    problem: Option<&'static str>,
    recovering: bool,
    /// The approval's attempt on screen (its QR or its fingerprint): a new one is mounted anew, its field empty.
    attempt_key: String,
    code_input: Option<gpui::Entity<TextInput>>,
    code_busy: bool,
    code_problem: Option<&'static str>,
    /// The approving device's question: whether a step runs, and whether the last one failed.
    approval_busy: bool,
    approval_failed: bool,
}

/// codeProblem (ApprovalNew): what an approval's step that failed says, by what failed.
fn code_problem(code: &str) -> &'static str {
    match code {
        "rule_violation:code_mismatch" => "e2e_code_mismatch",
        "not_found:approver" => "e2e_no_approver",
        "list_changed" => "e2e_setup_again",
        c if c.starts_with("not_found") => "e2e_approval_over",
        _ => "e2e_setup_failed",
    }
}

/// QrCode: the code of `text` (the core's `qr`, which Android scans), its dark modules black behind white rows of
/// the light ones and the four modules of quiet zone, so it reads as dark on light in either theme.
pub(crate) fn qr_svg(text: &str) -> Option<String> {
    const QUIET: usize = 4;
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M).ok()?;
    let size = code.width();
    let colors = code.to_colors();
    let side = size + 2 * QUIET;
    let light = |x: usize, y: usize| {
        if x < QUIET || y < QUIET || x >= QUIET + size || y >= QUIET + size {
            return true;
        }
        colors[(y - QUIET) * size + (x - QUIET)] == qrcode::Color::Light
    };
    let mut path = String::new();
    for y in 0..side {
        let mut x = 0;
        while x < side {
            if !light(x, y) {
                x += 1;
                continue;
            }
            let mut run = 1;
            while x + run < side && light(x + run, y) {
                run += 1;
            }
            path.push_str(&format!("M{x} {y}h{run}v1h-{run}z"));
            x += run;
        }
    }
    Some(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {side} {side}" shape-rendering="crispEdges"><rect width="{side}" height="{side}" fill="#000"/><path fill="#fff" d="{path}"/></svg>"##))
}

/// recoveryProblem: what a recovery that failed says, by what failed; nothing for the person's no.
fn recovery_problem(code: &str) -> Option<&'static str> {
    Some(match code {
        "refused" => return None,
        "bad_command:recovery_key" => "e2e_recovery_key_mistyped",
        "decrypt_failed" => "e2e_recovery_key_wrong",
        "list_changed" => "e2e_setup_again",
        _ => "e2e_setup_failed",
    })
}

/// The app's database key is in a keyring a person can lock (lockableKeyring): the desktop app's on Linux and macOS.
fn lockable_keyring() -> bool {
    cfg!(any(target_os = "linux", target_os = "macos"))
}

/// A sheet the gate draws over the app, a dialog where the rest is its bar: a recovery key to save (a first device's, a
/// change of keys', starting over's), a new device's request to be approved, or this new device's setup.
#[derive(Debug, PartialEq)]
enum GateSheet {
    RecoveryKey(String),
    Approval(serde_json::Value),
    Setup,
}

/// Whether the device may begin a way of its setup: a new one, with none begun or with its QR or its code.
fn may_begin(state: &EngineState) -> bool {
    match state {
        EngineState::NewDevice { setup: None } => true,
        EngineState::NewDevice { setup: Some(s) } => matches!(s.get("way").and_then(|w| w.as_str()), Some("qr") | Some("code")),
        _ => false,
    }
}

/// The sheet the gate draws for the engine's state, if any, with the setup's open or not: what the gate shows and what
/// the shell's keys wait for are this one choice.
fn gate_sheet(state: &EngineState, setup_open: bool) -> Option<GateSheet> {
    if let EngineState::FirstDevice { recovery_key: Some(key), .. } = state {
        return Some(GateSheet::RecoveryKey(key.clone()));
    }
    // A change of keys' new recovery key, which the person saves before anything goes up.
    if let EngineState::Ready { rotation: Some(rotation), .. } = state {
        if let Some(key) = rotation.get("recoveryKey").and_then(|k| k.as_str()) {
            return Some(GateSheet::RecoveryKey(key.to_string()));
        }
    }
    // Starting over's recovery key, as a first device's.
    if let EngineState::NewDevice { setup: Some(setup) } = state {
        if let (Some("reset"), Some(key)) = (setup.get("way").and_then(|w| w.as_str()), setup.get("recoveryKey").and_then(|k| k.as_str())) {
            return Some(GateSheet::RecoveryKey(key.to_string()));
        }
    }
    // A new device's request to be approved, until its transfer went.
    if let EngineState::Ready { approval: Some(approval), .. } = state {
        if approval.get("step").and_then(|s| s.as_str()) != Some("confirmed") {
            return Some(GateSheet::Approval(approval.clone()));
        }
    }
    // The setup's sheet, while the device is a new one that may begin a way.
    (setup_open && may_begin(state)).then_some(GateSheet::Setup)
}

#[derive(Clone, Copy)]
enum Run {
    /// New keys, asked first naming what the new list drops (askForNewKeys).
    NewKeys,
    /// Finish of a change of keys that waits.
    FinishKeys,
    FinishWithout,
    MakeIdentity,
    StartOver,
    TryAgain,
    OpenSetup,
    FinishSetup,
}

impl AppView {
    fn gate_run(&mut self, run: Run, cx: &mut Context<Self>) {
        match run {
            Run::NewKeys => self.ask_to_change_keys(cx),
            Run::FinishKeys => self.run_device_act(crate::settings::devices::DeviceAct::Finish, cx),
            Run::FinishWithout => self.run_device_act(crate::settings::devices::DeviceAct::FinishWithout, cx),
            Run::StartOver => {
                // Starting over deletes the database: the person says yes to that first.
                let go: crate::chat::actions::ConfirmRun = std::sync::Arc::new(|| smol::block_on(crate::e2e::app::start_over().recv()).unwrap_or(Ok(())).map(|_| None));
                let label = match crate::e2e::app::state() {
                    EngineState::Failed { lost_key: true, .. } => t("e2e_delete_device"),
                    _ => t("e2e_set_up_again"),
                };
                self.confirm_action(t("e2e_start_over_confirm"), label.clone(), label, go, cx);
            }
            Run::OpenSetup => {
                // The person's Set up opens it, and its attempt begins (its QR).
                self.gate.setup_open = true;
                self.gate.problem = None;
                self.gate.code_problem = None;
                cx.notify();
                self.begin_attempt(cx);
            }
            Run::MakeIdentity | Run::TryAgain | Run::FinishSetup => {
                if self.gate.busy {
                    return;
                }
                self.gate.busy = true;
                cx.notify();
                let rx = match run {
                    Run::MakeIdentity => crate::e2e::app::make_identity(),
                    Run::FinishSetup => crate::e2e::app::finish_setup(),
                    _ => crate::e2e::app::try_again(),
                };
                cx.spawn(async move |this, cx| {
                    let _ = rx.recv().await;
                    let _ = this.update(cx, |this, cx| {
                        this.gate.busy = false;
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    /// The bar for a state: its text, and its button's label and act.
    fn gate_bar(&self, state: &EngineState, server_key_changed: bool, backup: &crate::e2e::engine::backup::BackupShown) -> Option<(String, Option<(String, Run)>)> {
        Some(match state {
            EngineState::Ready { rotation: None, keys_again, .. } => {
                // After a change of keys that went on without devices, one of them may hold the keys still (e2e#49).
                if *keys_again {
                    return Some((t("e2e_keys_again"), Some((t("e2e_change_keys"), Run::NewKeys))));
                }
                // A new device's restore, as the person waits for their messages (Task 32).
                if let crate::e2e::engine::backup::BackupShown::Restoring { done, total } = backup {
                    let words = crate::i18n::tv("e2e_backup_restoring", &[("done", crate::i18n::format_number(*done).into()), ("total", crate::i18n::format_number(*total).into())]);
                    return Some((words, None));
                }
                if !server_key_changed {
                    return None;
                }
                (t("e2e_server_key_changed"), None)
            }
            EngineState::Ready { rotation: Some(rotation), .. } => {
                if rotation.get("recoveryKey").is_some_and(|k| !k.is_null()) {
                    return None;
                }
                if rotation.get("stuck").is_none() {
                    return Some((t("e2e_rotation_finish"), Some((t("e2e_finish"), Run::FinishKeys))));
                }
                // A change that can't finish says why, and what to do: going on without the devices gone.
                let gone = rotation.get("gone").and_then(|g| g.as_array()).is_some_and(|g| !g.is_empty()) && rotation.get("relisted").is_none();
                (crate::settings::devices::stuck_text(rotation), gone.then(|| (t("e2e_finish_without"), Run::FinishWithout)))
            }
            EngineState::FirstDevice { finishing: true, .. } => (t("e2e_first_device_finish"), Some((t("e2e_finish"), Run::MakeIdentity))),
            EngineState::FirstDevice { .. } => (t("e2e_first_device"), Some((t("e2e_set_up"), Run::MakeIdentity))),
            EngineState::NewDevice { setup } => {
                let way = setup.as_ref().and_then(|s| s.get("way")).and_then(|w| w.as_str());
                match way {
                    Some("finishing") => {
                        let devices: Vec<String> = setup.as_ref().and_then(|s| s.get("leavingOut")).and_then(|l| l.as_array()).map(|a| a.iter().filter_map(|d| d.as_str().map(str::to_string)).collect()).unwrap_or_default();
                        let text = if devices.is_empty() { t("e2e_new_device_finish") } else { tv("e2e_first_list_leaves_out", &[("devices", crate::i18n::format_conjunction(&devices).into())]) };
                        (text, Some((t("e2e_finish"), Run::FinishSetup)))
                    }
                    Some("reset") => (t("e2e_reset_finish"), Some((t("e2e_finish"), Run::FinishSetup))),
                    // An attempt whose sheet was closed shows the bar again.
                    // Its sheet open, the bar that opens it would only lie over it.
                    _ if self.gate.setup_open => return None,
                    _ => (t("e2e_new_device"), Some((t("e2e_set_up"), Run::OpenSetup))),
                }
            }
            EngineState::Removed => (t("e2e_removed_device"), Some((t("e2e_set_up_again"), Run::StartOver))),
            EngineState::Locked => (t("e2e_locked"), None),
            EngineState::Unsupported => (t("e2e_no_e2e_here"), None),
            EngineState::Failed { lost_key: true, .. } => (t("e2e_lost_key"), Some((t("e2e_delete_device"), Run::StartOver))),
            EngineState::Failed { refused: true, .. } => (t("e2e_open_refused"), Some((t("e2e_try_again"), Run::TryAgain))),
            EngineState::Failed { storage: true, .. } if lockable_keyring() => (t("e2e_keyring_failed"), Some((t("e2e_try_again"), Run::TryAgain))),
            EngineState::Failed { .. } => (t("e2e_failed"), None),
            EngineState::Starting | EngineState::Update { .. } => return None,
        })
    }

    /// Whether the gate draws a sheet over the app, which the shell's keys wait for as for any dialog.
    pub(crate) fn gate_sheet_open(&self) -> bool {
        gate_sheet(&crate::e2e::app::state(), self.gate.setup_open).is_some()
    }

    /// The gate: a sheet (a recovery key's, an approval's, the setup's), or the bar.
    pub(crate) fn e2e_gate_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shown = crate::e2e::app::shown();
        let state = shown.state.clone();
        let sheet = gate_sheet(&state, self.gate.setup_open);
        // Past a recovery key's sheet, the setup's closes once the device can't begin a way.
        if !matches!(sheet, Some(GateSheet::RecoveryKey(_))) && !may_begin(&state) {
            self.gate.setup_open = false;
        }
        match sheet {
            Some(GateSheet::RecoveryKey(key)) => return Some(self.recovery_key_view(key, window, cx)),
            Some(GateSheet::Approval(approval)) => return Some(self.approval_view(approval, window, cx)),
            Some(GateSheet::Setup) => return Some(self.setup_view(window, cx)),
            None => {}
        }
        // A new state shows its bar again; a restore's is a bar of its own, whose dismissal leaves a later one shown.
        let restoring = matches!(state, EngineState::Ready { rotation: None, keys_again: false, .. }) && matches!(shown.backup, crate::e2e::engine::backup::BackupShown::Restoring { .. });
        let key = if restoring { "restoring".to_string() } else { state.name().to_string() };
        if self.gate.hidden_for.as_deref().is_some_and(|h| h != key) {
            self.gate.hidden_for = None;
        }
        if self.gate.hidden_for.as_deref() == Some(key.as_str()) {
            return None;
        }
        let th = theme(cx).clone();
        let busy = self.gate.busy;
        let (text, button): (AnyElement, Option<(String, Run)>) = match &state {
            // UpdateNotice: where the platform has no end-to-end encryption yet, that; else update Duvet.
            EngineState::Update { minimum: None } => (div().child(t("e2e_no_e2e_here")).into_any_element(), None),
            EngineState::Update { minimum: Some(_) } => (
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(t("e2e_update")))
                    .child(ui::button("e2e-download", "duvet.chat/download", Variant::Secondary, Size::Sm, false, cx).on_click(|_, _, cx| cx.open_url(&format!("https://{}/download", crate::common::DUVET_DOMAIN))))
                    .into_any_element(),
                None,
            ),
            other => {
                let (text, button) = self.gate_bar(other, shown.server_key_changed, &shown.backup)?;
                (div().child(text).into_any_element(), button)
            }
        };
        let vp = window.viewport_size();
        let hide_key = key.clone();
        Some(
            div()
                .absolute()
                .left_0()
                .bottom(px(64.))
                .w(vp.width)
                .flex()
                .justify_center()
                // toast-in, and its `out:fly` 14 px down (#400).
                .child(crate::motion::surface(
                    crate::motion::Surface::Toast,
                    "e2e-gate-shown",
                    div()
                        .id("e2e-gate")
                        .occlude()
                        .relative()
                        .w(px((f32::from(vp.width) - 32.).min(480.)))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        // FLOATING_CARD (#808): its edge is a border inside the box, its padding 1 px less, so what's
                        // inside stays (#800).
                        .py(px(7.))
                        .pr(px(7.))
                        .pl(px(13.))
                        .rounded(px(18.))
                        .bg(th.c.card)
                        .shadow(th.shadow.float.clone())
                        .border_1()
                        .border_color(th.c.line)
                        .text_size(px(13.))
                        .line_height(relative(1.35))
                        .text_color(th.c.ink)
                        .child(div().relative().min_w_0().flex_1().child(text))
                        .when_some(button, |d, (label, run)| d.child(ui::button("e2e-gate-act", label, Variant::Primary, Size::Sm, busy, cx).on_click(cx.listener(move |this, _, _, cx| this.gate_run(run, cx)))))
                        .child(ui::icon_button("e2e-gate-hide", "x", Size::Sm, false, false, cx.listener(move |this, _, _, cx| {
                            this.gate.hidden_for = Some(hide_key.clone());
                            cx.notify();
                        }), cx).tooltip(ui::tooltip::tip(t("e2e_dismiss"), None))),
                ))
                .into_any_element(),
        )
    }

    /// RecoveryKeySheet: the first device's recovery key, its 48 characters in 12 groups of 4, which the person copies or
    /// downloads, then says they saved; nothing goes on before. Its upload's failure keeps it here, and Later then closes
    /// it, its upload waiting for Finish.
    fn recovery_key_view(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let groups: Vec<String> = key.chars().collect::<Vec<_>>().chunks(4).map(|c| c.iter().collect()).collect();
        let spaced = groups.join(" ");
        let g = &self.gate;
        let (saved, failed, busy, copied) = (g.saved, g.failed, g.busy, g.copied);
        let grid = div()
            .grid()
            .grid_cols(4)
            .gap_x(px(8.))
            .gap_y(px(6.))
            .p(px(12.))
            .rounded(px(12.))
            .bg(th.c.sunk)
            .font_family(faces::MONO)
            .text_size(px(15.))
            .text_color(th.c.ink)
            .children(groups.iter().map(|g| div().flex().justify_center().child(g.clone())));
        let copy_text = spaced.clone();
        let copy = ui::button("e2e-key-copy", if copied { t("e2e_recovery_copied") } else { t("e2e_recovery_copy") }, Variant::Secondary, Size::Sm, false, cx).on_click(cx.listener(move |this, _, _, cx| {
            // As a secret: taken off the clipboard a minute later, if it still holds it.
            cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
            this.gate.copied = true;
            cx.notify();
            let text = copy_text.clone();
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                let _ = this.update(cx, |this, cx| {
                    this.gate.copied = false;
                    cx.notify();
                });
                cx.background_executor().timer(std::time::Duration::from_secs(58)).await;
                let _ = cx.update(|cx| {
                    if cx.read_from_clipboard().and_then(|c| c.text()).as_deref() == Some(text.as_str()) {
                        cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
                    }
                });
            })
            .detach();
        }));
        let file_text = format!("{}\n\n{spaced}\n", t("e2e_recovery_file"));
        let download = ui::button("e2e-key-download", t("e2e_recovery_download"), Variant::Secondary, Size::Sm, false, cx).on_click(move |_, _, cx| {
            // A text file of its own, made here, in the Downloads folder: the key goes nowhere else.
            let dir = dirs::download_dir().unwrap_or_else(std::env::temp_dir);
            let path = dir.join("duvet-recovery-key.txt");
            match std::fs::write(&path, &file_text) {
                Ok(()) => cx.reveal_path(&path),
                Err(e) => log::error!("[e2e] The recovery key wasn't saved: {e}"),
            }
        });
        let check = div()
            .id("e2e-key-saved")
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .text_size(px(13.5))
            .text_color(th.c.ink)
            .child(ui::checkbox("e2e-key-saved-box", saved, cx).on_click(ui::keyed_click(cx.listener(|this, _, _, cx| {
                this.gate.saved = !this.gate.saved;
                cx.notify();
            }))))
            .child(t("e2e_recovery_saved"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.gate.saved = !this.gate.saved;
                cx.notify();
            }));
        let mut body = vec![grid.into_any_element(), div().flex().gap(px(8.)).child(copy).child(download).into_any_element(), check.into_any_element()];
        if failed {
            body.push(div().text_size(px(13.)).text_color(th.c.danger).child(t("e2e_recovery_failed")).into_any_element());
        }
        let mut foot = vec![div().flex_1().into_any_element()];
        if failed {
            foot.push(
                ui::button("e2e-key-later", t("e2e_recovery_later"), Variant::Secondary, Size::Md, busy, cx)
                    .on_click(cx.listener(|_, _, _, cx| {
                        let rx = crate::e2e::app::upload_later();
                        cx.spawn(async move |this, cx| {
                            let _ = rx.recv().await;
                            let _ = this.update(cx, |this, cx| {
                                this.gate = GateState::default();
                                cx.notify();
                            });
                        })
                        .detach();
                    }))
                    .into_any_element(),
            );
        }
        foot.push(
            ui::button("e2e-key-continue", t("e2e_recovery_continue"), Variant::Primary, Size::Md, !saved || busy, cx)
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.gate.saved || this.gate.busy {
                        return;
                    }
                    this.gate.busy = true;
                    this.gate.failed = false;
                    cx.notify();
                    let rx = crate::e2e::app::key_saved();
                    cx.spawn(async move |this, cx| {
                        let done = rx.recv().await.unwrap_or(Err(String::new()));
                        let _ = this.update(cx, |this, cx| {
                            this.gate.busy = false;
                            this.gate.failed = done.is_err();
                            if done.is_ok() {
                                this.gate.saved = false;
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }))
                .into_any_element(),
        );
        ui::sheet::dialog(
            ui::sheet::SheetParts { title: SharedString::from(t("e2e_recovery_title")), description: Some(if crate::e2e::app::state().name() == "ready" { t("e2e_rotation_why") } else { t("e2e_recovery_why") }.into()), body, foot, width: 440., lead: None, close_outside: false },
            |_, _| {},
            window,
            cx,
        )
        .into_any_element()
    }

    /// DeviceSetupCard in its sheet: the recovery key, or, with neither it nor another device, starting over, which says
    /// what's lost and asks before anything runs. Another device's approval comes with its own flow.
    fn setup_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let input = match &self.gate.key_input {
            Some(i) => i.clone(),
            None => {
                let i = cx.new(|cx| TextInput::new(cx, ""));
                cx.subscribe(&i, |_, _, _: &InputEvent, cx| cx.notify()).detach();
                self.gate.key_input = Some(i.clone());
                i
            }
        };
        let value = input.read(cx).text().to_string();
        let recovering = self.gate.recovering;
        let problem = self.gate.problem;
        let heading = |text: String| div().font_family(faces::SERIF_SM).text_size(px(15.)).text_color(th.c.ink).child(text);
        let use_key = ui::button("e2e-key-use", t("e2e_recovery_key_use"), Variant::Primary, Size::Sm, recovering || value.trim().is_empty(), cx).on_click(cx.listener(|this, _, _, cx| {
            let Some(input) = this.gate.key_input.clone() else { return };
            let key = input.read(cx).text().to_string();
            if this.gate.recovering || key.trim().is_empty() {
                return;
            }
            this.gate.recovering = true;
            this.gate.problem = None;
            cx.notify();
            let rx = crate::e2e::app::recover(key);
            cx.spawn(async move |this, cx| {
                let done = rx.recv().await.unwrap_or(Err("failed".into()));
                let _ = this.update(cx, |this, cx| {
                    this.gate.recovering = false;
                    match done {
                        Ok(()) => {
                            this.gate.setup_open = false;
                            this.gate.key_input = None;
                        }
                        Err(code) => this.gate.problem = recovery_problem(&code),
                    }
                    cx.notify();
                });
            })
            .detach();
        }));
        let invalid = matches!(problem, Some("e2e_recovery_key_mistyped") | Some("e2e_recovery_key_wrong"));
        let key_section = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(heading(t("e2e_setup_key_heading")))
            .child(div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(t("e2e_recovery_key")))
            .child(ui::field(&input, false, invalid, None, window, cx).font_family(faces::MONO))
            .when_some(problem, |d, p| d.child(div().text_size(px(13.)).text_color(th.c.danger).child(t(p))))
            .child(div().flex().justify_end().child(use_key));
        let start_over = ui::button("e2e-start-over", t("e2e_start_over"), Variant::Danger, Size::Sm, false, cx).on_click(cx.listener(|this, _, _, cx| {
            let go: crate::chat::actions::ConfirmRun = std::sync::Arc::new(|| smol::block_on(crate::e2e::app::reset_identity().recv()).unwrap_or(Ok(())).map(|_| None));
            this.gate.setup_open = false;
            this.confirm_action(t("e2e_start_over_warning"), t("e2e_start_over"), t("e2e_start_over"), go, cx);
        }));
        let over_section = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(heading(t("e2e_setup_start_over_heading")))
            .child(div().text_size(px(13.)).line_height(relative(1.45)).text_color(th.c.ink2).child(t("e2e_start_over_line")))
            .child(div().flex().child(start_over));
        let approve_section = div().flex().flex_col().gap(px(8.)).child(heading(t("e2e_setup_approve_heading"))).child(self.attempt_view(window, cx));
        let view = cx.entity().downgrade();
        ui::sheet::sheet(
            ui::sheet::SheetParts { title: SharedString::from(t("e2e_setup_title")), description: None, body: vec![key_section.into_any_element(), approve_section.into_any_element(), over_section.into_any_element()], foot: vec![], width: 440., lead: None, close_outside: true },
            move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    // Closed, the attempt shows no more, and no new QR is made.
                    this.gate.setup_open = false;
                    cx.notify();
                    let rx = crate::e2e::app::end_approval();
                    cx.spawn(async move |_, _| {
                        if let Ok(Err(e)) = rx.recv().await {
                            log::error!("[e2e] The attempt didn't end: {e}");
                        }
                    })
                    .detach();
                });
            },
            window,
            cx,
        )
        .into_any_element()
    }

    /// An attempt begins (its QR), where there's none: as the sheet opens, or the person's "Approve from another device".
    fn begin_attempt(&mut self, cx: &mut Context<Self>) {
        let rx = crate::e2e::app::begin_approval();
        cx.spawn(async move |this, cx| {
            let done = rx.recv().await.unwrap_or(Err("failed".into()));
            let _ = this.update(cx, |this, cx| {
                if let Err(code) = done {
                    this.gate.code_problem = Some(code_problem(&code));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// An approval step of the new device's, its outcome said under it.
    fn attempt_step(&mut self, rx: smol::channel::Receiver<Result<(), String>>, cx: &mut Context<Self>) {
        self.gate.code_busy = true;
        self.gate.code_problem = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let done = rx.recv().await.unwrap_or(Err("failed".into()));
            let _ = this.update(cx, |this, cx| {
                this.gate.code_busy = false;
                if let Err(code) = done {
                    this.gate.code_problem = Some(code_problem(&code));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// ApprovalNew: the attempt's QR, which a phone scans, or, with «Use a code instead», the fingerprint of what it
    /// asks, which the approving device shows too, then, once that device offered, an empty field for the six digits
    /// it shows. With no attempt, a button begins one.
    fn attempt_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let setup = match crate::e2e::app::state() {
            EngineState::NewDevice { setup: Some(s) } if matches!(s.get("way").and_then(|w| w.as_str()), Some("qr") | Some("code")) => Some(s),
            _ => None,
        };
        let Some(setup) = setup else {
            return div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(div().flex().child(ui::button("e2e-approve-begin", t("e2e_setup_approve_begin"), Variant::Secondary, Size::Sm, false, cx).on_click(cx.listener(|this, _, _, cx| this.begin_attempt(cx)))))
                .when_some(self.gate.code_problem, |d, p| d.child(div().text_size(px(13.)).text_color(th.c.danger).child(t(p))))
                .into_any_element();
        };
        let s = |k: &str| setup.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_string();
        let b = |k: &str| setup.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
        // Each attempt mounted anew: its field empty, what the one before said gone.
        let key = if s("way") == "code" { s("fingerprint") } else { s("qr") };
        if self.gate.attempt_key != key {
            self.gate.attempt_key = key;
            self.gate.code_input = None;
            self.gate.code_problem = None;
        }
        let busy = self.gate.code_busy;
        let mut col = div().flex().flex_col().items_center().gap(px(12.));
        if s("way") == "qr" {
            let qr = qr_svg(&s("qr")).map(|svg| div().size(px(192.)).flex_none().rounded(px(8.)).overflow_hidden().child(crate::ui::svg_image::svg_image(&svg).size(px(192.))));
            col = col
                .when_some(qr, |d, q| d.child(q))
                .child(div().text_size(px(13.)).text_color(th.c.ink2).text_center().child(t("e2e_setup_qr_line")))
                .child(ui::button("e2e-use-code", t("e2e_use_code"), Variant::Secondary, Size::Sm, busy, cx).on_click(cx.listener(|this, _, _, cx| {
                    if !this.gate.code_busy {
                        this.attempt_step(crate::e2e::app::use_code(), cx);
                    }
                })));
        } else {
            // Its fingerprints show here, in the app's own window: no page or script draws in it (the source's
            // browser wording, as only the Electrobun app had a box of Bun's besides its page).
            col = col
                .child(div().font_family(faces::MONO).text_size(px(15.)).text_color(th.c.ink).child(tv("e2e_code_fingerprint", &[("fingerprint", s("fingerprint").into())])))
                .child(div().text_size(px(13.)).text_color(th.c.ink2).text_center().child(t("e2e_code_fingerprint_line")));
            if b("accepted") {
                col = col.child(div().text_size(px(13.5)).text_color(th.c.ink).text_center().child(t("e2e_code_accepted")));
            } else if b("offered") {
                let input = match &self.gate.code_input {
                    Some(i) => i.clone(),
                    None => {
                        let i = cx.new(|cx| TextInput::new(cx, ""));
                        cx.subscribe(&i, |_, _, _: &InputEvent, cx| cx.notify()).detach();
                        self.gate.code_input = Some(i.clone());
                        i
                    }
                };
                let code = input.read(cx).text().to_string();
                let six = code.len() == 6 && code.bytes().all(|c| c.is_ascii_digit());
                let accept = ui::button("e2e-code-accept", t("e2e_code_accept"), Variant::Primary, Size::Sm, busy || !six, cx).on_click(cx.listener(|this, _, _, cx| {
                    let Some(input) = this.gate.code_input.clone() else { return };
                    let code = input.read(cx).text().to_string();
                    if this.gate.code_busy || !(code.len() == 6 && code.bytes().all(|c| c.is_ascii_digit())) {
                        return;
                    }
                    this.attempt_step(crate::e2e::app::accept_code(code), cx);
                }));
                let mismatch = self.gate.code_problem == Some("e2e_code_mismatch");
                col = col.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(t("e2e_code_label")))
                        .child(ui::field(&input, busy, mismatch, None, window, cx).font_family(faces::MONO).text_size(px(18.)))
                        .child(div().text_size(px(12.5)).text_color(th.c.ink2).child(t("e2e_approval_code_hint")))
                        .child(div().flex().justify_end().child(accept)),
                );
            } else {
                col = col.child(div().text_size(px(13.)).text_color(th.c.ink2).text_center().child(t("e2e_code_waiting")));
            }
        }
        col.when_some(self.gate.code_problem, |d, p| d.child(div().text_size(px(13.)).text_color(th.c.danger).text_center().child(t(p)))).into_any_element()
    }

    /// An approving device's step, its failure said in the dialog; the person's no isn't one.
    fn approval_step(&mut self, rx: smol::channel::Receiver<Result<(), String>>, cx: &mut Context<Self>) {
        if self.gate.approval_busy {
            return;
        }
        self.gate.approval_busy = true;
        self.gate.approval_failed = false;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let done = rx.recv().await.unwrap_or(Err("failed".into()));
            let _ = this.update(cx, |this, cx| {
                this.gate.approval_busy = false;
                if let Err(code) = done {
                    if code != "refused" {
                        log::error!("[e2e] The approval's step failed: {code}");
                        this.gate.approval_failed = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// ApprovalPrompt in its dialog: what a device of the person's says of a new one that asks to be approved: the
    /// fingerprint its screen shows, with a yes and a no before anything is offered; then the code to type into it, and
    /// when to confirm. Its name is the device's own word, on a line of its own, never in the title.
    fn approval_view(&mut self, approval: serde_json::Value, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let s = |k: &str| approval.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_string();
        let step = s("step");
        let device = s("device");
        let question = s("question");
        let busy = self.gate.approval_busy;
        let line = |text: String, color: gpui::Hsla, size: f32| div().text_size(px(size)).line_height(relative(1.4)).text_color(color).child(text);
        let mut body: Vec<AnyElement> = Vec::new();
        if step == "asked" {
            body.push(line(t("e2e_approval_asks"), th.c.ink, 13.5).font_family(faces::CONTENT).into_any_element());
            if approval.get("unfinished").and_then(|v| v.as_bool()) == Some(true) {
                body.push(line(t("e2e_approval_unfinished"), th.c.ink2, 13.).into_any_element());
            }
        }
        if step == "ended" {
            let said = if s("ended") == "listed" { t("e2e_approval_listed") } else { t("e2e_approval_over_here") };
            body.push(line(said, th.c.ink, 13.5).into_any_element());
        } else {
            body.push(div().font_family(faces::MONO).text_size(px(15.)).text_color(th.c.ink).child(tv("e2e_code_fingerprint", &[("fingerprint", s("fingerprint").into())])).into_any_element());
            body.push(line(t("e2e_approval_fingerprint_line"), th.c.ink2, 12.5).into_any_element());
            if !s("name").is_empty() {
                body.push(line(tv("e2e_approval_name", &[("name", s("name").into())]), th.c.ink2, 12.5).into_any_element());
            }
        }
        if step == "offered" {
            body.push(line(t("e2e_approval_waiting"), th.c.ink2, 13.).into_any_element());
        } else if step == "code" {
            body.push(line(t("e2e_approval_code"), th.c.ink2, 13.).into_any_element());
            body.push(div().flex().justify_center().font_family(faces::MONO).text_size(px(28.)).text_color(th.c.ink).child(s("code")).into_any_element());
            body.push(line(t("e2e_approval_confirm_after"), th.c.ink, 13.).font_weight(FontWeight::MEDIUM).into_any_element());
        }
        if self.gate.approval_failed {
            body.push(line(t("e2e_approval_failed"), th.c.danger, 13.).into_any_element());
        }
        let mut foot: Vec<AnyElement> = vec![div().flex_1().into_any_element()];
        let decline = {
            let device = device.clone();
            move |this: &mut AppView, cx: &mut Context<AppView>| this.approval_step(crate::e2e::app::decline_device(device.clone()), cx)
        };
        match step.as_str() {
            "asked" => {
                let no = decline.clone();
                foot.push(ui::button("e2e-approval-no", t("e2e_approval_no"), Variant::Quiet, Size::Md, busy, cx).on_click(cx.listener(move |this, _, _, cx| no(this, cx))).into_any_element());
                let (d, q) = (device.clone(), question.clone());
                foot.push(ui::button("e2e-approval-yes", t("e2e_approval_yes"), Variant::Primary, Size::Md, busy, cx).on_click(cx.listener(move |this, _, _, cx| this.approval_step(crate::e2e::app::approve_device(d.clone(), q.clone()), cx))).into_any_element());
            }
            "ended" => {
                let close = decline.clone();
                foot.push(ui::button("e2e-approval-close", t("e2e_approval_close"), Variant::Primary, Size::Md, busy, cx).on_click(cx.listener(move |this, _, _, cx| close(this, cx))).into_any_element());
            }
            _ => {
                let cancel = decline.clone();
                foot.push(ui::button("e2e-approval-cancel", t("e2e_cancel"), Variant::Quiet, Size::Md, busy, cx).on_click(cx.listener(move |this, _, _, cx| cancel(this, cx))).into_any_element());
                if step == "code" {
                    let d = device.clone();
                    foot.push(ui::button("e2e-approval-confirm", t("e2e_approval_confirm"), Variant::Primary, Size::Md, busy, cx).on_click(cx.listener(move |this, _, _, cx| this.approval_step(crate::e2e::app::confirm_approval(d.clone()), cx))).into_any_element());
                }
            }
        }
        let title = if step == "asked" { t("e2e_approval_ask") } else { t("e2e_approval_title") };
        // Esc and a press outside answer nothing: only its buttons do.
        ui::sheet::alert(ui::sheet::SheetParts { title: SharedString::from(title), description: None, body, foot, width: 400., lead: None, close_outside: false }, window, cx).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // EncryptionGate's dialogs and sheet are dialogs as any other: what the gate shows over the app (a recovery key to
    // save, an approval, the setup) is one choice, which the shell's keys ask as they ask of any dialog, so ⌘N and ⌃⌘T
    // don't act over them.
    #[test]
    fn the_gates_sheets_are_one_choice_that_the_shell_keys_wait_for() {
        let key = |k: &str| Some(GateSheet::RecoveryKey(k.into()));
        let ready = |rotation: Option<serde_json::Value>, approval: Option<serde_json::Value>| EngineState::Ready { rotation, approval, keys_again: false };
        let new_device = |setup: Option<serde_json::Value>| EngineState::NewDevice { setup };
        assert_eq!(gate_sheet(&EngineState::FirstDevice { recovery_key: Some("K1".into()), finishing: false }, false), key("K1"));
        assert_eq!(gate_sheet(&EngineState::FirstDevice { recovery_key: None, finishing: true }, true), None);
        assert_eq!(gate_sheet(&ready(Some(json!({"recoveryKey": "K2"})), None), false), key("K2"));
        assert_eq!(gate_sheet(&ready(Some(json!({"recoveryKey": null})), None), false), None);
        assert_eq!(gate_sheet(&new_device(Some(json!({"way": "reset", "recoveryKey": "K3"}))), false), key("K3"));
        assert_eq!(gate_sheet(&new_device(Some(json!({"way": "reset"}))), true), None);
        let asked = json!({"step": "asked", "device": "d"});
        assert_eq!(gate_sheet(&ready(None, Some(asked.clone())), false), Some(GateSheet::Approval(asked)));
        assert_eq!(gate_sheet(&ready(None, Some(json!({"step": "confirmed"}))), false), None);
        // A change of keys' recovery key comes before an approval.
        assert_eq!(gate_sheet(&ready(Some(json!({"recoveryKey": "K4"})), Some(json!({"step": "asked"}))), false), key("K4"));
        // The setup's sheet, only while it's open and the device may begin a way.
        for setup in [None, Some(json!({"way": "qr"})), Some(json!({"way": "code"}))] {
            assert_eq!(gate_sheet(&new_device(setup.clone()), true), Some(GateSheet::Setup));
            assert_eq!(gate_sheet(&new_device(setup), false), None);
        }
        assert_eq!(gate_sheet(&new_device(Some(json!({"way": "finishing"}))), true), None);
        assert_eq!(gate_sheet(&EngineState::ready(), true), None);
        // The gate draws what it chooses, and the shell counts it among its dialogs.
        let src = |s: &str| s.replace("\r\n", "\n");
        let gate = src(include_str!("e2e_gate.rs"));
        let view = &gate[gate.find("pub(crate) fn e2e_gate_view(").unwrap()..];
        let view = &view[..view.find("\n    }\n").unwrap()];
        assert!(view.contains("let sheet = gate_sheet(&state, self.gate.setup_open);"));
        assert!(!view.contains("recoveryKey") && !view.contains("approval: Some(") && !view.contains("if self.gate.setup_open {"));
        let shell = src(include_str!("mod.rs"));
        assert!(shell.contains("        popovers || dialogs || self.gate_sheet_open()\n    }"));
        assert!(!shell.contains("E2E engine's own sheets"));
    }
}
