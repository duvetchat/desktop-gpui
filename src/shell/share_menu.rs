//! The screen-share button's menu (VoiceChannelView's and MediaPanel's): Screen only, or Screen and audio, after which
//! the system's own picker follows (Duvet draws none). Drawn at the window's root, as every menu is.
use gpui::{AnyElement, Context, IntoElement, Pixels, Point};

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

/// menu_panel's narrowest: the menu's width as GPUI places it from a corner.
const MENU_WIDTH: f32 = 224.;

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
        let b = menu.button;
        // side top: 6 px over the button; align center, or end.
        let at: Point<Pixels> = if menu.centered {
            gpui::point(b.origin.x + b.size.width / 2. - gpui::px(MENU_WIDTH / 2.), b.origin.y - gpui::px(6.))
        } else {
            gpui::point(b.origin.x + b.size.width - gpui::px(MENU_WIDTH), b.origin.y - gpui::px(6.))
        };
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
            ui::menu::menu_panel(at, gpui::Corner::BottomLeft, items, move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.share_menu = None;
                    cx.notify();
                });
            }, cx)
            .into_any_element(),
        )
    }
}
