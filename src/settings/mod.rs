//! Settings (#357, SettingsScreen.svelte) in SettingsFrame's chassis: a sheet over the app, its side panel listing the
//! sections in groups (who the settings are for, the app's looks and sounds, the files behind the account, the
//! builder's tools) with a search over their names, and the page of the one picked under a toolbar that names it. The
//! sheet comes back on the section viewed last.
mod account;
pub mod developer;
pub mod app_media;
pub mod files;
pub mod transfers;
pub mod image_crop;
pub mod recipes;

use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, deferred, div, prelude::FluentBuilder, px, relative,
};

use crate::i18n::t;
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{radius, theme};
use crate::ui::{self, Size, text_input::{InputEvent, TextInput}};

pub use account::AccountForm;

/// SettingsSection: what the side panel lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Account,
    Security,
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

/// The side panel's groups, each with its title's key. Devices comes with the encryption engine, which this build
/// doesn't have yet; Activity privacy is the desktop app's.
pub fn section_groups() -> Vec<(&'static str, Vec<Section>)> {
    use Section::*;
    vec![
        ("settings_group_account", vec![Account, Security, Activity]),
        ("settings_group_app_media", vec![Appearance, Language, Audio, VoiceVideo, Licenses]),
        ("settings_group_files", vec![Attachments, Buckets]),
        ("settings_group_developer", vec![Developer]),
    ]
}

/// filterNav: only the sections whose label has what's typed (any case); a group left empty goes.
pub fn filter_nav(groups: Vec<(&'static str, Vec<Section>)>, query: &str, label: impl Fn(Section) -> String) -> Vec<(&'static str, Vec<Section>)> {
    let wanted = query.trim().to_lowercase();
    groups
        .into_iter()
        .map(|(title, items)| (title, if wanted.is_empty() { items } else { items.into_iter().filter(|s| label(*s).to_lowercase().contains(&wanted)).collect() }))
        .filter(|(_, items)| !items.is_empty())
        .collect()
}

/// The open sheet: its search and its sections' own state.
pub struct Settings {
    pub query: Entity<TextInput>,
    pub account: AccountForm,
    pub app_media: app_media::AppMediaForm,
    pub files: files::FilesForm,
    pub dev: developer::DevForm,
    /// The section whose data was last asked for, so a section loads as it opens.
    pub loaded: Option<Section>,
    pub sign_out_open: bool,
}

impl AppView {
    /// Opens Settings on the section viewed last (My account the first time).
    pub(crate) fn open_settings(&mut self, cx: &mut Context<Self>) {
        let query = cx.new(|cx| TextInput::new(cx, t("settings_search_placeholder")));
        cx.subscribe(&query, |_, _, _: &InputEvent, cx| cx.notify()).detach();
        let account = AccountForm::new(cx);
        let app_media = app_media::AppMediaForm::new(cx);
        self.settings = Some(Settings { query, account, app_media, files: files::FilesForm::new(), dev: Default::default(), loaded: None, sign_out_open: false });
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
            }
            match active_now {
                Section::Attachments => {
                    self.load_attachments(cx);
                    self.watch_transfers(cx);
                }
                Section::Buckets => {
                    self.load_buckets(cx);
                    self.watch_transfers(cx);
                }
                // The teams, and the buckets: a bot's pictures need an active one (myBuckets).
                Section::Developer => {
                    self.load_dev_teams(cx);
                    self.load_buckets(cx);
                }
                _ => {}
            }
        }
        let settings = self.settings.as_ref()?;
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let active = self.settings_section;
        let vp = window.viewport_size();
        let width = (f32::from(vp.width) - 48.).min(1040.);
        let height = (f32::from(vp.height) - 48.).min(760.);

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
            .child(ui::avatar::avatar("settings-me", me.as_ref().and_then(|u| crate::common::avatar_url(u.avatar.as_deref())), me.as_ref().map(|u| u.name()).unwrap_or(""), 40.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(div().truncate().text_size(px(14.5)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(me.as_ref().map(|u| u.name().to_string()).unwrap_or_default()))
                    .child(div().truncate().text_size(px(13.5)).text_color(th.c.ink2).child(t("settings_account_caption"))),
            );

        // The search, on the side panel's field.
        let query_text = settings.query.read(cx).text().to_string();
        let focused = settings.query.read(cx).is_focused(window);
        let qhandle = gpui::Focusable::focus_handle(settings.query.read(cx), cx);
        let search = div()
            .relative()
            .mt(px(12.))
            .h(px(36.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .rounded(radius::TILE)
            .bg(th.c.sb_field)
            .child(if focused { ui::ring(2., th.c.accent, radius::TILE) } else { ui::ring(0.5, th.c.sb_edge, radius::TILE) })
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, _| window.focus(&qhandle))
            .child(ui::lucide("search", 15., th.c.ink2))
            .child(div().min_w_0().flex_1().text_size(px(13.5)).text_color(th.c.ink).child(settings.query.clone()));

        let invites = st.team_invites.len();
        let shown = filter_nav(section_groups(), &query_text, Section::label);
        let mut nav = div().id("settings-nav").mt(px(12.)).min_h_0().flex_1().overflow_y_scroll().flex().flex_col().gap(px(16.));
        if shown.is_empty() {
            nav = nav.child(div().px(px(10.)).py(px(8.)).text_size(px(13.)).text_color(th.c.ink2).child(t("settings_search_empty")));
        }
        for (title, items) in shown {
            let mut group = div().flex().flex_col().gap(px(4.)).child(div().px(px(10.)).pt(px(12.)).pb(px(8.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(t(title)));
            for s in items {
                let picked = s == active;
                let count = if s == Section::Developer { invites } else { 0 };
                group = group.child(
                    recipes::nav_item(SharedString::from(format!("settings-nav-{s:?}")), picked, false, cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings_section = s;
                            cx.notify();
                        }))
                        .child(div().size(px(28.)).flex_none().rounded(radius::TILE).bg(gpui::rgb(s.tile())).flex().items_center().justify_center().child(ui::lucide(s.icon(), 16., gpui::white())))
                        .child(div().min_w_0().flex_1().truncate().child(s.label()))
                        .when(count > 0, |d| d.child(recipes::count_badge(count, cx))),
                );
            }
            nav = nav.child(group);
        }
        // The foot: the way out.
        let foot = div().mt(px(12.)).flex_none().child(
            recipes::nav_item("settings-sign-out", false, true, cx)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(s) = this.settings.as_mut() {
                        s.sign_out_open = true;
                    }
                    cx.notify();
                }))
                .child(div().size(px(28.)).flex_none().flex().items_center().justify_center().child(ui::lucide("log-out", 16., th.c.danger)))
                .child(t("settings_sign_out")),
        );
        let side = div()
            .w(px(272.))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .px(px(12.))
            .pt(px(14.))
            .pb(px(16.))
            .rounded_l(px(24.))
            .bg(th.c.sb_bg)
            .border_r_1()
            .border_color(th.c.sb_edge)
            .child(head)
            .child(search)
            .child(nav)
            .child(foot);

        // The page: its toolbar, its content, and the bars under it.
        let content = match active {
            Section::Account => self.account_section(window, cx),
            Section::Security => self.security_section(window, cx),
            Section::Appearance => self.appearance_section(window, cx),
            Section::Language => self.language_section(cx),
            Section::Activity => self.activity_section(cx),
            Section::Licenses => self.licenses_section(cx),
            Section::Attachments => self.attachments_section(cx),
            Section::Buckets => self.buckets_section(window, cx),
            Section::Developer => self.developer_section(window, cx),
            _ => vec![],
        };
        let bars = self.settings_bars(cx);
        let toolbar = div()
            .h(px(60.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(32.))
            .pr(px(20.))
            .border_b_1()
            .border_color(th.c.line)
            .child(div().min_w_0().flex_1().truncate().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(active.label()))
            .child(ui::icon_button("settings-close", "x", Size::Md, false, false, cx.listener(|this, _, _, cx| this.close_settings(cx)), cx).tooltip(ui::tooltip::tip(t("settings_close"), None)));
        let page = div()
            .min_w_0()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .rounded_r(px(24.))
            .bg(th.c.bg)
            .child(toolbar)
            .child(
                div()
                    .id(SharedString::from(format!("settings-page-{active:?}")))
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .px(px(32.))
                    .pt(px(28.))
                    .pb(px(48.))
                    .child(div().mx_auto().w_full().max_w(px(760.)).flex().flex_col().gap(px(28.)).children(content)),
            )
            .when(!bars.is_empty(), |d| d.child(div().flex_none().flex().flex_col().gap(px(8.)).children(bars)));

        let card = div()
            .id("settings")
            .occlude()
            .w(px(width))
            .h(px(height))
            .flex()
            .rounded(px(24.))
            .overflow_hidden()
            .shadow(th.shadow.float.clone())
            .text_color(th.c.ink)
            .font_family(crate::theme::faces::SANS)
            .line_height(relative(1.5))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(side)
            .child(page);
        let view = cx.entity().downgrade();
        let close_key = view.clone();
        let sheet = deferred(
            div()
                .id("settings-scrim")
                .absolute()
                .top_0()
                .left_0()
                .w(vp.width)
                .h(vp.height)
                .flex()
                .items_center()
                .justify_center()
                .bg(th.c.scrim)
                .occlude()
                .on_key_down(move |ev: &KeyDownEvent, _, cx| {
                    if ev.keystroke.key == "escape" {
                        let _ = close_key.update(cx, |this, cx| {
                            if this.settings.as_ref().is_some_and(|s| !s.sign_out_open) {
                                this.close_settings(cx);
                            }
                        });
                    }
                })
                .on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.close_settings(cx));
                })
                .child(card),
        )
        // Under the dialogs, menus and toasts it opens (900 and up).
        .with_priority(800);
        Some(div().absolute().top_0().left_0().child(sheet).children(self.language_menu(window, cx)).children(self.location_menu(cx)).children(self.files_dialogs(window, cx)).children(self.transfer_dialogs(window, cx)).children(self.sign_out_view(window, cx)).into_any_element())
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
        let foot = vec![
            ui::button("sign-out-cancel", t("settings_cancel"), ui::Variant::Quiet, Size::Md, false, cx).on_click(move |_, w, cx| cancel_close(w, cx)).into_any_element(),
            ui::button("sign-out-confirm", t("settings_sign_out"), ui::Variant::Primary, Size::Md, false, cx).on_click(cx.listener(|this, _, _, cx| this.sign_out(cx))).into_any_element(),
        ];
        Some(
            ui::sheet::sheet(ui::sheet::SheetParts { title: t("settings_sign_out_title").into(), description: None, body: vec![ui::sheet::sheet_text(t("settings_sign_out_text"), cx).into_any_element()], foot, width: 440. }, close, window, cx)
                .into_any_element(),
        )
    }

    /// signOut: the account goes from this device's list, the session ends, and the window goes to sign in.
    pub(crate) fn sign_out(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = store(cx).read(cx).state.me().map(str::to_string) {
            crate::accounts::forget_account(&id);
        }
        self.settings = None;
        // The API hears of it with the tokens it still has; the window doesn't wait for its answer.
        let (token, refresh) = (crate::storage::Storage::shared().get("duvet_session_token"), crate::storage::Storage::shared().get("duvet_refresh_token"));
        cx.background_spawn(async move { crate::api::auth::log_out_with(token, refresh) }).detach();
        crate::storage::Storage::shared().remove("duvet_session_token");
        crate::storage::Storage::shared().remove("duvet_refresh_token");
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
