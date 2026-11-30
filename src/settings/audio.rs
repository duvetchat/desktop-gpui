//! Settings → Audio (SettingsScreen.svelte's "audio"): the master volume, then each sound's, from 0 to 200%, each with
//! its slider and percent; a sound's own row has Preview, which plays it at its volume and shows Stop until it ends.
use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, StatefulInteractiveElement as _, Styled, Window, div, px};

use crate::i18n::t;
use crate::settings::recipes;
use crate::shell::AppView;
use crate::sounds::{self, Sound};
use crate::theme::theme;
use crate::ui;

impl AppView {
    pub(crate) fn audio_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let master = self.sound_row("master", None, t("settings_sound_master"), window, cx);
        let each: Vec<AnyElement> = sounds::SOUNDS.iter().map(|(sound, label)| self.sound_row(sound.key(), Some(*sound), t(label), window, cx)).collect();
        vec![recipes::group(Some(t("settings_sounds_all")), None, false, vec![master], cx), recipes::group(Some(t("settings_sounds_each")), None, false, each, cx)]
    }

    /// soundRow: Preview (a sound's), the slider and the percent.
    fn sound_row(&mut self, key: &'static str, sound: Option<Sound>, label: String, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let value = sounds::volume(key);
        let mut controls: Vec<AnyElement> = vec![];
        if let Some(sound) = sound {
            let playing = sounds::previewing() == Some(sound);
            let tip = if playing { t("settings_sound_stop") } else { t("settings_sound_preview") };
            controls.push(
                ui::icon_button(SharedString::from(format!("sound-preview-{key}")), if playing { "square" } else { "volume-2" }, ui::Size::Sm, false, false, cx.listener(move |this, _, _, cx| this.toggle_sound_preview(sound, cx)), cx)
                    .tooltip(ui::tooltip::tip(tip, None))
                    .into_any_element(),
            );
        }
        let view = cx.entity().downgrade();
        let on_change: Rc<dyn Fn(f32, &mut Window, &mut gpui::App)> = Rc::new(move |v, _, cx| {
            if sounds::volume(key) != v as f64 {
                sounds::set_volume(key, v as f64);
                let _ = view.update(cx, |_, cx| cx.notify());
            }
        });
        controls.push(ui::slider::slider(SharedString::from(format!("sound-{key}")), value as f32, 0., 200., on_change, window, cx));
        controls.push(div().w(px(40.)).flex_none().text_right().text_size(px(13.)).text_color(th.c.ink2).child(crate::i18n::format_percent(value)).into_any_element());
        recipes::row(None, label, None, false, controls, cx)
    }

    /// togglePreview: the sound, or its stop; the row shows Stop until the sound ends.
    fn toggle_sound_preview(&mut self, sound: Sound, cx: &mut Context<Self>) {
        sounds::toggle_preview(sound);
        cx.notify();
        if sounds::previewing() != Some(sound) {
            return;
        }
        cx.spawn(async move |this, cx| {
            while sounds::previewing() == Some(sound) {
                cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
            }
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }
}
