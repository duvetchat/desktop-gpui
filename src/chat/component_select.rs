//! ComponentSelect: a message's select menu, its own options or the Space's members, roles or rooms, its defaults
//! chosen. In a room's list a choice goes to the bot as it's made (one choice) or as the menu closes changed (several),
//! then the menu shows its defaults again, as the bot's answer is what counts; in a preview, choosing only changes what
//! it shows.
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Entity, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    Pixels, SharedString, StatefulInteractiveElement, Styled, Window, deferred, div, prelude::FluentBuilder, px,
};
use serde_json::Value;

use crate::i18n::t;
use crate::model::Space;
use crate::shell::AppView;
use crate::store::state::State;
use crate::theme::{Theme, faces, radius, theme};
use crate::ui::{self, focus::FocusStop, text_input::{InputEvent, TextInput}};

pub const STRING_SELECT: u64 = 3;
pub const USER_SELECT: u64 = 5;
pub const ROLE_SELECT: u64 = 6;
pub const MENTIONABLE_SELECT: u64 = 7;
pub const ROOM_SELECT: u64 = 8;

/// One of a select's choices; its key is its kind and value (`option:x`, `user:id`, `role:id`, `room:id`).
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub key: String,
    pub label: String,
    pub description: Option<String>,
    pub emoji: Option<Value>,
    /// A member's avatar (Some, even without a picture).
    pub avatar: Option<Option<String>>,
    pub color: Option<Hsla>,
    pub room_type: Option<u8>,
}

impl Choice {
    fn plain(key: String, label: String) -> Self {
        Choice { key, label, description: None, emoji: None, avatar: None, color: None, room_type: None }
    }
}

/// The select's choices: its options, or the Space's members, its roles by rank (not @everyone), both, or the rooms
/// the user can view of the types it takes, in the sidebar's order.
pub fn choices(c: &Value, space: Option<&Space>, st: &State) -> Vec<Choice> {
    let kind = c["type"].as_u64().unwrap_or(STRING_SELECT);
    if kind == STRING_SELECT {
        return c["options"]
            .as_array()
            .map(|o| {
                o.iter()
                    .map(|o| Choice {
                        description: o["description"].as_str().filter(|d| !d.is_empty()).map(str::to_string),
                        emoji: o.get("emoji").filter(|e| e.is_object()).cloned(),
                        ..Choice::plain(format!("option:{}", o["value"].as_str().unwrap_or("")), o["label"].as_str().unwrap_or("").to_string())
                    })
                    .collect()
            })
            .unwrap_or_default();
    }
    let Some(space) = space else { return vec![] };
    let users = || -> Vec<Choice> { crate::chat::members::space_members(space, st).into_iter().map(|m| Choice { avatar: Some(m.avatar.clone()), ..Choice::plain(format!("user:{}", m.user_id), m.name) }).collect() };
    let roles = || -> Vec<Choice> {
        let mut r: Vec<_> = space.roles.iter().filter(|r| r.id != space.id).collect();
        r.sort_by(|a, b| b.position.cmp(&a.position));
        r.into_iter().map(|r| Choice { color: r.color_from.map(|c| gpui::rgb(c as u32).into()), ..Choice::plain(format!("role:{}", r.id), r.name.clone()) }).collect()
    };
    match kind {
        USER_SELECT => users(),
        ROLE_SELECT => roles(),
        MENTIONABLE_SELECT => users().into_iter().chain(roles()).collect(),
        _ => {
            let types: Vec<u64> = c["room_types"].as_array().map(|a| a.iter().filter_map(|v| v.as_u64()).collect()).unwrap_or_default();
            let mut rooms: Vec<_> = space.rooms.iter().filter(|r| crate::permissions::can_view_room(space, r) && (types.is_empty() || types.contains(&(r.kind as u64)))).collect();
            rooms.sort_by_key(|r| r.position);
            rooms.into_iter().map(|r| Choice { room_type: Some(r.kind), ..Choice::plain(format!("room:{}", r.id), r.name.clone()) }).collect()
        }
    }
}

/// What's chosen until something is picked: the options marked default, or the default values.
pub fn defaults(c: &Value) -> Vec<String> {
    if c["type"].as_u64().unwrap_or(STRING_SELECT) == STRING_SELECT {
        return c["options"].as_array().map(|o| o.iter().filter(|o| o["default"].as_bool() == Some(true)).map(|o| format!("option:{}", o["value"].as_str().unwrap_or(""))).collect()).unwrap_or_default();
    }
    c["default_values"].as_array().map(|d| d.iter().map(|d| format!("{}:{}", d["type"].as_str().unwrap_or(""), d["id"].as_str().unwrap_or(""))).collect()).unwrap_or_default()
}

/// pick: one choice at most takes it and closes; several toggle it, up to the most.
pub fn pick(chosen: &[String], key: &str, max: usize) -> (Vec<String>, bool) {
    if max <= 1 {
        return (vec![key.to_string()], true);
    }
    if chosen.iter().any(|k| k == key) {
        return (chosen.iter().filter(|k| *k != key).cloned().collect(), false);
    }
    let mut out = chosen.to_vec();
    if out.len() < max {
        out.push(key.to_string());
    }
    (out, false)
}

/// Whether closing sends: several choices, changed since it opened, and at least the fewest.
pub fn sends_on_close(max: usize, min: usize, chosen: &[String], opened_with: &[String]) -> bool {
    let same = chosen.len() == opened_with.len() && chosen.iter().all(|k| opened_with.contains(k));
    max > 1 && !same && chosen.len() >= min
}

/// The values a choice sends: what follows its kind.
pub fn values(chosen: &[String]) -> Vec<String> {
    chosen.iter().map(|k| k.split_once(':').map_or(k.clone(), |(_, v)| v.to_string())).collect()
}

/// The open select: its message, room (none in a preview), component and key, what's chosen, its search, its field.
pub struct OpenSelect {
    pub room: Option<String>,
    pub space: Option<String>,
    pub message: String,
    pub key: String,
    pub component: Value,
    pub chosen: Vec<String>,
    pub opened_with: Vec<String>,
    pub query: Entity<TextInput>,
    pub field: Bounds<Pixels>,
    /// A modal's select: the field its choice goes to, in place of an interaction.
    pub modal_field: Option<String>,
}

/// A choice's mark: its emoji, a member's avatar, a role's dot, a room's icon.
pub fn choice_icon(ch: &Choice, size: f32, th: &Theme) -> Option<AnyElement> {
    if let Some(e) = &ch.emoji {
        if let Some(id) = e["id"].as_str().filter(|id| crate::common::is_uuid(id)) {
            return Some(crate::ui::picture::picture(format!("{}/emojis/{id}", crate::common::host_url()), size, size, gpui::ObjectFit::Contain).size(px(size)).flex_none().into_any_element());
        }
        let name = e["name"].as_str()?;
        return Some(crate::ui::twemoji::emoji_element(name, size));
    }
    if let Some(avatar) = &ch.avatar {
        return Some(crate::ui::avatar::avatar(SharedString::from(format!("sel-av-{}-{size}", ch.key)), avatar.clone(), &ch.label, size).into_any_element());
    }
    if ch.key.starts_with("role:") {
        return Some(div().flex_none().size(px(size / 2.)).rounded_full().bg(ch.color.unwrap_or(th.c.ink2)).into_any_element());
    }
    ch.room_type.map(|kind| ui::lucide(match kind { 2 => "volume-2", 3 => "folder", _ => "hash" }, size * 0.8, th.c.ink2).flex_none().into_any_element())
}

impl AppView {
    /// The select's own place: a preview keeps what it chose, a room's list only what's open.
    pub(crate) fn open_component_select(&mut self, room: Option<String>, message: String, key: String, component: Value, field: Bounds<Pixels>, modal: Option<(String, Vec<String>)>, window: &mut Window, cx: &mut Context<Self>) {
        let (modal_field, start) = modal.unzip();
        let shown = start.or_else(|| self.select_shown.get(&format!("{message}:{key}")).cloned()).unwrap_or_else(|| defaults(&component));
        let query = cx.new(|cx| TextInput::new(cx, t("chat_select_search")));
        cx.subscribe(&query, |_, _, _: &InputEvent, cx| cx.notify()).detach();
        let space = room.as_ref().and_then(|r| crate::store::store(cx).read(cx).state.spaces.iter().find(|s| s.rooms.iter().any(|x| &x.id == r)).map(|s| s.id.clone()));
        // A search (people, roles, rooms) takes the focus as it opens, as the popover's first field does.
        if component["type"].as_u64().unwrap_or(STRING_SELECT) != STRING_SELECT {
            window.focus(&gpui::Focusable::focus_handle(query.read(cx), cx));
        }
        self.component_select = Some(OpenSelect { room, space, message, key, component, opened_with: shown.clone(), chosen: shown, query, field, modal_field });
        cx.notify();
    }

    /// Closing sends several choices changed since it opened; the list's field shows its defaults again.
    pub(crate) fn close_component_select(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.component_select.take() else { return };
        let max = s.component["max_values"].as_u64().unwrap_or(1) as usize;
        let min = s.component["min_values"].as_u64().unwrap_or(1) as usize;
        if sends_on_close(max, min, &s.chosen, &s.opened_with) {
            self.submit_select(&s, cx);
        }
        cx.notify();
    }

    fn submit_select(&mut self, s: &OpenSelect, cx: &mut Context<Self>) {
        // A modal's select only sets its field (selectOf's onSubmit).
        if let Some(id) = &s.modal_field {
            self.set_modal_value(id, crate::chat::interaction_modal::ModalValue::Many(values(&s.chosen)), cx);
            return;
        }
        match (&s.room, s.component["custom_id"].as_str()) {
            (Some(room), Some(id)) => {
                let kind = s.component["type"].as_u64().unwrap_or(STRING_SELECT);
                self.interact(&room.clone(), &s.message.clone(), id, kind, Some(values(&s.chosen)), cx);
            }
            // A preview sends nothing: what was chosen only shows.
            _ => {
                self.select_shown.insert(format!("{}:{}", s.message, s.key), s.chosen.clone());
            }
        }
    }

    fn pick_choice(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(s) = self.component_select.as_mut() else { return };
        let max = s.component["max_values"].as_u64().unwrap_or(1) as usize;
        let (chosen, closes) = pick(&s.chosen, key, max);
        s.chosen = chosen;
        if closes {
            if let Some(s) = self.component_select.take() {
                self.submit_select(&s, cx);
            }
        }
        cx.notify();
    }

    /// The select's panel under its field: a search over people, roles and rooms, then the choices.
    pub(crate) fn component_select_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = self.component_select.as_ref()?;
        let th = theme(cx).clone();
        let st = crate::store::store(cx).read(cx).state.clone();
        let space = s.space.as_ref().and_then(|id| st.space(id)).cloned();
        let all = choices(&s.component, space.as_ref(), &st);
        let kind = s.component["type"].as_u64().unwrap_or(STRING_SELECT);
        let searchable = kind != STRING_SELECT;
        let query = s.query.read(cx).text().trim().to_lowercase();
        let shown: Vec<Choice> = if query.is_empty() { all } else { all.into_iter().filter(|c| c.label.to_lowercase().contains(&query)).collect() };
        let max = s.component["max_values"].as_u64().unwrap_or(1) as usize;
        let chosen = s.chosen.clone();
        let width = f32::from(s.field.size.width).max(224.);
        // Its options' stops, which the arrows, Home and End walk (optionKeys), and ↓ in its search goes to the first of.
        let stops = ui::focus::Stops::default();
        let mut panel = div()
            .id("component-select")
            .occlude()
            .relative()
            .w(px(width))
            .max_h(px(320.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(radius::PANEL)
            // FLOATING_CARD (#808), its edge a border inside its box (#800).
            .bg(th.c.card)
            .shadow(th.shadow.float.clone())
            .border_1()
            .border_color(th.c.line)
            .text_color(th.c.ink)
            // As over any popover: a menu over it takes the press first.
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if !this.a_menu_is_open() {
                    this.close_component_select(cx);
                }
            }))
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.close_component_select(cx);
                }
            }));
        if searchable {
            let focused = s.query.read(cx).is_focused(window);
            let handle = gpui::Focusable::focus_handle(s.query.read(cx), cx);
            let options = stops.clone();
            // Its margins the panel's 6 px less the card's border; its line a border always there, clear until the
            // focus turns it to the accent inside a 2 px tint, its padding 1 px less inside it (#800).
            panel = panel.child(
                div()
                    .relative()
                    .m(px(5.))
                    .mb(px(0.))
                    .h(px(32.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px(px(9.))
                    .rounded(radius::TILE)
                    .bg(th.c.field)
                    .border_1()
                    .border_color(if focused { th.c.accent } else { gpui::transparent_black() })
                    .text_size(px(13.))
                    .when(focused, |d| d.child(ui::ring(2., th.c.accent_tint, radius::TILE).inset(px(-3.))))
                    .on_mouse_down(gpui::MouseButton::Left, move |_, window, _| window.focus(&handle))
                    // The search's ↓: the first option takes the focus.
                    .on_key_down(move |ev: &gpui::KeyDownEvent, window: &mut Window, cx: &mut App| {
                        let first = options.borrow().first().map(|(_, h)| h.clone());
                        if let Some(first) = first.filter(|_| ev.keystroke.key == "down") {
                            cx.stop_propagation();
                            ui::focus::focus_by_keys(&first, window);
                        }
                    })
                    .child(div().min_w_0().flex_1().child(s.query.clone())),
            );
        }
        let tint = th.c.accent_tint;
        // 1 px less padding round the options, inside the card's border; under the search field the gap stays 6 px.
        let mut list = div()
            .id("component-select-list")
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .px(px(5.))
            .pb(px(5.))
            .pt(px(if searchable { 6. } else { 5. }))
            .flex()
            .flex_col()
            .on_key_down(ui::focus::list_keys(&stops));
        if shown.is_empty() {
            list = list.child(div().px(px(8.)).py(px(8.)).text_size(px(13.)).text_color(th.c.ink2).child(t("chat_select_no_results")));
        }
        for (i, ch) in shown.into_iter().enumerate() {
            let is_chosen = chosen.contains(&ch.key);
            let disabled = max > 1 && !is_chosen && chosen.len() >= max;
            let key = ch.key.clone();
            let mark: AnyElement = if max > 1 {
                div()
                    .size(px(16.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .when(is_chosen, |d| d.bg(th.c.accent).child(ui::lucide("check", 12., th.c.on_accent)))
                    .when(!is_chosen, |d| d.bg(th.c.secondary_fill).border_1().border_color(th.c.line))
                    .into_any_element()
            } else if is_chosen {
                ui::lucide("check", 15., th.c.accent_text).flex_none().into_any_element()
            } else {
                div().into_any_element()
            };
            list = list.child(
                div()
                    .id(SharedString::from(format!("sel-opt-{}", ch.key)))
                    .min_h(px(32.))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .py(px(6.))
                    .pl(px(8.))
                    .pr(px(10.))
                    .rounded(radius::TILE)
                    .when(disabled, |d| d.opacity(0.45))
                    .when(!disabled, |d| d.cursor_pointer().hover(move |s| s.bg(tint)).on_click(cx.listener(move |this, _, _, cx| this.pick_choice(&key, cx))))
                    // A <button> (role="option"), lit as under the pointer while the keys put the focus there, its ring
                    // inside its edge (-outline-offset-2).
                    .when(ui::focus::keyed(), |d| d.focus(move |s| s.bg(tint)))
                    .focus_stop(radius::TILE, None)
                    .ring_inside(px(0.))
                    .skip(disabled)
                    .listed(&stops, i)
                    .children(choice_icon(&ch, 20., &th))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(div().truncate().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(ch.label.clone()))
                            .children(ch.description.clone().map(|d| div().truncate().text_size(px(11.)).text_color(th.c.ink2).child(d))),
                    )
                    .child(mark),
            );
        }
        panel = panel.child(list);
        // Under its field, or above it where there's no room below (the popover's collision flip).
        let under = ui::floating::Anchor::new(s.field, ui::floating::Side::Bottom, ui::floating::Align::Start, px(6.));
        // Its Popover keeps the focus (#338): its first stop takes it as it opens (the search, which opening it focused,
        // else the first option), Tab goes round its own stops, and the focus goes back to the field as it closes.
        let panel = ui::focus::scope(panel, ui::focus::Opens::First);
        // float-in and fade-in, and float-out once it's closed (#400).
        let panel = crate::motion::surface(crate::motion::Surface::Float, "select-panel-shown", panel);
        Some(deferred(ui::floating::floating(under).child(panel)).with_priority(1000).into_any_element())
    }
}

/// The closed field: what's chosen (or its placeholder), the dots while its interaction waits, else the chevron.
#[allow(clippy::too_many_arguments)]
pub fn field(c: &Value, key: &str, room: Option<&str>, message: &str, entity: &gpui::WeakEntity<AppView>, waiting: bool, shown: Option<&Vec<String>>, open: bool, th: &Theme, cx: &App) -> AnyElement {
    field_inner(c, key, room, message, entity, waiting, shown, open, None, th, cx)
}

/// A modal's select: what's chosen in its field, which a choice sets.
#[allow(clippy::too_many_arguments)]
pub fn field_for_modal(c: &Value, key: &str, room: &str, field_id: &str, entity: &gpui::WeakEntity<AppView>, shown: &Vec<String>, open: bool, th: &Theme, cx: &App) -> AnyElement {
    field_inner(c, key, Some(room), "modal", entity, false, Some(shown), open, Some((field_id.to_string(), shown.clone())), th, cx)
}

#[allow(clippy::too_many_arguments)]
fn field_inner(c: &Value, key: &str, room: Option<&str>, message: &str, entity: &gpui::WeakEntity<AppView>, waiting: bool, shown: Option<&Vec<String>>, open: bool, modal: Option<(String, Vec<String>)>, th: &Theme, cx: &App) -> AnyElement {
    let st = &crate::store::store(cx).read(cx).state;
    let space = room.and_then(|r| st.spaces.iter().find(|s| s.rooms.iter().any(|x| x.id == r)));
    let all = choices(c, space, st);
    let keys = shown.cloned().unwrap_or_else(|| defaults(c));
    let picked: Vec<Choice> = keys.iter().filter_map(|k| all.iter().find(|ch| &ch.key == k).cloned()).collect();
    let disabled = c["disabled"].as_bool() == Some(true) || waiting;
    let bounds: Rc<Cell<Bounds<Pixels>>> = Default::default();
    let b = bounds.clone();
    let mut text = div().min_w_0().flex_1().flex().items_center().gap(px(6.)).overflow_hidden();
    if picked.is_empty() {
        text = text.child(div().truncate().text_color(th.c.ink2).child(c["placeholder"].as_str().filter(|p| !p.is_empty()).map(str::to_string).unwrap_or_else(|| t("chat_select_placeholder"))));
    } else {
        let n = picked.len();
        for (i, ch) in picked.iter().enumerate() {
            text = text.children(choice_icon(ch, 16., th)).child(div().truncate().text_color(th.c.ink).child(format!("{}{}", ch.label, if i + 1 < n { t("chat_select_separator") } else { String::new() })));
        }
    }
    let mut f = div()
        .id(SharedString::from(format!("csel-{message}-{key}")))
        .relative()
        .max_w(px(400.))
        .min_h(px(38.))
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .py(px(6.))
        .rounded(radius::CONTROL)
        .bg(th.c.card)
        // shadow-duvet-well is an inset shadow, which GPUI doesn't draw: its edge, as a hairline border; open, the border
        // turns to the accent inside a 3 px tint (#800).
        .border_1()
        .border_color(if open { th.c.accent } else { th.c.line })
        .when(open, |d| d.child(ui::ring(3., th.c.accent_tint, radius::CONTROL).inset(px(-4.))))
        .text_size(px(13.))
        .child(gpui::canvas(move |bounds, _, _| b.set(bounds), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
        .child(text);
    if waiting {
        f = f.child(div().flex_none().flex().items_center().gap(px(4.)).children((0..3).map(|_| div().size(px(6.)).rounded_full().bg(th.c.ink2))));
    } else {
        f = f.child(ui::lucide(if open { "chevron-up" } else { "chevron-down" }, 16., th.c.ink2).flex_none());
    }
    if disabled {
        return f.opacity(0.45).into_any_element();
    }
    let (room, message, key, component, entity) = (room.map(str::to_string), message.to_string(), key.to_string(), c.clone(), entity.clone());
    // A modal's select is a tab stop: its trigger, a button, marked for the keys as it is open (focus-visible's accent
    // border inside its 3 px tint). A message's is the message's, which the list walks with its own keys (#316).
    let in_modal = modal.is_some();
    let (accent, tint) = (th.c.accent, th.c.accent_tint);
    f.cursor_pointer()
        .on_click(move |_, window, cx| {
            let field = bounds.get();
            let _ = entity.update(cx, |this, cx| {
                if this.component_select.as_ref().is_some_and(|s| s.message == message && s.key == key) {
                    this.close_component_select(cx);
                } else {
                    this.open_component_select(room.clone(), message.clone(), key.clone(), component.clone(), field, modal.clone(), window, cx);
                }
            });
        })
        .when(ui::focus::keyed(), |d| d.focus(move |s| s.border_color(accent)))
        .focus_stop(radius::CONTROL, None)
        .mark(ui::ring(3., tint, radius::CONTROL).inset(px(-4.)))
        .skip(!in_modal)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn one_choice_closes_and_several_toggle_up_to_the_most() {
        assert_eq!(pick(&[], "option:a", 1), (vec!["option:a".to_string()], true));
        let (two, closes) = pick(&["option:a".into()], "option:b", 2);
        assert_eq!((two.clone(), closes), (vec!["option:a".to_string(), "option:b".into()], false));
        // Full: a third isn't taken; a chosen one goes.
        assert_eq!(pick(&two, "option:c", 2).0, two);
        assert_eq!(pick(&two, "option:a", 2).0, vec!["option:b".to_string()]);
    }

    #[test]
    fn closing_sends_only_a_changed_choice_of_enough() {
        let a = vec!["option:a".to_string()];
        let ab = vec!["option:a".to_string(), "option:b".into()];
        assert!(sends_on_close(3, 1, &ab, &a));
        assert!(!sends_on_close(3, 1, &a, &a));
        assert!(!sends_on_close(3, 2, &a, &ab));
        assert!(!sends_on_close(1, 1, &a, &[]));
    }

    #[test]
    fn defaults_and_values_read_as_the_source_does() {
        let c = json!({"type": 3, "options": [{"label": "A", "value": "a", "default": true}, {"label": "B", "value": "b"}]});
        assert_eq!(defaults(&c), vec!["option:a".to_string()]);
        let u = json!({"type": 5, "default_values": [{"type": "user", "id": "u1"}]});
        assert_eq!(defaults(&u), vec!["user:u1".to_string()]);
        assert_eq!(values(&["option:a:b".into(), "role:r".into()]), vec!["a:b".to_string(), "r".into()]);
    }
}
