//! FriendsView's New chat sheet (#206), opened over whatever is on screen by the Create chooser's Chat and Group and by
//! the Friends row's menu: the friends to pick, a name once two or more are picked (its place kept while hidden, so the
//! rows don't move), then Start chat or Create group. One friend picked opens the DM with them (lib/groups.ts's
//! newConversation); a group takes a name and 20 members at most, its owner among them. Opened for a chat (the
//! chooser's Chat, #771), it takes one friend, a press on another moving the pick, and has no name. Conversations are
//! made through the E2E engine's createConversation, which without an engine is the API's
//! `POST /api/users/@me/conversations` alone (madeAlone); on this platform the API answers 426 until its `desktop-linux`
//! entry, and the sheet says so.
use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative,
};

use crate::i18n::{t, tv};
use crate::shell::AppView;
use crate::store::store;
use crate::theme::theme;
use crate::ui::{self, Size, Variant, avatar::avatar, focus::FocusStop, text_input::TextInput};

/// MAX_MEMBERS (decision 17): a group's members, its owner among them.
pub const MAX_MEMBERS: usize = 20;

/// newConversation's plan.
#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    Refused(&'static str),
    Dm(String),
    Group(String, Vec<String>),
}

/// NewChatKind (lib/groups.ts): what the new chat dialog opens for. `Group`, any number of friends, one of them being the
/// DM with them; `Chat`, from the Create chooser's Chat (#771): a direct message, so one friend, the one pressed last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NewChatKind {
    Chat,
    #[default]
    Group,
}

/// pickFriend: the friends picked once `user` is pressed. For a group they join the others or leave them; for a direct
/// message they're the one picked, or nobody when pressed again.
pub fn pick_friend(picked: &[String], user: &str, kind: NewChatKind) -> Vec<String> {
    let had = picked.iter().any(|u| u == user);
    match kind {
        NewChatKind::Chat if had => vec![],
        NewChatKind::Chat => vec![user.to_string()],
        NewChatKind::Group if had => picked.iter().filter(|u| *u != user).cloned().collect(),
        NewChatKind::Group => picked.iter().cloned().chain([user.to_string()]).collect(),
    }
}

/// startsDirectMessage: whether the dialog says it starts a direct message (its title and its button): always for a
/// chat, and for a group while one friend is picked, which is the DM with them.
pub fn starts_direct_message(kind: NewChatKind, picked: usize) -> bool {
    kind == NewChatKind::Chat || picked == 1
}

/// newConversation: one friend is the DM with them, whatever name was typed; a group is two friends or more, named.
/// Nobody picked is refused in the words of what the dialog was opened for.
pub fn new_conversation(picked: &[String], typed_name: &str, kind: NewChatKind) -> Plan {
    match picked.len() {
        0 => Plan::Refused(if kind == NewChatKind::Chat { "people_new_chat_pick_friend" } else { "people_new_group_pick_friend" }),
        1 => Plan::Dm(picked[0].clone()),
        n if n + 1 > MAX_MEMBERS => Plan::Refused("e2e_group_full"),
        _ => match typed_name.trim() {
            "" => Plan::Refused("people_new_group_name_missing"),
            name => Plan::Group(name.to_string(), picked.to_vec()),
        },
    }
}

pub struct NewChat {
    pub kind: NewChatKind,
    pub picked: Vec<String>,
    pub name: Entity<TextInput>,
    pub refusal: Option<&'static str>,
    pub error: Option<String>,
    pub busy: bool,
}

impl AppView {
    pub(crate) fn open_new_chat(&mut self, kind: NewChatKind, cx: &mut Context<Self>) {
        let name = cx.new(|cx| TextInput::new(cx, t("people_new_group_name_placeholder")));
        self.new_chat = Some(NewChat { kind, picked: vec![], name, refusal: None, error: None, busy: false });
        cx.notify();
    }

    fn toggle_picked(&mut self, user: &str, cx: &mut Context<Self>) {
        let Some(nc) = self.new_chat.as_mut() else { return };
        nc.picked = pick_friend(&nc.picked, user, nc.kind);
        nc.refusal = None;
        cx.notify();
    }

    /// handleCreateGroup.
    fn create_chat(&mut self, cx: &mut Context<Self>) {
        let Some(nc) = self.new_chat.as_mut() else { return };
        if nc.busy {
            return;
        }
        nc.error = None;
        nc.refusal = None;
        let plan = new_conversation(&nc.picked, nc.name.read(cx).text(), nc.kind);
        let body = match &plan {
            Plan::Refused(why) => {
                nc.refusal = Some(why);
                cx.notify();
                return;
            }
            Plan::Dm(user) => serde_json::json!({ "type": 1, "user_id": user }),
            Plan::Group(name, users) => serde_json::json!({ "type": 2, "name": name, "user_ids": users }),
        };
        let dm = matches!(plan, Plan::Dm(_));
        nc.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::request("POST", "/api/users/@me/conversations", Some(&body), crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(v) => {
                        let id = v["id"].as_str().unwrap_or("").to_string();
                        if let Ok(conv) = serde_json::from_value::<crate::model::Conversation>(v) {
                            store(cx).update(cx, |s, cx| {
                                if !s.state.conversations.iter().any(|c| c.id == conv.id) {
                                    s.state_mut().conversations.insert(0, conv);
                                }
                                cx.notify();
                            });
                        }
                        this.new_chat = None;
                        this.open_conversation(&id, crate::shell::pane::OpenHow::Here, cx);
                    }
                    Err(e) => {
                        if let Some(nc) = this.new_chat.as_mut() {
                            nc.busy = false;
                            nc.error = Some(crate::api::api_error(&e, &t(if dm { "people_new_chat_failed" } else { "people_new_group_failed" })));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn new_chat_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let nc = self.new_chat.as_ref()?;
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let me = st.me().map(str::to_string);
        let picked = nc.picked.clone();
        let kind = nc.kind;
        // Its title and its button say a chat while it starts one: opened for a chat, or a group's with one friend.
        let starts_chat = starts_direct_message(kind, picked.len());
        let (refusal, error, name) = (nc.refusal, nc.error.clone(), nc.name.clone());
        let label = |s: String| div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(s);
        let mut friends = div().id("new-chat-friends").max_h(px(240.)).overflow_y_scroll().rounded(px(11.)).bg(th.c.card).p(px(4.)).flex().flex_col();
        if st.friends.is_empty() {
            friends = friends.child(div().p(px(16.)).text_center().text_size(px(13.)).text_color(th.c.ink2).child(t("people_new_chat_no_friends")));
        }
        for f in &st.friends {
            let other = f.other(me.as_deref());
            let selected = picked.contains(&other.id);
            let (hover, tint) = (th.c.hover, th.c.accent_tint);
            let uid = other.id.clone();
            let name = other.alias.clone().filter(|a| !a.is_empty()).unwrap_or_else(|| other.username.clone());
            friends = friends.child(
                div()
                    .id(SharedString::from(format!("new-chat-{}", other.id)))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(selected, |d| d.bg(tint))
                    .when(!selected, |d| d.hover(move |s| s.bg(hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_picked(&uid, cx)))
                    .child(avatar(SharedString::from(format!("new-chat-av-{}", other.id)), crate::common::avatar_url(other.avatar.as_deref()), &name, 32.))
                    .child(div().min_w_0().flex_1().truncate().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(name))
                    .when(selected, |d| d.child(ui::lucide("check", 16., th.c.accent_text).flex_none()))
                    // A button (FOCUS_RING), rounded-lg.
                    .focus_stop(px(8.), None),
            );
        }
        let head = div()
            .flex()
            .items_baseline()
            .child(label(t("people_new_chat_friends")))
            .when(!picked.is_empty(), |d| d.child(div().ml(px(4.)).text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(th.c.accent_text).child(tv("people_new_chat_chosen", &[("count", picked.len().into())]))));
        let group = picked.len() > 1;
        let mut body = vec![div().min_h_0().flex().flex_col().gap(px(6.)).child(head).child(friends).into_any_element()];
        // A name only for a group; its place is kept while hidden. Opened for a chat, which takes one friend, it has none.
        if kind == NewChatKind::Group {
            body.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .when(!group, |d| d.invisible())
                    .child(label(t("people_new_group_name")))
                    .child(ui::field(&name, false, false, None, window, cx))
                    .into_any_element(),
            );
        }
        if let Some(note) = refusal.map(|r| t(r)).or(error) {
            body.push(div().px(px(12.)).py(px(8.)).rounded(px(10.)).bg(crate::theme::mix_alpha(th.c.danger, 0.12)).text_size(px(13.)).line_height(relative(1.35)).text_color(th.c.danger).child(note).into_any_element());
        }
        let busy = nc.busy;
        let cancel = ui::button("new-chat-cancel", t("dialog_cancel"), Variant::Quiet, Size::Md, false, cx).on_click(cx.listener(|this, _, _, cx| {
            this.new_chat = None;
            cx.notify();
        }));
        let go = ui::button("new-chat-go", if starts_chat { t("people_new_chat_start") } else { t("people_new_group_create") }, Variant::Primary, Size::Md, busy, cx).on_click(cx.listener(|this, _, _, cx| this.create_chat(cx)));
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts {
                    title: if starts_chat { t("people_new_chat_title") } else { t("people_new_group_title") }.into(),
                    description: None,
                    body,
                    foot: vec![div().flex_1().into_any_element(), cancel.into_any_element(), go.into_any_element()],
                    width: 420.,
                    lead: None,
                    close_outside: true,
                },
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.new_chat = None;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_friend_is_a_dm_and_a_group_needs_a_name() {
        use NewChatKind::Group;
        assert_eq!(new_conversation(&[], "x", Group), Plan::Refused("people_new_group_pick_friend"));
        assert_eq!(new_conversation(&["a".into()], "ignored", Group), Plan::Dm("a".into()));
        assert_eq!(new_conversation(&["a".into(), "b".into()], "  ", Group), Plan::Refused("people_new_group_name_missing"));
        assert_eq!(new_conversation(&["a".into(), "b".into()], " Crew ", Group), Plan::Group("Crew".into(), vec!["a".into(), "b".into()]));
        let many: Vec<String> = (0..20).map(|i| i.to_string()).collect();
        assert_eq!(new_conversation(&many, "x", Group), Plan::Refused("e2e_group_full"));
    }

    // desktop#771: the Create chooser's Chat opens the dialog for a direct message: one friend, the one pressed last, and
    // nobody picked is refused in its own words. Its Group opens it as the Friends row's New group does.
    #[test]
    fn opened_for_a_chat_it_takes_one_friend_and_says_a_chat() {
        use NewChatKind::{Chat, Group};
        let one = |u: &str| vec![u.to_string()];
        assert_eq!(pick_friend(&[], "a", Chat), one("a"));
        assert_eq!(pick_friend(&one("a"), "b", Chat), one("b"));
        assert_eq!(pick_friend(&one("a"), "a", Chat), Vec::<String>::new());
        assert_eq!(pick_friend(&one("a"), "b", Group), vec!["a".to_string(), "b".to_string()]);
        assert_eq!(pick_friend(&["a".into(), "b".into()], "a", Group), one("b"));
        assert_eq!(new_conversation(&[], "", Chat), Plan::Refused("people_new_chat_pick_friend"));
        assert_eq!(new_conversation(&one("b"), "", Chat), Plan::Dm("b".into()));
        assert!(starts_direct_message(Chat, 0) && starts_direct_message(Group, 1));
        assert!(!starts_direct_message(Group, 0) && !starts_direct_message(Group, 2));
        assert_eq!(crate::i18n::t("people_new_chat_pick_friend"), "Pick a friend to chat with");
    }
}
