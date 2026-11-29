//! A Space's Bans (SpaceBans.svelte), for whoever may list them (Ban Members): each banned user with why, who banned
//! them and when, and Unban; a page at a time, from the first each time the section opens, kept current by the ban
//! events (store/bans.rs). Who banned them is a member the Space has loaded, or else their public profile, asked
//! about once each, four at a time, as the reactions dialog asks about who reacted.
use std::collections::{HashMap, HashSet};

use gpui::{AnyElement, AppContext, Context, FontWeight, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px};
use serde_json::Value;

use crate::i18n::{t, tv};
use crate::model::Space;
use crate::settings::recipes;
use crate::shell::AppView;
use crate::store::bans::SpaceBan;
use crate::theme::{faces, theme};
use crate::ui::{self, Size, Variant, toast::Kind};

/// How many profiles of who banned someone are asked about at once.
const AT_ONCE: usize = 4;

#[derive(Default)]
pub struct BansForm {
    pub loading: usize,
    pub failed: bool,
    pub unbanning: HashSet<String>,
    /// Who banned someone, asked about: their name and username, or none for one the API couldn't give.
    pub profiles: HashMap<String, Option<(String, String)>>,
    pub asked: HashSet<String>,
    pub waiting: Vec<String>,
    pub asking: usize,
}

fn name_of(ban: &SpaceBan) -> String {
    ban.user.alias.clone().unwrap_or_else(|| ban.user.username.clone())
}

impl AppView {
    fn bans_form(&mut self) -> Option<&mut BansForm> {
        self.space_settings.as_mut().map(|s| &mut s.bans)
    }

    /// load: anew each time it opens, or the next page.
    pub(crate) fn load_space_bans(&mut self, space: &str, fresh: bool, cx: &mut Context<Self>) {
        if let Some(f) = self.bans_form() {
            f.loading += 1;
            f.failed = false;
        }
        let view = cx.entity().downgrade();
        crate::store::store(cx).update(cx, |s, cx| {
            s.load_bans(space, fresh, cx, move |_, err, cx| {
                let _ = view.update(cx, |this, cx| {
                    if let Some(f) = this.bans_form() {
                        f.loading = f.loading.saturating_sub(1);
                        f.failed = err.is_some();
                    }
                    if let Some(e) = err {
                        this.toast(crate::api::api_error(&e, &t("space_bans_load_failed")), Kind::Error, cx);
                    }
                    cx.notify();
                });
            })
        });
    }

    fn unban(&mut self, space: &Space, ban: &SpaceBan, cx: &mut Context<Self>) {
        let (sid, uid, name) = (ban.space_id.clone(), ban.user_id.clone(), name_of(ban));
        let lifted = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let seen = lifted.clone();
        let done_name = name.clone();
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || match crate::api::request("DELETE", &format!("/api/spaces/{sid}/bans/{uid}"), None, crate::api::ANSWER_MS) {
            Ok(_) => {
                seen.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(Some((tv("space_bans_unbanned", &[("name", done_name.clone().into())]), Kind::Success)))
            }
            Err(e) => {
                // A ban lifted meanwhile from elsewhere is gone from the list too.
                if e.downcast_ref::<crate::api::ApiError>().is_some_and(|a| a.status == 404) {
                    seen.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                Err(crate::api::api_error(&e, &t("space_bans_unban_failed")))
            }
        });
        self.confirm_action(tv("space_bans_unban_confirm", &[("name", name.into()), ("space", space.name.clone().into())]), t("space_bans_unban"), t("space_bans_unban_busy"), run, cx);
        let (sid, uid) = (ban.space_id.clone(), ban.user_id.clone());
        if let Some(c) = self.confirm.as_mut() {
            c.then = Some(std::rc::Rc::new(move |_, _, cx| {
                if lifted.load(std::sync::atomic::Ordering::SeqCst) {
                    crate::store::store(cx).update(cx, |s, cx| {
                        s.ban_lifted(&sid, &uid);
                        cx.notify();
                    });
                }
            }));
        }
    }

    /// askNext: the next profiles of who banned someone, AT_ONCE at a time.
    fn ask_banners(&mut self, cx: &mut Context<Self>) {
        loop {
            let Some(f) = self.bans_form() else { return };
            if f.asking >= AT_ONCE || f.waiting.is_empty() {
                return;
            }
            let user = f.waiting.remove(0);
            f.asking += 1;
            cx.spawn(async move |this, cx| {
                let path = format!("/api/users/{user}");
                let res = cx.background_spawn(async move { crate::api::get::<Value>(&path) }).await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(f) = this.bans_form() {
                        f.asking -= 1;
                        let profile = res.ok().and_then(|v| {
                            let username = v["username"].as_str()?.to_string();
                            Some((v["alias"].as_str().map(str::to_string).unwrap_or_else(|| username.clone()), username))
                        });
                        f.profiles.insert(user.clone(), profile);
                    }
                    this.ask_banners(cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub(crate) fn bans_section(&mut self, space: &Space, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let mut out = vec![recipes::note(t("space_bans_note"), cx).into_any_element()];
        let list = crate::store::store(cx).read(cx).bans.lists.get(&space.id).cloned();
        let Some(f) = self.space_settings.as_ref().map(|s| &s.bans) else { return out };
        let loading = f.loading > 0;
        let Some(list) = list.filter(|l| !(l.bans.is_empty() && loading)) else {
            out.push(div().flex().flex_col().gap(px(8.)).children((0..3).map(|i| recipes::skeleton(SharedString::from(format!("ban-sk-{i}")), 64., cx))).into_any_element());
            return out;
        };
        if list.bans.is_empty() && !list.more {
            out.push(div().flex().flex_col().items_center().justify_center().py(px(56.)).text_color(th.c.ink2).child(ui::lucide("ban", 36., th.c.ink2)).child(div().mt(px(12.)).text_size(px(14.)).child(t("space_bans_empty"))).into_any_element());
            return out;
        }
        // Who banned them: a member the Space has loaded, else asked about once.
        let members: HashMap<String, (String, String)> = space
            .members
            .iter()
            .filter_map(|m| {
                let u = space.users.iter().find(|u| u.id == m.user_id)?;
                Some((u.id.clone(), (m.alias.clone().or_else(|| u.alias.clone()).unwrap_or_else(|| u.username.clone()), u.username.clone())))
            })
            .collect();
        let unknown: Vec<String> = list.bans.iter().map(|b| b.banned_by.clone()).filter(|id| !members.contains_key(id) && crate::common::is_uuid(id)).collect();
        if let Some(f) = self.bans_form() {
            for id in unknown {
                if f.asked.insert(id.clone()) {
                    f.waiting.push(id);
                }
            }
        }
        self.ask_banners(cx);
        let Some(f) = self.space_settings.as_ref().map(|s| &s.bans) else { return out };
        let (unbanning, profiles, failed) = (f.unbanning.clone(), f.profiles.clone(), f.failed);
        let rows: Vec<AnyElement> = list
            .bans
            .iter()
            .map(|ban| {
                let banner = members.get(&ban.banned_by).cloned().or_else(|| profiles.get(&ban.banned_by).cloned().flatten());
                let by = match &banner {
                    Some((name, _)) => tv("space_bans_banned_by", &[("who", "known".into()), ("name", name.clone().into())]),
                    None => tv("space_bans_banned_by", &[("who", "unknown".into()), ("name", "".into())]),
                };
                let at = crate::i18n::parse_rfc3339(&ban.created_at).map(crate::i18n::format_date_time_numeric).unwrap_or_default();
                let (sp, b) = (space.clone(), ban.clone());
                let busy = unbanning.contains(&ban.user_id);
                let mut unban = ui::button(SharedString::from(format!("unban-{}", ban.user_id)), t("space_bans_unban"), Variant::Secondary, Size::Sm, busy, cx);
                if !busy {
                    unban = unban.on_click(cx.listener(move |this, _, _, cx| this.unban(&sp, &b, cx)));
                }
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(10.))
                    .child(ui::avatar::avatar(SharedString::from(format!("ban-av-{}", ban.user_id)), crate::common::avatar_url(ban.user.avatar.as_deref()), &ban.user.username, 32.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(div().flex().min_w_0().items_baseline().gap(px(6.)).child(div().truncate().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(name_of(ban))).child(div().truncate().text_size(px(12.)).text_color(th.c.ink2).child(format!("@{}", ban.user.username))))
                            .child(match ban.reason.clone().filter(|r| !r.is_empty()) {
                                Some(r) => div().mt(px(2.)).font_family(faces::CONTENT).text_size(px(12.)).text_color(th.c.ink).child(r),
                                None => div().mt(px(2.)).italic().text_size(px(12.)).text_color(th.c.ink2).child(t("space_bans_no_reason")),
                            })
                            .child(div().mt(px(4.)).text_size(px(11.)).text_color(th.c.ink2).child(format!("{by}  ·  {at}"))),
                    )
                    .child(unban)
                    .into_any_element()
            })
            .collect();
        out.push(recipes::group(None, None, false, rows, cx));
        if list.more {
            let sid = space.id.clone();
            let label = if loading { t("space_bans_loading") } else if failed { t("space_bans_retry") } else { t("space_bans_load_more") };
            let mut more = ui::button("bans-more", label, Variant::Secondary, Size::Md, loading, cx).w_full();
            if !loading {
                more = more.on_click(cx.listener(move |this, _, _, cx| this.load_space_bans(&sid, false, cx)));
            }
            out.push(div().child(more).into_any_element());
        }
        out
    }
}

#[allow(unused_imports)]
use FluentBuilder as _;
