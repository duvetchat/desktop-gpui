//! ConversationView in a pane: its actions in the pane's bar (the call and its menu, a group owner's Add, pins and
//! search, then the members' button) and its body. Conversations are end-to-end encrypted; on this platform the API
//! answers a client without encryption 426 with no minimum (decisions 38 and 39), so the body says so
//! (ConversationUnavailable, UpdateNotice's `no_e2e_here`), as the source's Linux app does before its `desktop-linux`
//! entry.
use std::collections::HashSet;

use gpui::AppContext as _;
use std::sync::{Mutex, OnceLock};

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative,
};

use crate::i18n::t;
use crate::model::Conversation;
use crate::shell::AppView;
use crate::store::store;
use crate::theme::theme;
use crate::ui::{self, focus::FocusStop, menu};

impl AppView {
    /// The conversation's actions, as ConversationView hands them to the bar of a pane `pane_width` wide.
    pub(crate) fn conversation_actions(&mut self, conv: &Conversation, leaf: &str, column_open: bool, pane_width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
        // A DM with a contact the person verified wears their mark (Task 28).
        let partner = (conv.kind != 2).then(|| conv.members.iter().find(|m| Some(m.user_id.as_str()) != st.me()).map(|m| m.user_id.clone())).flatten();
        if partner.is_some_and(|u| crate::e2e::app::shown().contacts.verified.get(&u).copied().unwrap_or(false)) {
            row = row.child(div().id("dm-verified").px(px(4.)).tooltip(ui::tooltip::tip(t("e2e_verified"), None)).child(verified_mark(&th)));
        }
        // One press on the phone places a voice call; the chevron beside it opens Voice call and Video call (#370), under
        // it as it's drawn.
        let (c1, c2) = (id.clone(), id.clone());
        let chevron = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::default()));
        let noted = chevron.clone();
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
                        .child(ui::lucide("phone", 16., th.c.ink2))
                        .focus_stop(px(8.), None)
                        .mark(ui::focus_ring(px(8.), th.c.accent).rounded_r(px(7.)))
                        .skip(busy),
                )
                .child(
                    action(format!("call-menu-{id}"), &th)
                        .w(px(18.))
                        .px_0()
                        .justify_center()
                        .rounded_l(px(3.))
                        .tooltip(ui::tooltip::tip(t("people_conversation_call_options"), None))
                        .relative()
                        .child(gpui::canvas(move |b, _, _| noted.set(b), |_, _, _, _| {}).absolute().size_full())
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                            if busy {
                                return;
                            }
                            this.call_menu = if this.call_menu.as_ref().is_some_and(|(c, _)| c == &c2) { None } else { Some((c2.clone(), chevron.get())) };
                            cx.notify();
                        }))
                        .child(ui::lucide("chevron-down", 12., th.c.ink2))
                        .focus_stop(px(8.), None)
                        .mark(ui::focus_ring(px(8.), th.c.accent).rounded_l(px(7.)))
                        .skip(busy),
                ),
        );
        if conv.kind == 2 && st.me() == Some(conv.owner_id.as_str()) {
            row = row.child(
                action(format!("add-people-{id}"), &th)
                    .tooltip(ui::tooltip::tip(t("people_group_add_people"), None))
                    .on_click({
                        let id = id.clone();
                        cx.listener(move |this, _, _, cx| this.open_add_member(&id, cx))
                    })
                    .child(ui::lucide("user-plus", 16., th.c.ink2))
                    .child(t("people_group_bar_add"))
                    .focus_stop(px(8.), None),
            );
        }
        let pins_open = self.pins_panel.as_ref().is_some_and(|p| p.room == id);
        let (pins_id, entity) = (id.clone(), cx.entity().downgrade());
        let place = crate::chat::pins::pins_button_place(&self.pins_buttons, &id);
        row = row.child(
            ui::icon_button(SharedString::from(format!("pins-{leaf}")), "pin", ui::Size::Md, pins_open, false, move |ev, _, cx| {
                // From the keyboard, as a click at the button's middle (a room's pins, panes.rs).
                let at = match ev {
                    gpui::ClickEvent::Keyboard(k) => k.bounds.center(),
                    _ => ev.position(),
                };
                let _ = entity.update(cx, |this, cx| this.open_pins(&pins_id, gpui::point(at.x + px(15.), at.y + px(15.)), cx));
            }, cx)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .tooltip(ui::tooltip::tip(t("chat_pins_title"), None))
            .child(place),
        );
        row = row.child(self.search_field(leaf, &id, pane_width < 768., window, cx));
        // The chat's members, as a room's: a group's column where the pane has room for one; a DM's members, or a narrow
        // pane's, in the popover. The last of the chat's actions, right before the pane's More, where a room's is
        // (panes.rs): one place in every chat.
        let title = if conv.kind == 2 { crate::shell::pane::conversation_title(conv, st.me()) } else { t("people_members_title") };
        let column = (conv.kind == 2 && pane_width >= crate::chat::members::MEMBERS_COLUMN_MIN_PANE).then_some(true);
        row = row.child(self.members_button_of(column, column_open, crate::chat::members::MembersOf::Conversation(id.clone()), title, Some(id.clone()), cx));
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
            // ConversationView's Menu: under the chevron, its end at the chevron's, 6 px down.
            row = row.child(menu::menu_panel(ui::floating::Anchor::new(at, ui::floating::Side::Bottom, ui::floating::Align::End, px(6.)), items, move |_, cx| {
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
            })
            .focus_stop(px(12.), None)
            .skip(waits);
        Some(banner.into_any_element())
    }

    /// The conversation's body in the pane `pane`: ConversationUnavailable in place of its messages and box, and a
    /// group's members column.
    pub(crate) fn conversation_body(&mut self, pane: &str, conv: &Conversation, column_open: bool, focused: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        // A platform with encryption: its messages and box, read from and sent through the engine.
        if chats_here() {
            open_in_engine(&conv.id);
            let title = crate::shell::pane::conversation_title(conv, st.me());
            let chat = self.room_chat(pane, None, &conv.id, &title, focused, window, cx);
            let mut body = div().size_full().flex().overflow_hidden().bg(th.c.bg).child(div().min_w_0().flex_1().h_full().child(chat));
            if conv.kind == 2 && column_open {
                let members = crate::chat::members::conversation_members(conv, &st);
                body = body.child(self.members_column_of(members, None, Some(conv.id.clone()), &format!("conversation:{}", conv.id), cx));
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
            body = body.child(self.members_column_of(members, None, None, &format!("conversation:{}", conv.id), cx));
        }
        body.into_any_element()
    }
}

/// Whether a conversation's row keeps the sticker the API lists on it (#721): a sticker goes in the clear beside an
/// empty envelope, so it's drawn only for a row this device holds as that (`drawn`, drawnAs), or for the person's own
/// sent without text and not read yet (`typed` empty). Beside text or files, or before the row is held, it's the
/// server's word alone, and goes.
pub(crate) fn keeps_sticker(drawn: Option<&str>, typed: Option<&str>) -> bool {
    match drawn {
        Some(drawn) => drawn == "sticker",
        None => typed == Some(""),
    }
}

#[cfg(test)]
mod sticker_tests {
    #[test]
    fn a_conversation_s_sticker_shows_only_beside_an_empty_envelope() {
        use super::keeps_sticker;
        // Held: as drawnAs says.
        assert!(keeps_sticker(Some("sticker"), None));
        assert!(!keeps_sticker(Some("message"), None));
        assert!(!keeps_sticker(Some("voice_note"), None));
        assert!(!keeps_sticker(Some("nothing"), Some("")));
        // Not held: the person's own without text only.
        assert!(keeps_sticker(None, Some("")));
        assert!(!keeps_sticker(None, Some("hi")));
        assert!(!keeps_sticker(None, None));
        // drawnAs: an empty envelope with a sticker is one, beside text it's a message.
        assert_eq!(crate::e2e::files::drawn_as(None, &[], true), "sticker");
        assert_eq!(crate::e2e::files::drawn_as(Some("hi"), &[], true), "message");
    }
}

/// Whether this platform shows a conversation's chat: not where the engine says it has no encryption (`no_e2e_here`).
pub(crate) fn chats_here() -> bool {
    !matches!(crate::e2e::app::state(), crate::e2e::engine::EngineState::Update { minimum: None } | crate::e2e::engine::EngineState::Unsupported)
}

#[cfg(test)]
mod bar_tests {
    // #517: a conversation's search was 192 px wide in any pane. It folds to its icon in a narrow one, as a room's does.
    #[test]
    fn a_conversations_search_folds_in_a_narrow_pane_as_a_rooms_does() {
        let src = |s: &str| s.replace("\r\n", "\n");
        let chat = src(include_str!("conversation.rs"));
        let actions = &chat[chat.find("pub(crate) fn conversation_actions(").unwrap()..chat.find("#[cfg(test)]").unwrap()];
        assert!(actions.contains("self.search_field(leaf, &id, pane_width < 768., window, cx)"));
        let panes = src(include_str!("../shell/panes.rs"));
        assert!(panes.contains("self.conversation_actions(c, &leaf.id, conv_column, pane_width, window, cx)"));
        assert!(panes.contains("self.search_field(&leaf.id, &space.id, pane_width < 768., window, cx)"));
    }
}

#[cfg(test)]
mod author_tests {
    // desktop#845: a message whose author the API doesn't name takes them from the conversation's members with their
    // custom status, which the emoji after their name goes by.
    #[test]
    fn an_author_from_the_members_has_their_custom_status() {
        let src = include_str!("conversation.rs").replace("\r\n", "\n");
        // At a line's start, so this test's own text, which comes first in the file, doesn't match.
        let held = &src[src.find("\npub(crate) fn with_held_text(").unwrap()..];
        let fill = &held[..held.find("let written").unwrap()];
        assert!(fill.contains("is_bot: member.user.is_bot.unwrap_or(false), status_text: member.user.status_text.clone(), status_emoji: member.user.status_emoji.clone(), ..Default::default() });"));
    }
}

/// directMessageToMessage over a conversation's list: each row drawn from what this device holds of it (heldText).
/// A text or voice message numbered by the API draws the core's text from the author the API names, or the text the
/// person typed of their own; until the engine applied its number and its row was read, it's loading; applied and not
/// held, it waits (from before this device joined the group, `before_device`). The person's own being sent draws what
/// they typed. A row that's neither numbered, nor a notice, nor the person's own being sent draws nothing (#575), and
/// one from before the user joined the conversation that this device doesn't hold goes (Ruling 15). The rows it reads
/// are asked for.
pub(crate) fn with_held_text(conv: &Conversation, messages: &mut Vec<crate::chat::model::GatewayMessage>, me: Option<&str>) -> bool {
    use crate::chat::model::Held;
    let id = conv.id.as_str();
    let user = me.unwrap_or_default();
    let joined_as = conv.members.iter().find(|m| Some(m.user_id.as_str()) == me).map(|m| m.id.clone());
    let typed = |m: &crate::chat::model::GatewayMessage| crate::e2e::content::typed(id, &m.id, &m.author(), user);
    let mut before_joining = false;
    messages.retain(|m| {
        let numbered = m.seq.is_some();
        let notice = matches!(m.kind, 2..=4);
        let own_pending = m.is_pending() && m.author() == user;
        if !(numbered || notice || own_pending || typed(m).is_some()) {
            return false;
        }
        // Ruling 15: an encrypted row from before the user joined, which this device doesn't hold.
        let kept = match (&joined_as, numbered) {
            (Some(joined), true) => m.id.as_str() > joined.as_str() || crate::e2e::content::held_row(id, &m.id).flatten().is_some(),
            _ => true,
        };
        before_joining |= !kept;
        kept
    });
    let through = crate::e2e::content::through(id);
    let leaf = crate::e2e::content::joined(id);
    let mut wanted = vec![];
    for m in messages.iter_mut() {
        // Its author as the message names them, or else as the conversation's members do, their custom status included
        // (author_status, desktop#845).
        if m.user.is_none() {
            if let Some(member) = conv.members.iter().find(|x| Some(x.user_id.as_str()) == m.author_id.as_deref()) {
                m.user = Some(crate::model::GatewayUser { id: member.user_id.clone(), username: member.user.username.clone(), alias: member.user.alias.clone(), avatar: member.user.avatar.clone(), is_bot: member.user.is_bot.unwrap_or(false), status_text: member.user.status_text.clone(), status_emoji: member.user.status_emoji.clone(), ..Default::default() });
            }
        }
        let written = m.kind == 0 || m.kind == crate::chat::model::kind::VOICE;
        if !written {
            continue;
        }
        let Some(seq) = m.seq else {
            // The person's own being sent: what they typed.
            let t = typed(m);
            if !keeps_sticker(None, t.as_deref()) {
                m.drop_sticker();
            }
            if let Some(t) = t {
                m.content = Some(t);
            }
            continue;
        };
        wanted.push(m.id.clone());
        let author = m.author();
        if let Some(row) = crate::e2e::content::shown_row(id, &m.id, &author) {
            draw_row(m, &row);
            continue;
        }
        // A numbered row's files are only ever the core's: the API's list has them as sealed bytes.
        m.attachments = None;
        let t = typed(m);
        if !keeps_sticker(None, t.as_deref()) {
            m.drop_sticker();
        }
        if let Some(t) = t {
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
    before_joining
}

/// A message of the conversation as this device's row of it (content.rs's `readable`) has it: its text, its files, the
/// sticker it was sent alone as, who shared it and when it was edited.
pub(crate) fn draw_row(m: &mut crate::chat::model::GatewayMessage, row: &serde_json::Value) {
    m.content = row.get("text").and_then(|t| t.as_str()).map(str::to_string);
    // Its files as this device's core holds them, at the API's signed URLs of their IDs (heldFiles).
    let raw: Vec<serde_json::Value> = row.get("attachments").and_then(|a| a.as_array()).cloned().unwrap_or_default();
    let urls: std::collections::HashMap<String, Option<String>> = m.attachments.iter().flatten().map(|a| (a.id.clone(), a.url.clone())).collect();
    let url_of = |fid: &str| urls.get(fid).cloned().flatten();
    let files: Vec<crate::chat::model::Attachment> = raw
        .iter()
        .filter_map(crate::e2e::files::shown_file)
        .map(|file| {
            let sealed = crate::chat::model::SealedAttachment { url: url_of(&file.id), thumbnail_url: file.thumbnail_ref.as_ref().and_then(|r| url_of(&r.0)), file: file.clone() };
            crate::e2e::decrypted::know(sealed.openable());
            crate::chat::model::Attachment {
                id: file.id.clone(),
                message_id: Some(m.id.clone()),
                filename: file.name.clone(),
                content_type: if ["image/", "video/", "audio/"].iter().any(|p| file.said.starts_with(p)) { file.said.clone() } else { "application/octet-stream".into() },
                size_bytes: file.size,
                width: file.width.map(|w| w as u32),
                height: file.height.map(|h| h as u32),
                created_at: m.created_at.clone(),
                sealed: Some(Box::new(sealed)),
                ..Default::default()
            }
        })
        .collect();
    // A voice note by the convention (drawnAs): no text, and one audio file with its waveform and length.
    let drawn = crate::e2e::files::drawn_as(m.content.as_deref(), &raw, m.is_sticker());
    if drawn == "voice_note" {
        m.kind = crate::chat::model::kind::VOICE;
    }
    if !keeps_sticker(Some(drawn), None) {
        m.drop_sticker();
    }
    m.attachments = (!files.is_empty()).then_some(files);
    m.shared_by = row.get("shared_by").and_then(|v| v.as_str()).map(str::to_string);
    if let Some(edited) = row.get("edited_at").and_then(|e| e.as_i64()) {
        m.updated_at = crate::i18n::iso_utc(edited.div_euclid(1000));
    }
    m.held = crate::chat::model::Held::Shown;
}

/// ConversationView's olderHeld: by conversation, the oldest numbered row loaded it was asked for, and the answer once
/// it came (whether this device holds an older row, which the list pages on to past the before-joining notice).
fn older_held() -> std::sync::MutexGuard<'static, std::collections::HashMap<String, (i64, Option<bool>)>> {
    static O: OnceLock<Mutex<std::collections::HashMap<String, (i64, Option<bool>)>>> = OnceLock::new();
    O.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the conversation's list pages on past the notice of what's from before the user joined: only while the
/// device holds a row older than its oldest numbered one (I4: a member who left and came back holds their messages from
/// before). Asked of the engine as the oldest changes; until it answers, no.
pub(crate) fn pages_past_joining(view: gpui::WeakEntity<AppView>, conversation: &str, oldest: Option<i64>, cx: &mut Context<AppView>) -> bool {
    let Some(oldest) = oldest else { return false };
    if let Some((seq, answer)) = older_held().get(conversation) {
        if *seq == oldest {
            return answer.unwrap_or(false);
        }
    }
    older_held().insert(conversation.to_string(), (oldest, None));
    let rx = crate::e2e::app::held_before(conversation, oldest);
    let conv = conversation.to_string();
    cx.spawn(async move |_, cx| {
        let held = rx.recv().await.unwrap_or(false);
        if let Some(entry) = older_held().get_mut(&conv).filter(|(seq, _)| *seq == oldest) {
            entry.1 = Some(held);
        }
        let _ = view.update(cx, |_, cx| cx.notify());
    })
    .detach();
    false
}

/// What a conversation's start shows (ConversationView's people() and ConversationStart).
pub(crate) struct Intro {
    pub id: String,
    pub title: String,
    /// A DM's other person: their ID, avatar and @username, status and whether they're only on their phone.
    pub other: Option<(String, Option<String>, String, u8, bool)>,
    /// A group's faces: the others, four at most.
    pub faces: Vec<(String, Option<String>, String)>,
    /// The others' usernames, for a group's line.
    pub names: Vec<String>,
    /// The other person's first activity: whether it's listening, and its line.
    pub activity: Option<(bool, String)>,
    /// The Spaces shared with the other person: their ID, icon and name.
    pub shared: Vec<(String, Option<String>, String)>,
    pub add_people: bool,
    /// Call, unless a call goes on there (its banner has Join): whether it's offered disabled.
    pub call: Option<bool>,
    /// The day the messages from before end-to-end encryption were deleted, for a conversation from before it.
    pub cutover: Option<String>,
    pub before_joining: bool,
}

pub(crate) fn intro(conv: &Conversation, st: &crate::store::state::State, before_joining: bool) -> Intro {
    let me = st.me();
    let others: Vec<&crate::model::ConversationMember> = conv.members.iter().filter(|m| Some(m.user_id.as_str()) != me).collect();
    let other = if conv.kind == 2 { None } else { others.first().copied() };
    let activity = other.and_then(|o| crate::activity::shown_now(st.activities.get(&o.user_id)).first().map(crate::activity::activity_line));
    let shared = other
        .map(|o| st.spaces.iter().filter(|sp| sp.members.iter().any(|m| m.user_id == o.user_id)).map(|sp| (sp.id.clone(), sp.icon.as_deref().and_then(|i| crate::common::avatar_url(Some(i))), sp.name.clone())).collect())
        .unwrap_or_default();
    let ongoing = st.conversations_with_calls.contains(&conv.id);
    let waits = crate::store::calls::calling_from_another_device(&conv.id, &st.own_calls_ringing, st.active_call.as_ref());
    let cutover = (conv.legacy == Some(true))
        .then(|| crate::e2e::app::shown().cutover_at)
        .flatten()
        .and_then(|at| crate::i18n::parse_rfc3339(&at))
        .map(|secs| crate::i18n::tv("e2e_cutover", &[("date", crate::i18n::format_date_long(crate::i18n::local_date(secs)).into())]));
    Intro {
        id: conv.id.clone(),
        title: crate::shell::pane::conversation_title(conv, me),
        other: other.map(|o| (o.user_id.clone(), o.user.avatar.clone(), o.user.username.clone(), st.status_of(&o.user_id), st.mobile_only(&o.user_id))),
        faces: others.iter().take(4).map(|m| (m.user_id.clone(), m.user.avatar.clone(), m.user.username.clone())).collect(),
        names: others.iter().map(|m| m.user.username.clone()).collect(),
        activity,
        shared,
        add_people: conv.kind == 2 && me == Some(conv.owner_id.as_str()),
        call: (!ongoing).then_some(st.active_call.is_some() || waits),
        cutover,
        before_joining,
    }
}


/// The DM's other person's member menu, from their picture (MemberMenu with the conversation's members): no Space, the
/// conversation's box for Mention and its history for Share history. A person the conversation doesn't list has none.
fn intro_member_menu(view: gpui::WeakEntity<AppView>, conversation: String, user: String) -> impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    move |ev, _, cx| {
        let at = ev.position;
        let opened = view
            .update(cx, |this, cx| {
                let st = crate::store::store(cx).read(cx).state.clone();
                let Some(c) = st.conversations.iter().find(|c| c.id == conversation) else { return false };
                let Some(m) = crate::chat::members::conversation_members(c, &st).into_iter().find(|m| m.user_id == user) else { return false };
                let person = crate::chat::member_menu::person_of(&user, None, &m.name, m.bot, None);
                let mut state = crate::chat::member_menu::MemberMenuState::new(person, None, Some(conversation.clone()), gpui::point(at.x + px(20.), at.y - px(20.)), true);
                state.remove_from_group = false;
                this.open_member_menu(state, at, cx);
                true
            })
            .unwrap_or(false);
        if opened {
            cx.stop_propagation();
        }
    }
}

/// ChatIntro of a conversation: a DM's other person (their avatar, @username, status and activity, the start's line,
/// the Spaces shared with them), a group's faces and people; then Add people for a group's owner and Call while no call
/// goes on there; then what its encryption says (ConversationStart): when the messages from before it went, and that
/// those from before the user joined aren't on this device.
pub(crate) fn conversation_intro(intro: &Intro, view: gpui::WeakEntity<AppView>, th: &crate::theme::Theme, cx: &gpui::App) -> AnyElement {
    let face: AnyElement = match &intro.other {
        // Their picture has their member menu, as in the members list, its Profile beside it (#445).
        // A ContextMenu target, tabindex -1: a press gives it the focus, Tab passes it by, and the menu key opens its menu.
        Some((id, avatar, _, _, _)) => div()
            .id(SharedString::from(format!("intro-picture-{id}")))
            .rounded_full()
            .child(ui::avatar::avatar(SharedString::from(format!("intro-{id}")), crate::common::avatar_url(avatar.as_deref()), &intro.title, 64.))
            .focus_stop(px(32.), None)
            .tab_stop(false)
            .menu(intro_member_menu(view.clone(), intro.id.clone(), id.clone()))
            .into_any_element(),
        None => {
            let n = intro.faces.len();
            div()
                .relative()
                .h(px(48.))
                .w(px(if n == 0 { 0. } else { 48. + 36. * (n - 1) as f32 }))
                .children(intro.faces.iter().enumerate().map(|(i, (id, avatar, name))| {
                    div().absolute().top_0().left(px(36. * i as f32)).size(px(48.)).rounded_full().child(ui::avatar::avatar(SharedString::from(format!("intro-face-{id}")), crate::common::avatar_url(avatar.as_deref()), name, 48.)).child(ui::ring(4., th.c.bg, px(24.)))
                }))
                .into_any_element()
        }
    };
    let mut lines = div().max_w_full().flex().flex_col().items_center().gap(px(4.)).text_size(px(12.5)).text_color(th.c.ink2).text_center();
    match &intro.other {
        Some((_, _, username, status, mobile_only)) => {
            // userStatusToString: away reads as such (desktop#775), anything but these three as offline.
            let status_key = match status {
                1 => "online",
                2 => "dnd",
                3 => "idle",
                _ => "offline",
            };
            let mut row = div().flex().flex_wrap().items_center().justify_center().gap_x(px(12.)).gap_y(px(4.));
            if !username.is_empty() {
                row = row.child(format!("@{username}"));
            }
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .when(*status == 1, |d| d.child(crate::shell::sidebar::status_dot(1, *mobile_only, crate::shell::sidebar::Dot::Line, th.c.bg, th)))
                    .child(crate::i18n::tv("people_conversation_status", &[("status", status_key.into())])),
            );
            if let Some((listening, text)) = &intro.activity {
                row = row.child(crate::i18n::tv("people_conversation_activity", &[("kind", (if *listening { "listening" } else { "playing" }).into()), ("text", text.clone().into())]));
            }
            lines = lines.child(row).child(crate::i18n::tv("people_conversation_start_dm", &[("name", intro.title.clone().into())]));
        }
        None => {
            lines = lines.child(crate::i18n::format_conjunction(&intro.names)).child(t("people_conversation_start_group"));
        }
    }
    let mut actions = div().mt(px(8.)).flex().flex_wrap().items_center().justify_center().gap(px(8.));
    // pillClass with the Space's icon first; a right-click opens the Space (#445).
    for (id, icon, name) in &intro.shared {
        let menu = {
            let (id, name) = (id.clone(), name.clone());
            crate::chat::context_menus::on_right_click(view.clone(), move |_, _, _| {
                let id = id.clone();
                vec![vec![crate::chat::context_menus::Item::new("arrow-up-right", crate::i18n::tv("shell_menu_open_space", &[("name", name.clone().into())]), move |this, _, cx| this.open_place(&id, None, crate::shell::pane::OpenHow::Here, cx))]]
            })
        };
        actions = actions.child(
            div()
                .id(SharedString::from(format!("intro-space-{id}")))
                .h(px(28.))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(5.))
                .pl(px(4.))
                .pr(px(11.))
                .rounded(crate::theme::radius::TILE)
                .bg(th.c.pill)
                .shadow(th.shadow.raised.clone())
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.c.ink)
                .child(crate::shell::sidebar::space_icon(icon.clone(), name, 20., th))
                .child(name.clone())
                // A ContextMenu target, tabindex -1, as the picture.
                .focus_stop(crate::theme::radius::TILE, None)
                .tab_stop(false)
                .menu(menu),
        );
    }
    if intro.add_people {
        let (v, id) = (view.clone(), intro.id.clone());
        actions = actions.child(ui::icon_label_button(SharedString::from(format!("intro-add-{}", intro.id)), "user-plus", t("people_group_add_people"), ui::Variant::Secondary, ui::Size::Md, false, cx).on_click(move |_, _, cx| {
            let _ = v.update(cx, |this, cx| this.open_add_member(&id, cx));
        }));
    }
    if let Some(disabled) = intro.call {
        let (v, id) = (view.clone(), intro.id.clone());
        actions = actions.child(ui::icon_label_button(SharedString::from(format!("intro-call-{}", intro.id)), "phone", t("people_conversation_call"), ui::Variant::Primary, ui::Size::Md, disabled, cx).when(!disabled, |b| {
            b.on_click(move |_, _, cx| {
                let _ = v.update(cx, |this, cx| this.start_conversation_call(&id, false, cx));
            })
        }));
    }
    let start = (intro.cutover.is_some() || intro.before_joining).then(|| {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.))
            .px(px(24.))
            .pb(px(16.))
            .text_center()
            .text_size(px(12.5))
            .text_color(th.c.ink2)
            .children(intro.cutover.clone())
            .when(intro.before_joining, |d| d.child(t("e2e_before_joining")))
    });
    div()
        .w_full()
        .flex()
        .flex_col()
        .child(
            div()
                .w_full()
                .mt(px(24.))
                .mb(px(18.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .px(px(16.))
                .child(face)
                .child(div().mt(px(6.)).max_w_full().truncate().font_family(crate::theme::faces::SERIF).text_size(px(22.)).line_height(relative(1.15)).text_color(th.c.ink).child(intro.title.clone()))
                .child(lines.child(actions)),
        )
        .children(start)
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

/// The Add people sheet: the friends who aren't in the group yet, each a button that adds them.
pub struct AddMember {
    pub conversation: String,
    pub eligible: Vec<crate::model::GatewayUser>,
    pub busy: bool,
    pub error: Option<String>,
}

impl AppView {
    /// openAddMemberModal: the friends not in the group; a full group (decision 17) says so before anything is asked.
    pub(crate) fn open_add_member(&mut self, conversation: &str, cx: &mut Context<Self>) {
        let st = store(cx).read(cx).state.clone();
        let Some(conv) = st.conversations.iter().find(|c| c.id == conversation) else { return };
        let me = st.me();
        let eligible = st.friends.iter().map(|f| f.other(me)).filter(|u| !conv.members.iter().any(|m| m.user_id == u.id)).collect();
        let full = conv.members.len() >= crate::shell::new_chat::MAX_MEMBERS;
        self.add_member = Some(AddMember { conversation: conversation.to_string(), eligible, busy: false, error: full.then(|| t("e2e_group_full")) });
        cx.notify();
    }

    fn handle_add_member(&mut self, user: &str, cx: &mut Context<Self>) {
        let Some(am) = self.add_member.as_mut() else { return };
        if am.busy {
            return;
        }
        am.busy = true;
        am.error = None;
        let conversation = am.conversation.clone();
        let rx = crate::e2e::app::add_member(&conversation, user);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = rx.recv().await.unwrap_or_else(|_| Err(t("people_group_add_member_failed")));
            let _ = this.update(cx, |this, cx| {
                match res {
                    // onMemberAdded: the member in the conversation's list, which CONVERSATION_MEMBER_ADD says too.
                    Ok(member) => {
                        if let Ok(member) = serde_json::from_value::<crate::model::ConversationMember>(member) {
                            store(cx).update(cx, |s, cx| {
                                s.state_mut().member_added(&conversation, member);
                                cx.notify();
                            });
                        }
                        if this.add_member.as_ref().is_some_and(|a| a.conversation == conversation) {
                            this.add_member = None;
                        }
                    }
                    Err(words) => {
                        if let Some(am) = this.add_member.as_mut().filter(|a| a.conversation == conversation) {
                            am.busy = false;
                            am.error = Some(words);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn add_member_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let am = self.add_member.as_ref()?;
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let full = st.conversations.iter().find(|c| c.id == am.conversation).is_some_and(|c| c.members.len() >= crate::shell::new_chat::MAX_MEMBERS);
        let disabled = am.busy || full;
        let mut body: Vec<AnyElement> = vec![];
        if am.eligible.is_empty() {
            body.push(div().py(px(16.)).text_center().text_size(px(13.)).text_color(th.c.ink2).child(t("people_group_no_friends_left")).into_any_element());
        } else {
            let mut list = div().id("add-member-friends").max_h(px(256.)).overflow_y_scroll().flex().flex_col().gap(px(2.)).py(px(4.));
            for u in &am.eligible {
                let name = u.alias.clone().filter(|a| !a.is_empty()).unwrap_or_else(|| u.username.clone());
                let hover = th.c.hover;
                let uid = u.id.clone();
                list = list.child(
                    div()
                        .id(SharedString::from(format!("add-member-{}", u.id)))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(10.))
                        .py(px(8.))
                        .rounded(px(11.))
                        .when(disabled, |d| d.opacity(0.45))
                        .when(!disabled, |d| d.cursor_pointer().hover(move |s| s.bg(hover)).on_click(cx.listener(move |this, _, _, cx| this.handle_add_member(&uid, cx))))
                        .child(ui::avatar::avatar(SharedString::from(format!("add-member-av-{}", u.id)), crate::common::avatar_url(u.avatar.as_deref()), &name, 32.))
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(div().truncate().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(name))
                                .child(div().truncate().text_size(px(12.)).text_color(th.c.ink2).child(format!("@{}", u.username))),
                        )
                        .focus_stop(px(11.), None)
                        .skip(disabled),
                );
            }
            body.push(list.into_any_element());
        }
        if let Some(error) = &am.error {
            body.push(div().px(px(12.)).py(px(8.)).rounded(px(10.)).bg(crate::theme::mix_alpha(th.c.danger, 0.12)).text_size(px(13.)).line_height(relative(1.35)).text_color(th.c.danger).child(error.clone()).into_any_element());
        }
        let cancel = ui::button("add-member-cancel", t("dialog_cancel"), ui::Variant::Quiet, ui::Size::Md, false, cx).on_click(cx.listener(|this, _, _, cx| {
            this.add_member = None;
            cx.notify();
        }));
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts {
                    title: t("people_group_add_people_title").into(),
                    description: None,
                    body,
                    foot: vec![div().flex_1().into_any_element(), cancel.into_any_element()],
                    width: 400.,
                    lead: None,
                    close_outside: true,
                },
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.add_member = None;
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

impl AppView {
    /// A group's items in its pane's More, after the pane's splits (groupActions), and in its pane's title's menu (#753):
    /// Rename for its owner, Leave for any member. None for a DM.
    pub(crate) fn group_menu_items(&mut self, conv: &Conversation, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let me = store(cx).read(cx).state.me().map(str::to_string);
        if conv.kind != 2 {
            return vec![];
        }
        let mut items = vec![];
        if me.as_deref() == Some(conv.owner_id.as_str()) {
            let (id, current) = (conv.id.clone(), conv.name.clone().unwrap_or_default());
            items.push(menu::menu_item("group-rename", Some("pencil"), t("people_group_rename_menu"), None, false, false, cx.listener(move |this, _, window, cx| {
                this.pane_menu = None;
                this.sidebar_menu = None;
                this.rename_group(&id, &current, window, cx);
            }), cx));
        }
        let id = conv.id.clone();
        items.push(menu::menu_item("group-leave", Some("log-out"), t("people_group_leave_menu"), None, true, false, cx.listener(move |this, _, _, cx| {
            this.pane_menu = None;
            this.sidebar_menu = None;
            this.leave_group(&id, cx);
        }), cx));
        items
    }

    /// renameGroup: the name asked for from the one it has, selected; an unchanged or empty one asks nothing, and a
    /// refusal is a toast with the API's error. CONVERSATION_UPDATE says so too, which can be missed.
    fn rename_group(&mut self, id: &str, current: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (id, current_name) = (id.to_string(), current.to_string());
        let answer: crate::shell::prompt::Answer = std::rc::Rc::new(move |_this, name, cx| {
            let Some(name) = name.filter(|n| *n != current_name) else { return };
            let id = id.clone();
            cx.spawn(async move |this, cx| {
                let path = format!("/api/users/@me/conversations/{id}");
                let body = serde_json::json!({ "name": name });
                let res = cx.background_spawn(async move { crate::api::request("PATCH", &path, Some(&body), crate::api::ANSWER_MS) }).await;
                let _ = this.update(cx, |this, cx| match res {
                    Ok(updated) => {
                        let data = serde_json::json!({ "id": id, "name": updated.get("name"), "owner_id": updated.get("owner_id") });
                        store(cx).update(cx, |s, cx| s.apply_local("CONVERSATION_UPDATE", &data, cx));
                    }
                    Err(e) => this.toast(crate::api::api_error(&e, &t("people_group_rename_failed")), crate::ui::toast::Kind::Error, cx),
                });
            })
            .detach();
        });
        self.prompt_dialog(t("people_group_rename_prompt"), t("people_group_name_placeholder"), current.to_string(), answer, window, cx);
    }

    /// leaveGroup: "Leave the group?", whose refusal stays in the dialog in the app's words; done, the group goes here,
    /// its call too, whatever the gateway has said (conversationLeft).
    fn leave_group(&mut self, id: &str, cx: &mut Context<Self>) {
        let conv = id.to_string();
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || crate::e2e::app::leave_group(&conv).map(|_| None));
        let id = id.to_string();
        let then: crate::chat::actions::ConfirmThen = std::rc::Rc::new(move |_this, ok, cx| {
            if !ok {
                return;
            }
            let me = store(cx).read(cx).state.me().map(str::to_string).unwrap_or_default();
            let data = serde_json::json!({ "conversation_id": id, "user_id": me });
            store(cx).update(cx, |s, cx| s.apply_local("CONVERSATION_MEMBER_REMOVE", &data, cx));
        });
        self.confirm_action(t("people_group_leave_confirm"), t("people_group_leave_action"), t("people_group_leave_busy"), run, cx);
        if let Some(c) = self.confirm.as_mut() {
            c.then = Some(then);
        }
    }
}

/// The security number dialog (SafetyNumberDialog): whose it is, the number once loaded, and what went wrong.
pub struct SafetyAsk {
    pub user: String,
    pub name: String,
    pub number: Option<crate::e2e::engine::contacts::SafetyNumber>,
    pub problem: Option<String>,
    pub busy: bool,
    /// The latest load's number: an answer for one the person left is dropped.
    pub load: u64,
}

impl AppView {
    /// A contact's security number, one dialog for the app, as a profile, a member's menu or a changed key's notice
    /// asks for it.
    pub(crate) fn open_safety_number(&mut self, user: &str, name: &str, cx: &mut Context<Self>) {
        self.safety = Some(SafetyAsk { user: user.to_string(), name: name.to_string(), number: None, problem: None, busy: false, load: 0 });
        self.load_safety_number(None, cx);
    }

    /// The contact's number now, `said` shown above it (why it's another one).
    fn load_safety_number(&mut self, said: Option<String>, cx: &mut Context<Self>) {
        let Some(ask) = self.safety.as_mut() else { return };
        ask.load += 1;
        ask.number = None;
        ask.problem = said;
        let (load, user, name) = (ask.load, ask.user.clone(), ask.name.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let got = cx.background_spawn(async move { crate::e2e::app::safety_number(&user, &name) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(ask) = this.safety.as_mut().filter(|a| a.load == load) {
                    match got {
                        Ok(n) => ask.number = Some(n),
                        Err(words) => ask.problem = Some(words),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Mark as verified: only while the number is the one the person compared; one that changed meanwhile shows its new
    /// number, and says so.
    fn verify_safety_number(&mut self, cx: &mut Context<Self>) {
        let Some(ask) = self.safety.as_mut() else { return };
        let Some(number) = ask.number.clone() else { return };
        if ask.busy {
            return;
        }
        ask.busy = true;
        let (user, name) = (ask.user.clone(), ask.name.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (u, n, d) = (user.clone(), name.clone(), number.digits.clone());
            let got = cx.background_spawn(async move { crate::e2e::app::verify_contact(&u, &d, &n) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(ask) = this.safety.as_mut().filter(|a| a.user == user) {
                    ask.busy = false;
                    match got {
                        Ok(true) => {}
                        Ok(false) => {
                            let said = crate::i18n::tv("e2e_safety_changed", &[("name", name.clone().into())]);
                            this.load_safety_number(Some(said), cx);
                        }
                        Err(words) => ask.problem = Some(words),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn safety_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ask = self.safety.as_ref()?;
        let th = theme(cx).clone();
        let verified = crate::e2e::app::shown().contacts.verified.get(&ask.user).copied().unwrap_or(false);
        let mut col = div().flex().flex_col().items_center().gap(px(12.));
        match &ask.number {
            Some(number) => {
                let mut grid = div().grid().grid_cols(4).gap_x(px(20.)).gap_y(px(6.)).font_family(crate::theme::faces::MONO).text_size(px(17.)).text_color(th.c.ink);
                for group in number.digits.split(' ') {
                    grid = grid.child(group.to_string());
                }
                col = col.child(grid);
                if let Some(svg) = crate::shell::e2e_gate::qr_svg(&number.qr) {
                    col = col.child(div().size(px(192.)).flex_none().rounded(px(8.)).overflow_hidden().child(crate::ui::svg_image::svg_image(&svg).size(px(192.))));
                }
                col = col.child(div().text_center().text_size(px(13.)).text_color(th.c.ink2).child(crate::i18n::tv("e2e_safety_compare", &[("name", ask.name.clone().into())])));
                if verified {
                    col = col.child(div().flex().items_center().gap(px(6.)).text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.alive_text).child(verified_mark(&th)).child(t("e2e_verified")));
                } else {
                    col = col.child(ui::button("safety-verify", t("e2e_mark_verified"), ui::Variant::Primary, ui::Size::Md, ask.busy, cx).when(!ask.busy, |b| b.on_click(cx.listener(|this, _, _, cx| this.verify_safety_number(cx)))));
                }
            }
            None if ask.problem.is_none() => {
                col = col.child(div().flex().items_center().gap(px(8.)).text_size(px(13.)).text_color(th.c.ink2).child(ui::spinner("safety-loading", 16., th.c.line, th.c.ink2)).child(t("e2e_safety_loading")));
            }
            None => {}
        }
        if let Some(problem) = &ask.problem {
            col = col.child(div().text_center().text_size(px(13.)).text_color(th.c.danger).child(problem.clone()));
        }
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts {
                    title: t("e2e_verify_number").into(),
                    description: Some(crate::i18n::tv("e2e_safety_digits", &[("name", ask.name.clone().into())]).into()),
                    body: vec![col.into_any_element()],
                    foot: vec![],
                    width: 440.,
                    lead: None,
                    close_outside: true,
                },
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.safety = None;
                        cx.notify();
                    });
                },
                window,
                cx,
            )
            .into_any_element(),
        )
    }

    /// KeyChangeNotice: each contact's changed key over a conversation's message box, until the person closes it, with
    /// their security number to check; for one the person had verified, the strong notice.
    pub(crate) fn key_change_notices(&mut self, conv: &Conversation, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let changes = crate::e2e::app::shown().contacts.changes;
        let me = store(cx).read(cx).state.me().map(str::to_string);
        let members: Vec<String> = conv.members.iter().map(|m| m.user_id.clone()).filter(|u| Some(u) != me.as_ref()).collect();
        crate::e2e::engine::contacts::changed_in(&changes, &members)
            .into_iter()
            .filter_map(|user| {
                let change = changes.get(&user)?.clone();
                let name = conv.members.iter().find(|m| m.user_id == user).map(|m| m.user.alias.clone().unwrap_or_else(|| m.user.username.clone())).unwrap_or_else(|| user.clone());
                let mut text = crate::i18n::tv("e2e_key_changed", &[("name", name.clone().into())]);
                if change.verified {
                    text = format!("{text} {}", crate::i18n::tv("e2e_key_changed_verified", &[("name", name.clone().into())]));
                }
                let (u1, n1, u2, c2) = (user.clone(), name.clone(), user.clone(), change.change.clone());
                let row = div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .line_height(relative(1.3))
                    .when(change.verified, |d| d.mb(px(8.)).rounded(px(12.)).px(px(12.)).py(px(8.)).bg(crate::theme::mix_alpha(th.c.danger, 0.1)).text_color(th.c.ink))
                    .when(!change.verified, |d| d.px(px(6.)).pb(px(8.)).text_color(th.c.ink2))
                    .child(ui::lucide("shield-alert", 16., if change.verified { th.c.danger } else { th.c.ink2 }).flex_none())
                    .child(div().min_w_0().flex_1().child(text))
                    .child(ui::button(SharedString::from(format!("key-verify-{user}")), t("e2e_verify_number"), ui::Variant::Secondary, ui::Size::Sm, false, cx).on_click(cx.listener(move |this, _, _, cx| this.open_safety_number(&u1, &n1, cx))))
                    .child(
                        ui::icon_button(SharedString::from(format!("key-close-{user}")), "x", ui::Size::Sm, false, false, move |_, _, _| crate::e2e::app::close_key_change(&u2, &c2), cx)
                            .tooltip(ui::tooltip::tip(t("e2e_key_changed_close"), None)),
                    );
                Some(row.into_any_element())
            })
            .collect()
    }

    /// askBeforeSend: a verified contact's changed key asks before what goes to the conversation next, naming them;
    /// their yes, to the changes they were shown, lets it go (and what waited with it), then `go` runs. Nothing to ask,
    /// `go` runs at once. A no keeps everything as it was, then `no` runs, when there's one: what waited for the answer.
    pub(crate) fn ask_before_send(&mut self, conversation: &str, go: Box<dyn FnOnce(&mut AppView, &mut Context<AppView>)>, no: Option<crate::chat::actions::ConfirmNo>, cx: &mut Context<Self>) {
        // Most sends: no change waits for anyone's yes, and nothing need be asked of the engine.
        let pending = crate::e2e::app::shown().contacts.changes.values().any(|c| c.verified && !c.confirmed);
        if !pending {
            return go(self, cx);
        }
        let id = conversation.to_string();
        let members: Vec<crate::model::ConversationMember> = store(cx).read(cx).state.conversations.iter().find(|c| c.id == id).map(|c| c.members.clone()).unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let changes = cx.background_spawn(async move { crate::e2e::app::key_changes_in(&id) }).await;
            let _ = this.update(cx, |this, cx| {
                let users: Vec<String> = changes.keys().cloned().collect();
                let waiting = crate::e2e::engine::contacts::waiting_for_yes(&changes, &users);
                if waiting.is_empty() {
                    return go(this, cx);
                }
                let names: Vec<String> = waiting.iter().map(|u| members.iter().find(|m| &m.user_id == u).map(|m| m.user.alias.clone().unwrap_or_else(|| m.user.username.clone())).unwrap_or_else(|| u.clone())).collect();
                let message = crate::i18n::tv("e2e_key_changed_verified", &[("name", crate::i18n::format_conjunction(&names).into())]);
                let shown: Vec<(String, String)> = waiting.iter().map(|u| (u.clone(), changes.get(u).map(|c| c.change.clone()).unwrap_or_default())).collect();
                let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || {
                    crate::e2e::app::confirm_key_changes(shown.clone());
                    Ok(None)
                });
                let go = std::rc::Rc::new(std::cell::RefCell::new(Some(go)));
                let then: crate::chat::actions::ConfirmThen = std::rc::Rc::new(move |this, ok, cx| {
                    if ok {
                        if let Some(go) = go.borrow_mut().take() {
                            go(this, cx);
                        }
                    }
                });
                this.confirm_action(message, t("e2e_send_anyway"), t("e2e_send_anyway"), run, cx);
                if let Some(c) = this.confirm.as_mut() {
                    c.then = Some(then);
                    c.no = no;
                }
            });
        })
        .detach();
    }
}

/// VerifiedMark: a verified contact's shield, in the alive ink.
pub(crate) fn verified_mark(th: &crate::theme::Theme) -> gpui::Svg {
    ui::lucide("shield-check", 16., th.c.alive_text)
}

/// What the share dialog says of a share once answered (sharing.ts' outcomeLine; `name`: whom it went to): nothing when
/// it went whole; that it was cut, from when the member gets every message; why it didn't go.
pub(crate) fn share_outcome_line(outcome: &crate::e2e::engine::history::ShareOutcome, name: &str) -> Option<String> {
    use crate::e2e::engine::history::ShareOutcome;
    match outcome {
        ShareOutcome::Sent { truncated: false, .. } => None,
        ShareOutcome::Sent { start, .. } => {
            let tm = crate::local_time::local_tm(start.div_euclid(1000));
            let date = crate::i18n::format_date_long((tm.tm_year + 1900, (tm.tm_mon + 1) as u32, tm.tm_mday as u32));
            Some(crate::i18n::tv("e2e_share_history_truncated", &[("name", name.to_string().into()), ("date", date.into())]))
        }
        ShareOutcome::Limit { retry_after_ms } => {
            // formatRelativeTime(minutes, "minute"), in English's words.
            let minutes = retry_after_ms.div_ceil(60_000).max(1);
            let when = if minutes == 1 { "in 1 minute".to_string() } else { format!("in {minutes} minutes") };
            Some(crate::i18n::tv("e2e_share_history_limit", &[("when", when.into())]))
        }
        ShareOutcome::NoDevice => Some(crate::i18n::tv("e2e_share_history_no_device", &[("name", name.to_string().into())])),
        ShareOutcome::Refused { error } => Some(error.clone().unwrap_or_else(|| t("e2e_share_history_failed"))),
    }
}

/// Each range's words (sharing.ts' RANGE_WORDS): the dialog's choices.
fn range_words(range: &str) -> String {
    t(match range {
        "day" => "e2e_range_day",
        "week" => "e2e_range_week",
        "month" => "e2e_range_month",
        _ => "e2e_range_all",
    })
}

/// The share dialog (ShareHistoryDialog): with whom, how far back, and what it said once answered (`done` once it went
/// cut, so nothing more is offered).
pub struct ShareAsk {
    pub conversation: String,
    pub user: String,
    pub name: String,
    pub range: &'static str,
    pub sharing: bool,
    pub said: Option<(String, bool)>,
}

impl AppView {
    /// A member menu's Share history: how far back, then the share, on the person's tap alone.
    pub(crate) fn open_share_history(&mut self, conversation: &str, user: &str, name: &str, cx: &mut Context<Self>) {
        self.share_ask = Some(ShareAsk { conversation: conversation.into(), user: user.into(), name: name.into(), range: "week", sharing: false, said: None });
        cx.notify();
    }

    /// Share: once the API took it the dialog closes (its notice shows in the chat), unless it was cut; one that didn't
    /// go says why, and Share goes again.
    fn share_history_now(&mut self, cx: &mut Context<Self>) {
        let ready = crate::e2e::app::state().name() == "ready";
        let Some(ask) = self.share_ask.as_mut().filter(|a| !a.sharing && ready) else { return };
        ask.sharing = true;
        ask.said = None;
        let (conversation, user, name, range) = (ask.conversation.clone(), ask.user.clone(), ask.name.clone(), ask.range);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (c, u) = (conversation.clone(), user.clone());
            let got = cx.background_spawn(async move { crate::e2e::app::share_history(&c, &u, range) }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(ask) = this.share_ask.as_mut().filter(|a| a.conversation == conversation && a.user == user) else { return };
                ask.sharing = false;
                match got {
                    Ok(outcome) => match share_outcome_line(&outcome, &name) {
                        None => this.share_ask = None,
                        Some(text) => ask.said = Some((text, matches!(outcome, crate::e2e::engine::history::ShareOutcome::Sent { .. }))),
                    },
                    Err(words) => ask.said = Some((words, false)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn share_history_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ask = self.share_ask.as_ref()?;
        let th = theme(cx).clone();
        let ready = crate::e2e::app::state().name() == "ready";
        let (sharing, done) = (ask.sharing, ask.said.as_ref().is_some_and(|s| s.1));
        let locked = sharing || done;
        // Its arrows, Home and End move the focus and the range among the options (RadioGroup's keys).
        let (stops, view) = (crate::ui::focus::Stops::default(), cx.entity().downgrade());
        let mut list = div().flex().flex_col().gap(px(4.)).on_key_down(crate::ui::focus::radio_keys(&stops, false, move |i, _, cx| {
            let _ = view.update(cx, |this, cx| {
                if let Some(a) = this.share_ask.as_mut() {
                    a.range = crate::e2e::engine::history::RANGES[i];
                    cx.notify();
                }
            });
        }));
        for (i, range) in crate::e2e::engine::history::RANGES.into_iter().enumerate() {
            let checked = ask.range == range;
            let words = range_words(range);
            let mut chars = words.chars();
            let label: String = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
            let (hover, ink) = (crate::theme::mix_alpha(th.c.ink, 0.05), th.c.ink);
            list = list.child(
                div()
                    .id(SharedString::from(format!("share-range-{range}")))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(12.))
                    .px(px(12.))
                    .py(px(8.))
                    .text_size(px(14.))
                    .text_color(ink)
                    .when(checked, |d| d.bg(crate::theme::mix_alpha(th.c.ink, 0.1)))
                    .when(locked, |d| d.opacity(0.5))
                    .when(!locked, |d| {
                        d.cursor_pointer().hover(move |s| s.bg(hover)).on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(a) = this.share_ask.as_mut() {
                                a.range = range;
                                cx.notify();
                            }
                        }))
                    })
                    .child(
                        div()
                            .size(px(16.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .border(px(2.))
                            .border_color(if checked { th.c.accent } else { th.c.line })
                            .when(checked, |d| d.child(div().size(px(8.)).rounded_full().bg(th.c.accent))),
                    )
                    .child(label)
                    .focus_stop(px(12.), None)
                    .tab_stop(checked)
                    .skip(locked)
                    .listed(&stops, i),
            );
        }
        let mut body = vec![list.into_any_element()];
        let note = |text: String, quiet: bool| div().text_size(px(13.)).line_height(relative(1.35)).text_color(if quiet { th.c.ink2 } else { th.c.danger }).child(text).into_any_element();
        if let Some((text, done)) = &ask.said {
            body.push(note(text.clone(), *done));
        } else if !ready {
            body.push(note(t("e2e_not_ready"), false));
        }
        let mut foot = vec![div().flex_1().into_any_element()];
        if !done {
            foot.push(
                ui::button("share-cancel", t("e2e_cancel"), ui::Variant::Quiet, ui::Size::Md, sharing, cx)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.share_ask.as_ref().is_some_and(|a| a.sharing) {
                            this.share_ask = None;
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
            );
            let label = if sharing { t("e2e_share_history_sharing") } else { t("e2e_share_history_send") };
            foot.push(ui::button("share-send", label, ui::Variant::Primary, ui::Size::Md, sharing || !ready, cx).on_click(cx.listener(|this, _, _, cx| this.share_history_now(cx))).into_any_element());
        }
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts {
                    title: crate::i18n::tv("e2e_share_history_with", &[("name", ask.name.clone().into())]).into(),
                    description: Some(crate::i18n::tv("e2e_share_history_line", &[("name", ask.name.clone().into())]).into()),
                    body,
                    foot,
                    width: 440.,
                    lead: None,
                    close_outside: !sharing,
                },
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        // While the share is on its way it doesn't close: its answer says how it went.
                        if !this.share_ask.as_ref().is_some_and(|a| a.sharing) {
                            this.share_ask = None;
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

    /// SharedHistoryOffer: what other members shared of the conversation's history with this person, over its message
    /// box, the engine's newest three: who shared how far back, Add to this device (on the person's word alone, Ruling
    /// 22) and Dismiss. One that didn't come in says so, and can be asked again.
    pub(crate) fn shared_offers(&mut self, conv: &Conversation, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let offers = crate::e2e::app::shown().offers.get(&conv.id).cloned().unwrap_or_default();
        offers
            .into_iter()
            .map(|offer| {
                let name = conv.members.iter().find(|m| m.user_id == offer.from_user_id).map(|m| m.user.alias.clone().filter(|a| !a.is_empty()).unwrap_or_else(|| m.user.username.clone())).unwrap_or_else(|| offer.from_user_id.chars().take(8).collect());
                let mut text = crate::i18n::tv("e2e_shared_with_you", &[("a", name.into()), ("range", offer.range.clone().unwrap_or_else(|| "all".into()).into())]);
                if self.offers_failed.contains(&offer.share_id) {
                    text = format!("{text} {}", t("e2e_shared_add_failed"));
                }
                let adding = self.offers_adding.contains(&offer.share_id);
                let (add_id, dismiss_id) = (offer.share_id.clone(), offer.share_id.clone());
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
                    .child(ui::button(SharedString::from(format!("offer-add-{}", offer.share_id)), t("e2e_shared_add"), ui::Variant::Primary, ui::Size::Sm, adding, cx).when(!adding, |b| {
                        b.on_click(cx.listener(move |this, _, _, cx| this.add_shared(&add_id, cx)))
                    }))
                    .child(ui::button(SharedString::from(format!("offer-dismiss-{}", offer.share_id)), t("e2e_dismiss"), ui::Variant::Quiet, ui::Size::Sm, adding, cx).when(!adding, |b| {
                        b.on_click(cx.listener(move |this, _, _, cx| {
                            this.offers_failed.remove(&dismiss_id);
                            crate::e2e::app::dismiss_shared(&dismiss_id);
                            cx.notify();
                        }))
                    }))
                    .into_any_element()
            })
            .collect()
    }

    /// Add to this device: the package comes in, and the engine has the conversation's rows read again.
    fn add_shared(&mut self, share: &str, cx: &mut Context<Self>) {
        if !self.offers_adding.insert(share.to_string()) {
            return;
        }
        self.offers_failed.remove(share);
        cx.notify();
        let share = share.to_string();
        cx.spawn(async move |this, cx| {
            let s = share.clone();
            let got = cx.background_spawn(async move { crate::e2e::app::import_shared(&s) }).await;
            let _ = this.update(cx, |this, cx| {
                this.offers_adding.remove(&share);
                if let Err(e) = got {
                    log::error!("[e2e] A shared history didn't come in: {e}");
                    this.offers_failed.insert(share.clone());
                }
                cx.notify();
            });
        })
        .detach();
    }
}
