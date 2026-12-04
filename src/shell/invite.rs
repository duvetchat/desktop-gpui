//! InviteModal: a room's invite link, made as it opens and again when its expiry changes (30 minutes to 7 days, or
//! never; 7 days by default), with Copy (Copied for 2 s) and when the link expires. A failure says so, with Try again.
use std::time::Duration;

use gpui::{AnyElement, AppContext, ClipboardItem, Context, FontWeight, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px};

use crate::i18n::t;
use crate::i18n_units::{Unit, relative_future, unit_long};
use crate::shell::AppView;
use crate::theme::{faces, theme};
use crate::ui::{self, Size, Variant, select};

/// EXPIRY_OPTIONS: each in seconds, with its span (None: never).
pub const EXPIRY_OPTIONS: [(u64, Option<(u64, Unit)>); 7] = [
    (30 * 60, Some((30, Unit::Minute))),
    (60 * 60, Some((1, Unit::Hour))),
    (6 * 60 * 60, Some((6, Unit::Hour))),
    (12 * 60 * 60, Some((12, Unit::Hour))),
    (24 * 60 * 60, Some((1, Unit::Day))),
    (7 * 24 * 60 * 60, Some((7, Unit::Day))),
    (0, None),
];

pub struct Invite {
    pub space: String,
    pub room: String,
    pub room_name: String,
    pub max_age: u64,
    /// The link and the expiry it was made with.
    pub link: Option<(String, u64)>,
    pub loading: bool,
    pub error: Option<String>,
    pub copied: bool,
    pub request: u64,
}

impl AppView {
    pub(crate) fn open_invite(&mut self, space: &str, room: &str, name: &str, cx: &mut Context<Self>) {
        self.invite = Some(Invite { space: space.into(), room: room.into(), room_name: name.into(), max_age: 7 * 24 * 60 * 60, link: None, loading: false, error: None, copied: false, request: 0 });
        self.make_invite(cx);
    }

    fn make_invite(&mut self, cx: &mut Context<Self>) {
        let Some(inv) = self.invite.as_mut() else { return };
        inv.request += 1;
        let (id, age) = (inv.request, inv.max_age);
        inv.link = None;
        inv.error = None;
        inv.copied = false;
        inv.loading = true;
        let path = format!("/api/spaces/{}/rooms/{}/invites", inv.space, inv.room);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let body = serde_json::json!({ "max_age": age });
            let res = cx.background_spawn(async move { crate::api::request("POST", &path, Some(&body), crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(inv) = this.invite.as_mut().filter(|i| i.request == id) else { return };
                inv.loading = false;
                match res {
                    Ok(v) => {
                        let code = v["code"].as_str().unwrap_or("").to_string();
                        inv.link = Some((format!("{}/invite?code={}", crate::common::DUVET_DOMAIN, urlencoding(&code)), age));
                    }
                    Err(e) => inv.error = Some(crate::api::api_error(&e, &t("people_invite_failed"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn copy_invite(&mut self, cx: &mut Context<Self>) {
        let Some(inv) = self.invite.as_mut() else { return };
        let Some((link, _)) = inv.link.clone() else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(link));
        inv.copied = true;
        let req = inv.request;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(inv) = this.invite.as_mut().filter(|i| i.request == req) {
                    inv.copied = false;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn invite_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let inv = self.invite.as_ref()?;
        let th = theme(cx).clone();
        let locale = crate::i18n::locale();
        let span_name = |s: Option<(u64, Unit)>| s.map(|(n, u)| unit_long(&locale, n, u)).unwrap_or_else(|| t("people_invite_never"));
        let mut body = vec![div().text_size(px(13.)).text_color(th.c.ink).child(t("people_invite_line")).into_any_element()];
        if inv.loading {
            body.push(div().py(px(24.)).flex().justify_center().child(ui::spinner("invite-spinner", 28., th.c.secondary_fill, th.c.accent)).into_any_element());
        } else if let Some(err) = &inv.error {
            body.push(div().py(px(8.)).text_center().text_size(px(13.)).text_color(th.c.danger).child(err.clone()).into_any_element());
            body.push(ui::button("invite-retry", t("dialog_try_again"), Variant::Secondary, Size::Md, false, cx).w_full().on_click(cx.listener(|this, _, _, cx| this.make_invite(cx))).into_any_element());
        } else if let Some((link, age)) = inv.link.clone() {
            let copied = inv.copied;
            body.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .py(px(5.))
                    .pr(px(5.))
                    .pl(px(12.))
                    .rounded(px(12.))
                    .bg(th.c.card)
                    .child(div().min_w_0().flex_1().truncate().font_family(faces::MONO).text_size(px(13.)).text_color(th.c.ink).child(link))
                    .child(
                        ui::button("invite-copy", if copied { t("people_invite_copied") } else { t("people_invite_copy") }, Variant::Primary, Size::Sm, false, cx)
                            .flex_row_reverse()
                            .child(ui::lucide(if copied { "check" } else { "copy" }, 14., th.c.on_accent))
                            .on_click(cx.listener(|this, _, _, cx| this.copy_invite(cx))),
                    )
                    .into_any_element(),
            );
            let span = EXPIRY_OPTIONS.iter().find(|(s, _)| *s == age).and_then(|(_, sp)| *sp);
            let note = match span {
                Some((n, u)) => crate::i18n::tv("people_invite_expires", &[("when", relative_future(&locale, n, u).into())]),
                None => t("people_invite_never_expires"),
            };
            body.push(div().text_size(px(12.)).text_color(th.c.ink2).child(note).into_any_element());
        }
        let mut pills = div().flex().flex_wrap().gap(px(6.));
        for (seconds, span) in EXPIRY_OPTIONS {
            let picked = inv.max_age == seconds;
            pills = pills.child(select::pill(SharedString::from(format!("invite-age-{seconds}")), span_name(span), picked, cx).on_click(cx.listener(move |this, _, _, cx| {
                let changed = this.invite.as_mut().is_some_and(|i| {
                    let c = i.max_age != seconds;
                    i.max_age = seconds;
                    c
                });
                if changed {
                    this.make_invite(cx);
                }
            })));
        }
        body.push(div().flex().flex_col().gap(px(8.)).child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(t("people_invite_expire_after"))).child(pills).into_any_element());
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts { title: t("people_invite_title").into(), description: Some(format!("#{}", inv.room_name).into()), body, foot: vec![], width: 460., lead: None, close_outside: true },
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.invite = None;
                        cx.notify();
                    });
                },
                window,
                cx,
            )
            .when(false, |d| d)
            .into_any_element(),
        )
    }
}

/// encodeURIComponent for an invite's code.
pub(crate) fn urlencoding(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}
