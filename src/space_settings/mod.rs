//! A Space's settings (ServerSettings.svelte and settings/SpaceSettingsScreen.svelte, #357): a sheet in the settings'
//! chassis (settings/frame.rs), its head the Space's icon and name, its sections each shown to those whose permissions
//! its controls need (lib/space-settings.ts's settingsSections), grouped as the design map arranges them: the Space's
//! own face, the people in it, and the apps and data behind it.
pub mod bans;
pub mod emojis;
mod files;
pub mod invites;
pub mod members;
pub mod overview;
pub mod roles;
pub mod room;
pub mod webhooks;

use std::rc::Rc;

use gpui::{AnyElement, AppContext, Context, FontWeight, IntoElement, ParentElement, Styled, Window, div, px};

use crate::i18n::t;
use crate::model::Space;
use crate::permissions::flag;
use crate::settings::frame::{self, Frame, NavEntry};
use crate::shell::AppView;
use crate::store::store;
use crate::theme::theme;
use crate::ui::text_input::{InputEvent, TextInput};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpaceSection {
    Overview,
    Roles,
    Members,
    Invites,
    Bans,
    Emojis,
    Stickers,
    Webhooks,
    Storage,
    Attachments,
}

impl SpaceSection {
    fn key(self) -> &'static str {
        match self {
            SpaceSection::Overview => "space_section_overview",
            SpaceSection::Roles => "space_section_roles",
            SpaceSection::Members => "space_section_members",
            SpaceSection::Invites => "space_section_invites",
            SpaceSection::Bans => "space_section_bans",
            SpaceSection::Emojis => "space_section_emojis",
            SpaceSection::Stickers => "space_section_stickers",
            SpaceSection::Webhooks => "space_section_webhooks",
            SpaceSection::Storage => "space_section_storage",
            SpaceSection::Attachments => "space_section_attachments",
        }
    }

    pub fn label(self) -> String {
        t(self.key())
    }

    fn icon(self) -> &'static str {
        match self {
            SpaceSection::Overview => "settings",
            SpaceSection::Roles => "shield",
            SpaceSection::Members => "users",
            SpaceSection::Invites => "link-2",
            SpaceSection::Bans => "ban",
            SpaceSection::Emojis => "smile",
            SpaceSection::Stickers => "sticker",
            SpaceSection::Webhooks => "webhook",
            SpaceSection::Storage => "database",
            SpaceSection::Attachments => "paperclip",
        }
    }

    fn tile(self) -> u32 {
        match self {
            SpaceSection::Overview => 0x5e6380,
            SpaceSection::Roles => 0x7c5cff,
            SpaceSection::Members => 0x0e8fd6,
            SpaceSection::Invites => 0x2f9e62,
            SpaceSection::Bans => 0xb0443b,
            SpaceSection::Emojis => 0xf59e0b,
            SpaceSection::Stickers => 0xf97316,
            SpaceSection::Webhooks => 0xe44fcb,
            SpaceSection::Storage => 0x0b6fe8,
            SpaceSection::Attachments => 0x5f45b5,
        }
    }
}

/// settingsSections: the sections a member with these permissions may open, in their order.
pub fn settings_sections(permissions: u32) -> Vec<SpaceSection> {
    use SpaceSection::*;
    let has = |f: u32| permissions & f == f;
    let mut out = vec![];
    if has(flag::ADMINISTRATOR) {
        out.push(Overview);
    }
    if has(flag::MANAGE_ROLES) {
        out.extend([Roles, Members]);
    }
    if has(flag::MANAGE_INVITES) {
        out.push(Invites);
    }
    if has(flag::BAN_MEMBERS) {
        out.push(Bans);
    }
    out.extend([Emojis, Stickers]);
    if has(flag::MANAGE_SPACE_WEBHOOKS) {
        out.push(Webhooks);
    }
    if has(flag::MANAGE_SPACE_BUCKETS) {
        out.push(Storage);
    }
    if has(flag::MANAGE_SPACE_BUCKETS) || has(flag::MANAGE_SPACE_ATTACHMENTS) {
        out.push(Attachments);
    }
    out
}

/// groupSettingsSections: the design map's three groups, each with the sections it has here; an empty one goes.
pub fn group_sections(sections: &[SpaceSection]) -> Vec<(&'static str, Vec<SpaceSection>)> {
    use SpaceSection::*;
    [("space_group_space", vec![Overview, Roles, Emojis, Stickers]), ("space_group_people", vec![Members, Invites, Bans]), ("space_group_apps_data", vec![Webhooks, Storage, Attachments])]
        .into_iter()
        .map(|(title, items)| (title, items.into_iter().filter(|s| sections.contains(s)).collect::<Vec<_>>()))
        .filter(|(_, items)| !items.is_empty())
        .collect()
}

/// The open screen: whose it is, the section shown, its search, and each section's own state.
pub struct SpaceSettings {
    pub space_id: String,
    pub section: SpaceSection,
    pub query: gpui::Entity<TextInput>,
    pub overview: overview::OverviewForm,
    pub roles: roles::RolesForm,
    pub members: members::MembersForm,
    /// The Space's invites, none while they load.
    pub invites: Option<Vec<invites::InviteLink>>,
    pub bans: bans::BansForm,
    pub emojis: emojis::ItemsForm,
    pub stickers: emojis::ItemsForm,
    pub webhooks: webhooks::WebhooksForm,
    /// The Space's files and buckets, as Settings keeps the user's (settings/files.rs, its owner the Space).
    pub files: crate::settings::files::FilesForm,
    /// The section whose data was last asked for, so a section loads as it opens.
    pub loaded: Option<SpaceSection>,
}

impl AppView {
    pub(crate) fn space_of(&self, id: &str, cx: &gpui::App) -> Option<Space> {
        store(cx).read(cx).state.spaces.iter().find(|s| s.id == id).cloned()
    }

    /// Opens a Space's settings on its first section the user may open (Overview for an Administrator).
    pub(crate) fn open_space_settings_screen(&mut self, space_id: &str, cx: &mut Context<Self>) {
        let Some(space) = self.space_of(space_id, cx) else { return };
        let query = cx.new(|cx| TextInput::new(cx, t("settings_search_placeholder")));
        cx.subscribe(&query, |_, _, _: &InputEvent, cx| cx.notify()).detach();
        self.focus_when_drawn(&query, cx);
        let overview = overview::OverviewForm::new(&space, cx);
        let roles = roles::RolesForm::new(cx);
        let members = members::MembersForm::new(cx);
        let webhooks = webhooks::WebhooksForm::new(cx);
        let (emojis, stickers) = (emojis::ItemsForm::new(emojis::ItemKind::Emoji, cx), emojis::ItemsForm::new(emojis::ItemKind::Sticker, cx));
        let first = settings_sections(crate::permissions::space_permissions(&space)).first().copied().unwrap_or(SpaceSection::Emojis);
        self.space_settings = Some(SpaceSettings { space_id: space_id.to_string(), section: first, query, overview, roles, members, invites: None, bans: Default::default(), emojis, stickers, webhooks, files: crate::settings::files::FilesForm::of(crate::settings::files::Owner::Space(space_id.to_string())), loaded: None });
        cx.notify();
    }

    pub(crate) fn close_space_settings(&mut self, cx: &mut Context<Self>) {
        self.space_settings = None;
        cx.notify();
    }

    pub(crate) fn space_settings_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.space_settings.as_ref()?.space_id.clone();
        // A Space that's gone (deleted, or left) takes its settings with it.
        let Some(space) = self.space_of(&id, cx) else {
            self.space_settings = None;
            return None;
        };
        let sections = settings_sections(crate::permissions::space_permissions(&space));
        // One they can't open (a permission gone) gives way to the first they can, before it shows.
        if let Some(s) = self.space_settings.as_mut().filter(|s| !sections.contains(&s.section)) {
            s.section = sections.first().copied().unwrap_or(SpaceSection::Emojis);
        }
        let active = self.space_settings.as_ref()?.section;
        // A section's data loads as it opens, each time it does.
        if self.space_settings.as_ref()?.loaded != Some(active) {
            if let Some(s) = self.space_settings.as_mut() {
                s.loaded = Some(active);
            }
            match active {
                SpaceSection::Invites => self.load_space_invites(&space.id, cx),
                SpaceSection::Bans => self.load_space_bans(&space.id, true, cx),
                SpaceSection::Webhooks => {
                    let rooms = webhooks::webhook_rooms(&space).into_iter().map(|r| r.id).collect();
                    self.load_webhooks(webhooks::Holder::Space, &space.id, rooms, cx);
                }
                SpaceSection::Emojis => self.load_items(&space.id, emojis::ItemKind::Emoji, cx),
                SpaceSection::Stickers => self.load_items(&space.id, emojis::ItemKind::Sticker, cx),
                // Storage lists the buckets; Attachments its files and, for who manages buckets, the buckets as its
                // locations. The transfer under way shows on both, for who manages buckets.
                SpaceSection::Storage | SpaceSection::Attachments => {
                    let owner = crate::settings::files::Owner::Space(space.id.clone());
                    let can_buckets = crate::permissions::has_space_permission(&space, crate::permissions::flag::MANAGE_SPACE_BUCKETS);
                    if active == SpaceSection::Attachments {
                        self.load_attachments(&owner, cx);
                    } else if can_buckets {
                        self.load_buckets(&owner, cx);
                    }
                    if can_buckets {
                        self.watch_transfers(&owner, cx);
                    }
                }
                _ => {}
            }
        }
        let th = theme(cx).clone();

        let head = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .p(px(10.))
            .child(crate::shell::sidebar::space_icon(crate::common::avatar_url(space.icon.as_deref()), &space.name, 40., &th))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(div().truncate().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(space.name.clone()))
                    .child(div().truncate().text_size(px(13.5)).text_color(th.c.ink2).child(t("space_settings_title"))),
            )
            .into_any_element();

        let query = self.space_settings.as_ref()?.query.clone();
        let query_text = query.read(cx).text().to_string();
        let groups = frame::filter_nav(group_sections(&sections), &query_text, SpaceSection::label)
            .into_iter()
            .map(|(title, items)| {
                let entries = items
                    .into_iter()
                    .map(|s| NavEntry {
                        key: format!("{s:?}"),
                        label: s.label(),
                        icon: s.icon(),
                        tile: s.tile(),
                        picked: s == active,
                        count: 0,
                        pick: Rc::new(move |this: &mut AppView, cx: &mut Context<AppView>| {
                            if let Some(ss) = this.space_settings.as_mut() {
                                ss.section = s;
                            }
                            cx.notify();
                        }),
                    })
                    .collect();
                (t(title), entries)
            })
            .collect();

        let content = match active {
            SpaceSection::Overview => self.overview_section(&space, window, cx),
            SpaceSection::Roles => self.roles_section(&space, window, cx),
            SpaceSection::Members => self.members_section(&space, window, cx),
            SpaceSection::Invites => self.invites_section(&space, cx),
            SpaceSection::Bans => self.bans_section(&space, cx),
            SpaceSection::Webhooks => {
                let rooms = webhooks::webhook_rooms(&space);
                // Webhooks.svelte's own column: its parts 20 px apart, where the page's sections are 28.
                let parts = self.webhooks_view(webhooks::Holder::Space, &space, &rooms, window, cx);
                vec![div().flex().flex_col().gap(px(20.)).children(parts).into_any_element()]
            }
            SpaceSection::Emojis => self.items_section(&space, emojis::ItemKind::Emoji, window, cx),
            SpaceSection::Stickers => self.items_section(&space, emojis::ItemKind::Sticker, window, cx),
            SpaceSection::Storage => self.space_storage_section(&space, window, cx),
            SpaceSection::Attachments => self.space_attachments_section(&space, window, cx),
        };
        let files_owner = crate::settings::files::Owner::Space(space.id.clone());
        let bars: Vec<AnyElement> = self.move_bar(&files_owner, cx).into_iter().collect();
        let sheet = self.settings_frame(
            Frame {
                id: "space-settings",
                head,
                query,
                groups,
                foot: None,
                title: active.label(),
                page_key: format!("{active:?}"),
                wide: active == SpaceSection::Roles,
                content,
                bars,
                close: Rc::new(|this: &mut AppView, cx: &mut Context<AppView>| this.close_space_settings(cx)),
                escape_closes: Rc::new(|this: &AppView| this.space_settings.as_ref().is_some_and(|s| !s.overview.notifications_open && s.roles.picker.is_none() && s.members.open.is_none() && !s.webhooks.room_open && !s.files.location_open && s.files.text_preview.is_none() && s.files.bucket_files.is_none()) && this.transfers.move_dialog.is_none() && this.transfers.failures.is_none()),
            },
            window,
            cx,
        );
        Some(div().absolute().top_0().left_0().child(sheet).children(self.default_notifications_menu(cx)).children(self.role_color_picker(window, cx)).children(self.members_menus(&space, cx)).children(self.webhook_room_menu(webhooks::Holder::Space, &webhooks::webhook_rooms(&space), cx)).children(self.location_menu(&files_owner, cx)).children(self.files_dialogs(&files_owner, window, cx)).children(self.transfer_dialogs(window, cx)).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_follow_permissions() {
        use SpaceSection::*;
        // Anyone gets the emojis and stickers.
        assert_eq!(settings_sections(0), vec![Emojis, Stickers]);
        // An Administrator, or the owner, gets every section.
        assert_eq!(settings_sections(u32::MAX), vec![Overview, Roles, Members, Invites, Bans, Emojis, Stickers, Webhooks, Storage, Attachments]);
        // Managing a Space's files alone opens its attachments.
        assert_eq!(settings_sections(flag::MANAGE_SPACE_ATTACHMENTS), vec![Emojis, Stickers, Attachments]);
        assert_eq!(settings_sections(flag::BAN_MEMBERS | flag::MANAGE_INVITES), vec![Invites, Bans, Emojis, Stickers]);
    }

    #[test]
    fn space_settings_room_settings_and_create_room_open_with_their_field_focused() {
        // The opener's body, from its name to its closing brace (a Windows checkout has CRLF).
        let opener = |src: &str, name: &str| -> String {
            let src = src.replace("\r\n", "\n");
            let from = &src[src.find(name).unwrap()..];
            from[..from.find("\n    }\n").unwrap()].to_string()
        };
        assert!(opener(include_str!("mod.rs"), "fn open_space_settings_screen(").contains("self.focus_when_drawn(&query, cx);"));
        assert!(opener(include_str!("room.rs"), "fn open_room_settings(").contains("self.focus_when_drawn(&query, cx);"));
        assert!(opener(include_str!("../shell/sidebar_menus.rs"), "fn open_create_room(").contains("self.focus_when_drawn(&name, cx);"));
        // The app focuses it as it next draws, before anything is drawn.
        let render = opener(include_str!("../shell/mod.rs"), "fn render(&mut self, window: &mut Window, cx: &mut Context<Self>)");
        assert!(render.contains("if let Some(f) = self.focus_soon.take() {\n            f.focus(window);"));
    }

    #[test]
    fn groups_drop_what_is_empty() {
        use SpaceSection::*;
        let got = group_sections(&[Emojis, Stickers, Attachments]);
        assert_eq!(got, vec![("space_group_space", vec![Emojis, Stickers]), ("space_group_apps_data", vec![Attachments])]);
    }
}
