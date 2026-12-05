//! ReactionsDialog: who reacted to a message, from its menu (on its first reaction) or a reaction's right click (on
//! that one): its reactions with their counts down the left, and the picked one's people, oldest first. The Space's
//! members name them; anyone else is asked of the API, once per person shown each time it opens. It follows the
//! reaction events, and closes once no reaction is left.
use std::collections::HashMap;

use gpui::{
    AnyElement, AppContext, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative,
};

use crate::i18n::t;
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{faces, radius, theme};
use crate::ui::{self, avatar::avatar, focus::FocusStop};

pub struct Reactors {
    pub room: String,
    pub message: String,
    pub picked: String,
    /// Opened from the chat's own list, whose box each person's menu's Mention writes in (#445); a preview's (the pins, a
    /// search result, a thread) has none to give.
    pub mention: bool,
    /// What the API said of each person it was asked about: their name, username and avatar, or None for someone it
    /// couldn't say (a deleted user).
    pub profiles: HashMap<String, Option<(String, String, Option<String>)>>,
}

impl AppView {
    pub(crate) fn show_reactors(&mut self, room: &str, message: &str, picked: Option<String>, mention: bool, cx: &mut Context<Self>) {
        let first = store(cx).read(cx).state.room_messages.get(room).and_then(|l| l.messages.iter().find(|m| m.id == message)).and_then(|m| m.reactions.as_ref()).and_then(|r| r.first()).map(|r| r.key());
        self.message_menu = None;
        self.reactors = Some(Reactors { room: room.to_string(), message: message.to_string(), picked: picked.or(first).unwrap_or_default(), mention, profiles: HashMap::new() });
        cx.notify();
    }

    /// reactorOf: a person the view doesn't know, asked of the API (getBotUser), once.
    fn ask_reactor(&mut self, user: &str, cx: &mut Context<Self>) {
        let Some(r) = self.reactors.as_mut() else { return };
        if r.profiles.contains_key(user) {
            return;
        }
        r.profiles.insert(user.to_string(), None);
        let (user, message) = (user.to_string(), r.message.clone());
        cx.spawn(async move |this, cx| {
            let path = format!("/api/users/{user}");
            let got = cx.background_spawn(async move { crate::api::request("GET", &path, None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(r) = this.reactors.as_mut().filter(|r| r.message == message) else { return };
                if let Ok(v) = got {
                    let username = v["username"].as_str().unwrap_or("").to_string();
                    let name = v["alias"].as_str().map(str::to_string).unwrap_or_else(|| username.clone());
                    r.profiles.insert(user, Some((name, username, crate::common::avatar_url(v["avatar"].as_str()))));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn reactors_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let r = self.reactors.as_ref()?;
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let reactions = st.room_messages.get(&r.room).and_then(|l| l.messages.iter().find(|m| m.id == r.message)).and_then(|m| m.reactions.clone()).unwrap_or_default();
        if reactions.is_empty() {
            self.reactors = None;
            return None;
        }
        let current = reactions.iter().find(|x| x.key() == r.picked).unwrap_or(&reactions[0]).clone();
        let space = st.spaces.iter().find(|s| s.rooms.iter().any(|x| x.id == r.room)).cloned();
        // The view's members name them (reactorOf): the Space's, or the conversation's.
        let members = match (&space, st.conversations.iter().find(|c| c.id == r.room)) {
            (Some(s), _) => crate::chat::members::space_members(s, &st),
            (None, Some(c)) => crate::chat::members::conversation_members(c, &st),
            _ => vec![],
        };
        let mut people = vec![];
        let mut ask = vec![];
        for u in &current.users {
            match members.iter().find(|m| &m.user_id == u) {
                Some(m) => people.push((u.clone(), m.name.clone(), Some(m.username.clone()), m.avatar.clone())),
                None => match r.profiles.get(u) {
                    Some(Some((name, username, av))) => people.push((u.clone(), name.clone(), Some(username.clone()), av.clone())),
                    Some(None) => people.push((u.clone(), t("media_reactor_unknown"), None, None)),
                    None => {
                        ask.push(u.clone());
                        people.push((u.clone(), t("media_reactor_unknown"), None, None));
                    }
                },
            }
        }
        let mut tabs = div().id("reactors-tabs").w(px(96.)).flex_none().flex().flex_col().gap(px(2.)).overflow_y_scroll().border_r_1().border_color(th.c.line).pr(px(8.)).pl(px(4.));
        for x in &reactions {
            let selected = x.key() == current.key();
            let key = x.key();
            let hover = th.c.hover;
            let glyph: AnyElement = crate::chat::view::reaction_emoji(x, 18.);
            tabs = tabs.child(
                div()
                    .id(SharedString::from(format!("reactor-tab-{key}")))
                    .h(px(32.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .rounded(radius::TILE)
                    .text_size(px(13.))
                    .cursor_pointer()
                    .when(selected, |d| d.bg(th.c.accent_tint).text_color(th.c.ink))
                    .when(!selected, |d| d.text_color(th.c.ink2).hover(move |s| s.bg(hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(r) = this.reactors.as_mut() {
                            r.picked = key.clone();
                        }
                        cx.notify();
                    }))
                    .child(glyph)
                    .child(div().font_weight(FontWeight::MEDIUM).child(x.count.to_string()))
                    .focus_stop(radius::TILE, None),
            );
        }
        let mut list = div().id("reactors-list").min_w_0().flex_1().overflow_y_scroll().pl(px(8.)).flex().flex_col().gap(px(2.));
        let (space_id, room_id, mention) = (space.as_ref().map(|s| s.id.clone()), r.room.clone(), r.mention);
        for (id, name, username, av) in &people {
            // Their member menu on a right-click (#445): a member as the Space has them, their Profile beside their row;
            // anyone else as the dialog shows them. Its Mention, from the chat's own list, closes the dialog and puts
            // them in that chat's box.
            let menu = {
                let (user, name, space_id, room_id) = (id.clone(), name.clone(), space_id.clone(), room_id.clone());
                let member = members.iter().find(|m| &m.user_id == id).map(|m| (m.member_id.clone(), m.bot));
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let st = store(cx).read(cx).state.clone();
                    let sp = space_id.as_ref().and_then(|s| st.space(s));
                    let (member_id, bot) = member.clone().unwrap_or((None, false));
                    let person = crate::chat::member_menu::person_of(&user, member_id.as_deref(), &name, bot, sp);
                    let at = ev.position;
                    let mut state = crate::chat::member_menu::MemberMenuState::new(person, space_id.clone(), mention.then(|| room_id.clone()), gpui::point(at.x + px(20.), at.y - px(20.)), true);
                    state.conversation = None;
                    state.remove_from_group = false;
                    state.profile = member.is_some();
                    this.open_member_menu(state, at, cx);
                })
            };
            list = list.child(
                div()
                    .id(SharedString::from(format!("reactor-row-{id}")))
                    .on_mouse_down(gpui::MouseButton::Right, menu)
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(12.))
                    .child(avatar(SharedString::from(format!("reactor-{id}")), av.clone(), name, 32.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(div().truncate().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(name.clone()))
                            .children(username.clone().map(|u| div().truncate().text_size(px(11.5)).text_color(th.c.ink2).child(format!("@{u}")))),
                    ),
            );
        }
        for u in ask {
            self.ask_reactor(&u, cx);
        }
        let entity = cx.entity().downgrade();
        let vp = window.viewport_size();
        let h = (f32::from(vp.height) * 0.8).min(448.) - 80.;
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts {
                    title: t("media_reactions_title").into(),
                    description: None,
                    body: vec![div().h(px(h)).min_h_0().flex().line_height(relative(1.3)).child(tabs).child(list).into_any_element()],
                    foot: vec![],
                    width: 460.,
                    lead: None,
                    close_outside: true,
                },
                move |_, cx| {
                    let _ = entity.update(cx, |this, cx| {
                        this.reactors = None;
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
