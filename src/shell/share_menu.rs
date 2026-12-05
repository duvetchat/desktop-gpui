//! The screen-share button's menu (VoiceChannelView's and MediaPanel's): Screen only, or Screen and audio, after which
//! the system's own picker follows (Duvet draws none). Drawn at the window's root, as every menu is.
use gpui::{AnyElement, Context, IntoElement, Pixels};

use super::AppView;
use crate::i18n::t;
use crate::ui;

/// Where a menu opens: the button's bounds, and whether it centres on them (the room's bar, a call's stage) or lines
/// up with their end (the voice panel).
#[derive(Clone, Copy)]
pub struct ShareMenu {
    pub button: gpui::Bounds<Pixels>,
    pub centered: bool,
}

impl AppView {
    pub(crate) fn open_share_menu(&mut self, button: gpui::Bounds<Pixels>, centered: bool, cx: &mut Context<Self>) {
        self.share_menu = if self.share_menu.is_some() { None } else { Some(ShareMenu { button, centered }) };
        cx.notify();
    }

    pub(crate) fn share_menu_view(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.share_menu?;
        // Out of voice, or sharing already: nothing to choose.
        if crate::voice::snapshot().room.is_none() || crate::voice::screen::sharing() {
            self.share_menu = None;
            return None;
        }
        // side top: 6 px over the button, or under it where there's no room above; align center, or end.
        let align = if menu.centered { ui::floating::Align::Center } else { ui::floating::Align::End };
        let at = ui::floating::Anchor::new(menu.button, ui::floating::Side::Top, align, gpui::px(6.));
        let items = vec![
            ui::menu::menu_item("share-screen-only", Some("screen-share"), t("call_share_screen_only"), None, false, false, cx.listener(|this, _, _, cx| {
                this.share_menu = None;
                crate::voice::screen::share(false);
                cx.notify();
            }), cx),
            ui::menu::menu_item("share-screen-audio", Some("volume-2"), t("call_share_screen_with_audio"), None, false, false, cx.listener(|this, _, _, cx| {
                this.share_menu = None;
                crate::voice::screen::share(true);
                cx.notify();
            }), cx),
        ];
        let view = cx.entity().downgrade();
        Some(
            ui::menu::menu_panel(at, items, move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.share_menu = None;
                    cx.notify();
                });
            }, cx)
            .into_any_element(),
        )
    }
}
