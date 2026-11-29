//! The app's words (messages/*.json at the pinned commit), in ICU MessageFormat: `{name}`, `{n, number}`,
//! `{n, plural, one {…} other {…}}` with `#`, and `{x, select, a {…} other {…}}`. Rich tags (`<terms>…</terms>`) stay
//! in the text for the caller (`rich`), as lib/i18n/rich.ts reads them.
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

macro_rules! locales {
    ($($code:literal => $file:literal),* $(,)?) => {
        &[$(($code, include_str!(concat!("../assets/messages/", $file)))),*]
    };
}

const LOCALES: &[(&str, &str)] = locales! {
    "en" => "en.json", "en-GB" => "en-GB.json", "de" => "de.json", "es" => "es.json", "es-ES" => "es-ES.json",
    "fi" => "fi.json", "fr" => "fr.json", "it" => "it.json", "ja" => "ja.json", "ko" => "ko.json",
    "pt-BR" => "pt-BR.json", "ru" => "ru.json", "th" => "th.json", "uk" => "uk.json", "vi" => "vi.json",
    "zh-CN" => "zh-CN.json", "zh-TW" => "zh-TW.json",
};

type Table = HashMap<String, String>;

fn tables() -> &'static HashMap<&'static str, Table> {
    static T: OnceLock<HashMap<&'static str, Table>> = OnceLock::new();
    T.get_or_init(|| {
        LOCALES
            .iter()
            .filter_map(|(code, json)| match serde_json::from_str::<Table>(json) {
                Ok(t) => Some((*code, t)),
                Err(err) => {
                    eprintln!("messages {code}: {err}");
                    None
                }
            })
            .collect()
    })
}

fn current() -> &'static RwLock<String> {
    static L: OnceLock<RwLock<String>> = OnceLock::new();
    L.get_or_init(|| RwLock::new(system_locale()))
}

/// The system's language, as lib/i18n/locale.ts picks one: the exact tag, else its language alone, else English.
pub fn system_locale() -> String {
    let raw = std::env::var("LC_ALL")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var("LANG").ok())
        .unwrap_or_default();
    let tag = raw.split('.').next().unwrap_or("").replace('_', "-");
    pick(&tag)
}

pub fn pick(tag: &str) -> String {
    if LOCALES.iter().any(|(c, _)| *c == tag) {
        return tag.to_string();
    }
    let lang = tag.split('-').next().unwrap_or("");
    if LOCALES.iter().any(|(c, _)| *c == lang) {
        return lang.to_string();
    }
    "en".to_string()
}

pub fn set_locale(code: &str) {
    if let Ok(mut l) = current().write() {
        *l = pick(code);
    }
}

pub fn locale() -> String {
    current().read().map(|l| l.clone()).unwrap_or_else(|_| "en".into())
}

pub fn locales() -> Vec<&'static str> {
    LOCALES.iter().map(|(c, _)| *c).collect()
}

fn raw(key: &str) -> String {
    let t = tables();
    let loc = locale();
    t.get(loc.as_str())
        .and_then(|m| m.get(key))
        .or_else(|| t.get("en").and_then(|m| m.get(key)))
        .cloned()
        .unwrap_or_else(|| key.to_string())
}

/// A value an argument takes.
#[derive(Clone, Debug)]
pub enum Arg {
    Text(String),
    Num(f64),
}

impl From<&str> for Arg {
    fn from(v: &str) -> Self {
        Arg::Text(v.to_string())
    }
}
impl From<String> for Arg {
    fn from(v: String) -> Self {
        Arg::Text(v)
    }
}
impl From<usize> for Arg {
    fn from(v: usize) -> Self {
        Arg::Num(v as f64)
    }
}
impl From<i64> for Arg {
    fn from(v: i64) -> Self {
        Arg::Num(v as f64)
    }
}
impl From<u64> for Arg {
    fn from(v: u64) -> Self {
        Arg::Num(v as f64)
    }
}
impl From<f64> for Arg {
    fn from(v: f64) -> Self {
        Arg::Num(v)
    }
}

pub fn t(key: &str) -> String {
    format(&raw(key), &[], None)
}

pub fn tv(key: &str, args: &[(&str, Arg)]) -> String {
    format(&raw(key), args, None)
}

fn num_text(n: f64) -> String {
    if n.fract() == 0.0 {
        let s = format!("{}", n as i64);
        // Group thousands, as Intl.NumberFormat("en") does.
        let (sign, digits) = s.strip_prefix('-').map(|d| ("-", d)).unwrap_or(("", &s));
        let mut out = String::new();
        for (i, ch) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(ch);
        }
        format!("{sign}{out}")
    } else {
        format!("{n}")
    }
}

fn arg_text(a: &Arg) -> String {
    match a {
        Arg::Text(s) => s.clone(),
        Arg::Num(n) => num_text(*n),
    }
}

/// The plural category of `n`: `one` for 1, `other` otherwise, the two cases every table here writes.
fn plural_case(n: f64) -> &'static str {
    if n == 1.0 { "one" } else { "other" }
}

/// Reads one `{…}` group from `s` starting after its `{`, returning its body and the index after its `}`.
fn group(s: &[char], start: usize) -> (String, usize) {
    let mut depth = 1;
    let mut i = start;
    while i < s.len() {
        match s[i] {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return (s[start..i].iter().collect(), i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    (s[start..].iter().collect(), s.len())
}

fn cases(body: &str) -> Vec<(String, String)> {
    let s: Vec<char> = body.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        while i < s.len() && s[i].is_whitespace() {
            i += 1;
        }
        let k0 = i;
        while i < s.len() && s[i] != '{' && !s[i].is_whitespace() {
            i += 1;
        }
        let key: String = s[k0..i].iter().collect();
        while i < s.len() && s[i] != '{' {
            i += 1;
        }
        if i >= s.len() {
            break;
        }
        let (text, next) = group(&s, i + 1);
        out.push((key, text));
        i = next;
    }
    out
}

pub fn format(msg: &str, args: &[(&str, Arg)], hash: Option<f64>) -> String {
    let s: Vec<char> = msg.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let get = |name: &str| args.iter().find(|(k, _)| *k == name).map(|(_, v)| v.clone());
    while i < s.len() {
        match s[i] {
            '{' => {
                let (body, next) = group(&s, i + 1);
                i = next;
                let mut parts = body.splitn(3, ',');
                let name = parts.next().unwrap_or("").trim().to_string();
                let kind = parts.next().map(|k| k.trim().to_string());
                let rest = parts.next().unwrap_or("").to_string();
                match kind.as_deref() {
                    None | Some("number") => {
                        out.push_str(&get(&name).map(|a| arg_text(&a)).unwrap_or_else(|| format!("{{{name}}}")))
                    }
                    Some("plural") | Some("selectordinal") => {
                        let n = match get(&name) {
                            Some(Arg::Num(n)) => n,
                            Some(Arg::Text(t)) => t.parse().unwrap_or(0.0),
                            None => 0.0,
                        };
                        let all = cases(&rest);
                        let exact = format!("={}", n);
                        let pick = all
                            .iter()
                            .find(|(k, _)| *k == exact)
                            .or_else(|| all.iter().find(|(k, _)| k == plural_case(n)))
                            .or_else(|| all.iter().find(|(k, _)| k == "other"));
                        if let Some((_, text)) = pick {
                            out.push_str(&format(text, args, Some(n)));
                        }
                    }
                    Some("select") => {
                        let v = get(&name).map(|a| arg_text(&a)).unwrap_or_default();
                        let all = cases(&rest);
                        let pick = all
                            .iter()
                            .find(|(k, _)| *k == v)
                            .or_else(|| all.iter().find(|(k, _)| k == "other"));
                        if let Some((_, text)) = pick {
                            out.push_str(&format(text, args, hash));
                        }
                    }
                    Some(_) => out.push_str(&get(&name).map(|a| arg_text(&a)).unwrap_or_default()),
                }
            }
            '#' if hash.is_some() => {
                out.push_str(&num_text(hash.unwrap_or(0.0)));
                i += 1;
            }
            '\'' if i + 1 < s.len() && s[i + 1] == '\'' => {
                out.push('\'');
                i += 2;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// A text split at its tags (lib/i18n/rich.ts): plain runs and the runs inside `<name>…</name>`.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Plain(String),
    Tag(String, String),
}

pub fn rich(text: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let Some(close) = rest[open..].find('>') else { break };
        let name = &rest[open + 1..open + close];
        if name.starts_with('/') || name.is_empty() {
            break;
        }
        let end_tag = format!("</{name}>");
        let after = &rest[open + close + 1..];
        let Some(end) = after.find(&end_tag) else { break };
        if open > 0 {
            out.push(Piece::Plain(rest[..open].to_string()));
        }
        out.push(Piece::Tag(name.to_string(), after[..end].to_string()));
        rest = &after[end + end_tag.len()..];
    }
    if !rest.is_empty() {
        out.push(Piece::Plain(rest.to_string()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plurals_and_hash() {
        let m = "{count, plural, one {Minimum # character} other {Minimum # characters}}";
        assert_eq!(format(m, &[("count", 8usize.into())], None), "Minimum 8 characters");
        assert_eq!(format(m, &[("count", 1usize.into())], None), "Minimum 1 character");
    }

    #[test]
    fn select_and_args() {
        let m = "{who, select, you {You} other {{name}}} left";
        assert_eq!(format(m, &[("who", "you".into())], None), "You left");
        assert_eq!(format(m, &[("who", "x".into()), ("name", "Ana".into())], None), "Ana left");
    }

    #[test]
    fn rich_tags() {
        assert_eq!(
            rich("I agree to the <terms>Terms of use</terms>"),
            vec![Piece::Plain("I agree to the ".into()), Piece::Tag("terms".into(), "Terms of use".into())]
        );
    }

    #[test]
    fn english_resolves() {
        assert_eq!(t("auth_sign_in"), "Sign in");
        assert!(tables().len() >= 17);
    }
}
