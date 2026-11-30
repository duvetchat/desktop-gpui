//! ConversationView in a pane: its actions in the pane's bar (the call and its menu, a group owner's Add, the members'
//! faces, pins and search) and its body. Conversations are end-to-end encrypted; on this platform the API answers a
//! client without encryption 426 with no minimum (decisions 38 and 39), so the body says so (ConversationUnavailable,
//! UpdateNotice's `no_e2e_here`), as the source's Linux app does before its `desktop-linux` entry.
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use gpui::{
    AnyElement, Context, Corner, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative,
};

use crate::i18n::t;
use crate::model::Conversation;
use crate::shell::AppView;
use crate::store::store;
use crate::theme::theme;
use crate::ui::{self, menu};

impl AppView {
    /// The conversation's actions, as ConversationView hands them to the pane's bar.
    pub(crate) fn conversation_actions(&mut self, conv: &Conversation, leaf: &str, column_open: bool, roomy: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        // Nothing while the user is in a call, places one or one rings them, nor while their own call there still rings
        // from another device.
        let busy = st.active_call.is_some() || crate::store::calls::calling_from_another_device(&conv.id, &st.own_calls_ringing, st.active_call.as_ref());
        let hover = th.c.card;
        let action = |id: String, th: &crate::theme::Theme| {
            div()
                .id(SharedString::from(id))
                .flex()
                .items_center()
                .gap(px(4.))
                .p(px(6.))
                .rounded(px(8.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.c.ink2)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .when(busy, |d| d.opacity(0.4).cursor_not_allowed())
        };
        let id = conv.id.clone();
        let call_open = self.call_menu.as_ref().filter(|(c, _)| c == &id).map(|(_, at)| *at);
        let mut row = div().flex_none().flex().items_center().gap(px(4.));
        // One press on the phone places a voice call; the chevron beside it opens Voice call and Video call (#370).
        let (c1, c2) = (id.clone(), id.clone());
        row = row.child(
            div()
                .flex()
                .gap(px(1.))
                .child(
                    action(format!("call-{id}"), &th)
                        .rounded_r(px(3.))
                        .tooltip(ui::tooltip::tip(t("people_conversation_start_call"), None))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !busy {
                                this.start_conversation_call(&c1, false, cx)
                            }
                        }))
                        .child(ui::lucide("phone", 16., th.c.ink2)),
                )
                .child(
                    action(format!("call-menu-{id}"), &th)
                        .w(px(18.))
                        .px_0()
                        .justify_center()
                        .rounded_l(px(3.))
                        .tooltip(ui::tooltip::tip(t("people_conversation_call_options"), None))
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                            if busy {
                                return;
                            }
                            this.call_menu = if this.call_menu.as_ref().is_some_and(|(c, _)| c == &c2) { None } else { Some((c2.clone(), ev.position())) };
                            cx.notify();
                        }))
                        .child(ui::lucide("chevron-down", 12., th.c.ink2)),
                ),
        );
        if conv.kind == 2 && st.me() == Some(conv.owner_id.as_str()) {
            row = row.child(
                action(format!("add-people-{id}"), &th)
                    .tooltip(ui::tooltip::tip(t("people_group_add_people"), None))
                    .child(ui::lucide("user-plus", 16., th.c.ink2))
                    .child(t("people_group_bar_add")),
            );
        }
        let members = crate::chat::members::conversation_members(conv, &st);
        // A group's column where the pane has room for one; a DM's members, or a narrow pane's, in the popover.
        let title = if conv.kind == 2 { crate::shell::pane::conversation_title(conv, st.me()) } else { t("people_members_title") };
        let column = (conv.kind == 2 && roomy).then_some(true);
        row = row.child(self.members_button_of(members, column, column_open, crate::chat::members::MembersOf::Conversation(id.clone()), title, None, cx));
        row = row.child(ui::icon_button(SharedString::from(format!("pins-{leaf}")), "pin", ui::Size::Md, false, false, |_, _, _| {}, cx).tooltip(ui::tooltip::tip(t("chat_pins_title"), None)));
        row = row.child(self.search_field(leaf, "", false, window, cx));
        if let Some(at) = call_open {
            let (v, vid) = (id.clone(), id.clone());
            let entity = cx.entity().downgrade();
            let items = vec![
                menu::menu_item("voice-call", Some("phone"), t("people_conversation_voice_call"), None, false, false, cx.listener(move |this, _, _, cx| {
                    this.call_menu = None;
                    this.start_conversation_call(&v, false, cx);
                }), cx),
                menu::menu_item("video-call", Some("video"), t("people_conversation_video_call"), None, false, false, cx.listener(move |this, _, _, cx| {
                    this.call_menu = None;
                    this.start_conversation_call(&vid, true, cx);
                }), cx),
            ];
            row = row.child(menu::menu_panel(gpui::point(at.x + px(9.), at.y + px(14.)), Corner::TopRight, items, move |_, cx| {
                let _ = entity.update(cx, |this, cx| {
                    this.call_menu = None;
                    cx.notify();
                });
            }, cx));
        }
        row.into_any_element()
    }

    /// startConversationCall: CALL_INITIATE to the conversation's members, and the call card's "Calling…".
    pub(crate) fn start_conversation_call(&mut self, conversation: &str, video: bool, cx: &mut Context<Self>) {
        let members: Vec<String> = store(cx).read(cx).state.conversations.iter().find(|c| c.id == conversation).map(|c| c.members.iter().map(|m| m.user_id.clone()).collect()).unwrap_or_default();
        let conversation = conversation.to_string();
        store(cx).update(cx, |s, cx| {
            s.start_call(&conversation, members, video);
            cx.notify();
        });
        cx.notify();
    }

    /// The banner over a conversation with a call going on that this client doesn't show: Join, with who is in it; or,
    /// while the user's own call there still rings from another device, "Calling from another device".
    pub(crate) fn call_banner(&mut self, conv: &Conversation, cx: &mut Context<Self>) -> Option<AnyElement> {
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        if !crate::store::calls::offers_join(&conv.id, st.conversations_with_calls.contains(&conv.id), st.active_call.as_ref()) {
            return None;
        }
        let waits = crate::store::calls::calling_from_another_device(&conv.id, &st.own_calls_ringing, st.active_call.as_ref());
        // Who is in the call's voice, four faces at most, then how many more.
        let people: Vec<(String, Option<String>, String)> = st
            .call_voice_states
            .iter()
            .filter(|v| v.room_id == conv.id)
            .map(|v| {
                let m = conv.members.iter().find(|m| m.user_id == v.user_id);
                (v.user_id.clone(), m.and_then(|m| m.user.avatar.clone()), m.map(|m| m.user.alias.clone().unwrap_or_else(|| m.user.username.clone())).unwrap_or_else(|| v.user_id.chars().take(8).collect()))
            })
            .collect();
        let shown = people.len().min(4);
        let faces = div().relative().flex_none().w(px(if shown == 0 { 0. } else { 20. + 14. * (shown - 1) as f32 })).h(px(20.)).children(people.iter().take(4).enumerate().map(|(i, (id, avatar, name))| {
            div().absolute().top_0().left(px(14. * i as f32)).size(px(20.)).rounded_full().child(ui::avatar::avatar(SharedString::from(format!("call-banner-{id}")), crate::common::avatar_url(avatar.as_deref()), name, 20.)).child(ui::ring(2., th.c.line, px(10.)))
        }));
        let more = people.len().saturating_sub(4);
        let names = crate::i18n::format_unit_list(&people.iter().map(|p| p.2.clone()).collect::<Vec<_>>());
        let hover = th.c.hover;
        let members: Vec<String> = conv.members.iter().map(|m| m.user_id.clone()).collect();
        let id = conv.id.clone();
        let banner = div()
            .id(SharedString::from(format!("call-banner-{}", conv.id)))
            .mx(px(16.))
            .mt(px(8.))
            .h(px(36.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .px(px(16.))
            .rounded(px(12.))
            .bg(th.c.sunk)
            .text_size(px(13.))
            .text_color(th.c.alive_text)
            .child(ui::lucide("phone", 16., th.c.alive_text))
            .child(div().font_weight(FontWeight::MEDIUM).child(if waits { t("people_conversation_calling_elsewhere") } else { t("people_conversation_join_call") }))
            .when(shown > 0, |d| d.child(div().id(SharedString::from(format!("call-banner-faces-{}", conv.id))).tooltip(ui::tooltip::tip(names, None)).child(faces)))
            .when(more > 0, |d| d.child(div().text_size(px(12.)).child(format!("+{}", crate::i18n::format("{n, number}", &[("n", (more as i64).into())], None)))))
            .when(!waits, |d| {
                d.cursor_pointer().hover(move |s| s.bg(hover)).on_click(cx.listener(move |_, _, _, cx| {
                    let (id, members) = (id.clone(), members.clone());
                    store(cx).update(cx, |s, cx| {
                        s.join_conversation_call(&id, members);
                        cx.notify();
                    });
                }))
            });
        Some(banner.into_any_element())
    }

    /// The conversation's body: ConversationUnavailable in place of its messages and box, and a group's members column.
    pub(crate) fn conversation_body(&mut self, conv: &Conversation, column_open: bool, focused: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        // A platform with encryption: its messages and box, read from and sent through the engine.
        let unavailable_here = matches!(crate::e2e::app::state(), crate::e2e::engine::EngineState::Update { minimum: None } | crate::e2e::engine::EngineState::Unsupported);
        if !unavailable_here {
            open_in_engine(&conv.id);
            let title = crate::shell::pane::conversation_title(conv, st.me());
            let chat = self.room_chat(None, &conv.id, &title, focused, window, cx);
            let mut body = div().size_full().flex().overflow_hidden().bg(th.c.bg).child(div().min_w_0().flex_1().h_full().child(chat));
            if conv.kind == 2 && column_open {
                let members = crate::chat::members::conversation_members(conv, &st);
                body = body.child(self.members_column_of(members, None, None, cx));
            }
            return body.into_any_element();
        }
        let unavailable = div()
            .min_w_0()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .px(px(16.))
                    .py(px(24.))
                    .child(div().max_w(px(42. * 7.)).text_center().text_size(px(13.5)).line_height(relative(1.45)).text_color(th.c.ink2).child(t("e2e_no_e2e_here"))),
            );
        let mut body = div().size_full().flex().overflow_hidden().bg(th.c.bg).child(unavailable);
        if conv.kind == 2 && column_open {
            let members = crate::chat::members::conversation_members(conv, &st);
            body = body.child(self.members_column_of(members, None, None, cx));
        }
        body.into_any_element()
    }
}

/// directMessageToMessage over a conversation's list: each row drawn from what this device holds of it (heldText).
/// A text or voice message numbered by the API draws the core's text from the author the API names, or the text the
/// person typed of their own; until the engine applied its number and its row was read, it's loading; applied and not
/// held, it waits (from before this device joined the group, `before_device`). The person's own being sent draws what
/// they typed. A row that's neither numbered, nor a notice, nor the person's own being sent draws nothing (#575), and
/// one from before the user joined the conversation that this device doesn't hold goes (Ruling 15). The rows it reads
/// are asked for.
pub(crate) fn with_held_text(conv: &Conversation, messages: &mut Vec<crate::chat::model::GatewayMessage>, me: Option<&str>) {
    use crate::chat::model::Held;
    let id = conv.id.as_str();
    let user = me.unwrap_or_default();
    let joined_as = conv.members.iter().find(|m| Some(m.user_id.as_str()) == me).map(|m| m.id.clone());
    let typed = |m: &crate::chat::model::GatewayMessage| crate::e2e::content::typed(id, &m.id, &m.author(), user);
    messages.retain(|m| {
        let numbered = m.seq.is_some();
        let notice = matches!(m.kind, 2..=4);
        let own_pending = m.is_pending() && m.author() == user;
        if !(numbered || notice || own_pending || typed(m).is_some()) {
            return false;
        }
        // Ruling 15: an encrypted row from before the user joined, which this device doesn't hold.
        match (&joined_as, numbered) {
            (Some(joined), true) => m.id.as_str() > joined.as_str() || crate::e2e::content::held_row(id, &m.id).flatten().is_some(),
            _ => true,
        }
    });
    let through = crate::e2e::content::through(id);
    let leaf = crate::e2e::content::joined(id);
    let mut wanted = vec![];
    for m in messages.iter_mut() {
        // Its author as the message names them, or else as the conversation's members do.
        if m.user.is_none() {
            if let Some(member) = conv.members.iter().find(|x| Some(x.user_id.as_str()) == m.author_id.as_deref()) {
                m.user = Some(crate::model::GatewayUser { id: member.user_id.clone(), username: member.user.username.clone(), alias: member.user.alias.clone(), avatar: member.user.avatar.clone(), is_bot: member.user.is_bot.unwrap_or(false), ..Default::default() });
            }
        }
        let written = m.kind == 0 || m.kind == crate::chat::model::kind::VOICE;
        if !written {
            continue;
        }
        let Some(seq) = m.seq else {
            // The person's own being sent: what they typed.
            if let Some(t) = typed(m) {
                m.content = Some(t);
            }
            continue;
        };
        wanted.push(m.id.clone());
        let author = m.author();
        if let Some(row) = crate::e2e::content::shown_row(id, &m.id, &author) {
            m.content = row.get("text").and_then(|t| t.as_str()).map(str::to_string);
            if let Some(edited) = row.get("edited_at").and_then(|e| e.as_i64()) {
                m.updated_at = crate::i18n::iso_utc(edited.div_euclid(1000));
            }
            m.held = Held::Shown;
            continue;
        }
        if let Some(t) = typed(m) {
            m.content = Some(t);
            m.held = Held::Shown;
            continue;
        }
        m.content = None;
        let held = crate::e2e::content::held_row(id, &m.id);
        // Not applied this session, or not this far: it may come. Out of its group, it waits.
        let to_apply = match through {
            None => true,
            Some(Some(t)) => seq as i64 > t,
            Some(None) => false,
        };
        let loading = held.is_none() || (held == Some(None) && to_apply);
        m.held = if loading { Held::Loading } else { Held::Waiting { before_device: leaf.is_some_and(|j| (seq as i64) < j) } };
    }
    crate::e2e::content::want(id, wanted);
}

/// The start of a conversation: a DM's with the other person's name, a group's.
pub(crate) fn intro_line(conv: &Conversation, st: &crate::store::state::State) -> String {
    if conv.kind == 2 {
        return t("people_conversation_start_group");
    }
    let me = st.me();
    let other = conv.members.iter().find(|m| Some(m.user_id.as_str()) != me);
    let name = other.map(|m| m.user.alias.clone().unwrap_or_else(|| m.user.username.clone())).unwrap_or_default();
    crate::i18n::tv("people_conversation_start_dm", &[("name", name.into())])
}

/// ChatIntro of a conversation: its name, and its start's line.
pub(crate) fn conversation_intro(title: &str, line: &str, th: &crate::theme::Theme) -> AnyElement {
    div()
        .px(px(28.))
        .pt(px(28.))
        .pb(px(16.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(div().font_family(crate::theme::faces::SERIF).text_size(px(22.)).text_color(th.c.ink).child(title.to_string()))
        .child(div().text_size(px(12.5)).text_color(th.c.ink2).child(line.to_string()))
        .into_any_element()
}

/// The conversations opened in the engine this session (ConversationView's open on mount), by ID.
fn opened() -> std::sync::MutexGuard<'static, std::collections::HashSet<String>> {
    static O: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();
    O.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The person opened the conversation: its group made, joined or applied, once per engine session.
pub(crate) fn open_in_engine(id: &str) {
    if crate::e2e::app::state().name() != "ready" {
        return;
    }
    if opened().insert(id.to_string()) {
        crate::e2e::app::open_conversation(id);
    }
}

/// The engine started over (a READY, another account): every conversation opens in it again.
pub(crate) fn forget_opened() {
    opened().clear();
}

/// The conversations whose state bar's button is running what the person asked for: it waits disabled meanwhile.
fn state_busy() -> std::sync::MutexGuard<'static, HashSet<String>> {
    static BUSY: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    BUSY.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// A user's name as the app shows it (ConversationView's nameOf): a member's; one who left, as the API has them, or
/// their ID without that. Off the main thread.
fn name_of_user(members: &[crate::model::ConversationMember], user: &str) -> String {
    if let Some(m) = members.iter().find(|m| m.user_id == user) {
        return m.user.alias.clone().unwrap_or_else(|| m.user.username.clone());
    }
    crate::api::get::<crate::settings::developer::BotUser>(&format!("/api/users/{user}")).map(|u| u.alias.unwrap_or(u.username)).unwrap_or_else(|_| user.to_string())
}

impl AppView {
    /// ConversationState: what a conversation says over its message box of its encrypted group, nothing while it goes
    /// on. Blocked, its restart for whoever may make it and the wait for the others; waiting for its owner, or for
    /// another member to let this device back in; members other than those this device first saw, with who they are
    /// now and the person's yes; a group holding people the conversation doesn't show; who can't receive yet.
    pub(crate) fn conversation_state_bar(&mut self, conv: &Conversation, cx: &mut Context<Self>) -> Option<AnyElement> {
        let said = crate::e2e::app::conversation_state(&conv.id)?;
        let th = theme(cx).clone();
        let name_of = |id: &str| conv.members.iter().find(|m| m.user_id == id).map(|m| m.user.alias.clone().unwrap_or_else(|| m.user.username.clone())).unwrap_or_else(|| id.chars().take(8).collect());
        let names = |list: Option<&serde_json::Value>| crate::i18n::format_conjunction(&list.and_then(|l| l.as_array()).map(|a| a.iter().filter_map(|u| u.as_str()).map(name_of).collect::<Vec<_>>()).unwrap_or_default());
        let owner = name_of(&conv.owner_id);
        enum Act {
            Restart,
            Accept(serde_json::Value),
        }
        let (text, act): (String, Option<(String, Act)>) = match said.get("name").and_then(|n| n.as_str())? {
            "blocked" => match said.get("restart").and_then(|r| r.as_str()) {
                Some("mine") => (t("e2e_blocked"), Some((t("e2e_blocked_restart"), Act::Restart))),
                Some("owner") => (format!("{} {}", t("e2e_blocked"), crate::i18n::tv("e2e_blocked_wait", &[("owner", owner.into())])), None),
                _ => (t("e2e_blocked"), None),
            },
            "wait_owner" => (crate::i18n::tv("e2e_wait_owner", &[("owner", owner.into())]), None),
            "wait_rejoin" => (t("e2e_wait_rejoin"), None),
            "members_changed" => {
                let people = said.get("people").cloned().unwrap_or_default();
                let detail = crate::i18n::tv("e2e_members_now", &[("names", names(people.get("members")).into())]);
                (format!("{} {}", t("e2e_members_changed"), detail), Some((t("e2e_members_accept"), Act::Accept(people))))
            }
            "other_members" => (format!("{} {}", t("e2e_members_changed"), crate::i18n::tv("e2e_members_now", &[("names", names(said.get("users")).into())])), None),
            "no_device" => (crate::i18n::tv("e2e_no_device", &[("name", names(said.get("users")).into())]), None),
            _ => return None,
        };
        let id = conv.id.clone();
        let busy = state_busy().contains(&id);
        let button = act.map(|(label, act)| {
            ui::button(SharedString::from(format!("e2e-state-{id}")), label, ui::Variant::Primary, ui::Size::Sm, busy, cx).on_click(cx.listener(move |this, _, _, cx| {
                if !state_busy().insert(id.clone()) {
                    return;
                }
                cx.notify();
                match &act {
                    Act::Restart => this.restart_encryption(&id, cx),
                    Act::Accept(people) => {
                        let rx = crate::e2e::app::accept_members(&id, people.clone());
                        let id = id.clone();
                        cx.spawn(async move |this, cx| {
                            if let Ok(Err(e)) = rx.recv().await {
                                log::error!("[e2e] What the person asked for failed: {e}");
                            }
                            state_busy().remove(&id);
                            let _ = this.update(cx, |_, cx| cx.notify());
                        })
                        .detach();
                    }
                }
            }))
        });
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(6.))
                .pb(px(8.))
                .text_size(px(12.5))
                .line_height(relative(1.3))
                .text_color(th.c.ink2)
                .child(div().min_w_0().flex_1().child(text))
                .children(button)
                .into_any_element(),
        )
    }

    /// Restart encryption (confirmRestart): whom it leaves out, those the group holds that the conversation no longer
    /// has, named first, and it goes only on the person's yes; with nobody left out it goes at once. Someone else left
    /// meanwhile, the dialog says the members changed. A refusal is a toast.
    fn restart_encryption(&mut self, id: &str, cx: &mut Context<Self>) {
        let members = store(cx).read(cx).state.conversations.iter().find(|c| c.id == id).map(|c| c.members.clone()).unwrap_or_default();
        let id = id.to_string();
        cx.spawn(async move |this, cx| {
            let conv = id.clone();
            let asked = cx
                .background_executor().spawn(async move {
                    let out = crate::e2e::app::restart_group(&conv, vec![])?;
                    let names: Vec<String> = out.iter().map(|u| name_of_user(&members, u)).collect();
                    Ok::<_, String>((out, names))
                })
                .await;
            state_busy().remove(&id);
            let _ = this.update(cx, |this, cx| {
                cx.notify();
                let (out, names) = match asked {
                    Ok(asked) => asked,
                    Err(words) => return this.toast(words, crate::ui::toast::Kind::Error, cx),
                };
                if out.is_empty() {
                    return;
                }
                let message = crate::i18n::tv("e2e_restart_leaves_out", &[("names", crate::i18n::format_conjunction(&names).into())]);
                let go: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || match crate::e2e::app::restart_group(&id, out.clone()) {
                    Ok(again) if again.is_empty() => Ok(None),
                    Ok(_) => Err(t("e2e_members_changed")),
                    Err(words) => Err(words),
                });
                this.confirm_action(message, t("e2e_blocked_restart"), t("e2e_blocked_restart"), go, cx);
            });
        })
        .detach();
    }
}
