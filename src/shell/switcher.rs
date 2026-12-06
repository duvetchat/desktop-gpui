//! QuickSwitcher.svelte and lib/nav.ts's fuzzyScore and rankByQuery: Ctrl+K jumps to a Space, a room of any Space, a
//! conversation or a friend by typing part of its name. With nothing typed it lists what has news, mentions first, then
//! the Spaces. Arrows (and Ctrl+N, Ctrl+P) move, Enter opens, Escape closes.
use gpui::{
    AnyElement, App, Context, Entity, Focusable, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, deferred, div, prelude::*, px, relative,
};
use unicode_normalization::UnicodeNormalization;

use crate::common::avatar_url;
use crate::i18n::{t, tv};
use crate::model::{ROOM_CATEGORY, ROOM_VOICE};
use crate::permissions::{can_view_room, shown_rooms};
use crate::shell::pane::{self, OpenHow};
use crate::shell::sidebar::{group_mark, kbd, space_icon};
use crate::shell::AppView;
use crate::store::state::State;
use crate::theme::{radius, theme};
use crate::ui::{self, avatar::avatar, text_input::{InputEvent, TextInput}};

const MAX_RESULTS: usize = 50;

fn fold(s: &str) -> String {
    s.nfd().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).collect::<String>().to_lowercase()
}

/// fuzzyScore: how well `text` matches `query`, or None. Whole beats a start, a start beats a word's start, then any
/// place; else its letters in order, fewer gaps first. Case and accents don't count; an empty query matches all.
pub fn fuzzy_score(query: &str, text: &str) -> Option<i64> {
    let q = fold(query.trim());
    if q.is_empty() {
        return Some(0);
    }
    let t: Vec<char> = fold(text).chars().collect();
    let qc: Vec<char> = q.chars().collect();
    let ts: String = t.iter().collect();
    if ts == q {
        return Some(1000);
    }
    if ts.starts_with(&q) {
        return Some(800 - t.len() as i64);
    }
    // The match's place in characters, as JavaScript's indexOf counts UTF-16 units (the same for these texts).
    let at = (0..t.len()).find(|&i| t[i..].starts_with(&qc));
    if let Some(at) = at.filter(|&a| a > 0) {
        let before = t[at - 1];
        return Some(if before.is_whitespace() || "-_./#@".contains(before) { 600 - at as i64 } else { 400 - at as i64 });
    }
    let mut ti = 0usize;
    let mut gaps = 0i64;
    for ch in qc {
        let found = (ti..t.len()).find(|&i| t[i] == ch)?;
        if found != ti {
            gaps += 1;
        }
        ti = found + 1;
    }
    Some(200 - gaps * 10 - t.len() as i64)
}

/// rankByQuery: the items that match, best first; ties keep their order.
pub fn rank_by_query<T: Clone>(items: &[T], query: &str, text_of: impl Fn(&T) -> String) -> Vec<T> {
    let mut v: Vec<(usize, i64, T)> = items.iter().enumerate().filter_map(|(i, it)| fuzzy_score(query, &text_of(it)).map(|s| (i, s, it.clone()))).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v.into_iter().map(|(_, _, it)| it).collect()
}

#[derive(Clone, Debug)]
pub enum Item {
    Space { id: String, name: String, icon: Option<String> },
    Room { id: String, space_id: String, name: String, space_name: String, voice: bool, mentions: u64, unread: bool },
    Conversation { id: String, name: String, sub: String, group: bool, avatar: Option<String>, mentions: u64, unread: bool },
    Friend { user_id: String, name: String, avatar: Option<String> },
}

impl Item {
    fn name(&self) -> String {
        match self {
            Item::Space { name, .. } | Item::Room { name, .. } | Item::Conversation { name, .. } | Item::Friend { name, .. } => name.clone(),
        }
    }
    fn key(&self) -> String {
        match self {
            Item::Space { id, .. } => format!("space:{id}"),
            Item::Room { id, .. } => format!("room:{id}"),
            Item::Conversation { id, .. } => format!("conv:{id}"),
            Item::Friend { user_id, .. } => format!("friend:{user_id}"),
        }
    }
    fn news(&self) -> Option<(bool, u64)> {
        match self {
            Item::Room { unread, mentions, .. } | Item::Conversation { unread, mentions, .. } => Some((*unread, *mentions)),
            _ => None,
        }
    }
}

/// Every place the switcher can go: the Spaces, their rooms the user can view, the conversations, and the friends with
/// no conversation yet.
pub fn all_items(st: &State) -> Vec<Item> {
    let me = st.me();
    let mut items = vec![];
    for sp in &st.spaces {
        items.push(Item::Space { id: sp.id.clone(), name: sp.name.clone(), icon: sp.icon.as_deref().and_then(|i| avatar_url(Some(i))) });
    }
    for sp in &st.spaces {
        for r in shown_rooms(sp) {
            if r.kind == ROOM_CATEGORY || !can_view_room(sp, r) {
                continue;
            }
            let quiet = crate::shell::room_quiet(&st.notification_levels, &sp.id, sp.default_notifications, &r.id);
            let mentions = if quiet { 0 } else { st.mention_counts.get(&r.id).copied().unwrap_or(0) };
            items.push(Item::Room {
                id: r.id.clone(),
                space_id: sp.id.clone(),
                name: r.name.clone(),
                space_name: sp.name.clone(),
                voice: r.kind == ROOM_VOICE,
                mentions,
                unread: !quiet && (st.unread_rooms.contains(&r.id) || mentions > 0),
            });
        }
    }
    let mut dm_with = std::collections::HashSet::new();
    for conv in &st.conversations {
        let other = conv.members.iter().find(|m| Some(m.user_id.as_str()) != me);
        if conv.kind == 1 {
            if let Some(o) = other {
                dm_with.insert(o.user_id.clone());
            }
        }
        let quiet = crate::shell::conversation_quiet(&st.notification_levels, &conv.id);
        let mentions = if quiet { 0 } else { st.mention_counts.get(&conv.id).copied().unwrap_or(0) };
        items.push(Item::Conversation {
            id: conv.id.clone(),
            name: pane::conversation_title(conv, me),
            sub: if conv.kind == 2 { tv("shell_group_members", &[("count", conv.members.len().into())]) } else { t("shell_chat_kind_dm") },
            group: conv.kind == 2 || other.is_none(),
            avatar: if conv.kind == 2 { None } else { other.and_then(|o| avatar_url(o.user.avatar.as_deref())) },
            mentions,
            unread: !quiet && (st.unread_conversations.contains(&conv.id) || mentions > 0),
        });
    }
    for f in &st.friends {
        let u = f.other(me);
        if dm_with.contains(&u.id) {
            continue;
        }
        items.push(Item::Friend { user_id: u.id.clone(), name: u.alias.clone().unwrap_or(u.username.clone()), avatar: avatar_url(u.avatar.as_deref()) });
    }
    items
}

/// The results: by the query, or with nothing typed what has news (mentions first), then the Spaces.
pub fn results(items: &[Item], query: &str) -> Vec<Item> {
    if !query.trim().is_empty() {
        return rank_by_query(items, query, Item::name).into_iter().take(MAX_RESULTS).collect();
    }
    let mut news: Vec<Item> = items.iter().filter(|i| i.news().is_some_and(|n| n.0)).cloned().collect();
    news.sort_by(|a, b| b.news().map(|n| n.1).unwrap_or(0).cmp(&a.news().map(|n| n.1).unwrap_or(0)));
    news.extend(items.iter().filter(|i| matches!(i, Item::Space { .. })).cloned());
    news.truncate(MAX_RESULTS);
    news
}

pub struct Switcher {
    pub input: Entity<TextInput>,
    pub active: usize,
    pub how: OpenHow,
    /// Where the highlighted result is drawn, which the menu key opens its menu below.
    active_row: std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
}

impl AppView {
    /// openSwitcher: it opens empty, on its first result; its pick opens here, or in a new tab from New tab.
    pub(crate) fn open_switcher(&mut self, how: OpenHow, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| TextInput::new(cx, t("shell_switcher_placeholder")));
        cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Changed => {
                if let Some(s) = this.switcher.as_mut() {
                    s.active = 0;
                }
                cx.notify();
            }
            InputEvent::Submitted => this.choose_active(window, cx),
            _ => {}
        })
        .detach();
        input.read(cx).focus_handle(cx).focus(window);
        self.switcher = Some(Switcher { input, active: 0, how, active_row: Default::default() });
        cx.notify();
    }

    pub(crate) fn close_switcher(&mut self, cx: &mut Context<Self>) {
        self.switcher = None;
        cx.notify();
    }

    fn choose_active(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &self.switcher else { return };
        let st = store_state(cx);
        let list = results(&all_items(&st), s.input.read(cx).text());
        if let Some(item) = list.get(s.active).cloned() {
            let how = s.how;
            self.choose(item, how, cx);
        }
    }

    fn choose(&mut self, item: Item, how: OpenHow, cx: &mut Context<Self>) {
        self.switcher = None;
        match item {
            Item::Space { id, .. } => self.open_space(&id, how, cx),
            Item::Room { id, space_id, .. } => self.open_room(&space_id, &id, how, cx),
            Item::Conversation { id, .. } => self.open_conversation(&id, how, cx),
            Item::Friend { user_id, .. } => self.open_friend_dm(&user_id, how, cx),
        }
        cx.notify();
    }

    /// A result's menu (#445): Open, as its click, Open in new tab and Open beside. The box keeps the keyboard.
    fn open_switcher_menu(&mut self, item: Item, at: gpui::Point<gpui::Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let items: crate::chat::context_menus::Items = std::rc::Rc::new(move |this, _, _| {
            use crate::chat::context_menus::Item as MenuItem;
            let Some(how) = this.switcher.as_ref().map(|s| s.how) else { return vec![] };
            let (a, b, c) = (item.clone(), item.clone(), item.clone());
            vec![vec![
                MenuItem::new("corner-down-left", t("shell_switcher_open"), move |this, _, cx| this.choose(a.clone(), how, cx)),
                MenuItem::new("app-window", t("shell_open_in_new_tab"), move |this, _, cx| this.choose(b.clone(), OpenHow::Tab, cx)),
                MenuItem::new("columns-2", t("shell_open_beside"), move |this, _, cx| this.choose(c.clone(), OpenHow::Beside, cx)),
            ]]
        });
        self.open_context_menu(at, items, window, cx)
    }

    /// openFriendDM: the direct conversation with a friend, the one there is or a new one.
    pub(crate) fn open_friend_dm(&mut self, user_id: &str, how: OpenHow, cx: &mut Context<Self>) {
        let st = store_state(cx);
        if let Some(conv) = st.conversations.iter().find(|c| c.kind == 1 && c.members.iter().any(|m| m.user_id == user_id)) {
            let id = conv.id.clone();
            self.open_conversation(&id, how, cx);
            return;
        }
        let uid = user_id.to_string();
        cx.spawn(async move |this, cx| {
            let made = cx
                .background_spawn(async move { crate::api::request("POST", "/api/users/@me/conversations", Some(&serde_json::json!({ "type": 1, "user_id": uid })), crate::api::ANSWER_MS) })
                .await;
            match made.and_then(|v| Ok(serde_json::from_value::<crate::model::Conversation>(v)?)) {
                Ok(conv) => {
                    let _ = this.update(cx, |this, cx| {
                        let id = conv.id.clone();
                        crate::store::store(cx).update(cx, |s, cx| {
                            if !s.state.conversations.iter().any(|c| c.id == conv.id) {
                                s.state_mut().conversations.insert(0, conv);
                            }
                            cx.notify();
                        });
                        this.open_conversation(&id, how, cx);
                    });
                }
                Err(e) => log::warn!("{}", crate::api::api_error(&e, &t("public_app_open_chat_failed"))),
            }
        })
        .detach();
    }

    pub(super) fn switcher_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = self.switcher.as_ref()?;
        let th = theme(cx).clone();
        let st = store_state(cx);
        let query = s.input.read(cx).text().to_string();
        let list = results(&all_items(&st), &query);
        let active = s.active.min(list.len().saturating_sub(1));
        let input = s.input.clone();
        let mut rows = div().id("switcher-list").min_h_0().flex_1().overflow_y_scroll().px(px(7.)).pt(px(4.)).pb(px(8.)).flex().flex_col();
        if list.is_empty() {
            rows = rows.child(div().px(px(12.)).py(px(32.)).text_center().text_size(px(13.)).text_color(th.c.ink2).child(if query.trim().is_empty() {
                t("shell_switcher_empty")
            } else {
                tv("shell_switcher_no_match", &[("query", query.trim().to_string().into())])
            }));
        }
        for (i, item) in list.iter().enumerate() {
            let is_active = i == active;
            let mark: AnyElement = match item {
                Item::Space { name, icon, .. } => space_icon(icon.clone(), name, 24., &th),
                Item::Room { voice, .. } => div()
                    .size(px(24.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::CHIP)
                    .bg(th.c.secondary_fill)
                    .child(ui::lucide(if *voice { "volume-2" } else { "hash" }, 15., if *voice { th.c.alive_text } else { th.c.ink2 }))
                    .into_any_element(),
                Item::Conversation { group: true, .. } => group_mark(24., &th),
                Item::Conversation { name, avatar: src, id, .. } => avatar(SharedString::from(format!("sw-{id}")), src.clone(), name, 24.),
                Item::Friend { name, avatar: src, user_id } => avatar(SharedString::from(format!("sw-{user_id}")), src.clone(), name, 24.),
            };
            let sub = match item {
                Item::Space { .. } => t("shell_switcher_kind_space"),
                Item::Room { space_name, .. } => space_name.clone(),
                Item::Conversation { sub, .. } => sub.clone(),
                Item::Friend { .. } => t("shell_switcher_kind_friend"),
            };
            let (unread, mentions) = item.news().unwrap_or((false, 0));
            let pick = item.clone();
            let how = s.how;
            let menu_item = item.clone();
            let active_row = s.active_row.clone();
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("sw-row-{}", item.key())))
                    .h(px(40.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .rounded(px(11.))
                    .cursor_pointer()
                    .when(is_active, |d| d.bg(th.c.accent_tint))
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if let Some(s) = this.switcher.as_mut() {
                            if s.active != i {
                                s.active = i;
                                cx.notify();
                            }
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(pick.clone(), how, cx)))
                    .on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                        if this.open_switcher_menu(menu_item.clone(), ev.position, window, cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .when(is_active, |d| d.child(gpui::canvas(move |b, _, _| active_row.set(b), |_, _, _, _| {}).absolute().size_full()))
                    .child(mark)
                    .child(div().max_w(relative(0.6)).min_w_0().truncate().text_size(px(13.5)).font_weight(if unread { FontWeight::BOLD } else { FontWeight::MEDIUM }).child(item.name()))
                    .child(div().min_w_0().flex_1().truncate().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(sub))
                    .when(mentions > 0, |d| d.child(div().h(px(16.)).min_w(px(16.)).px(px(4.)).flex().flex_none().items_center().justify_center().rounded_full().bg(th.c.accent).text_color(th.c.on_accent).text_size(px(10.5)).font_weight(FontWeight::BOLD).child(mentions.to_string())))
                    .when(is_active, |d| d.child(div().flex_none().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.accent_text).child(t("shell_switcher_open")))),
            );
        }
        let n = list.len();
        let vp = window.viewport_size();
        let width = (f32::from(vp.width) - 48.).min(640.);
        let panel = div()
            .id("switcher")
            .occlude()
            .absolute()
            .top(vp.height * 0.11)
            .left((vp.width - px(width)) / 2.)
            .w(px(width))
            .max_h(vp.height * 0.66)
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(20.))
            // FLOATING_CARD (#808), its edge a border inside its box: each padding along that edge is 1 px less (#800).
            .bg(th.c.card)
            .shadow(th.shadow.float.clone())
            .border_1()
            .border_color(th.c.line)
            .text_color(th.c.ink)
            .font_family(crate::theme::faces::SANS)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                let k = &ev.keystroke;
                let down = k.key == "down" || (k.key == "n" && k.modifiers.control);
                let up = k.key == "up" || (k.key == "p" && k.modifiers.control);
                if k.key == "escape" {
                    this.close_switcher(cx);
                } else if (down || up) && n > 0 {
                    if let Some(s) = this.switcher.as_mut() {
                        s.active = if down { (s.active + 1) % n } else { (s.active + n - 1) % n };
                    }
                    cx.notify();
                } else if k.key == "enter" {
                    this.choose_active(window, cx);
                } else if crate::chat::default_menu::is_menu_key(k) {
                    // The box keeps the keys: the menu key opens the highlighted result's menu, at its bottom left.
                    let Some(s) = this.switcher.as_ref() else { return };
                    let st = store_state(cx);
                    let Some(item) = results(&all_items(&st), s.input.read(cx).text()).get(s.active).cloned() else { return };
                    let at = crate::chat::default_menu::key_menu_point(s.active_row.get(), window.viewport_size());
                    this.open_switcher_menu(item, at, window, cx);
                } else {
                    return;
                }
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(15.))
                    .pt(px(13.))
                    .pb(px(14.))
                    .border_b_1()
                    .border_color(th.c.line)
                    .child(ui::lucide("search", 18., th.c.ink2))
                    .child(div().min_w_0().flex_1().text_size(px(17.)).line_height(relative(1.2)).child(input))
                    .child(kbd(&t("keys_esc"), &th)),
            )
            .child(rows)
            .child(div().flex_none().px(px(15.)).pt(px(9.)).pb(px(8.)).border_t_1().border_color(th.c.line).text_size(px(11.5)).text_color(th.c.ink2).child(t("shell_switcher_help")));
        Some(
            deferred(
                div()
                    .id("switcher-scrim")
                    .absolute()
                    .inset_0()
                    .size_full()
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| this.close_switcher(cx)))
                    // SCRIM's scrim-in and scrim-out, and the switcher's pop and pop-out about its top, each its own. Its panel
                    // keeps the focus as a Dialog's content does (#267).
                    .child(crate::motion::surface(crate::motion::Surface::Scrim, "switcher-shade", div().absolute().inset_0().size_full().bg(th.c.scrim)))
                    .child(crate::motion::surface(crate::motion::Surface::Pop, "switcher-panel", crate::ui::focus::scope(panel, crate::ui::focus::Opens::First))),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}

fn store_state(cx: &App) -> std::sync::Arc<State> {
    crate::store::store(cx).read(cx).state.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scores_rank_as_the_source() {
        assert_eq!(fuzzy_score("gen", "general"), Some(800 - 7));
        assert_eq!(fuzzy_score("General", "général"), Some(1000));
        assert_eq!(fuzzy_score("club", "Duvet Club"), Some(600 - 6));
        assert_eq!(fuzzy_score("vet", "Duvet"), Some(400 - 2));
        assert_eq!(fuzzy_score("dc", "Duvet Club"), Some(200 - 10 - 10));
        assert_eq!(fuzzy_score("zz", "Duvet"), None);
        let ranked = rank_by_query(&["releases".to_string(), "general".to_string(), "lounge".to_string()], "l", |s| s.clone());
        assert_eq!(ranked, ["lounge", "releases", "general"]);
    }
}
