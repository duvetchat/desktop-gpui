//! lib/moderation.ts and BanDialog: what the user may do to a member of a Space from a menu or a profile (canModerate:
//! kick them, ban them, both or neither), the kick asked first, and the ban's dialog with its optional reason, 512
//! characters at most once trimmed. A refusal shows the API's reason in a toast; the ban's dialog stays with what was
//! typed, to try again or cancel.
use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable, FontWeight, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, px, relative,
};

use crate::i18n::{t, tv};
use crate::model::Space;
use crate::permissions::{can_moderate, flag};
use crate::shell::AppView;
use crate::theme::{faces, theme};
use crate::ui::{self, Size, Variant, message_box::{MessageBox, MessageBoxEvent}, toast::Kind};

pub const REASON_MAX: usize = 512;

/// A member of a Space, as a kick or a ban takes them.
#[derive(Clone, Debug, PartialEq)]
pub struct ModerationTarget {
    pub space_id: String,
    pub space_name: String,
    pub user_id: String,
    /// Their member ID, which a kick goes by.
    pub member_id: Option<String>,
    /// Their name as the Space shows it (MemberOnSidebar.username: their alias there, else their account name).
    pub name: String,
}

/// moderationOf: the target, and whether a kick (which needs their member ID) and a ban are the user's; None for neither.
pub fn moderation_of(space: &Space, user_id: &str, member_id: Option<&str>, username: &str) -> Option<(ModerationTarget, bool, bool)> {
    let kick = member_id.is_some() && can_moderate(space, user_id, flag::KICK_MEMBERS);
    let ban = can_moderate(space, user_id, flag::BAN_MEMBERS);
    if !kick && !ban {
        return None;
    }
    let target = ModerationTarget {
        space_id: space.id.clone(),
        space_name: space.name.clone(),
        user_id: user_id.to_string(),
        member_id: member_id.map(str::to_string),
        name: username.to_string(),
    };
    Some((target, kick, ban))
}

/// The ban being asked: who, and the reason's box.
pub struct BanAsk {
    pub target: ModerationTarget,
    pub reason: Entity<MessageBox>,
    pub banning: bool,
}

/// The reason's length as the API counts it: trimmed, each code point one.
pub fn reason_length(reason: &str) -> usize {
    reason.trim().chars().count()
}

impl AppView {
    /// kickFromSpace: asks, then kicks; the Space's events take them out of its lists.
    pub(crate) fn kick_from_space(&mut self, target: ModerationTarget, cx: &mut Context<Self>) {
        let Some(member) = target.member_id.clone() else { return };
        let path = format!("/api/spaces/{}/members/{member}", target.space_id);
        let name = target.name.clone();
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || {
            Ok(Some(match crate::api::request("DELETE", &path, None, crate::api::ANSWER_MS) {
                Ok(_) => (tv("mod_kick_done", &[("name", name.clone().into())]), Kind::Success),
                Err(e) => (crate::api::api_error(&e, &t("mod_kick_failed")), Kind::Error),
            }))
        });
        self.confirm_action(
            tv("mod_kick_confirm", &[("name", target.name.clone().into()), ("space", target.space_name.clone().into())]),
            t("mod_kick_confirm_button"),
            t("mod_kick_busy"),
            run,
            cx,
        );
    }

    /// transferSpace: asks whether to hand the Space on to them (Transfer ownership, its owner's alone), then does. The
    /// Space takes its new owner from the API's answer at once, as the SPACE_UPDATE that follows brings it to every
    /// member; a refusal shows the API's reason in a toast.
    pub(crate) fn transfer_space(&mut self, space_id: String, space_name: String, user: String, name: String, cx: &mut Context<Self>) {
        let saved: std::sync::Arc<std::sync::Mutex<Option<serde_json::Value>>> = Default::default();
        let (path, slot) = (format!("/api/spaces/{space_id}/owner"), saved.clone());
        let (who, place) = (name.clone(), space_name.clone());
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || {
            let body = serde_json::json!({ "user_id": user });
            Ok(Some(match crate::api::request("PUT", &path, Some(&body), crate::api::ANSWER_MS) {
                Ok(space) => {
                    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(space);
                    (tv("space_transfer_done", &[("name", who.clone().into()), ("space", place.clone().into())]), Kind::Success)
                }
                Err(e) => (crate::api::api_error(&e, &t("space_transfer_failed")), Kind::Error),
            }))
        });
        self.confirm_action(
            tv("space_transfer_confirm", &[("name", name.into()), ("space", space_name.into())]),
            t("space_transfer"),
            t("space_transfer_busy"),
            run,
            cx,
        );
        if let Some(c) = self.confirm.as_mut() {
            c.then = Some(std::rc::Rc::new(move |_, _, cx| {
                let Some(space) = saved.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
                let owner = space.get("owner_id").cloned().unwrap_or_default();
                let update = serde_json::json!({ "id": space_id, "owner_id": owner });
                crate::store::store(cx).update(cx, |s, cx| s.apply_local("SPACE_UPDATE", &update, cx));
            }));
        }
    }

    /// banRequest: opens the ban's dialog for them, its reason empty and focused.
    pub(crate) fn ask_ban(&mut self, target: ModerationTarget, window: &mut Window, cx: &mut Context<Self>) {
        let reason = cx.new(|cx| {
            let mut b = MessageBox::new(cx, t("mod_ban_reason_placeholder"));
            b.area = true;
            b
        });
        cx.subscribe(&reason, |this, _, ev: &MessageBoxEvent, cx| match ev {
            MessageBoxEvent::Submitted => this.ban(cx),
            MessageBoxEvent::Escape => {
                if this.ban_ask.as_ref().is_some_and(|b| !b.banning) {
                    this.ban_ask = None;
                }
                cx.notify();
            }
            _ => cx.notify(),
        })
        .detach();
        let handle = reason.read(cx).focus_handle(cx);
        window.focus(&handle);
        self.ban_ask = Some(BanAsk { target, reason, banning: false });
        cx.notify();
    }

    fn ban(&mut self, cx: &mut Context<Self>) {
        let Some(ask) = self.ban_ask.as_mut() else { return };
        let reason = ask.reason.read(cx).text().trim().to_string();
        if ask.banning || reason.chars().count() > REASON_MAX {
            return;
        }
        ask.banning = true;
        let target = ask.target.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let path = format!("/api/spaces/{}/bans/{}", target.space_id, target.user_id);
            let body = if reason.is_empty() { serde_json::json!({}) } else { serde_json::json!({ "reason": reason }) };
            let res = cx.background_spawn(async move { crate::api::request("PUT", &path, Some(&body), crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(answer) => {
                        this.ban_ask = None;
                        // The Space's list of bans has them at once (banAdded), if it's loaded.
                        if let Ok(ban) = serde_json::from_value::<crate::store::bans::SpaceBan>(answer) {
                            crate::store::store(cx).update(cx, |s, cx| {
                                s.ban_added(ban);
                                cx.notify();
                            });
                        }
                        this.toast(tv("mod_ban_done", &[("name", target.name.clone().into())]), Kind::Success, cx);
                    }
                    Err(e) => {
                        if let Some(a) = this.ban_ask.as_mut() {
                            a.banning = false;
                        }
                        this.toast(crate::api::api_error(&e, &t("mod_ban_failed")), Kind::Error, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn ban_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ask = self.ban_ask.as_ref()?;
        let th = theme(cx).clone();
        let banning = ask.banning;
        let length = reason_length(ask.reason.read(cx).text());
        let too_long = length > REASON_MAX;
        let focused = ask.reason.read(cx).focus_handle(cx).is_focused(window);
        let label = div()
            .flex()
            .items_baseline()
            .justify_between()
            .gap(px(8.))
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(th.c.ink2)
            .child(div().flex().child(t("mod_ban_reason_label").split('<').next().unwrap_or("").trim_end().to_string()).child(div().ml(px(3.)).font_weight(FontWeight::NORMAL).child(rich_muted(&t("mod_ban_reason_label")))))
            .child(div().when(too_long, |d| d.text_color(th.c.danger)).child(tv("mod_ban_reason_count", &[("count", length.into()), ("max", REASON_MAX.into())])));
        // fieldClass("area"): its hairline a border inside its box, its fill within it and its padding 1 px less; focused,
        // the accent's border inside a 3 px tint, round the border (#800).
        let area = div()
            .relative()
            .w_full()
            .min_h(px(73.))
            .px(px(11.))
            .py(px(7.))
            .rounded(px(12.))
            .border_1()
            .border_color(if focused { th.c.accent } else { th.c.line })
            .child(ui::padding_fill(th.c.sunk, px(11.)))
            .when(focused, |d| d.child(ui::ring(3., th.c.accent_tint, px(12.)).inset(px(-4.))))
            .font_family(faces::SANS)
            .text_size(px(13.5))
            .line_height(relative(1.4))
            .text_color(th.c.ink)
            .when(banning, |d| d.opacity(0.6))
            .child(ask.reason.clone());
        let mut body = vec![div().flex().flex_col().gap(px(6.)).child(label).child(area).into_any_element()];
        if too_long {
            body.push(div().text_size(px(12.)).line_height(relative(1.35)).text_color(th.c.danger).child(tv("mod_ban_reason_too_long", &[("max", REASON_MAX.into())])).into_any_element());
        }
        let cancel = ui::button("ban-cancel", t("mod_ban_cancel"), Variant::Quiet, Size::Md, banning, cx).on_click(cx.listener(|this, _, _, cx| {
            if this.ban_ask.as_ref().is_some_and(|b| !b.banning) {
                this.ban_ask = None;
                cx.notify();
            }
        }));
        let go = ui::button("ban-go", if banning { t("mod_ban_banning") } else { t("mod_ban_confirm") }, Variant::Danger, Size::Md, banning || too_long, cx)
            .min_w(px(80.))
            .on_click(cx.listener(|this, _, _, cx| this.ban(cx)));
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts {
                    title: tv("mod_ban_title", &[("name", ask.target.name.clone().into())]).into(),
                    description: Some(tv("mod_ban_description", &[("space", ask.target.space_name.clone().into())]).into()),
                    body,
                    foot: vec![div().flex_1().into_any_element(), cancel.into_any_element(), go.into_any_element()],
                    width: 440.,
                    lead: None,
                    close_outside: true,
                },
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if this.ban_ask.as_ref().is_some_and(|b| !b.banning) {
                            this.ban_ask = None;
                            cx.notify();
                        }
                    });
                },
                window,
                cx,
            )
            .into_any_element(),
        )
    }
}

/// The `<muted>` part of a Rich message (mod_ban_reason_label's "(optional)").
fn rich_muted(s: &str) -> String {
    s.split_once("<muted>").and_then(|(_, r)| r.split_once("</muted>")).map(|(m, _)| m.to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_counts_code_points_once_trimmed() {
        assert_eq!(reason_length("  héllo 👋  "), 7);
        assert_eq!(reason_length(""), 0);
    }

    #[test]
    fn the_label_reads_its_muted_part() {
        assert_eq!(rich_muted("Reason <muted>(optional)</muted>"), "(optional)");
    }
}
