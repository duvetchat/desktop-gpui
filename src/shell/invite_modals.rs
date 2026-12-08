//! SpaceInviteModal.svelte and BotInviteModal.svelte: what one of Duvet's own links opens (openDuvetLink), from its
//! button in a message's text, its card or its menu. Space invite shows the invite's Space, then Join Space, which joins
//! it (a toast says so) and stays open, saying the user is in. Add a bot to a Space shows the bot, then the Spaces the
//! user can add it to (Manage Bots in them): a press adds it there and closes. Each closes the pins list and a thread
//! first, as what a preview opens elsewhere does (onOpenElsewhere).
use gpui::{AnyElement, AppContext, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, px, relative};

use crate::i18n::{t, tv};
use crate::settings::developer::BotUser;
use crate::shell::AppView;
use crate::shell::add_space::{InviteInfo, code_segment};
use crate::store::store;
use crate::theme::{Theme, mix_alpha, radius, theme};
use crate::ui::{self, Size, Variant, toast::Kind};

/// Both sheets' width (`max-w-[420px]`).
const WIDTH: f32 = 420.;

pub struct SpaceInvite {
    pub code: String,
    pub invite: Option<InviteInfo>,
    pub loading: bool,
    /// The invite didn't load (notFound).
    pub not_found: bool,
    pub joining: bool,
    pub joined: bool,
    /// The API's refusal of the join, or its fallback.
    pub error: Option<String>,
}

pub struct BotInvite {
    pub bot: String,
    pub user: Option<BotUser>,
    pub loading: bool,
    /// Why the bot can't be shown: its words' key, drawn in the app's language of the moment.
    pub error: Option<&'static str>,
    pub adding: bool,
}

/// spinnerClass("lg") in the second ink, as Join a Space's.
fn loading(id: &'static str, th: &Theme) -> AnyElement {
    div().py(px(32.)).flex().items_center().justify_center().child(ui::spinner(id, 24., mix_alpha(th.c.ink2, 0.25), th.c.ink2)).into_any_element()
}

/// A line at the sheet's middle (`py-4 text-center text-[13px]`).
fn centred(words: String, ink: gpui::Hsla) -> AnyElement {
    div().py(px(16.)).text_center().text_size(px(13.)).text_color(ink).child(words).into_any_element()
}

/// A Space's or a bot's initial, as its tile shows it.
pub(crate) fn initial(name: &str) -> String {
    name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()
}

impl AppView {
    /// openSpaceInvite: Space invite on the code, which loads.
    pub(crate) fn open_space_invite(&mut self, code: &str, cx: &mut Context<Self>) {
        self.pins_panel = None;
        self.thread = None;
        self.space_invite = Some(SpaceInvite { code: code.to_string(), invite: None, loading: true, not_found: false, joining: false, joined: false, error: None });
        cx.notify();
        let code = code.to_string();
        cx.spawn(async move |this, cx| {
            let ask = code.clone();
            let res = cx.background_spawn(async move { crate::api::get::<InviteInfo>(&format!("/api/invites/{}", code_segment(&ask).ok_or_else(|| anyhow::anyhow!("no invite"))?)) }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(s) = this.space_invite.as_mut().filter(|s| s.code == code) else { return };
                s.loading = false;
                match res {
                    Ok(info) => s.invite = Some(info),
                    Err(_) => s.not_found = true,
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// handleJoin: joins the Space, which comes with the gateway's SPACE_CREATE; the sheet stays, saying the user is in.
    fn join_space_invite(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.space_invite.as_mut() else { return };
        if s.joining {
            return;
        }
        s.joining = true;
        s.error = None;
        let code = s.code.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let ask = code.clone();
            let res = cx.background_spawn(async move { crate::api::request("POST", &format!("/api/invites/{}/join", code_segment(&ask).ok_or_else(|| anyhow::anyhow!("no invite"))?), None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(s) = this.space_invite.as_mut().filter(|s| s.code == code) else { return };
                s.joining = false;
                match res {
                    Ok(_) => {
                        s.joined = true;
                        this.toast(t("people_space_invite_joined"), Kind::Success, cx);
                    }
                    Err(e) => s.error = Some(crate::api::api_error(&e, &t("people_join_failed"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// openBotInvite: Add a bot to a Space on the bot, which loads: a user who isn't a bot is no bot to add.
    pub(crate) fn open_bot_invite(&mut self, bot: &str, cx: &mut Context<Self>) {
        self.pins_panel = None;
        self.thread = None;
        self.bot_invite = Some(BotInvite { bot: bot.to_string(), user: None, loading: true, error: None, adding: false });
        cx.notify();
        let (bot, path) = (bot.to_string(), format!("/api/users/{bot}"));
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::get::<BotUser>(&path) }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(b) = this.bot_invite.as_mut().filter(|b| b.bot == bot) else { return };
                b.loading = false;
                match res {
                    Ok(user) if user.is_bot => b.user = Some(user),
                    Ok(_) => b.error = Some("people_bot_invite_not_bot"),
                    Err(_) => b.error = Some("people_bot_invite_not_found"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// handleAdd: the bot added to the Space, a toast saying where, and the sheet closes; a refusal is a toast.
    fn add_invited_bot(&mut self, space: &str, cx: &mut Context<Self>) {
        let Some(b) = self.bot_invite.as_mut() else { return };
        if b.adding {
            return;
        }
        b.adding = true;
        let (bot, space) = (b.bot.clone(), space.to_string());
        cx.notify();
        let path = format!("/api/spaces/{space}/bots/{bot}");
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::request("POST", &path, None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(b) = this.bot_invite.as_mut().filter(|b| b.bot == bot) {
                    b.adding = false;
                }
                match res {
                    Ok(_) => {
                        let name = store(cx).read(cx).state.space(&space).map(|s| s.name.clone());
                        let words = match name {
                            Some(space) => tv("people_bot_invite_added", &[("space", space.into())]),
                            None => t("people_bot_invite_added_unnamed"),
                        };
                        this.toast(words, Kind::Success, cx);
                        if this.bot_invite.as_ref().is_some_and(|b| b.bot == bot) {
                            this.bot_invite = None;
                        }
                    }
                    Err(e) => this.toast(crate::api::api_error(&e, &t("people_bot_invite_failed")), Kind::Error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn space_invite_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = self.space_invite.as_ref()?;
        let th = theme(cx).clone();
        let mut body = vec![];
        if s.loading {
            body.push(loading("space-invite-loading", &th));
        } else if s.not_found {
            body.push(centred(t("people_invite_not_found"), th.c.danger));
        } else if let Some(invite) = &s.invite {
            let count = tv("people_space_invite_member_count", &[("count", invite.member_count.into())]);
            body.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .p(px(12.))
                    .rounded(radius::CARD)
                    .bg(th.c.card)
                    .shadow(th.shadow.raised.clone())
                    .child(div().size(px(48.)).flex_none().flex().items_center().justify_center().rounded(px(13.)).bg(th.c.chosen).text_color(th.c.chosen_ink).text_size(px(18.)).line_height(px(28.)).font_weight(FontWeight::BOLD).child(initial(&invite.space_name)))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(invite.space_name.clone()))
                            .children((!invite.description.is_empty()).then(|| div().line_clamp(2).text_ellipsis().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(invite.description.clone())))
                            .child(
                                div()
                                    .mt(px(2.))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(div().size(px(8.)).flex_none().rounded_full().bg(th.c.alive))
                                    .child(div().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(count)),
                            ),
                    )
                    .into_any_element(),
            );
            // ERROR_NOTE: a refusal, a tinted block.
            if let Some(error) = s.error.clone() {
                body.push(div().px(px(12.)).py(px(8.)).rounded(radius::CONTROL).bg(mix_alpha(th.c.danger, 0.1)).text_size(px(13.)).line_height(relative(1.35)).text_color(th.c.danger).child(error).into_any_element());
            }
            body.push(if s.joined {
                div().h(px(34.)).w_full().flex().items_center().justify_center().rounded(radius::CONTROL).bg(th.c.chosen).text_color(th.c.chosen_ink).text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(t("people_space_invite_in")).into_any_element()
            } else {
                let words = if s.joining { t("people_join_joining") } else { t("people_space_invite_join") };
                ui::button("space-invite-join", words, Variant::Primary, Size::Md, s.joining, cx).w_full().on_click(cx.listener(|this, _, _, cx| this.join_space_invite(cx))).into_any_element()
            });
        }
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts { title: t("people_space_invite_title").into(), description: None, body, foot: vec![], width: WIDTH, lead: None, close_outside: true },
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.space_invite = None;
                        cx.notify();
                    });
                },
                window,
                cx,
            )
            .into_any_element(),
        )
    }

    pub(crate) fn bot_invite_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let b = self.bot_invite.as_ref()?;
        let th = theme(cx).clone();
        let mut body = vec![];
        if b.loading {
            body.push(loading("bot-invite-loading", &th));
        } else if let Some(error) = b.error {
            body.push(centred(t(error), th.c.danger));
        } else if let Some(user) = &b.user {
            body.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(ui::avatar::avatar(SharedString::from(format!("bot-invite-{}", user.id)), crate::common::avatar_url(user.avatar.as_deref()), &user.username, 40.))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().truncate().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(user.username.clone()))
                            .child(div().flex_none().px(px(6.)).py(px(2.)).rounded(px(5.)).bg(th.c.secondary_fill).text_color(th.c.ink2).text_size(px(9.5)).line_height(px(9.5)).font_weight(FontWeight::BOLD).child(t("people_tag_bot"))),
                    )
                    .into_any_element(),
            );
            body.push(div().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(t("people_bot_invite_pick")).into_any_element());
            // The Spaces the user can add a bot to: the API takes Manage Bots in the Space.
            let st = store(cx).read(cx).state.clone();
            let spaces: Vec<_> = st.spaces.iter().filter(|s| crate::permissions::has_space_permission(s, crate::permissions::flag::MANAGE_BOTS)).collect();
            let (adding, hover) = (b.adding, th.c.hover);
            let mut list = div().id("bot-invite-spaces").mx(px(-4.)).px(px(4.)).max_h(px(192.)).flex().flex_col().gap(px(2.)).overflow_y_scroll();
            for space in &spaces {
                let id = space.id.clone();
                let mut row = div()
                    .id(SharedString::from(format!("bot-invite-space-{id}")))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(12.))
                    .px(px(8.))
                    .py(px(6.))
                    .child(div().size(px(32.)).flex_none().flex().items_center().justify_center().rounded(radius::TILE).bg(th.c.chosen).text_color(th.c.chosen_ink).text_size(px(14.)).font_weight(FontWeight::BOLD).child(initial(&space.name)))
                    .child(div().truncate().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(space.name.clone()));
                row = if adding { row.opacity(0.45) } else { row.cursor_pointer().hover(move |s| s.bg(hover)).on_click(cx.listener(move |this, _, _, cx| this.add_invited_bot(&id, cx))) };
                list = list.child(row);
            }
            body.push(list.into_any_element());
            if st.spaces.is_empty() {
                body.push(centred(t("people_bot_invite_no_spaces"), th.c.ink2));
            } else if spaces.is_empty() {
                body.push(centred(t("people_bot_invite_no_permission"), th.c.ink2));
            }
        }
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts { title: t("people_bot_invite_title").into(), description: None, body, foot: vec![], width: WIDTH, lead: None, close_outside: true },
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.bot_invite = None;
                        cx.notify();
                    });
                },
                window,
                cx,
            )
            .into_any_element(),
        )
    }
}
