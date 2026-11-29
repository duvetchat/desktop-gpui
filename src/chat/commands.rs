//! lib/commands.ts: what the "/" menu offers (a command, or each subcommand in its group), what follows the slash,
//! and a use's options from its fields, checked as the API checks them.
use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::i18n::tv;

pub mod option_type {
    pub const SUBCOMMAND: u8 = 1;
    pub const SUBCOMMAND_GROUP: u8 = 2;
    pub const STRING: u8 = 3;
    pub const INTEGER: u8 = 4;
    pub const BOOLEAN: u8 = 5;
    pub const USER: u8 = 6;
    pub const ROOM: u8 = 7;
    pub const ROLE: u8 = 8;
    pub const MENTIONABLE: u8 = 9;
    pub const NUMBER: u8 = 10;
}
use option_type::*;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub name: String,
    pub value: Value,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CommandOption {
    #[serde(rename = "type")]
    pub kind: u8,
    pub name: String,
    pub description: String,
    pub required: Option<bool>,
    pub options: Option<Vec<CommandOption>>,
    pub choices: Option<Vec<Choice>>,
    pub min_value: Option<f64>,
    pub max_value: Option<f64>,
    pub min_length: Option<usize>,
    pub max_length: Option<usize>,
    pub room_types: Option<Vec<u8>>,
}

impl CommandOption {
    pub fn required(&self) -> bool {
        self.required == Some(true)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ApplicationCommand {
    pub id: String,
    pub application_id: String,
    pub name: String,
    pub description: String,
    pub options: Vec<CommandOption>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CommandBot {
    pub id: String,
    pub username: String,
    pub alias: Option<String>,
    pub avatar: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CommandApplication {
    pub id: String,
    pub name: String,
    pub bot: CommandBot,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpaceCommands {
    pub applications: Vec<CommandApplication>,
    pub commands: Vec<ApplicationCommand>,
}

/// CommandEntry: what runs, its name (the command's, its group's, its subcommand's), and the options it takes.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandEntry {
    pub command: ApplicationCommand,
    pub group: Option<CommandOption>,
    pub subcommand: Option<CommandOption>,
    pub name: String,
    pub description: String,
    pub options: Vec<CommandOption>,
}

fn is_sub(o: &CommandOption) -> bool {
    o.kind == SUBCOMMAND
}
fn is_group(o: &CommandOption) -> bool {
    o.kind == SUBCOMMAND_GROUP
}

/// commandEntries: the command itself, or each of its subcommands, in its group when it's in one.
pub fn entries(c: &ApplicationCommand) -> Vec<CommandEntry> {
    if !c.options.iter().any(|o| is_sub(o) || is_group(o)) {
        return vec![CommandEntry { command: c.clone(), group: None, subcommand: None, name: c.name.clone(), description: c.description.clone(), options: c.options.clone() }];
    }
    let entry = |s: &CommandOption, g: Option<&CommandOption>| CommandEntry {
        command: c.clone(),
        group: g.cloned(),
        subcommand: Some(s.clone()),
        name: [Some(c.name.as_str()), g.map(|g| g.name.as_str()), Some(s.name.as_str())].into_iter().flatten().collect::<Vec<_>>().join(" "),
        description: s.description.clone(),
        options: s.options.clone().unwrap_or_default(),
    };
    c.options
        .iter()
        .flat_map(|o| {
            if is_sub(o) {
                vec![entry(o, None)]
            } else if is_group(o) {
                o.options.iter().flatten().filter(|s| is_sub(s)).map(|s| entry(s, Some(o))).collect()
            } else {
                vec![]
            }
        })
        .collect()
}

/// matchingCommands: what runs whose name starts with what follows the slash.
pub fn matching(list: &SpaceCommands, query: &str) -> Vec<CommandEntry> {
    let prefix = query.to_lowercase();
    list.commands.iter().flat_map(entries).filter(|e| e.name.starts_with(&prefix)).collect()
}

/// commandQuery: what follows the slash while the whole message names something to run: "/" and a word, or a command
/// with subcommands' name and up to two more words.
pub fn command_query(raw: &str, list: Option<&SpaceCommands>) -> Option<String> {
    let rest = raw.strip_prefix('/')?;
    if !rest.chars().any(char::is_whitespace) {
        return Some(rest.to_string());
    }
    let (name, tail) = rest.split_once(' ')?;
    if name.is_empty() || name.chars().any(char::is_whitespace) || tail.contains('\n') || tail.contains('\t') {
        return None;
    }
    // " word" once or twice: up to two more words, each possibly empty, apart by single spaces.
    let words: Vec<&str> = tail.split(' ').collect();
    if words.len() > 2 || words.iter().any(|w| w.chars().any(char::is_whitespace)) {
        return None;
    }
    let command = list?.commands.iter().find(|c| c.name == name.to_lowercase())?;
    command.options.iter().any(|o| is_sub(o) || is_group(o)).then(|| rest.to_string())
}

/// A field's value: its text, a choice's value, a member's, role's or room's ID, or a switch's state.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    Text(String),
    Value(Value),
    Switch(bool),
}

fn parse_number(o: &CommandOption, text: &str) -> Option<Value> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    if o.kind == INTEGER {
        let digits = t.strip_prefix('-').unwrap_or(t);
        if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let n: i64 = t.parse().ok()?;
        return (n.unsigned_abs() <= (1u64 << 53) - 1).then(|| json!(n));
    }
    let n: f64 = t.parse().ok()?;
    (n.is_finite() && n.abs() <= 2f64.powi(53)).then(|| json!(n))
}

fn bound(n: f64) -> String {
    let s = format!("{n}");
    s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
}

fn check(o: &CommandOption, v: &FieldValue) -> Result<Value, String> {
    let option = o.name.clone();
    let text = match v {
        FieldValue::Text(t) if o.choices.as_ref().is_none_or(|c| c.is_empty()) => t,
        FieldValue::Text(t) => return Ok(json!(t)),
        FieldValue::Value(v) => return Ok(v.clone()),
        FieldValue::Switch(b) => return Ok(json!(b)),
    };
    if o.kind == INTEGER || o.kind == NUMBER {
        let Some(n) = parse_number(o, text) else {
            return Err(tv(if o.kind == INTEGER { "chat_command_option_integer" } else { "chat_command_option_number" }, &[("option", option.into())]));
        };
        let f = n.as_f64().unwrap_or(0.);
        if let Some(min) = o.min_value.filter(|m| f < *m) {
            return Err(tv("chat_command_option_min", &[("option", option.into()), ("min", bound(min).into())]));
        }
        if let Some(max) = o.max_value.filter(|m| f > *m) {
            return Err(tv("chat_command_option_max", &[("option", option.into()), ("max", bound(max).into())]));
        }
        return Ok(n);
    }
    if o.kind == STRING {
        let length = text.chars().count();
        let max = o.max_length.unwrap_or(6000);
        if let Some(min) = o.min_length.filter(|m| length < *m) {
            return Err(tv("chat_command_option_min_length", &[("option", option.into()), ("count", min.into())]));
        }
        if length > max {
            return Err(tv("chat_command_option_max_length", &[("option", option.into()), ("count", max.into())]));
        }
    }
    Ok(json!(text))
}

/// usedOptions: the options a use sends from its fields, or the first rule a field breaks. An empty field gives
/// nothing; a required switch is false until it's turned on.
pub fn used_options(entry: &CommandEntry, fields: &HashMap<String, FieldValue>) -> Result<Vec<Value>, String> {
    let mut out = vec![];
    for o in &entry.options {
        let v = fields.get(&o.name).cloned().or_else(|| (o.kind == BOOLEAN && o.required()).then_some(FieldValue::Switch(false)));
        let empty = matches!(&v, Some(FieldValue::Text(t)) if t.is_empty() && o.choices.as_ref().is_none_or(|c| c.is_empty()));
        let Some(v) = v.filter(|_| !empty) else {
            if o.required() {
                return Err(tv("chat_command_option_required", &[("option", o.name.clone().into())]));
            }
            continue;
        };
        let value = check(o, &v)?;
        out.push(json!({ "name": o.name, "type": o.kind, "value": value }));
    }
    Ok(out)
}

/// commandUse: a subcommand's options under it, and the subcommand under its group.
pub fn command_use(entry: &CommandEntry, options: Vec<Value>) -> Value {
    let mut used = options;
    if let Some(s) = &entry.subcommand {
        used = vec![json!({ "name": s.name, "type": SUBCOMMAND, "options": used })];
    }
    if let Some(g) = &entry.group {
        used = vec![json!({ "name": g.name, "type": SUBCOMMAND_GROUP, "options": used })];
    }
    json!({ "id": entry.command.id, "name": entry.command.name, "type": 1, "options": used })
}

/// Whether an option's field is typed (a text or a number without choices), else picked.
pub fn is_text(o: &CommandOption) -> bool {
    matches!(o.kind, STRING | INTEGER | NUMBER) && o.choices.as_ref().is_none_or(|c| c.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list() -> SpaceCommands {
        serde_json::from_value(json!({
            "applications": [{"id": "app", "name": "Helper", "bot": {"id": "bot", "username": "helper"}}],
            "commands": [
                {"id": "c1", "application_id": "app", "name": "ping", "description": "Pong", "options": []},
                {"id": "c2", "application_id": "app", "name": "perms", "description": "", "options": [
                    {"type": 2, "name": "user", "description": "", "options": [
                        {"type": 1, "name": "get", "description": "Read", "options": [{"type": 6, "name": "who", "description": "", "required": true}]}
                    ]},
                    {"type": 1, "name": "list", "description": "All", "options": []}
                ]},
                {"id": "c3", "application_id": "app", "name": "roll", "description": "", "options": [
                    {"type": 4, "name": "sides", "description": "", "required": true, "min_value": 2, "max_value": 100},
                    {"type": 5, "name": "loud", "description": "", "required": true}
                ]}
            ]
        }))
        .unwrap()
    }

    #[test]
    fn entries_and_queries_follow_the_source() {
        let l = list();
        let names: Vec<String> = matching(&l, "p").into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["ping", "perms user get", "perms list"]);
        assert_eq!(command_query("/pi", Some(&l)), Some("pi".into()));
        assert_eq!(command_query("/perms user g", Some(&l)), Some("perms user g".into()));
        assert_eq!(command_query("/ping now", Some(&l)), None);
        assert_eq!(command_query("hi", Some(&l)), None);
    }

    #[test]
    fn options_are_checked_and_nested() {
        let l = list();
        let roll = matching(&l, "roll").remove(0);
        let mut f = HashMap::new();
        assert!(used_options(&roll, &f).unwrap_err().contains("sides"));
        f.insert("sides".to_string(), FieldValue::Text("1".into()));
        assert!(used_options(&roll, &f).unwrap_err().contains("at least"));
        f.insert("sides".to_string(), FieldValue::Text("6".into()));
        let used = used_options(&roll, &f).unwrap();
        assert_eq!(used[0]["value"], json!(6));
        assert_eq!(used[1]["value"], json!(false));
        let get = matching(&l, "perms user get").remove(0);
        let mut f = HashMap::new();
        f.insert("who".to_string(), FieldValue::Value(json!("u1")));
        let u = command_use(&get, used_options(&get, &f).unwrap());
        assert_eq!(u["options"][0]["name"], "user");
        assert_eq!(u["options"][0]["options"][0]["name"], "get");
        assert_eq!(u["options"][0]["options"][0]["options"][0]["value"], "u1");
    }
}
