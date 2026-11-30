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
    L.get_or_init(|| RwLock::new(match locale_pref() {
        Some(code) => code,
        None => system_locale(),
    }))
}

/// lib/i18n/locale.ts's LOCALE_KEY: the language picked in Settings; none is Match system.
pub const LOCALE_KEY: &str = "duvet.locale.v1";

/// parseLocalePref: a saved pick, if it's a language the app ships; an unknown one is Match system.
pub fn parse_locale_pref(raw: Option<&str>) -> Option<String> {
    raw.filter(|r| LOCALES.iter().any(|(c, _)| c == r)).map(str::to_string)
}

pub fn locale_pref() -> Option<String> {
    parse_locale_pref(crate::storage::Storage::shared().get(LOCALE_KEY).as_deref())
}

/// setLocalePref: the pick saved, and the app in that language (Match system: the system's).
pub fn set_locale_pref(pick: Option<&str>) {
    let store = crate::storage::Storage::shared();
    match pick {
        Some(code) => store.set(LOCALE_KEY, code),
        None => store.set(LOCALE_KEY, "system"),
    }
    set_locale(&pick.map(str::to_string).unwrap_or_else(system_locale));
}

/// LOCALE_NAMES: each language's name in itself.
pub fn locale_name(code: &str) -> &'static str {
    match code {
        "en" => "English",
        "es" => "Español",
        "fr" => "Français",
        "de" => "Deutsch",
        "pt-BR" => "Português (Brasil)",
        "it" => "Italiano",
        "fi" => "Suomi",
        "en-GB" => "English (UK)",
        "es-ES" => "Español (España)",
        "ru" => "Русский",
        "uk" => "Українська",
        "zh-CN" => "简体中文",
        "zh-TW" => "繁體中文",
        "ja" => "日本語",
        "ko" => "한국어",
        "th" => "ไทย",
        "vi" => "Tiếng Việt",
        _ => "English",
    }
}

/// SHIPPED: the languages the picker lists, in its order.
pub const SHIPPED: [&str; 17] = ["en", "en-GB", "es", "es-ES", "pt-BR", "it", "fr", "de", "fi", "ru", "uk", "zh-CN", "zh-TW", "ja", "ko", "th", "vi"];

/// LOCALE_FLAGS and flagEmoji: the flag the picker shows beside a language, as regional indicator symbols.
pub fn locale_flag(code: &str) -> String {
    let region = match code {
        "en" => "US",
        "es" => "MX",
        "fr" => "FR",
        "de" => "DE",
        "pt-BR" => "BR",
        "it" => "IT",
        "fi" => "FI",
        "en-GB" => "GB",
        "es-ES" => "ES",
        "ru" => "RU",
        "uk" => "UA",
        "zh-CN" => "CN",
        "zh-TW" => "TW",
        "ja" => "JP",
        "ko" => "KR",
        "th" => "TH",
        "vi" => "VN",
        _ => return String::new(),
    };
    region.chars().filter_map(|c| char::from_u32(0x1F1E6 + (c as u32 - 'A' as u32))).collect()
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


/// Seconds since the epoch of an RFC 3339 time (`2026-11-29T10:00:00.123Z`, or with an offset); None when it doesn't
/// read, as `Date.parse` gives NaN.
pub fn parse_rfc3339(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || (b[10] != b'T' && b[10] != b't' && b[10] != b' ') {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?, num(17..19)?);
    let mut rest = &s[19..];
    if let Some(r) = rest.strip_prefix('.') {
        rest = r.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    let offset = match rest {
        "Z" | "z" | "" => 0,
        o if o.len() == 6 && (o.starts_with('+') || o.starts_with('-')) => {
            let sign = if o.starts_with('-') { -1 } else { 1 };
            sign * (o[1..3].parse::<i64>().ok()? * 3600 + o[4..6].parse::<i64>().ok()? * 60)
        }
        _ => return None,
    };
    // Days from the civil date (Howard Hinnant's algorithm).
    let (yy, mm) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let doy = (153 * mm + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + h * 3600 + mi * 60 + se - offset)
}

/// The local calendar date of a moment, as the system's time zone has it.
pub fn local_date(secs: i64) -> (i32, u32, u32) {
    let tm = crate::local_time::local_tm(secs);
    (tm.tm_year + 1900, (tm.tm_mon + 1) as u32, tm.tm_mday as u32)
}

/// formatDate with its default options: the date in numbers as `Intl.DateTimeFormat(locale)` writes it.
pub fn format_date_numeric(locale: &str, (y, m, d): (i32, u32, u32)) -> String {
    match locale {
        "en" => format!("{m}/{d}/{y}"),
        "en-GB" | "fr" | "pt-BR" => format!("{d:02}/{m:02}/{y}"),
        "es" | "es-ES" | "it" | "vi" => format!("{d}/{m}/{y}"),
        "de" | "fi" | "ru" | "uk" => match locale {
            "de" | "fi" => format!("{d}.{m}.{y}"),
            _ => format!("{d:02}.{m:02}.{y}"),
        },
        "ja" | "zh-CN" | "zh-TW" => format!("{y}/{m}/{d}"),
        "ko" => format!("{y}. {m}. {d}."),
        // Thai writes the Buddhist era's year.
        "th" => format!("{d}/{m}/{}", y + 543),
        _ => format!("{m}/{d}/{y}"),
    }
}

/// formatDate(at, { weekday: "short" }): the day's short name (0 Sunday) in the app's language.
pub fn weekday_short(locale: &str, day: u32) -> String {
    let lang = locale.split(['-', '_']).next().unwrap_or("en");
    let names: [&str; 7] = match lang {
        "es" => ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"],
        "pt" => ["dom.", "seg.", "ter.", "qua.", "qui.", "sex.", "sáb."],
        "fr" => ["dim.", "lun.", "mar.", "mer.", "jeu.", "ven.", "sam."],
        "de" => ["So.", "Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa."],
        "it" => ["dom", "lun", "mar", "mer", "gio", "ven", "sab"],
        "ru" => ["вс", "пн", "вт", "ср", "чт", "пт", "сб"],
        "uk" => ["нд", "пн", "вт", "ср", "чт", "пт", "сб"],
        "fi" => ["su", "ma", "ti", "ke", "to", "pe", "la"],
        "ja" | "zh" => ["日", "月", "火", "水", "木", "金", "土"],
        "ko" => ["일", "월", "화", "수", "목", "금", "토"],
        _ => ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
    };
    let mut name = names[(day % 7) as usize].to_string();
    if lang == "zh" {
        name = format!("周{}", ["日", "一", "二", "三", "四", "五", "六"][(day % 7) as usize]);
    }
    name
}

/// formatDate(at, { day: "numeric", month: "numeric", year?: "2-digit" }): a short date, with the year when asked.
pub fn format_short_date(locale: &str, (y, m, d): (i32, u32, u32), year: bool) -> String {
    let yy = (y % 100).abs();
    match (locale, year) {
        ("en-GB" | "fr" | "pt-BR", false) => format!("{d:02}/{m:02}"),
        ("en-GB" | "fr" | "pt-BR", true) => format!("{d:02}/{m:02}/{yy:02}"),
        ("es" | "es-ES" | "it" | "vi", false) => format!("{d}/{m}"),
        ("es" | "es-ES" | "it" | "vi", true) => format!("{d}/{m}/{yy:02}"),
        ("de" | "fi", false) => format!("{d}.{m}."),
        ("de" | "fi", true) => format!("{d}.{m}.{yy:02}"),
        ("ru" | "uk", false) => format!("{d:02}.{m:02}"),
        ("ru" | "uk", true) => format!("{d:02}.{m:02}.{yy:02}"),
        ("ja" | "zh-CN" | "zh-TW", false) => format!("{m}/{d}"),
        ("ja" | "zh-CN" | "zh-TW", true) => format!("{yy:02}/{m}/{d}"),
        ("ko", false) => format!("{m}. {d}."),
        ("ko", true) => format!("{yy:02}. {m}. {d}."),
        (_, false) => format!("{m}/{d}"),
        (_, true) => format!("{m}/{d}/{yy:02}"),
    }
}

/// formatDate(new Date(iso)): None when the time doesn't read.
pub fn format_date(iso: &str) -> Option<String> {
    parse_rfc3339(iso).map(|s| format_date_numeric(&locale(), local_date(s)))
}

const MONTHS_SHORT: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTHS_LONG: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// formatDate(at, { dateStyle: "medium" }), in English's words as the app's other dates are until their locales are
/// in: "Nov 29, 2026".
pub fn format_date_medium((y, m, d): (i32, u32, u32)) -> String {
    format!("{} {d}, {y}", MONTHS_SHORT[(m.clamp(1, 12) - 1) as usize])
}

/// formatNumber of a count, in English's grouping: "12,345".
pub fn format_number(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// formatDate(at, { dateStyle: "long" }), in English's words: "November 29, 2026".
pub fn format_date_long((y, m, d): (i32, u32, u32)) -> String {
    format!("{} {d}, {y}", MONTHS_LONG[(m.clamp(1, 12) - 1) as usize])
}

/// formatDate(at, { dateStyle: "long", timeStyle: "short" }) of an instant: "November 29, 2026 at 12:51 PM", on this
/// device's clock and its 12- or 24-hour habit.
pub fn format_date_long_time(secs: i64) -> String {
    let tm = crate::local_time::local_tm(secs);
    let (y, m, d) = (tm.tm_year + 1900, (tm.tm_mon + 1) as u32, tm.tm_mday as u32);
    let (h, min) = (tm.tm_hour as u32, tm.tm_min as u32);
    let time = if crate::chat::groups::twelve_hour() {
        format!("{}:{min:02} {}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "AM" } else { "PM" })
    } else {
        format!("{h:02}:{min:02}")
    };
    format!("{} {d}, {y} at {time}", MONTHS_LONG[(m.clamp(1, 12) - 1) as usize])
}

/// toLocaleString's date and time to the second ({ year, month, day, hour, minute, second: "numeric" }): the numeric
/// date, then the time on this device's 12- or 24-hour habit: "11/29/2026, 1:30:05 AM".
pub fn format_date_time_numeric(secs: i64) -> String {
    let tm = crate::local_time::local_tm(secs);
    let (y, m, d) = (tm.tm_year + 1900, (tm.tm_mon + 1) as u32, tm.tm_mday as u32);
    let (h, min, sec) = (tm.tm_hour as u32, tm.tm_min as u32, tm.tm_sec as u32);
    let time = if crate::chat::groups::twelve_hour() {
        format!("{}:{min:02}:{sec:02} {}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "AM" } else { "PM" })
    } else {
        format!("{h:02}:{min:02}:{sec:02}")
    };
    format!("{}, {time}", format_date_numeric(&locale(), (y, m, d)))
}

/// formatList(items, { type: "unit", style: "short" }) in `locale`: Intl.ListFormat's separators for two items, between
/// the first ones of several, and before the last of several (read from Bun's Intl for each shipped language).
pub fn format_unit_list_in(locale: &str, items: &[String]) -> String {
    let (pair, middle, end) = match locale {
        "es" | "es-ES" => (" y ", ", ", ", "),
        "pt-BR" | "it" => (" e ", ", ", " e "),
        "fr" => (" et ", ", ", " et "),
        "de" => (", ", ", ", " und "),
        "uk" => (" і ", ", ", " і "),
        "th" => (" ", " ", " และ "),
        "zh-CN" => ("", "", ""),
        "ru" | "zh-TW" | "ja" | "ko" => (" ", " ", " "),
        _ => (", ", ", ", ", "),
    };
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a}{pair}{b}"),
        [first @ .., last] => format!("{}{end}{last}", first.join(middle)),
    }
}

pub fn format_unit_list(items: &[String]) -> String {
    format_unit_list_in(&locale(), items)
}

/// formatList(items) in `locale`: Intl.ListFormat's conjunction ("A and B", "A, B, and C"), its separators for two items,
/// between the first ones of several, and before the last of several (read from Bun's Intl for each shipped language).
pub fn format_conjunction_in(locale: &str, items: &[String]) -> String {
    let (pair, middle, end) = match locale {
        "en-GB" => (" and ", ", ", " and "),
        "es" | "es-ES" => (" y ", ", ", " y "),
        "pt-BR" | "it" => (" e ", ", ", " e "),
        "fr" => (" et ", ", ", " et "),
        "de" => (" und ", ", ", " und "),
        "uk" => (" і ", ", ", " і "),
        "ru" => (" и ", ", ", " и "),
        "fi" => (" ja ", ", ", " ja "),
        "ja" => ("、", "、", "、"),
        "ko" => (" 및 ", ", ", " 및 "),
        "zh-CN" | "zh-TW" => ("和", "、", "和"),
        "th" => ("และ", " ", " และ"),
        "vi" => (" và ", ", ", " và "),
        _ => (" and ", ", ", ", and "),
    };
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a}{pair}{b}"),
        [first @ .., last] => format!("{}{end}{last}", first.join(middle)),
    }
}

pub fn format_conjunction(items: &[String]) -> String {
    format_conjunction_in(&locale(), items)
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
    fn dates_read_and_write() {
        assert_eq!(parse_rfc3339("1970-01-02T00:00:00Z"), Some(86400));
        assert_eq!(parse_rfc3339("2026-11-29T10:00:00.123456+01:00"), Some(1795942800));
        assert_eq!(parse_rfc3339("nope"), None);
        assert_eq!(format_date_numeric("en", (2026, 11, 9)), "11/9/2026");
        assert_eq!(format_date_numeric("de", (2026, 11, 9)), "9.11.2026");
        assert_eq!(format_date_numeric("en-GB", (2026, 11, 9)), "09/11/2026");
    }

    #[test]
    fn lists_join_as_intl_does() {
        let abc = ["A".to_string(), "B".into(), "C".into()];
        assert_eq!(format_conjunction_in("en", &abc[..2]), "A and B");
        assert_eq!(format_conjunction_in("en", &abc), "A, B, and C");
        assert_eq!(format_conjunction_in("en-GB", &abc), "A, B and C");
        assert_eq!(format_conjunction_in("zh-CN", &abc), "A、B和C");
    }

    /// Whether `text` has `word` as a whole word (no letter on either side), and, with `after`, right after a character
    /// it takes and a space.
    fn has_word(text: &str, word: &str, after: Option<fn(char) -> bool>) -> bool {
        let lower = text.to_lowercase();
        let (hay, word) = if after.is_some() { (text.to_string(), word.to_string()) } else { (lower, word.to_lowercase()) };
        hay.match_indices(&word).any(|(i, _)| {
            let before = hay[..i].chars().rev().collect::<Vec<_>>();
            let next = hay[i + word.len()..].chars().next();
            let whole = !before.first().is_some_and(|c| c.is_alphabetic()) && !next.is_some_and(|c| c.is_alphabetic());
            match after {
                Some(takes) => whole && before.first() == Some(&' ') && before.get(1).is_some_and(|c| takes(*c)),
                None => whole,
            }
        })
    }

    /// The first pass spoke formally, and its move to the informal you left formal words behind (desktop#563). Spanish's
    /// su, le and ustedes can't be caught so: they're also the third person, and ustedes Latin America's plural you.
    #[test]
    fn the_reader_is_addressed_as_the_glossary_says() {
        let all = tables();
        // Spain says vosotros to more than one person, so ustedes is formal there.
        for (locale, words) in [("es", &["usted"][..]), ("es-ES", &["usted", "ustedes"][..])] {
            let found: Vec<&String> = all[locale].iter().filter(|(_, m)| words.iter().any(|w| has_word(m, w, None))).map(|(k, _)| k).collect();
            assert!(found.is_empty(), "{locale}: {found:?}");
        }
        // German writes the formal you with a capital and sie and ihr in lower case: one after a lower-case word, a comma
        // or a semicolon is the formal one.
        let takes: fn(char) -> bool = |c| c.is_lowercase() || c == ',' || c == ';';
        let formal = ["Sie", "Ihnen", "Ihr", "Ihre", "Ihrem", "Ihren", "Ihrer", "Ihres"];
        assert!(has_word("Wählen Sie eine Datei", "Sie", Some(takes)));
        assert!(has_word("Gespeichert; Ihre Datei", "Ihre", Some(takes)));
        assert!(!has_word("Fertig. Sie ist da", "Sie", Some(takes)));
        assert!(!has_word("die Siedlung", "Sie", Some(takes)));
        assert!(has_word("¿Usted?", "usted", None) && !has_word("ustedes", "usted", None));
        let found: Vec<&String> = all["de"].iter().filter(|(_, m)| formal.iter().any(|w| has_word(m, w, Some(takes)))).map(|(k, _)| k).collect();
        assert!(found.is_empty(), "de: {found:?}");
    }

    #[test]
    fn english_resolves() {
        assert_eq!(t("auth_sign_in"), "Sign in");
        assert!(tables().len() >= 17);
    }
}

/// The locale's decimal mark, as Intl.NumberFormat writes it: a comma for most of Europe and Latin America.
fn decimal_mark() -> char {
    let l = locale();
    let lang = l.split(['-', '_']).next().unwrap_or("en");
    if matches!(lang, "en" | "ja" | "ko" | "zh" | "he" | "th") { '.' } else { ',' }
}

/// formatFileSize: bytes whole, KB with one decimal, MB with two, in the locale's words.
/// A whole percent in the locale's way, as Intl's percent style writes it: 42%, 42 % (French with a narrow no-break
/// space; German, Spanish, Finnish and Russian with a no-break space).
pub fn format_percent_in(locale: &str, value: f64) -> String {
    let n = value.round() as i64;
    match locale.split('-').next().unwrap_or("") {
        "fr" => format!("{n}\u{202f}%"),
        "de" | "es" | "fi" | "ru" => format!("{n}\u{a0}%"),
        _ => format!("{n}%"),
    }
}

/// A whole percent in the app's language.
pub fn format_percent(value: f64) -> String {
    format_percent_in(&locale(), value)
}

pub fn format_file_size(bytes: u64) -> String {
    let fixed = |n: f64, d: usize| format!("{n:.d$}").replace('.', &decimal_mark().to_string());
    if bytes < 1024 {
        tv("format_size_bytes", &[("size", Arg::Text(bytes.to_string()))])
    } else if bytes < 1024 * 1024 {
        tv("format_size_kb", &[("size", Arg::Text(fixed(bytes as f64 / 1024., 1)))])
    } else {
        tv("format_size_mb", &[("size", Arg::Text(fixed(bytes as f64 / 1_048_576., 2)))])
    }
}

/// chatFileSize: as formatFileSize up to a megabyte, then megabytes with one decimal (2.5 MB), as the chat writes it.
pub fn chat_file_size(bytes: u64) -> String {
    if bytes < 1024 * 1024 {
        return format_file_size(bytes);
    }
    let size = format!("{:.1}", bytes as f64 / 1_048_576.).replace('.', &decimal_mark().to_string());
    tv("format_size_mb", &[("size", Arg::Text(size))])
}

/// The UTC instant of a local day's midnight (new Date(y, m - 1, d)), in seconds.
pub fn local_midnight(y: i32, m: u32, d: u32) -> i64 {
    // SAFETY: an all-zero `tm` is a valid one, whose fields are then set.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = y - 1900;
    tm.tm_mon = m as i32 - 1;
    tm.tm_mday = d as i32;
    tm.tm_isdst = -1;
    crate::local_time::local_instant(&mut tm)
}

/// An instant as Date.toISOString writes it: `2026-11-29T05:00:00.000Z`.
pub fn iso_utc(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    // The civil date from days (Howard Hinnant's algorithm).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod unit_list_tests {
    use super::format_unit_list_in;

    fn abc(n: usize) -> Vec<String> {
        ["A", "B", "C"][..n].iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn lists_join_as_intl_does() {
        // Bun's Intl.ListFormat({ type: "unit", style: "short" }).
        for (locale, two, three) in [
            ("en", "A, B", "A, B, C"),
            ("es", "A y B", "A, B, C"),
            ("pt-BR", "A e B", "A, B e C"),
            ("fr", "A et B", "A, B et C"),
            ("de", "A, B", "A, B und C"),
            ("ru", "A B", "A B C"),
            ("uk", "A і B", "A, B і C"),
            ("zh-CN", "AB", "ABC"),
            ("th", "A B", "A B และ C"),
        ] {
            assert_eq!(format_unit_list_in(locale, &abc(2)), two, "{locale}");
            assert_eq!(format_unit_list_in(locale, &abc(3)), three, "{locale}");
        }
        assert_eq!(format_unit_list_in("en", &abc(1)), "A");
    }
}
