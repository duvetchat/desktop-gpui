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
use crate::ui::{self, avatar::avatar};

pub struct Reactors {
    pub room: String,
    pub message: String,
    pub picked: String,
    /// What the API said of each person it was asked about: their name, username and avatar, or None for someone it
    /// couldn't say (a deleted user).
    pub profiles: HashMap<String, Option<(String, String, Option<String>)>>,
}

impl AppView {
    pub(crate) fn show_reactors(&mut self, room: &str, message: &str, picked: Option<String>, cx: &mut Context<Self>) {
        let first = store(cx).read(cx).state.room_messages.get(room).and_then(|l| l.messages.iter().find(|m| m.id == message)).and_then(|m| m.reactions.as_ref()).and_then(|r| r.first()).map(|r| r.key());
        self.message_menu = None;
        self.reactors = Some(Reactors { room: room.to_string(), message: message.to_string(), picked: picked.or(first).unwrap_or_default(), profiles: HashMap::new() });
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
        let members = space.as_ref().map(|s| crate::chat::members::space_members(s, &st)).unwrap_or_default();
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
            let glyph: AnyElement = match &x.emoji_id {
                Some(id) => crate::ui::picture::picture(format!("{}/emojis/{id}", crate::common::host_url()), 18., 18., gpui::ObjectFit::Contain).size(px(18.)).into_any_element(),
                None => div().font_family(faces::EMOJI).text_size(px(16.)).line_height(px(18.)).child(x.emoji_name.clone()).into_any_element(),
            };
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
                    .child(div().font_weight(FontWeight::MEDIUM).child(x.count.to_string())),
            );
        }
        let mut list = div().id("reactors-list").min_w_0().flex_1().overflow_y_scroll().pl(px(8.)).flex().flex_col().gap(px(2.));
        for (id, name, username, av) in &people {
            list = list.child(
                div()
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
