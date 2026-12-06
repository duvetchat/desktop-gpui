//! InteractionModal and lib/modals.ts: the modal a bot opens for the user (one at a time, a newer one in its place),
//! with its text displays and its labels with their inputs: a text, a select, a radio or checkbox group, a checkbox.
//! Submit sends what was entered once every field is valid, as the API checks them; while the bot answers the fields
//! wait, and if it doesn't the modal stays open with the reason under it. Esc, Cancel or the × closes it, telling the
//! bot nothing; a click outside doesn't, as what was entered would be lost.
use std::collections::HashMap;

use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative,
};
use serde_json::{Value, json};

use crate::i18n::{t, tv};
use crate::shell::AppView;
use crate::theme::{faces, radius, theme};
use crate::ui::{self, Size, Variant, focus::FocusStop, message_box::{MessageBox, MessageBoxEvent}, text_input::{InputEvent, TextInput}};

pub const TEXT_DISPLAY: u64 = 10;
pub const TEXT_INPUT: u64 = 4;
pub const LABEL: u64 = 18;
pub const RADIO_GROUP: u64 = 21;
pub const CHECKBOX_GROUP: u64 = 22;
pub const CHECKBOX: u64 = 23;
const SELECTS: [u64; 5] = [3, 5, 6, 7, 8];
const MAX_TEXT: usize = 4000;

/// A field's value: a text, what a select or a checkbox group chose, a radio group's choice, a checkbox's state.
#[derive(Clone, Debug, PartialEq)]
pub enum ModalValue {
    Text(String),
    Many(Vec<String>),
    One(Option<String>),
    Check(bool),
}

fn kind(c: &Value) -> u64 {
    c["type"].as_u64().unwrap_or(0)
}

/// modalInputs: each label with the input it holds.
pub fn modal_inputs(modal: &Value) -> Vec<(Value, Value)> {
    modal["components"]
        .as_array()
        .map(|l| l.iter().filter(|c| kind(c) == LABEL && c["component"]["custom_id"].is_string()).map(|c| (c.clone(), c["component"].clone())).collect())
        .unwrap_or_default()
}

fn id_of(input: &Value) -> String {
    input["custom_id"].as_str().unwrap_or("").to_string()
}

/// isRequired: unless it says otherwise; a checkbox always has a value.
pub fn is_required(input: &Value) -> bool {
    kind(input) != CHECKBOX && input["required"].as_bool() != Some(false)
}

/// How many a select or a checkbox group chooses: 1 and 1 unless it says, a group 1 and all its options.
fn bounds(input: &Value) -> (usize, usize) {
    let max = if kind(input) == CHECKBOX_GROUP { input["options"].as_array().map_or(1, |o| o.len()) } else { 1 };
    (input["min_values"].as_u64().map_or(1, |v| v as usize), input["max_values"].as_u64().map_or(max, |v| v as usize))
}

fn default_options(input: &Value) -> Vec<String> {
    input["options"].as_array().map(|o| o.iter().filter(|o| o["default"].as_bool() == Some(true)).filter_map(|o| o["value"].as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// initialValues: a text input's value, the choices that are default, a checkbox's state.
pub fn initial_values(modal: &Value) -> HashMap<String, ModalValue> {
    modal_inputs(modal)
        .into_iter()
        .map(|(_, input)| {
            let v = match kind(&input) {
                TEXT_INPUT => ModalValue::Text(input["value"].as_str().unwrap_or("").to_string()),
                RADIO_GROUP => ModalValue::One(default_options(&input).into_iter().next()),
                CHECKBOX => ModalValue::Check(input["default"].as_bool() == Some(true)),
                3 | CHECKBOX_GROUP => ModalValue::Many(default_options(&input)),
                _ => ModalValue::Many(input["default_values"].as_array().map(|d| d.iter().filter_map(|d| d["id"].as_str().map(str::to_string)).collect()).unwrap_or_default()),
            };
            (id_of(&input), v)
        })
        .collect()
}

/// Why a field's value can't be sent, as the API checks it.
pub fn problem_of(input: &Value, value: Option<&ModalValue>) -> Option<String> {
    match kind(input) {
        CHECKBOX => None,
        TEXT_INPUT => {
            // In characters, as the API counts them.
            let length = match value {
                Some(ModalValue::Text(s)) => s.chars().count(),
                _ => 0,
            };
            let min = input["min_length"].as_u64().unwrap_or(0) as usize;
            let max = input["max_length"].as_u64().map_or(MAX_TEXT, |m| m as usize);
            if length == 0 {
                return is_required(input).then(|| t("dialog_field_required"));
            }
            if length < min {
                return Some(tv("dialog_field_too_short", &[("min", min.into())]));
            }
            (length > max).then(|| tv("dialog_field_too_long", &[("max", max.into())]))
        }
        RADIO_GROUP => (!matches!(value, Some(ModalValue::One(Some(_)))) && is_required(input)).then(|| t("dialog_field_required")),
        _ => {
            let count = match value {
                Some(ModalValue::Many(v)) => v.len(),
                _ => 0,
            };
            if count == 0 {
                return is_required(input).then(|| t("dialog_field_required"));
            }
            let (min, max) = bounds(input);
            if count >= min && count <= max {
                None
            } else if min == max {
                Some(tv("dialog_field_choose_count", &[("count", min.into())]))
            } else {
                Some(tv("dialog_field_choose_range", &[("min", min.into()), ("max", max.into())]))
            }
        }
    }
}

/// modalAnswers: each label with its input and what was entered, or each field's problem by custom_id.
pub fn modal_answers(modal: &Value, values: &HashMap<String, ModalValue>) -> Result<Vec<Value>, HashMap<String, String>> {
    let mut components = vec![];
    let mut problems = HashMap::new();
    for (label, input) in modal_inputs(modal) {
        let id = id_of(&input);
        let value = values.get(&id);
        if let Some(p) = problem_of(&input, value) {
            problems.insert(id, p);
            continue;
        }
        let mut answer = json!({ "type": kind(&input), "custom_id": id });
        if let Some(n) = input["id"].as_u64() {
            answer["id"] = json!(n);
        }
        match (kind(&input), value) {
            (TEXT_INPUT, Some(ModalValue::Text(s))) => answer["value"] = json!(s),
            (TEXT_INPUT, _) => answer["value"] = json!(""),
            (RADIO_GROUP, Some(ModalValue::One(v))) => answer["value"] = json!(v),
            (RADIO_GROUP, _) => answer["value"] = Value::Null,
            (CHECKBOX, v) => answer["value"] = json!(matches!(v, Some(ModalValue::Check(true)))),
            (_, Some(ModalValue::Many(v))) => answer["values"] = json!(v),
            _ => answer["values"] = json!([]),
        }
        let mut wrapped = json!({ "type": LABEL, "component": answer });
        if let Some(n) = label["id"].as_u64() {
            wrapped["id"] = json!(n);
        }
        components.push(wrapped);
    }
    if problems.is_empty() { Ok(components) } else { Err(problems) }
}

/// A modal select's chosen values as its choices' keys: a role of the Space as a role, any other ID as a person.
pub fn select_keys(input: &Value, chosen: &[String], space: Option<&crate::model::Space>) -> Vec<String> {
    let kind_of = |id: &str| match input["type"].as_u64().unwrap_or(3) {
        3 => "option",
        6 => "role",
        8 => "room",
        7 if space.is_some_and(|s| s.roles.iter().any(|r| r.id == id)) => "role",
        _ => "user",
    };
    chosen.iter().map(|id| format!("{}:{id}", kind_of(id))).collect()
}

/// A modal's text field: one line, or a paragraph (style 2).
#[derive(Clone)]
pub enum TextField {
    Line(Entity<TextInput>),
    Area(Entity<MessageBox>),
}

/// The modal open: where its interaction happened (its room, the message whose component opened it), its bot, the
/// application its submit goes to, and what's entered.
pub struct OpenedModal {
    pub room: String,
    pub message: Option<String>,
    pub application: String,
    pub from_name: String,
    pub from_avatar: Option<String>,
    pub modal: Value,
    pub values: HashMap<String, ModalValue>,
    pub texts: HashMap<String, TextField>,
    pub problems: HashMap<String, String>,
    pub sending: bool,
    pub failure: Option<(String, String)>,
}

impl AppView {
    /// answered: a first response that is a modal (9) opens it, in place of one open.
    pub(crate) fn modal_answer(&mut self, res: &Value, room: &str, message: Option<&str>, from: (String, Option<String>), cx: &mut Context<Self>) {
        if res["type"].as_u64() != Some(9) || !res["data"].is_object() {
            return;
        }
        let Some(app) = res["application_id"].as_str() else { return };
        let modal = res["data"].clone();
        let values = initial_values(&modal);
        let mut texts = HashMap::new();
        for (_, input) in modal_inputs(&modal) {
            if kind(&input) != TEXT_INPUT {
                continue;
            }
            let id = id_of(&input);
            let start = input["value"].as_str().unwrap_or("").to_string();
            let placeholder = input["placeholder"].as_str().unwrap_or("").to_string();
            let max = input["max_length"].as_u64().map_or(MAX_TEXT, |m| m as usize);
            let key = id.clone();
            let field = if input["style"].as_u64() == Some(2) {
                let b = cx.new(|cx| {
                    let mut b = MessageBox::new(cx, placeholder);
                    b.area = true;
                    b.set_text(start, cx);
                    b
                });
                cx.subscribe(&b, move |this, _, ev: &MessageBoxEvent, cx| {
                    if matches!(ev, MessageBoxEvent::Changed) {
                        if let Some(m) = this.interaction_modal.as_mut() {
                            m.problems.remove(&key);
                        }
                        cx.notify();
                    }
                })
                .detach();
                TextField::Area(b)
            } else {
                let i = cx.new(|cx| {
                    let mut i = TextInput::new(cx, placeholder);
                    i.set_max_len(max);
                    i.set_text(start, cx);
                    i
                });
                cx.subscribe(&i, move |this, _, ev: &InputEvent, cx| {
                    // Enter in a one-line text submits, as the form's.
                    if matches!(ev, InputEvent::Submitted) {
                        this.submit_modal(cx);
                    } else if let Some(m) = this.interaction_modal.as_mut() {
                        m.problems.remove(&key);
                    }
                    cx.notify();
                })
                .detach();
                TextField::Line(i)
            };
            texts.insert(id, field);
        }
        self.component_select = None;
        self.modal_focus_first = true;
        self.interaction_modal = Some(OpenedModal { room: room.to_string(), message: message.map(str::to_string), application: app.to_string(), from_name: from.0, from_avatar: from.1, modal, values, texts, problems: HashMap::new(), sending: false, failure: None });
        cx.notify();
    }

    /// What a modal's text fields hold now, with its other values.
    fn modal_values(&self, cx: &gpui::App) -> HashMap<String, ModalValue> {
        let Some(m) = self.interaction_modal.as_ref() else { return HashMap::new() };
        let mut values = m.values.clone();
        for (id, f) in &m.texts {
            let text = match f {
                TextField::Line(i) => i.read(cx).text().to_string(),
                TextField::Area(b) => b.read(cx).text().to_string(),
            };
            values.insert(id.clone(), ModalValue::Text(text));
        }
        values
    }

    pub(crate) fn set_modal_value(&mut self, id: &str, value: ModalValue, cx: &mut Context<Self>) {
        if let Some(m) = self.interaction_modal.as_mut() {
            m.values.insert(id.to_string(), value);
            m.problems.remove(id);
        }
        cx.notify();
    }

    pub(crate) fn close_modal(&mut self, cx: &mut Context<Self>) {
        self.interaction_modal = None;
        self.component_select = None;
        cx.notify();
    }

    /// submit: the answers once every field is valid; the modal closes once the bot takes them.
    pub(crate) fn submit_modal(&mut self, cx: &mut Context<Self>) {
        let values = self.modal_values(cx);
        let Some(m) = self.interaction_modal.as_mut() else { return };
        if m.sending {
            return;
        }
        let components = match modal_answers(&m.modal, &values) {
            Ok(c) => c,
            Err(problems) => {
                m.problems = problems;
                cx.notify();
                return;
            }
        };
        m.problems.clear();
        m.failure = None;
        m.sending = true;
        let custom_id = m.modal["custom_id"].as_str().unwrap_or("").to_string();
        let body = json!({ "type": 5, "room_id": m.room, "application_id": m.application, "message_id": m.message, "data": { "custom_id": custom_id, "components": components } });
        let shown = custom_id.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::post("/api/interactions", Some(&body)) }).await;
            let _ = this.update(cx, |this, cx| {
                // A newer modal took its place: this answer is the old one's.
                let Some(m) = this.interaction_modal.as_mut().filter(|m| m.modal["custom_id"].as_str() == Some(shown.as_str())) else { return };
                match res {
                    Ok(_) => this.interaction_modal = None,
                    Err(e) => {
                        let status = e.downcast_ref::<crate::api::ApiError>().map(|a| a.status).unwrap_or(0);
                        let text = t(if status == 504 { "chat_interaction_no_response" } else { "chat_interaction_failed" });
                        m.sending = false;
                        m.failure = Some((text.clone(), crate::api::api_error(&e, &text)));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn interaction_modal_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.interaction_modal.as_ref()?;
        // The first field takes the focus as it opens.
        if self.modal_focus_first {
            if let Some((_, input)) = modal_inputs(&m.modal).first() {
                match m.texts.get(&id_of(input)) {
                    Some(TextField::Line(i)) => window.focus(&gpui::Focusable::focus_handle(i.read(cx), cx)),
                    Some(TextField::Area(b)) => window.focus(&gpui::Focusable::focus_handle(b.read(cx), cx)),
                    None => {}
                }
            }
        }
        self.modal_focus_first = false;
        let m = self.interaction_modal.as_ref()?;
        let th = theme(cx).clone();
        let st = crate::store::store(cx).read(cx).state.clone();
        let space = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == m.room)).cloned();
        let names = crate::chat::view::chip_names(&m.room, &st);
        let md = crate::chat::markdown::Names { users: names.users.clone(), rooms: names.rooms.clone(), emojis: names.emojis.clone(), ..Default::default() };
        let sending = m.sending;
        let mut fields = div().id("modal-fields").min_h_0().flex_1().overflow_y_scroll().flex().flex_col().gap(px(16.)).py(px(4.));
        let open_select = self.component_select.as_ref().map(|s| (s.key.clone(), s.chosen.clone()));
        for (i, c) in m.modal["components"].as_array().cloned().unwrap_or_default().into_iter().enumerate() {
            if kind(&c) == TEXT_DISPLAY {
                fields = fields.child(div().min_w_0().font_family(faces::CONTENT).text_size(px(13.5)).text_color(th.c.ink).child(crate::chat::markdown::render_at(c["content"].as_str().unwrap_or(""), &md, 13.5, th.c.ink, crate::chat::markdown::Tone::Bare, &th)));
                continue;
            }
            if kind(&c) != LABEL || !c["component"]["custom_id"].is_string() {
                continue;
            }
            let input = c["component"].clone();
            let id = id_of(&input);
            let problem = m.problems.get(&id).cloned();
            let value = m.values.get(&id).cloned();
            let mut field = div().flex().flex_col().gap(px(6.));
            let label_text = c["label"].as_str().unwrap_or("").to_string();
            if kind(&input) == CHECKBOX {
                let on = matches!(value, Some(ModalValue::Check(true)));
                let (key, box_key) = (id.clone(), id.clone());
                field = field.child(
                    div()
                        .id(SharedString::from(format!("modal-check-{i}")))
                        .flex()
                        .items_start()
                        .gap(px(10.))
                        .text_size(px(13.5))
                        .when(!sending, |d| d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.set_modal_value(&key, ModalValue::Check(!on), cx))))
                        .child(div().mt(px(2.)).child(ui::checkbox(SharedString::from(format!("modal-check-box-{i}")), on, cx).skip(sending).on_click(ui::keyed_click(cx.listener(move |this, _, _, cx| this.set_modal_value(&box_key, ModalValue::Check(!on), cx))))))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(label_text)),
                );
            } else {
                field = field.child(div().flex().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(label_text).when(is_required(&input), |d| d.child(div().text_color(th.c.danger).child("*"))));
            }
            if let Some(desc) = c["description"].as_str().filter(|d| !d.is_empty()) {
                field = field.child(div().text_size(px(12.)).text_color(th.c.ink2).child(desc.to_string()));
            }
            match kind(&input) {
                TEXT_INPUT => match m.texts.get(&id) {
                    Some(TextField::Line(e)) => field = field.child(div().when(sending, |d| d.opacity(0.6)).child(ui::field(e, true, problem.is_some(), None, window, cx))),
                    Some(TextField::Area(b)) => {
                        let focused = b.read(cx).is_focused(window);
                        let handle = gpui::Focusable::focus_handle(b.read(cx), cx);
                        // fieldClass("area"): its hairline a border inside its box, its fill within it and its padding 1 px
                        // less; focused, the accent's border inside a 3 px tint; with a problem, the danger's (#800).
                        let line = if focused {
                            th.c.accent
                        } else if problem.is_some() {
                            th.c.danger
                        } else {
                            th.c.line
                        };
                        field = field.child(
                            div()
                                .relative()
                                .w_full()
                                .min_h(px(96.))
                                .px(px(11.))
                                .py(px(7.))
                                .rounded(radius::CONTROL)
                                .border_1()
                                .border_color(line)
                                .child(ui::padding_fill(th.c.card, radius::CONTROL - px(1.)))
                                .when(focused, |d| d.child(ui::ring(3., th.c.accent_tint, radius::CONTROL).inset(px(-4.))))
                                .text_size(px(14.))
                                .line_height(relative(1.45))
                                .when(sending, |d| d.opacity(0.6))
                                .on_mouse_down(gpui::MouseButton::Left, move |_, window, _| window.focus(&handle))
                                .child(b.clone()),
                        );
                    }
                    None => {}
                },
                RADIO_GROUP | CHECKBOX_GROUP => {
                    let radio = kind(&input) == RADIO_GROUP;
                    let tint = th.c.accent_tint;
                    let hover = th.c.hover;
                    let mut group = div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .p(px(4.))
                        .rounded(px(13.))
                        .bg(th.c.card)
                        .border_1()
                        .border_color(if problem.is_some() { th.c.danger } else { th.c.line });
                    let options = input["options"].as_array().cloned().unwrap_or_default();
                    // Its radios' arrows move the focus and the check among them, as a browser's (RadioInputType).
                    let stops = ui::focus::Stops::default();
                    if radio {
                        let (view, key) = (cx.entity().downgrade(), id.clone());
                        let values: Vec<String> = options.iter().map(|o| o["value"].as_str().unwrap_or("").to_string()).collect();
                        group = group.on_key_down(ui::focus::radio_keys(&stops, true, move |j, _, cx| {
                            let _ = view.update(cx, |this, cx| this.set_modal_value(&key, ModalValue::One(Some(values[j].clone())), cx));
                        }));
                    }
                    // A radio group is one tab stop, as a browser's: its checked radio, else its first.
                    let radio_stop = options.iter().position(|o| matches!(&value, Some(ModalValue::One(Some(x))) if o["value"].as_str() == Some(x.as_str()))).unwrap_or(0);
                    for (j, o) in options.into_iter().enumerate() {
                        let v = o["value"].as_str().unwrap_or("").to_string();
                        let checked = match &value {
                            Some(ModalValue::One(Some(x))) => *x == v,
                            Some(ModalValue::Many(xs)) => xs.contains(&v),
                            _ => false,
                        };
                        // What a press on the option's row sets, and the keyboard's click on its radio or its box.
                        let next = if radio {
                            ModalValue::One(Some(v.clone()))
                        } else {
                            let mut xs = match &value {
                                Some(ModalValue::Many(xs)) => xs.clone(),
                                _ => vec![],
                            };
                            if checked {
                                xs.retain(|x| x != &v);
                            } else {
                                xs.push(v.clone());
                            }
                            ModalValue::Many(xs)
                        };
                        let set = |key: String, next: ModalValue, cx: &mut Context<Self>| -> Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)> {
                            Box::new(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| this.set_modal_value(&key, next.clone(), cx)))
                        };
                        let mark = if radio {
                            div()
                                .id(SharedString::from(format!("modal-opt-radio-{i}-{j}")))
                                .mt(px(2.))
                                .size(px(16.))
                                .flex_none()
                                .rounded_full()
                                .border_1()
                                .border_color(if checked { th.c.accent } else { th.c.line })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(checked, |d| d.child(div().size(px(8.)).rounded_full().bg(th.c.accent)))
                                // The radio input's ring, round its border; the group's other radios out of Tab's order.
                                .focus_stop(px(8.), None)
                                .mark(ui::focus_ring(px(8.), th.c.accent).inset(px(-5.)))
                                .tab_stop(j == radio_stop)
                                .skip(sending)
                                .listed(&stops, j)
                                .on_click(ui::keyed_click(set(id.clone(), next.clone(), cx)))
                                .into_any_element()
                        } else {
                            div().mt(px(2.)).child(ui::checkbox(SharedString::from(format!("modal-opt-box-{i}-{j}")), checked, cx).skip(sending).on_click(ui::keyed_click(set(id.clone(), next.clone(), cx)))).into_any_element()
                        };
                        group = group.child(
                            div()
                                .id(SharedString::from(format!("modal-opt-{i}-{j}")))
                                .flex()
                                .items_start()
                                .gap(px(10.))
                                .px(px(10.))
                                .py(px(8.))
                                .rounded(radius::TILE)
                                .when(checked, |d| d.bg(tint))
                                .when(!checked, |d| d.hover(move |s| s.bg(hover)))
                                .when(!sending, |d| d.cursor_pointer().on_click(set(id.clone(), next, cx)))
                                .child(mark)
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(div().text_size(px(13.5)).child(o["label"].as_str().unwrap_or("").to_string()))
                                        .children(o["description"].as_str().filter(|d| !d.is_empty()).map(|d| div().text_size(px(12.)).text_color(th.c.ink2).child(d.to_string()))),
                                ),
                        );
                    }
                    field = field.child(group);
                }
                k if SELECTS.contains(&k) => {
                    // selectOf: what's chosen as its defaults, so that it shows it, and no minimum, so any change comes back.
                    let chosen = match &value {
                        Some(ModalValue::Many(v)) => v.clone(),
                        _ => vec![],
                    };
                    let key = format!("modal:{id}");
                    let shown = select_keys(&input, &chosen, space.as_ref());
                    let open = open_select.as_ref().filter(|(k, _)| *k == key).map(|(_, c)| c.clone());
                    let mut component = input.clone();
                    component["min_values"] = json!(0);
                    component["disabled"] = json!(sending);
                    let entity = cx.entity().downgrade();
                    field = field.child(crate::chat::component_select::field_for_modal(&component, &key, &m.room, &id, &entity, open.as_ref().unwrap_or(&shown), open.is_some(), &th, cx));
                }
                _ => {}
            }
            if let Some(p) = problem {
                field = field.child(div().text_size(px(12.)).text_color(th.c.danger).child(p));
            }
            fields = fields.child(field);
        }
        let mut body = vec![fields.into_any_element()];
        if let Some((text, detail)) = m.failure.clone() {
            body.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .text_size(px(13.))
                    .text_color(th.c.danger)
                    .child(div().flex().items_center().gap(px(6.)).child(ui::lucide("circle-alert", 16., th.c.danger)).child(text.clone()))
                    .when(detail != text, |d| d.child(div().pl(px(22.)).text_size(px(12.)).opacity(0.8).child(detail)))
                    .into_any_element(),
            );
        }
        let cancel = ui::button("modal-cancel", t("chat_modal_cancel"), Variant::Quiet, Size::Md, false, cx).on_click(cx.listener(|this, _, _, cx| this.close_modal(cx)));
        let mut submit = ui::button("modal-submit", if sending { String::new() } else { t("chat_modal_submit") }, Variant::Primary, Size::Md, sending, cx).relative().min_w(px(80.));
        if sending {
            submit = submit.child(div().absolute().inset_0().flex().items_center().justify_center().gap(px(4.)).children((0..3).map(|_| div().size(px(6.)).rounded_full().bg(th.c.on_accent))));
        } else {
            submit = submit.on_click(cx.listener(|this, _, _, cx| this.submit_modal(cx)));
        }
        let lead = crate::ui::avatar::avatar("modal-from", m.from_avatar.clone(), &m.from_name, 28.).into_any_element();
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts {
                    title: m.modal["title"].as_str().unwrap_or("").to_string().into(),
                    description: Some(m.from_name.clone().into()),
                    body,
                    foot: vec![cancel.into_any_element(), submit.into_any_element()],
                    width: 448.,
                    lead: Some(lead),
                    close_outside: false,
                },
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| this.close_modal(cx));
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

    fn modal() -> Value {
        json!({"custom_id": "m", "title": "T", "components": [
            {"type": 10, "content": "Hi"},
            {"type": 18, "id": 1, "label": "Name", "component": {"type": 4, "id": 2, "custom_id": "name", "style": 1, "min_length": 2, "max_length": 5}},
            {"type": 18, "id": 3, "label": "Size", "component": {"type": 21, "id": 4, "custom_id": "size", "options": [{"label": "S", "value": "s"}, {"label": "M", "value": "m", "default": true}]}},
            {"type": 18, "id": 5, "label": "Extras", "component": {"type": 22, "id": 6, "custom_id": "extras", "required": false, "min_values": 2, "options": [{"label": "A", "value": "a"}, {"label": "B", "value": "b"}, {"label": "C", "value": "c"}]}},
            {"type": 18, "id": 7, "label": "Agree", "component": {"type": 23, "id": 8, "custom_id": "agree"}},
            {"type": 18, "id": 9, "label": "Track", "component": {"type": 3, "id": 10, "custom_id": "track", "options": [{"label": "D", "value": "d"}]}}
        ]})
    }

    #[test]
    fn fields_start_from_what_the_bot_gave_them() {
        let v = initial_values(&modal());
        assert_eq!(v["name"], ModalValue::Text(String::new()));
        assert_eq!(v["size"], ModalValue::One(Some("m".into())));
        assert_eq!(v["extras"], ModalValue::Many(vec![]));
        assert_eq!(v["agree"], ModalValue::Check(false));
        assert_eq!(v["track"], ModalValue::Many(vec![]));
        assert_eq!(modal_inputs(&modal()).len(), 5);
    }

    #[test]
    fn each_field_is_held_to_the_apis_rules() {
        let m = modal();
        let mut v = initial_values(&m);
        let problems = modal_answers(&m, &v).unwrap_err();
        // Required and empty: the name and the select; the optional group and the checkbox are fine.
        assert!(problems.contains_key("name") && problems.contains_key("track"));
        assert!(!problems.contains_key("extras") && !problems.contains_key("agree") && !problems.contains_key("size"));
        v.insert("name".into(), ModalValue::Text("a".into()));
        v.insert("extras".into(), ModalValue::Many(vec!["a".into()]));
        let problems = modal_answers(&m, &v).unwrap_err();
        assert_eq!(problems["name"], tv("dialog_field_too_short", &[("min", 2usize.into())]));
        assert_eq!(problems["extras"], tv("dialog_field_choose_range", &[("min", 2usize.into()), ("max", 3usize.into())]));
        // Five characters, an emoji counting as one.
        v.insert("name".into(), ModalValue::Text("abcd😀".into()));
        v.insert("extras".into(), ModalValue::Many(vec!["a".into(), "c".into()]));
        v.insert("track".into(), ModalValue::Many(vec!["d".into()]));
        let answers = modal_answers(&m, &v).unwrap();
        assert_eq!(answers.len(), 5);
        assert_eq!(answers[0], json!({"type": 18, "id": 1, "component": {"type": 4, "id": 2, "custom_id": "name", "value": "abcd😀"}}));
        assert_eq!(answers[1]["component"]["value"], json!("m"));
        assert_eq!(answers[2]["component"]["values"], json!(["a", "c"]));
        assert_eq!(answers[3]["component"]["value"], json!(false));
        assert_eq!(answers[4]["component"]["values"], json!(["d"]));
    }

    #[test]
    fn a_modal_selects_choices_read_as_keys() {
        assert_eq!(select_keys(&json!({"type": 6}), &["r".into()], None), vec!["role:r".to_string()]);
        assert_eq!(select_keys(&json!({"type": 3}), &["d".into()], None), vec!["option:d".to_string()]);
        assert_eq!(select_keys(&json!({"type": 7}), &["u".into()], None), vec!["user:u".to_string()]);
    }
}
