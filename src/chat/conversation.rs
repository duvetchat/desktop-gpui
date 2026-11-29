//! ConversationView in a pane: its actions in the pane's bar (the call and its menu, a group owner's Add, the members'
//! faces, pins and search) and its body. Conversations are end-to-end encrypted; on this platform the API answers a
//! client without encryption 426 with no minimum (decisions 38 and 39), so the body says so (ConversationUnavailable,
//! UpdateNotice's `no_e2e_here`), as the source's Linux app does before its `desktop-linux` entry.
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
        let busy = false;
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
                .when(busy, |d| d.opacity(0.4))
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
                        .on_click(cx.listener(move |this, _, _, cx| this.start_conversation_call(&c1, false, cx)))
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

    /// startConversationCall: the call starts with the voice phase; until then the press is kept as the intent.
    pub(crate) fn start_conversation_call(&mut self, conversation: &str, video: bool, cx: &mut Context<Self>) {
        log::info!("[calls] call in {conversation} (video: {video}) waits for the voice phase");
        cx.notify();
    }

    /// The conversation's body: ConversationUnavailable in place of its messages and box, and a group's members column.
    pub(crate) fn conversation_body(&mut self, conv: &Conversation, column_open: bool, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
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
