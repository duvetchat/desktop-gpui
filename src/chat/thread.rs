//! A message's thread (MessageList's thread sheet, lib/threads.ts): the thread as it is now, each message a
//! MessagePreview in a card with its Reply, over the thread's own message box, which replies to the root (mentioning
//! its author) or to the message picked.
use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder, px,
};

use crate::chat::markdown::Names;
use crate::chat::model::GatewayMessage;
use crate::i18n::{t, tv};
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{radius, theme};
use crate::ui::{self, message_box::{MessageBox, MessageBoxEvent}};

pub struct ThreadView {
    pub room: String,
    pub root: GatewayMessage,
    pub loading: bool,
    pub error: Option<String>,
    pub loaded: Vec<GatewayMessage>,
    pub input: Entity<MessageBox>,
    /// The message of the thread picked to reply to, and its @; else the root, mentioning its author.
    pub reply_to: Option<(String, bool)>,
}

/// threadNow: the thread's messages as loaded, each as the list has it now, and the replies to any of them the list
/// has since, oldest first.
pub fn thread_now(loaded: &[GatewayMessage], list: &[GatewayMessage]) -> Vec<GatewayMessage> {
    if loaded.is_empty() {
        return vec![];
    }
    let mut shown: Vec<GatewayMessage> = loaded.iter().map(|m| list.iter().find(|x| x.id == m.id).cloned().unwrap_or_else(|| m.clone())).collect();
    loop {
        let mut grew = false;
        for m in list {
            let to = m.referenced_message.as_ref().and_then(|r| r.message_id.clone());
            if let Some(to) = to {
                if shown.iter().any(|s| s.id == to) && !shown.iter().any(|s| s.id == m.id) {
                    shown.push(m.clone());
                    grew = true;
                }
            }
        }
        if !grew {
            break;
        }
    }
    shown.sort_by(|a, b| crate::i18n::parse_rfc3339(&a.created_at).cmp(&crate::i18n::parse_rfc3339(&b.created_at)).then(a.id.cmp(&b.id)));
    shown
}

impl AppView {
    /// openThreadModal: the sheet, then the thread from the API.
    pub(crate) fn open_thread(&mut self, room: &str, root: GatewayMessage, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| MessageBox::new(cx, t("chat_thread_placeholder")));
        let names = crate::chat::view::chip_names(room, &store(cx).read(cx).state);
        input.update(cx, |i, cx| i.set_names(names, cx));
        cx.subscribe_in(&input, window, |this, _, ev: &MessageBoxEvent, window, cx| match ev {
            MessageBoxEvent::Submitted => this.send_in_thread(cx),
            MessageBoxEvent::Escape => {
                // Escape closes the thread; the reply bar's × goes back to the root.
                this.thread = None;
                cx.notify();
                let _ = window;
            }
            _ => {}
        })
        .detach();
        gpui::Focusable::focus_handle(input.read(cx), cx).focus(window);
        self.message_menu = None;
        self.thread = Some(ThreadView { room: room.to_string(), root: root.clone(), loading: true, error: None, loaded: vec![], input, reply_to: None });
        cx.notify();
        let (room, id) = (room.to_string(), root.id.clone());
        cx.spawn(async move |this, cx| {
            let path = format!("/api/rooms/{room}/messages/{id}/thread");
            let got = cx.background_spawn(async move { crate::api::request("GET", &path, None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(t) = this.thread.as_mut().filter(|t| t.root.id == id) else { return };
                t.loading = false;
                match got.and_then(|v| Ok(serde_json::from_value::<Vec<GatewayMessage>>(v)?)) {
                    Ok(list) => t.loaded = list,
                    Err(e) => t.error = Some(crate::api::api_error(&e, &crate::i18n::t("chat_thread_load_failed"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// sendThreadReply: the box's text as a reply to the message picked, or to the root mentioning its author.
    pub(crate) fn send_in_thread(&mut self, cx: &mut Context<Self>) {
        let Some(th) = self.thread.as_mut() else { return };
        let text = th.input.read(cx).text().trim().to_string();
        if text.is_empty() {
            return;
        }
        let reply = th.reply_to.take().unwrap_or((th.root.id.clone(), true));
        let room = th.room.clone();
        th.input.update(cx, |i, cx| i.set_text("", cx));
        store(cx).update(cx, |s, cx| s.send_room_message(&room, crate::store::messages::Outgoing { content: text, reply_to: Some(reply), ..Default::default() }, cx));
        cx.notify();
    }

    pub(crate) fn thread_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tv_ = self.thread.as_ref()?;
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let space = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == tv_.room)).cloned();
        let list = st.room_messages.get(&tv_.room).map(|l| l.messages.clone()).unwrap_or_default();
        let shown = thread_now(&tv_.loaded, &list);
        let names = Names {
            users: space.as_ref().map(|s| crate::chat::members::space_members(s, &st).into_iter().map(|m| (m.user_id, m.name)).collect()).unwrap_or_default(),
            rooms: st.spaces.iter().flat_map(|sp| crate::permissions::mentionable_rooms(sp).into_iter().map(|r| (r.id.clone(), r.name.clone())).collect::<Vec<_>>()).collect(),
            emojis: crate::chat::emoji_data::custom_emojis(&st).into_iter().map(|e| (e.id, e.name)).collect(),
            hits: vec![],
            on_click: Some(crate::chat::view::text_clicks(space.as_ref().map(|s| s.id.clone()), cx.entity().downgrade())),
            on_menu: Some(crate::chat::default_menu::link_menu(cx.entity().downgrade())),
        };
        let entity = cx.entity().downgrade();
        let seen = crate::chat::embeds::Seen::of(self);
        let (root_author, _, _) = crate::chat::view::author_of(&tv_.root, space.as_ref());
        let mut body = div().id("thread-list").min_h_0().flex_1().max_h(px(520.)).overflow_y_scroll().py(px(4.));
        if tv_.loading {
            body = body.child(div().py(px(32.)).flex().justify_center().child(ui::spinner("thread-spin", 24., th.c.line, th.c.ink2)));
        } else if let Some(e) = &tv_.error {
            body = body.child(div().text_size(px(14.)).text_color(th.c.danger).child(e.clone()));
        } else if shown.is_empty() {
            body = body.child(div().text_size(px(14.)).text_color(th.c.ink2).child(t("chat_thread_empty")));
        } else {
            let mut col = div().flex().flex_col().gap(px(8.));
            for m in &shown {
                let group = SharedString::from(format!("thr-{}", m.id));
                let can_reply = !m.is_notice() && !m.is_ephemeral() && !m.is_pending();
                let (author, _, _) = crate::chat::view::author_of(m, space.as_ref());
                let id = m.id.clone();
                col = col.child(
                    div()
                        .id(group.clone())
                        .group(group.clone())
                        .relative()
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(radius::CARD)
                        .bg(th.c.card)
                        .shadow(th.shadow.raised.clone())
                        .child(crate::chat::pins::preview(m, space.as_ref(), &tv_.room, &names, self.expanded_previews.contains(&m.id), &seen, &entity, &th, cx))
                        .when(can_reply, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .top(px(6.))
                                    .right(px(6.))
                                    .invisible()
                                    .group_hover(group.clone(), |s| s.visible())
                                    .child(
                                        ui::icon_button(SharedString::from(format!("thr-reply-{id}")), "reply", ui::Size::Sm, false, false, {
                                            let e = entity.clone();
                                            let id = id.clone();
                                            move |_, window, cx| {
                                                let _ = e.update(cx, |this, cx| {
                                                    if let Some(t) = this.thread.as_mut() {
                                                        t.reply_to = Some((id.clone(), true));
                                                        gpui::Focusable::focus_handle(t.input.read(cx), cx).focus(window);
                                                    }
                                                    cx.notify();
                                                });
                                            }
                                        }, cx)
                                        .tooltip(ui::tooltip::tip(tv("chat_thread_reply_to", &[("name", author.clone().into())]), None)),
                                    ),
                            )
                        }),
                );
            }
            body = body.child(col);
        }
        // The thread's own box, which replies in it, and the reply bar of a message picked.
        let picked = tv_.reply_to.as_ref().and_then(|(id, mention)| shown.iter().find(|m| &m.id == id).map(|m| (m.clone(), *mention)));
        let mut foot = div().flex().flex_col();
        if let Some((m, mention)) = picked {
            let (name, _, _) = crate::chat::view::author_of(&m, space.as_ref());
            let me = st.me().map(str::to_string);
            let own = m.author_id == me;
            let line: String = crate::i18n::rich(&tv("chat_reply_to", &[("own", if own { "yes" } else { "no" }.into()), ("name", name.clone().into())])).into_iter().map(|p| match p {
                crate::i18n::Piece::Plain(s) | crate::i18n::Piece::Tag(_, s) => s,
            }).collect();
            foot = foot.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(6.))
                    .pb(px(8.))
                    .text_size(px(12.5))
                    .text_color(th.c.ink2)
                    .child(ui::lucide("reply", 14., th.c.ink2))
                    .child(div().flex_none().child(line))
                    .child(div().min_w_0().flex_1().truncate().child(m.content.clone().unwrap_or_default()))
                    .child(
                        div()
                            .id("thr-mention")
                            .h(px(26.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .rounded(px(8.))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .when(mention, |d| d.bg(th.c.accent_tint).text_color(th.c.accent_text))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some((_, m)) = this.thread.as_mut().and_then(|t| t.reply_to.as_mut()) {
                                    *m = !*m;
                                }
                                cx.notify();
                            }))
                            .child(ui::lucide("at-sign", 13., if mention { th.c.accent_text } else { th.c.ink2 }))
                            .child(t(if mention { "chat_reply_mention_on" } else { "chat_reply_mention_off" })),
                    )
                    .child(ui::icon_button("thr-reply-cancel", "x", ui::Size::Sm, false, false, {
                        let e = entity.clone();
                        move |_, _, cx| {
                            let _ = e.update(cx, |this, cx| {
                                if let Some(t) = this.thread.as_mut() {
                                    t.reply_to = None;
                                }
                                cx.notify();
                            });
                        }
                    }, cx)),
            );
        }
        let focused = tv_.input.read(cx).is_focused(window);
        if !tv_.loading && tv_.error.is_none() {
            foot = foot.child(crate::chat::composer::thread_field(&tv_.input, focused, &th, cx));
        }
        let close = {
            let e = entity.clone();
            move |_: &mut Window, cx: &mut gpui::App| {
                let _ = e.update(cx, |this, cx| {
                    this.thread = None;
                    cx.notify();
                });
            }
        };
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts {
                    title: t("chat_thread_title").into(),
                    description: Some(tv("chat_thread_from", &[("name", root_author.into())]).into()),
                    body: vec![body.into_any_element(), foot.into_any_element()],
                    foot: vec![],
                    width: 672.,
                    lead: None,
                    close_outside: true,
                },
                close,
                window,
                cx,
            )
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: &str, at: &str, reply: Option<&str>) -> GatewayMessage {
        GatewayMessage { id: id.into(), created_at: at.into(), referenced_message: reply.map(|r| crate::chat::model::ReferencedMessage { message_id: Some(r.into()), ..Default::default() }), ..Default::default() }
    }

    #[test]
    fn the_thread_takes_the_lists_replies() {
        let loaded = vec![msg("a", "2026-11-29T10:00:00Z", None), msg("b", "2026-11-29T10:01:00Z", Some("a"))];
        let list = vec![msg("b", "2026-11-29T10:01:00Z", Some("a")), msg("c", "2026-11-29T10:02:00Z", Some("b")), msg("d", "2026-11-29T10:03:00Z", None)];
        let shown: Vec<String> = thread_now(&loaded, &list).into_iter().map(|m| m.id).collect();
        assert_eq!(shown, vec!["a", "b", "c"]);
    }
}
