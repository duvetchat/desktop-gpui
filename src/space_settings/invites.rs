//! A Space's Invites (SpaceSettingsScreen.svelte's "invites"): the invites that still work, each with its code, its
//! room, who made it and when it expires, revoked after asking; loaded each time the section opens.
use gpui::{AnyElement, AppContext, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px};
use serde::Deserialize;

use crate::i18n::{t, tv};
use crate::model::Space;
use crate::settings::recipes;
use crate::shell::AppView;
use crate::theme::{faces, theme};
use crate::ui::{self, LitHover, focus::FocusStop, toast::Kind};

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct InviteLink {
    pub id: String,
    pub code: String,
    pub room_id: String,
    pub created_by: String,
    pub created_at: String,
    /// When it stops working; none for one that works until it's revoked.
    pub expires_at: Option<String>,
}

/// inviteCreator: who made it, as the Space names them.
pub fn invite_creator(space: &Space, user: &str) -> String {
    space.users.iter().find(|u| u.id == user).map(|u| u.alias.clone().unwrap_or_else(|| u.username.clone())).unwrap_or_else(|| t("space_unknown_user"))
}

impl AppView {
    /// loadSpaceInvites: as the section opens.
    pub(crate) fn load_space_invites(&mut self, space: &str, cx: &mut Context<Self>) {
        if let Some(s) = self.space_settings.as_mut() {
            s.invites = None;
        }
        let path = format!("/api/spaces/{space}/invites");
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::get::<Vec<InviteLink>>(&path) }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(list) => {
                        if let Some(s) = this.space_settings.as_mut() {
                            s.invites = Some(list);
                        }
                    }
                    Err(e) => {
                        if let Some(s) = this.space_settings.as_mut() {
                            s.invites = Some(vec![]);
                        }
                        this.toast(crate::api::api_error(&e, &t("space_invites_load_failed")), Kind::Error, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn revoke_invite(&mut self, space: &str, invite: &InviteLink, cx: &mut Context<Self>) {
        let path = format!("/api/spaces/{space}/invites/{}", invite.id);
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || crate::api::request("DELETE", &path, None, crate::api::ANSWER_MS).map(|_| None).map_err(|e| crate::api::api_error(&e, &t("space_invites_load_failed"))));
        self.confirm_action(t("space_invite_revoke_confirm"), t("space_invite_revoke"), t("space_invite_revoke_busy"), run, cx);
        let id = invite.id.clone();
        if let Some(c) = self.confirm.as_mut() {
            c.then = Some(std::rc::Rc::new(move |this, ok, _| {
                if let (true, Some(list)) = (ok, this.space_settings.as_mut().and_then(|s| s.invites.as_mut())) {
                    list.retain(|i| i.id != id);
                }
            }));
        }
    }

    pub(crate) fn invites_section(&mut self, space: &Space, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let mut out = vec![recipes::note(t("space_invites_note"), cx).into_any_element()];
        let Some(list) = self.space_settings.as_ref().map(|s| s.invites.clone()) else { return out };
        let Some(list) = list else {
            out.push(div().flex().flex_col().gap(px(8.)).children((0..3).map(|i| recipes::skeleton(SharedString::from(format!("inv-sk-{i}")), 56., cx))).into_any_element());
            return out;
        };
        if list.is_empty() {
            out.push(div().flex().flex_col().items_center().justify_center().py(px(56.)).text_color(th.c.ink2).child(ui::lucide("link-2", 36., th.c.ink2)).child(div().mt(px(12.)).text_size(px(14.5)).child(t("space_invites_empty"))).into_any_element());
            return out;
        }
        let hover = th.c.hover_soft;
        let rows: Vec<AnyElement> = list
            .iter()
            .map(|invite| {
                let room = space.rooms.iter().find(|r| r.id == invite.room_id).map(|r| format!("#{}", r.name)).unwrap_or_else(|| t("space_invite_room_deleted"));
                let expires = match invite.expires_at.as_deref().and_then(crate::i18n::parse_rfc3339) {
                    Some(at) => tv("space_invite_expires", &[("date", crate::i18n::format_date_time_numeric(at).into())]),
                    None => t("space_invite_never_expires"),
                };
                let group = SharedString::from(format!("inv-{}", invite.id));
                let (sid, inv) = (space.id.clone(), invite.clone());
                let danger = th.c.danger;
                let revoke = div()
                    .id(SharedString::from(format!("inv-revoke-{}", invite.id)))
                    .h(px(28.))
                    .px(px(10.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .rounded(crate::theme::radius::TILE)
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(th.c.ink2)
                    .opacity(0.)
                    .group_hover(group.clone(), |s| s.opacity(1.))
                    // group-focus-within: the button is all its group holds that takes the focus.
                    .focus(|s| s.opacity(1.))
                    .cursor_pointer()
                    .lit_hover(move |s| s.bg(crate::theme::mix_alpha(danger, 0.15)).text_color(danger))
                    .tooltip(ui::tooltip::tip(t("space_invite_revoke"), None))
                    .on_click(cx.listener(move |this, _, _, cx| this.revoke_invite(&sid, &inv, cx)))
                    .child(ui::lit_lucide("trash-2", 14., th.c.ink2, danger))
                    .child(t("space_invite_revoke"))
                    .focus_stop(crate::theme::radius::TILE, None);
                div()
                    .id(SharedString::from(format!("inv-row-{}", invite.id)))
                    .group(group)
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(10.))
                    .hover(move |s| s.bg(hover))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(div().truncate().font_family(faces::MONO).text_size(px(14.)).text_color(th.c.ink).child(invite.code.clone()))
                            .child(div().text_size(px(13.)).text_color(th.c.ink2).child(format!("{room}  ·  {}  ·  {expires}", invite_creator(space, &invite.created_by)))),
                    )
                    .child(revoke)
                    .into_any_element()
            })
            .collect();
        out.push(recipes::group(None, None, false, rows, cx));
        out
    }
}

#[allow(unused_imports)]
use FluentBuilder as _;
