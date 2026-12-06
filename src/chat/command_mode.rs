//! The "/" menu over a room's box (ChatInput's command menu, the Space's commands kept 5 minutes) and the box in
//! command mode (CommandOptions): what was picked, with a field for each of its options; Enter sends it once the
//! fields are valid, the fields waiting while the bot answers; Esc, its × or Backspace in an empty first field goes
//! back to the box.
use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative,
};
use serde_json::{Value, json};

use crate::chat::commands::{self, CommandApplication, CommandEntry, FieldValue, SpaceCommands, option_type};
use crate::i18n::{Piece, rich, t, tv};
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{Theme, radius, theme};
use crate::ui::{self, avatar::avatar, focus::FocusStop, menu, text_input::{InputEvent, TextInput}};

/// The "/" menu: what follows the slash, what matches, the one the arrows are on.
#[derive(Clone)]
pub struct CommandMenu {
    pub query: String,
    pub selected: usize,
}

pub struct CommandMode {
    pub entry: CommandEntry,
    pub app: CommandApplication,
    pub inputs: HashMap<String, Entity<TextInput>>,
    pub picked: HashMap<String, (Value, String)>,
    pub switches: HashMap<String, bool>,
    pub sending: bool,
    pub notice: Option<String>,
    /// The picker of an option's choices that's open, and its option's field, which it opens under.
    pub choosing: Option<(String, gpui::Bounds<gpui::Pixels>)>,
    /// Held while the command is its box's: its send's answer holds it weakly, so the answer to a command that ended
    /// before it came (its chat left) closes nothing (CommandOptions' `gone`, #328).
    pub mark: std::rc::Rc<()>,
}

const COMMANDS_KEPT: Duration = Duration::from_secs(5 * 60);

impl AppView {
    /// getSpaceCommands: the Space's commands, kept 5 minutes; a list on its way is asked for once.
    pub(crate) fn space_commands(&mut self, space: &str, cx: &mut Context<Self>) -> Option<SpaceCommands> {
        if let Some((at, list)) = self.space_commands.get(space) {
            if at.elapsed() < COMMANDS_KEPT {
                return list.clone();
            }
        }
        self.space_commands.insert(space.to_string(), (Instant::now(), None));
        let space = space.to_string();
        cx.spawn(async move |this, cx| {
            let path = format!("/api/spaces/{space}/commands");
            let got = cx.background_spawn(async move { crate::api::request("GET", &path, None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                match got.and_then(|v| Ok(serde_json::from_value::<SpaceCommands>(v)?)) {
                    Ok(list) => {
                        this.space_commands.insert(space.clone(), (Instant::now(), Some(list)));
                    }
                    Err(e) => {
                        log::warn!("Failed to load the space's commands: {e}");
                        this.space_commands.remove(&space);
                    }
                }
                // The menu shows again with the list.
                let rooms: Vec<String> = this.room_views.keys().cloned().collect();
                for r in rooms {
                    this.refresh_suggestion(&r, cx);
                }
                cx.notify();
            });
        })
        .detach();
        None
    }

    /// The "/" menu for the box's text, in a room the user can send messages in; true when it's open.
    pub(crate) fn refresh_command_menu(&mut self, room: &str, raw: &str, cx: &mut Context<Self>) -> bool {
        let st = store(cx).read(cx).state.clone();
        let Some(space) = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == room)).cloned() else { return false };
        let can_send = space.rooms.iter().find(|r| r.id == room).is_some_and(|r| crate::permissions::has_permission(&space, r, crate::permissions::flag::SEND_MESSAGES));
        let cached = self.space_commands.get(&space.id).and_then(|(_, l)| l.clone());
        let query = if can_send { commands::command_query(raw, cached.as_ref()) } else { None };
        let Some(query) = query else {
            if let Some(v) = self.room_views.get_mut(room) {
                v.command_menu = None;
            }
            return false;
        };
        if cached.is_none() {
            self.space_commands(&space.id, cx);
        }
        let view = self.room_views.get_mut(room).expect("the box's room");
        let selected = view.command_menu.as_ref().filter(|m| m.query == query).map(|m| m.selected).unwrap_or(0);
        view.command_menu = Some(CommandMenu { query, selected });
        let n = cached.map(|l| commands::matching(&l, &view.command_menu.as_ref().expect("set").query).len()).unwrap_or(0);
        view.input.update(cx, |i, _| i.menu_open = n > 0);
        true
    }

    fn command_matches(&self, room: &str) -> (Vec<CommandEntry>, Vec<CommandApplication>) {
        let Some(menu) = self.room_views.get(room).and_then(|v| v.command_menu.as_ref()) else { return (vec![], vec![]) };
        let space = self.room_views.get(room).map(|v| v.space.clone()).unwrap_or_default();
        match self.space_commands.get(&space).and_then(|(_, l)| l.as_ref()) {
            Some(l) => (commands::matching(l, &menu.query), l.applications.clone()),
            None => (vec![], vec![]),
        }
    }

    /// pickCommand: the box in command mode for what was picked, its first field focused.
    pub(crate) fn pick_command(&mut self, room: &str, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let (list, apps) = self.command_matches(room);
        let Some(view) = self.room_views.get_mut(room) else { return };
        let Some(i) = index.or(view.command_menu.as_ref().map(|m| m.selected)) else { return };
        let Some(entry) = list.get(i).cloned() else { return };
        let Some(app) = apps.iter().find(|a| a.id == entry.command.application_id).cloned() else { return };
        view.command_menu = None;
        view.input.update(cx, |b, cx| {
            b.menu_open = false;
            b.set_text("", cx);
        });
        let mut inputs = HashMap::new();
        let mut first = None;
        for o in entry.options.iter().filter(|o| commands::is_text(o)) {
            let input = cx.new(|cx| TextInput::new(cx, o.description.clone()));
            let (r, name) = (room.to_string(), o.name.clone());
            cx.subscribe_in(&input, window, move |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::Submitted = ev {
                    this.send_command(&r, cx);
                }
                let _ = (&name, window);
            })
            .detach();
            first.get_or_insert_with(|| input.clone());
            inputs.insert(o.name.clone(), input);
        }
        if let Some(f) = &first {
            gpui::Focusable::focus_handle(f.read(cx), cx).focus(window);
        } else {
            self.command_focus.focus(window);
        }
        let view = self.room_views.get_mut(room).expect("read above");
        view.command = Some(CommandMode { entry, app, inputs, picked: HashMap::new(), switches: HashMap::new(), sending: false, notice: None, choosing: None, mark: std::rc::Rc::new(()) });
        cx.notify();
    }

    pub(crate) fn exit_command(&mut self, room: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(v) = self.room_views.get_mut(room) {
            v.command = None;
            let input = v.input.clone();
            gpui::Focusable::focus_handle(input.read(cx), cx).focus(window);
        }
        cx.notify();
    }

    /// send: the command's use, once usedOptions finds the fields valid; a failure keeps the command and its values.
    pub(crate) fn send_command(&mut self, room: &str, cx: &mut Context<Self>) {
        let Some(mode) = self.room_views.get_mut(room).and_then(|v| v.command.as_mut()) else { return };
        if mode.sending {
            return;
        }
        let mut fields: HashMap<String, FieldValue> = HashMap::new();
        for (name, input) in &mode.inputs {
            fields.insert(name.clone(), FieldValue::Text(input.read(cx).text().to_string()));
        }
        for (name, (v, _)) in &mode.picked {
            fields.insert(name.clone(), FieldValue::Value(v.clone()));
        }
        for (name, on) in &mode.switches {
            fields.insert(name.clone(), FieldValue::Switch(*on));
        }
        let used = match commands::used_options(&mode.entry, &fields) {
            Ok(u) => u,
            Err(problem) => {
                mode.notice = Some(problem);
                cx.notify();
                return;
            }
        };
        mode.sending = true;
        mode.notice = None;
        let mark = std::rc::Rc::downgrade(&mode.mark);
        let data = commands::command_use(&mode.entry, used);
        let body = json!({ "type": 2, "room_id": room, "application_id": mode.app.id, "data": data });
        let bot = &mode.app.bot;
        let from = (bot.alias.clone().unwrap_or_else(|| bot.username.clone()), crate::common::avatar_url(bot.avatar.as_deref()));
        cx.notify();
        let room = room.to_string();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::post("/api/interactions", Some(&body)) }).await;
            let _ = this.update(cx, |this, cx| {
                // A modal it answers with opens, from the command's bot.
                if let Ok(answer) = &res {
                    this.modal_answer(answer, &room, None, from.clone(), cx);
                }
                // A command gone before its answer, as leaving its chat ends it, leaves alone whatever the box has now.
                if mark.upgrade().is_none() {
                    return;
                }
                let Some(view) = this.room_views.get_mut(&room) else { return };
                match res {
                    Ok(_) => view.command = None,
                    Err(e) => {
                        let status = e.downcast_ref::<crate::api::ApiError>().map(|a| a.status).unwrap_or(0);
                        if let Some(m) = view.command.as_mut() {
                            m.sending = false;
                            m.notice = Some(crate::api::api_error(&e, &t(if status == 504 { "chat_interaction_no_response" } else { "chat_interaction_failed" })));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The "/" menu over the box: what matches, each with its description and its bot.
    pub(crate) fn command_menu_view(&mut self, room: &str, th: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.room_views.get(room)?.command_menu.clone()?;
        let (list, apps) = self.command_matches(room);
        if list.is_empty() {
            return None;
        }
        let head_text = if menu.query.is_empty() { t("chat_commands_label") } else { tv("chat_commands_matching", &[("query", menu.query.clone().into())]) };
        let mut head = div().px(px(8.)).pt(px(6.)).pb(px(6.)).flex().flex_wrap().text_size(px(10.5)).line_height(px(10.5)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2);
        for p in rich(&head_text) {
            head = match p {
                Piece::Plain(s) => head.child(s.to_uppercase().replace(' ', "\u{a0}")),
                Piece::Tag(_, s) => head.child(div().font_weight(FontWeight::BOLD).child(s.to_uppercase())),
            };
        }
        let mut panel = div()
            .id(SharedString::from(format!("commands-{room}")))
            .absolute()
            .bottom(relative(1.))
            .mb(px(6.))
            .left_0()
            .w(px(560.))
            .max_w_full()
            .max_h(px(300.))
            .overflow_y_scroll()
            .p(px(6.))
            .rounded(radius::PANEL)
            .bg(th.c.bg)
            .border_1()
            .border_color(th.c.line)
            .child(head);
        for (i, e) in list.iter().enumerate() {
            let lit = i == menu.selected;
            let bot = apps.iter().find(|a| a.id == e.command.application_id).map(|a| a.bot.clone());
            let (r, r_key) = (room.to_string(), room.to_string());
            panel = panel.child(
                div()
                    .id(SharedString::from(format!("cmd-{room}-{i}")))
                    .min_h(px(34.))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(radius::TILE)
                    .cursor_pointer()
                    .when(lit, |d| d.bg(th.c.accent_tint))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.pick_command(&r, Some(i), window, cx);
                    }))
                    .child(div().flex_none().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(format!("/{}", e.name)))
                    .child(div().min_w_0().flex_1().truncate().text_size(px(12.)).text_color(th.c.ink2).child(e.description.clone()))
                    .children(bot.map(|b| {
                        let name = b.alias.clone().unwrap_or(b.username.clone());
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(11.))
                            .text_color(th.c.ink2)
                            .child(avatar(SharedString::from(format!("cmd-bot-{i}")), crate::common::avatar_url(b.avatar.as_deref()), &name, 16.))
                            .child(name)
                    }))
                    // A button, its press kept off the box's focus; the keyboard's click picks it.
                    .on_click(ui::keyed_click(cx.listener(move |this, _, window, cx| this.pick_command(&r_key, Some(i), window, cx))))
                    .focus_stop(radius::TILE, None),
            );
        }
        Some(panel.into_any_element())
    }

    /// The box in command mode. What its pick gives the focus to takes Tab out of the message list too (#339): its
    /// first text field, a tab stop as every field is, else the row itself, a stop while none of its fields is.
    pub(crate) fn command_row(&mut self, room: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let th = theme(cx).clone();
        let mode = self.room_views.get(room)?.command.as_ref()?;
        let st = store(cx).read(cx).state.clone();
        let space = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == room)).cloned();
        let bot_name = mode.app.bot.alias.clone().unwrap_or(mode.app.bot.username.clone());
        let r_exit = room.to_string();
        // The command's row, in the message box's field's place, and flush with the bar as the field is (desktop#803).
        let mut row = div()
            .id(SharedString::from(format!("command-{room}")))
            .track_focus(&self.command_focus.clone().tab_stop(mode.inputs.is_empty()))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(8.))
            .on_key_down(cx.listener({
                let r = room.to_string();
                move |this, ev: &gpui::KeyDownEvent, window, cx| match ev.keystroke.key.as_str() {
                    "escape" => {
                        cx.stop_propagation();
                        this.exit_command(&r, window, cx);
                    }
                    // Enter on one of its buttons is the button's (handleKeyDown's `target.tagName !== "BUTTON"`): it
                    // sends from the row itself or a text field.
                    "enter" => {
                        let on_field = this.command_focus.is_focused(window)
                            || this.room_views.get(&r).and_then(|v| v.command.as_ref()).is_some_and(|m| m.inputs.values().any(|i| i.read(cx).is_focused(window)));
                        if on_field {
                            this.send_command(&r, cx);
                        }
                    }
                    "backspace" => {
                        // Backspace in an empty first field goes back to the box.
                        let empty_first = this.room_views.get(&r).and_then(|v| v.command.as_ref()).is_some_and(|m| {
                            m.entry.options.first().is_none_or(|o| m.inputs.get(&o.name).is_none_or(|i| i.read(cx).text().is_empty()))
                        });
                        if empty_first {
                            this.exit_command(&r, window, cx);
                        }
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .h(px(28.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(8.))
                    .pr(px(4.))
                    .rounded(radius::TILE)
                    .bg(th.c.chosen)
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(th.c.chosen_ink)
                    .child(avatar(SharedString::from("cmd-row-bot"), crate::common::avatar_url(mode.app.bot.avatar.as_deref()), &bot_name, 16.))
                    .child(format!("/{}", mode.entry.name))
                    .child(
                        div()
                            .id("cmd-cancel")
                            .size(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.8))
                            .tooltip(ui::tooltip::tip(t("chat_command_cancel"), None))
                            .on_click(cx.listener(move |this, _, window, cx| this.exit_command(&r_exit, window, cx)))
                            .child(ui::lucide("x", 14., th.c.chosen_ink))
                            .focus_stop(px(6.), None),
                    ),
            );
        for o in &mode.entry.options {
            let label = div().flex_none().flex().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(o.name.clone()).when(o.required(), |d| d.child(div().text_color(th.c.danger).child("*")));
            let field: AnyElement = if o.kind == option_type::BOOLEAN && o.required() {
                let on = mode.switches.get(&o.name).copied().unwrap_or(false);
                let (r, name) = (room.to_string(), o.name.clone());
                ui::toggle(SharedString::from(format!("cmd-sw-{}", o.name)), on, mode.sending, cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(m) = this.room_views.get_mut(&r).and_then(|v| v.command.as_mut()) {
                            let v = m.switches.entry(name.clone()).or_insert(false);
                            *v = !*v;
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            } else if let Some(input) = mode.inputs.get(&o.name) {
                let focused = input.read(cx).is_focused(window);
                // Its line is a border always there, clear until the focus turns it to the accent inside a 2 px tint,
                // and its padding is 1 px less inside it (#800).
                div()
                    .relative()
                    .h(px(32.))
                    .w(px(176.))
                    .flex()
                    .items_center()
                    .px(px(9.))
                    .rounded(radius::TILE)
                    .bg(th.c.field)
                    .border_1()
                    .border_color(if focused { th.c.accent } else { gpui::transparent_black() })
                    .text_size(px(13.))
                    .text_color(th.c.ink)
                    .when(mode.sending, |d| d.opacity(0.45))
                    .when(focused, |d| d.child(ui::ring(2., th.c.accent_tint, radius::TILE).inset(px(-3.))))
                    .child(input.clone())
                    .into_any_element()
            } else {
                // A choice, a member, a role, a room or an optional switch: picked from a list.
                let shown = mode.picked.get(&o.name).map(|(_, l)| l.clone());
                let (r, name) = (room.to_string(), o.name.clone());
                // Where the field is drawn, which its list opens under.
                let drawn = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::default()));
                let noted = drawn.clone();
                div()
                    .id(SharedString::from(format!("cmd-pick-{}", o.name)))
                    .relative()
                    .w(px(208.))
                    .min_h(px(32.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .px(px(12.))
                    .rounded(radius::CONTROL)
                    .bg(th.c.card)
                    .border_1()
                    .border_color(th.c.line)
                    .text_size(px(13.))
                    .text_color(if shown.is_some() { th.c.ink } else { th.c.ink2 })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                        if let Some(m) = this.room_views.get_mut(&r).and_then(|v| v.command.as_mut()) {
                            m.choosing = Some((name.clone(), drawn.get()));
                        }
                        cx.notify();
                    }))
                    // Its border box: an absolute child's place starts inside the border.
                    .child(gpui::canvas(move |b, _, _| noted.set(b), |_, _, _, _| {}).absolute().top(px(-1.)).left(px(-1.)).right(px(-1.)).bottom(px(-1.)))
                    .child(div().truncate().child(shown.unwrap_or_else(|| o.description.clone())))
                    .child(ui::lucide("chevron-down", 16., th.c.ink2))
                    // ComponentSelect's trigger, disabled while the bot answers; its own mark for the keyboard: the
                    // accent's border inside the accent's 3 px tint.
                    .focus_stop(radius::CONTROL, None)
                    .mark(div().absolute().inset_0().child(div().absolute().inset(px(-1.)).rounded(radius::CONTROL).border_1().border_color(th.c.accent)).child(ui::ring(3., th.c.accent_tint, radius::CONTROL).inset(px(-4.))))
                    .skip(mode.sending)
                    .into_any_element()
            };
            row = row.child(div().flex().items_center().gap(px(6.)).child(label).child(field));
        }
        if mode.sending {
            row = row.child(div().flex().items_center().gap(px(4.)).children((0..3).map(|_| div().size(px(6.)).rounded_full().bg(th.c.ink2))));
        }
        let mut col = div().flex().flex_col().gap(px(4.)).flex_1().min_w_0().child(row);
        if let Some(n) = &mode.notice {
            col = col.child(div().flex().items_center().gap(px(6.)).px(px(4.)).text_size(px(13.)).text_color(th.c.danger).child(ui::lucide("circle-alert", 16., th.c.danger)).child(n.clone()));
        }
        // The options' list of an option being picked.
        if let Some((name, at)) = mode.choosing.clone() {
            let o = mode.entry.options.iter().find(|o| o.name == name).cloned();
            if let Some(o) = o {
                let mut items: Vec<(Value, String)> = vec![];
                if let Some(choices) = o.choices.as_ref().filter(|c| !c.is_empty()) {
                    items = choices.iter().map(|c| (c.value.clone(), c.name.clone())).collect();
                } else if o.kind == option_type::BOOLEAN {
                    items = vec![(json!(true), t("chat_command_option_true")), (json!(false), t("chat_command_option_false"))];
                } else if let Some(sp) = space.as_ref() {
                    if matches!(o.kind, option_type::USER | option_type::MENTIONABLE) {
                        items.extend(crate::chat::members::space_members(sp, &st).into_iter().map(|m| (json!(m.user_id), m.name)));
                    }
                    if matches!(o.kind, option_type::ROLE | option_type::MENTIONABLE) {
                        items.extend(sp.roles.iter().filter(|r| r.id != sp.id).map(|r| (json!(r.id), r.name.clone())));
                    }
                    if o.kind == option_type::ROOM {
                        items.extend(sp.rooms.iter().filter(|r| r.kind != crate::model::ROOM_CATEGORY && crate::permissions::can_view_room(sp, r) && o.room_types.as_ref().is_none_or(|t| t.contains(&r.kind))).map(|r| (json!(r.id), r.name.clone())));
                    }
                }
                let entity = cx.entity().downgrade();
                // ComponentSelect's options: stops, which its arrows, Home and End walk.
                let stops = ui::focus::Stops::default();
                let rows: Vec<AnyElement> = items
                    .into_iter()
                    .enumerate()
                    .map(|(i, (v, label))| {
                        let (r, name, l) = (room.to_string(), name.clone(), label.clone());
                        menu::option_button(SharedString::from(format!("cmd-choice-{i}")), label, &stops, i, cx.listener(move |this, _, _, cx| {
                            if let Some(m) = this.room_views.get_mut(&r).and_then(|v| v.command.as_mut()) {
                                m.picked.insert(name.clone(), (v.clone(), l.clone()));
                                m.choosing = None;
                            }
                            cx.notify();
                        }), cx)
                    })
                    .collect();
                let r = room.to_string();
                // ComponentSelect's Popover: under the field, its start at the field's, 6 px down; over it where the box
                // leaves no room below.
                let under = ui::floating::Anchor::new(at, ui::floating::Side::Bottom, ui::floating::Align::Start, px(6.));
                col = col.child(menu::popover_panel(menu::Place::Beside(under), rows, Some(crate::motion::Surface::Float), menu::Keys::Popover(stops), move |_, cx| {
                    let _ = entity.update(cx, |this, cx| {
                        if let Some(m) = this.room_views.get_mut(&r).and_then(|v| v.command.as_mut()) {
                            m.choosing = None;
                        }
                        cx.notify();
                    });
                }, cx));
            }
        }
        Some(col.into_any_element())
    }
}
