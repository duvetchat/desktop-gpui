//! EncryptionGate.svelte, RecoveryKeySheet.svelte and UpdateNotice.svelte: what the app says of its encrypted
//! conversations by the engine's state. Nothing while it starts or once it's ready (but a server key that changed); a
//! first device's recovery key, once made, is a dialog only "I saved it" and its upload close (decision 23); every
//! other state is a bar at the bottom centre with what the person can do, which its × hides until the state changes.
//! What deletes the device's data asks first.
use gpui::{AnyElement, ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative};

use super::AppView;
use crate::e2e::engine::EngineState;
use crate::i18n::t;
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
}

/// The app's database key is in a keyring a person can lock (lockableKeyring): the desktop app's on Linux and macOS.
fn lockable_keyring() -> bool {
    cfg!(any(target_os = "linux", target_os = "macos"))
}

#[derive(Clone, Copy)]
enum Run {
    MakeIdentity,
    StartOver,
    TryAgain,
}

impl AppView {
    fn gate_run(&mut self, run: Run, cx: &mut Context<Self>) {
        match run {
            Run::StartOver => {
                // Starting over deletes the database: the person says yes to that first.
                let go: crate::chat::actions::ConfirmRun = std::sync::Arc::new(|| smol::block_on(crate::e2e::app::start_over().recv()).unwrap_or(Ok(())).map(|_| None));
                let label = match crate::e2e::app::state() {
                    EngineState::Failed { lost_key: true, .. } => t("e2e_delete_device"),
                    _ => t("e2e_set_up_again"),
                };
                self.confirm_action(t("e2e_start_over_confirm"), label.clone(), label, go, cx);
            }
            Run::MakeIdentity | Run::TryAgain => {
                if self.gate.busy {
                    return;
                }
                self.gate.busy = true;
                cx.notify();
                let rx = if matches!(run, Run::MakeIdentity) { crate::e2e::app::make_identity() } else { crate::e2e::app::try_again() };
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
    fn gate_bar(&self, state: &EngineState, server_key_changed: bool) -> Option<(String, Option<(String, Run)>)> {
        Some(match state {
            EngineState::Ready { rotation: None, .. } => {
                if !server_key_changed {
                    return None;
                }
                (t("e2e_server_key_changed"), None)
            }
            EngineState::Ready { .. } => return None,
            EngineState::FirstDevice { finishing: true, .. } => (t("e2e_first_device_finish"), Some((t("e2e_finish"), Run::MakeIdentity))),
            EngineState::FirstDevice { .. } => (t("e2e_first_device"), Some((t("e2e_set_up"), Run::MakeIdentity))),
            EngineState::NewDevice { setup } => {
                let way = setup.as_ref().and_then(|s| s.get("way")).and_then(|w| w.as_str());
                match way {
                    Some("finishing") => (t("e2e_new_device_finish"), None),
                    Some("reset") => (t("e2e_reset_finish"), None),
                    _ => (t("e2e_new_device"), None),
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

    /// The gate: the recovery key's dialog, or the bar.
    pub(crate) fn e2e_gate_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shown = crate::e2e::app::shown();
        let state = shown.state.clone();
        if let EngineState::FirstDevice { recovery_key: Some(key), .. } = &state {
            return Some(self.recovery_key_view(key.clone(), window, cx));
        }
        // A new state shows its bar again.
        let key = state.name().to_string();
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
                let (text, button) = self.gate_bar(other, shown.server_key_changed)?;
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
                .child(
                    div()
                        .id("e2e-gate")
                        .occlude()
                        .relative()
                        .w(px((f32::from(vp.width) - 32.).min(480.)))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .py(px(8.))
                        .pr(px(8.))
                        .pl(px(14.))
                        .rounded(px(18.))
                        .bg(th.c.bg)
                        .shadow(th.shadow.float.clone())
                        .child(div().absolute().inset_0().rounded(px(18.)).bg(th.c.glass_strong))
                        .child(ui::ring(1., th.c.glass_edge, px(18.)).top_0().left_0().right_0().bottom_0())
                        .text_size(px(13.))
                        .line_height(relative(1.35))
                        .text_color(th.c.ink)
                        .child(div().relative().min_w_0().flex_1().child(text))
                        .when_some(button, |d, (label, run)| d.child(ui::button("e2e-gate-act", label, Variant::Primary, Size::Sm, busy, cx).on_click(cx.listener(move |this, _, _, cx| this.gate_run(run, cx)))))
                        .child(ui::icon_button("e2e-gate-hide", "x", Size::Sm, false, false, cx.listener(move |this, _, _, cx| {
                            this.gate.hidden_for = Some(hide_key.clone());
                            cx.notify();
                        }), cx).tooltip(ui::tooltip::tip(t("e2e_dismiss"), None))),
                )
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
            .child(ui::checkbox("e2e-key-saved-box", saved, cx))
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
                    .on_click(cx.listener(|this, _, _, cx| {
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
        ui::sheet::sheet(
            ui::sheet::SheetParts { title: SharedString::from(t("e2e_recovery_title")), description: Some(t("e2e_recovery_why").into()), body, foot, width: 440., lead: None, close_outside: false },
            |_, _| {},
            window,
            cx,
        )
        .into_any_element()
    }
}
