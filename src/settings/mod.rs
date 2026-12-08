//! Settings (#357, SettingsScreen.svelte) in SettingsFrame's chassis: a sheet over the app, its side panel listing the
//! sections in groups (who the settings are for, the app's looks and sounds, the files behind the account, the
//! builder's tools) with a search over their names, and the page of the one picked under a toolbar that names it. The
//! sheet comes back on the section viewed last.
pub mod account;
pub mod delete_account;
pub mod devices;
pub mod frame;
pub mod developer;
mod audio;
pub mod app_media;
pub mod files;
pub mod transfers;
pub mod image_crop;
pub mod recipes;
mod voice_video;

use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use std::rc::Rc;

use crate::i18n::t;
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{radius, theme};
use crate::ui::{self, Size, focus::FocusStop, text_input::{InputEvent, TextInput}};

pub use account::AccountForm;

/// SettingsSection: what the side panel lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Account,
    Security,
    Devices,
    Activity,
    Appearance,
    Language,
    Audio,
    VoiceVideo,
    Licenses,
    Attachments,
    Buckets,
    Developer,
}

impl Section {
    pub fn label(self) -> String {
        t(match self {
            Section::Account => "settings_section_account",
            Section::Security => "settings_section_security",
            Section::Devices => "e2e_devices",
            Section::Activity => "settings_section_activity",
            Section::Appearance => "settings_section_appearance",
            Section::Language => "settings_language_title",
            Section::Audio => "settings_section_audio",
            Section::VoiceVideo => "settings_section_voice_video",
            Section::Licenses => "settings_section_licenses",
            Section::Attachments => "settings_section_attachments",
            Section::Buckets => "settings_section_buckets",
            Section::Developer => "settings_section_developer",
        })
    }

    fn icon(self) -> &'static str {
        match self {
            Section::Account => "user",
            Section::Security => "shield",
            Section::Devices => "monitor-smartphone",
            Section::Activity => "activity",
            Section::Appearance => "palette",
            Section::Language => "languages",
            Section::Audio => "volume-2",
            Section::VoiceVideo => "mic",
            Section::Licenses => "scale",
            Section::Attachments => "paperclip",
            Section::Buckets => "database",
            Section::Developer => "code",
        }
    }

    /// Its tile's colour.
    fn tile(self) -> u32 {
        match self {
            Section::Account => 0x5e6380,
            Section::Security => 0x2f9e62,
            Section::Devices => 0x7a5af8,
            Section::Activity => 0xe44fcb,
            Section::Appearance => 0x2f4cff,
            Section::Language => 0x0e8fd6,
            Section::Audio => 0xf97316,
            Section::VoiceVideo => 0xe01890,
            Section::Licenses => 0x64748b,
            Section::Attachments => 0x0b6fe8,
            Section::Buckets => 0x0e8fd6,
            Section::Developer => 0x5f45b5,
        }
    }
}

/// The side panel's groups, each with its title's key. Devices is the encryption engine's, which the app's own window
/// has; Activity privacy is the desktop app's.
pub fn section_groups() -> Vec<(&'static str, Vec<Section>)> {
    use Section::*;
    vec![
        ("settings_group_account", vec![Account, Security, Devices, Activity]),
        ("settings_group_app_media", vec![Appearance, Language, Audio, VoiceVideo, Licenses]),
        ("settings_group_files", vec![Attachments, Buckets]),
        ("settings_group_developer", vec![Developer]),
    ]
}

#[cfg(test)]
use frame::filter_nav;

/// The open sheet: its search and its sections' own state.
pub struct Settings {
    pub query: Entity<TextInput>,
    pub account: AccountForm,
    pub app_media: app_media::AppMediaForm,
    pub files: files::FilesForm,
    pub dev: developer::DevForm,
    pub voice: voice_video::VoiceVideoForm,
    pub devices: devices::DevicesForm,
    /// The section whose data was last asked for, so a section loads as it opens.
    pub loaded: Option<Section>,
    pub sign_out_open: bool,
    /// Delete account's dialog, while it's open.
    pub delete_account: Option<delete_account::DeleteAccount>,
}

impl AppView {
    /// Opens Settings on the section viewed last (My account the first time).
    pub(crate) fn open_settings(&mut self, cx: &mut Context<Self>) {
        let query = cx.new(|cx| TextInput::new(cx, t("settings_search_placeholder")));
        cx.subscribe(&query, |_, _, _: &InputEvent, cx| cx.notify()).detach();
        let account = AccountForm::new(cx);
        let app_media = app_media::AppMediaForm::new(cx);
        self.settings = Some(Settings { query, account, app_media, files: files::FilesForm::new(), dev: Default::default(), voice: Default::default(), devices: Default::default(), loaded: None, sign_out_open: false, delete_account: None });
        cx.notify();
    }

    pub(crate) fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.settings = None;
        cx.notify();
    }

    pub(crate) fn settings_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        // A section's data loads as it opens (Attachments, S3 buckets), each time it does.
        let active_now = self.settings_section;
        if self.settings.as_ref()?.loaded != Some(active_now) {
            if let Some(s) = self.settings.as_mut() {
                s.loaded = Some(active_now);
                // Leaving Voice and video ends its test and preview.
                s.voice.close();
            }
            match active_now {
                Section::VoiceVideo => self.open_voice_video(cx),
                Section::Devices => self.load_devices(cx),
                Section::Attachments => {
                    self.load_attachments(&files::Owner::Me, cx);
                    self.watch_transfers(&files::Owner::Me, cx);
                }
                Section::Buckets => {
                    self.load_buckets(&files::Owner::Me, cx);
                    self.watch_transfers(&files::Owner::Me, cx);
                }
                // The teams, and the buckets: a bot's pictures need an active one (myBuckets).
                Section::Developer => {
                    self.load_dev_teams(cx);
                    self.load_buckets(&files::Owner::Me, cx);
                }
                _ => {}
            }
        }
        let settings = self.settings.as_ref()?;
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let active = self.settings_section;

        // The side panel's head: who the settings are of, which opens My account.
        let me = st.current_user.clone();
        let head_picked = active == Section::Account;
        let (accent_tint, sb_hover) = (th.c.accent_tint, th.c.sb_hover);
        let head = div()
            .id("settings-head")
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .p(px(10.))
            .rounded(radius::ROW)
            .cursor_pointer()
            .when(head_picked, |d| d.bg(accent_tint))
            .when(!head_picked, |d| d.hover(move |s| s.bg(sb_hover)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_section = Section::Account;
                cx.notify();
            }))
            .focus_stop(radius::ROW, None)
            .child(ui::avatar::avatar("settings-me", me.as_ref().and_then(|u| crate::common::avatar_url(u.avatar.as_deref())), me.as_ref().map(|u| u.name()).unwrap_or(""), 40.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(div().truncate().text_size(px(14.5)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(me.as_ref().map(|u| u.name().to_string()).unwrap_or_default()))
                    .child(div().truncate().text_size(px(13.5)).text_color(th.c.ink2).child(t("settings_account_caption"))),
            )
            .into_any_element();

        let query = settings.query.clone();
        let query_text = query.read(cx).text().to_string();
        let invites = st.team_invites.len();
        let groups = frame::filter_nav(section_groups(), &query_text, Section::label)
            .into_iter()
            .map(|(title, items)| {
                let entries = items
                    .into_iter()
                    .map(|s| frame::NavEntry {
                        key: format!("{s:?}"),
                        label: s.label(),
                        icon: s.icon(),
                        tile: s.tile(),
                        picked: s == active,
                        count: if s == Section::Developer { invites } else { 0 },
                        pick: Rc::new(move |this: &mut AppView, cx: &mut Context<AppView>| {
                            this.settings_section = s;
                            cx.notify();
                        }),
                    })
                    .collect();
                (t(title), entries)
            })
            .collect();
        // The foot: the way out.
        let foot = recipes::nav_item("settings-sign-out", false, true, cx)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(s) = this.settings.as_mut() {
                    s.sign_out_open = true;
                }
                this.load_devices(cx);
                cx.notify();
            }))
            .child(div().size(px(28.)).flex_none().flex().items_center().justify_center().child(ui::lucide("log-out", 16., th.c.danger)))
            .child(t("settings_sign_out"))
            .into_any_element();

        let content = match active {
            Section::Account => self.account_section(window, cx),
            Section::Security => self.security_section(window, cx),
            Section::Devices => self.devices_section(cx),
            Section::Appearance => self.appearance_section(window, cx),
            Section::Language => self.language_section(cx),
            Section::Activity => self.activity_section(cx),
            Section::Licenses => self.licenses_section(cx),
            Section::Attachments => self.attachments_section(window, cx),
            Section::Buckets => self.buckets_section(window, cx),
            Section::Developer => self.developer_section(window, cx),
            Section::Audio => self.audio_section(window, cx),
            Section::VoiceVideo => self.voice_video_section(cx),
        };
        let bars = self.settings_bars(cx);
        let sheet = self.settings_frame(
            frame::Frame {
                id: "settings",
                head,
                query,
                groups,
                foot: Some(foot),
                title: active.label(),
                page_key: format!("{active:?}"),
                wide: false,
                content,
                bars,
                close: Rc::new(|this: &mut AppView, cx: &mut Context<AppView>| this.close_settings(cx)),
                escape_closes: Rc::new(|this: &AppView| this.settings.as_ref().is_some_and(|s| !s.sign_out_open && s.delete_account.is_none())),
            },
            window,
            cx,
        );
        Some(div().absolute().top_0().left_0().child(sheet).children(self.language_menu(window, cx)).children(self.voice_device_menu(cx)).children(self.location_menu(&files::Owner::Me, cx)).children(self.files_dialogs(&files::Owner::Me, window, cx)).children(self.transfer_dialogs(window, cx)).children(self.sign_out_view(window, cx)).children(self.delete_account_view(window, cx)).children(self.device_removal_view(window, cx)).into_any_element())
    }

    /// The sign-out dialog: signing out keeps this device and its data (decision 13).
    fn sign_out_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.settings.as_ref()?.sign_out_open {
            return None;
        }
        let view = cx.entity().downgrade();
        let close = move |_: &mut Window, cx: &mut gpui::App| {
            let _ = view.update(cx, |this, cx| {
                if let Some(s) = this.settings.as_mut() {
                    s.sign_out_open = false;
                }
                cx.notify();
            });
        };
        let cancel_close = close.clone();
        // Signing out keeps this device and its data (decision 13); deleting them is the dialog's other way out, which
        // asks first with what it loses.
        let mut body = vec![ui::sheet::sheet_text(t("settings_sign_out_text"), cx).into_any_element()];
        if crate::e2e::engine::devices::has_device_data(&crate::e2e::app::state()) {
            body.push(ui::button("sign-out-delete-device", t("e2e_delete_device"), ui::Variant::Danger, Size::Md, false, cx).w_full().on_click(cx.listener(|this, _, _, cx| this.ask_to_delete_this_device(cx))).into_any_element());
        }
        let foot = vec![
            ui::button("sign-out-cancel", t("settings_cancel"), ui::Variant::Quiet, Size::Md, false, cx).on_click(move |_, w, cx| cancel_close(w, cx)).into_any_element(),
            ui::button("sign-out-confirm", t("settings_sign_out"), ui::Variant::Primary, Size::Md, false, cx).on_click(cx.listener(|this, _, _, cx| this.sign_out(cx))).into_any_element(),
        ];
        Some(
            ui::sheet::dialog(ui::sheet::SheetParts { title: t("settings_sign_out_title").into(), description: None, body, foot, width: 440., lead: None, close_outside: true }, close, window, cx)
                .into_any_element(),
        )
    }

    /// signOut: the account goes from this device's list, the session ends, and the window goes to sign in.
    pub(crate) fn sign_out(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = store(cx).read(cx).state.me().map(str::to_string) {
            crate::accounts::forget_account(&id);
        }
        self.settings = None;
        // A stream filling the screen gives the window back (desktop#697's 42ad3d9), once this update is done.
        self.streams.full_screen = None;
        if self.streams.take_made_full_screen() {
            cx.defer(|cx| {
                if let Some(w) = cx.active_window() {
                    let _ = w.update(cx, |_, window, _| {
                        if window.is_fullscreen() {
                            window.toggle_fullscreen();
                        }
                    });
                }
            });
        }
        // Signing out closes the voice controls' window.
        self.put_back_media(cx);
        // The API hears of it with the tokens it still has; the window doesn't wait for its answer.
        let (token, refresh) = (crate::storage::Storage::shared().get("duvet_session_token"), crate::storage::Storage::shared().get("duvet_refresh_token"));
        cx.background_spawn(async move { crate::api::auth::log_out_with(token, refresh) }).detach();
        crate::storage::Storage::shared().remove("duvet_session_token");
        crate::storage::Storage::shared().remove("duvet_refresh_token");
        // The pictures' bytes kept for this account, in memory and on disk, go.
        crate::ui::picture::forget_fetched();
        reset_store(cx);
        cx.emit(crate::app::Navigate(crate::app::Route::SignIn));
    }
}

/// What a page that loads again starts from: no connection and nobody's state.
pub(crate) fn reset_store(cx: &mut Context<AppView>) {
    store(cx).update(cx, |s, cx| {
        s.disconnect();
        *s = crate::store::Store::new();
        cx.notify();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_keeps_the_sections_whose_name_has_it_and_drops_empty_groups() {
        let label = |s: Section| format!("{s:?}");
        let all = filter_nav(section_groups(), "  ", label);
        assert_eq!(all.len(), 4);
        let got = filter_nav(section_groups(), "AUD", label);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, "settings_group_app_media");
        assert_eq!(got[0].1, vec![Section::Audio]);
        assert!(filter_nav(section_groups(), "zzz", label).is_empty());
    }
}
