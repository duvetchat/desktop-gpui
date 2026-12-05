//! What the source asks of Intl for spans of time, in the app's language: a count of minutes, hours or days as
//! `formatNumber(n, { style: "unit", unitDisplay: "long" })` writes it ("30 minutes", "1 hora"), and a span from now as
//! `formatRelativeTime(n, unit)` does ("in 7 days", "dans 7 jours"). Each of the app's languages, with CLDR's plural
//! rules for them.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Minute,
    Hour,
    Day,
}

/// CLDR's plural category for a whole number in a language: one, few, many or other.
fn category(lang: &str, n: u64) -> &'static str {
    match lang {
        "ru" | "uk" => {
            let (m10, m100) = (n % 10, n % 100);
            if m10 == 1 && m100 != 11 {
                "one"
            } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                "few"
            } else {
                "many"
            }
        }
        "fr" | "pt" if n <= 1 => "one",
        "fr" | "pt" => "other",
        "ja" | "zh" | "ko" | "vi" | "th" => "other",
        _ if n == 1 => "one",
        _ => "other",
    }
}

/// The unit's long names in a language, by plural category: (one, few, many, other).
fn names(lang: &str, unit: Unit) -> [&'static str; 4] {
    use Unit::*;
    match (lang, unit) {
        ("de", Minute) => ["Minute", "", "", "Minuten"],
        ("de", Hour) => ["Stunde", "", "", "Stunden"],
        ("de", Day) => ["Tag", "", "", "Tage"],
        ("es", Minute) => ["minuto", "", "", "minutos"],
        ("es", Hour) => ["hora", "", "", "horas"],
        ("es", Day) => ["día", "", "", "días"],
        ("fi", Minute) => ["minuutti", "", "", "minuuttia"],
        ("fi", Hour) => ["tunti", "", "", "tuntia"],
        ("fi", Day) => ["päivä", "", "", "päivää"],
        ("fr", Minute) => ["minute", "", "", "minutes"],
        ("fr", Hour) => ["heure", "", "", "heures"],
        ("fr", Day) => ["jour", "", "", "jours"],
        ("it", Minute) => ["minuto", "", "", "minuti"],
        ("it", Hour) => ["ora", "", "", "ore"],
        ("it", Day) => ["giorno", "", "", "giorni"],
        ("pt", Minute) => ["minuto", "", "", "minutos"],
        ("pt", Hour) => ["hora", "", "", "horas"],
        ("pt", Day) => ["dia", "", "", "dias"],
        ("ru", Minute) => ["минута", "минуты", "минут", "минуты"],
        ("ru", Hour) => ["час", "часа", "часов", "часа"],
        ("ru", Day) => ["день", "дня", "дней", "дня"],
        ("uk", Minute) => ["хвилина", "хвилини", "хвилин", "хвилини"],
        ("uk", Hour) => ["година", "години", "годин", "години"],
        ("uk", Day) => ["день", "дні", "днів", "дня"],
        ("ja", Minute) => ["", "", "", "分"],
        ("ja", Hour) => ["", "", "", "時間"],
        ("ja", Day) => ["", "", "", "日"],
        ("zh", Minute) => ["", "", "", "分钟"],
        ("zh", Hour) => ["", "", "", "小时"],
        ("zh", Day) => ["", "", "", "天"],
        ("ko", Minute) => ["", "", "", "분"],
        ("ko", Hour) => ["", "", "", "시간"],
        ("ko", Day) => ["", "", "", "일"],
        ("vi", Minute) => ["", "", "", "phút"],
        ("vi", Hour) => ["", "", "", "giờ"],
        ("vi", Day) => ["", "", "", "ngày"],
        ("th", Minute) => ["", "", "", "นาที"],
        ("th", Hour) => ["", "", "", "ชั่วโมง"],
        ("th", Day) => ["", "", "", "วัน"],
        (_, Minute) => ["minute", "", "", "minutes"],
        (_, Hour) => ["hour", "", "", "hours"],
        (_, Day) => ["day", "", "", "days"],
    }
}

fn lang_of(locale: &str) -> &str {
    locale.split(['-', '_']).next().unwrap_or("en")
}

fn name(locale: &str, unit: Unit, n: u64) -> String {
    // zh-TW writes the traditional characters.
    if locale == "zh-TW" {
        return match unit {
            Unit::Minute => "分鐘",
            Unit::Hour => "小時",
            Unit::Day => "天",
        }
        .to_string();
    }
    let lang = lang_of(locale);
    let [one, few, many, other] = names(lang, unit);
    match category(lang, n) {
        "one" if !one.is_empty() => one,
        "few" if !few.is_empty() => few,
        "many" if !many.is_empty() => many,
        _ => other,
    }
    .to_string()
}

/// formatNumber(n, { style: "unit", unit, unitDisplay: "long" }).
pub fn unit_long(locale: &str, n: u64, unit: Unit) -> String {
    let word = name(locale, unit, n);
    if lang_of(locale) == "ko" { format!("{n}{word}") } else { format!("{n} {word}") }
}

/// formatRelativeTime(n, unit) for a span from now (n > 0).
pub fn relative_future(locale: &str, n: u64, unit: Unit) -> String {
    let lang = lang_of(locale);
    let word = name(locale, unit, n);
    match lang {
        // In 7 Tagen: the dative plural.
        "de" => format!("in {n} {}", if unit == Unit::Day && n != 1 { "Tagen".to_string() } else { word }),
        "es" => format!("dentro de {n} {word}"),
        "fr" => format!("dans {n} {word}"),
        "it" => format!("tra {n} {word}"),
        "pt" => format!("em {n} {word}"),
        "fi" => format!(
            "{n} {} päästä",
            match unit {
                Unit::Minute => "minuutin",
                Unit::Hour => "tunnin",
                Unit::Day => "päivän",
            }
        ),
        "ru" | "uk" => {
            let ru = lang == "ru";
            let acc = match (unit, category(lang, n)) {
                (Unit::Minute, "one") => if ru { "минуту" } else { "хвилину" },
                (Unit::Minute, "few") => if ru { "минуты" } else { "хвилини" },
                (Unit::Minute, _) => if ru { "минут" } else { "хвилин" },
                (Unit::Hour, "one") => if ru { "час" } else { "годину" },
                (Unit::Hour, "few") => if ru { "часа" } else { "години" },
                (Unit::Hour, _) => if ru { "часов" } else { "годин" },
                (Unit::Day, "one") => "день",
                (Unit::Day, "few") => if ru { "дня" } else { "дні" },
                (Unit::Day, _) => if ru { "дней" } else { "днів" },
            };
            format!("через {n} {acc}")
        }
        "ja" => format!("{n} {word}後"),
        "zh" => format!("{n} {word}{}", if locale == "zh-TW" { "後" } else { "后" }),
        "ko" => format!("{n}{word} 후"),
        "vi" => format!("sau {n} {word} nữa"),
        "th" => format!("ในอีก {n} {word}"),
        _ => format!("in {n} {word}"),
    }
}

/// The units formatTimestamp counts a span before now in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Span {
    Minute,
    Hour,
    Day,
    Week,
}

/// CLDR's pattern for `{n}` of a unit before now in a language, by plural category: (one, few, many, other), an empty
/// one taking other's.
fn past_patterns(locale: &str, span: Span) -> [&'static str; 4] {
    use Span::*;
    if locale == "zh-TW" {
        return ["", "", "", match span {
            Minute => "{n} 分鐘前",
            Hour => "{n} 小時前",
            Day => "{n} 天前",
            Week => "{n} 週前",
        }];
    }
    match (lang_of(locale), span) {
        ("de", Minute) => ["vor {n} Minute", "", "", "vor {n} Minuten"],
        ("de", Hour) => ["vor {n} Stunde", "", "", "vor {n} Stunden"],
        ("de", Day) => ["vor {n} Tag", "", "", "vor {n} Tagen"],
        ("de", Week) => ["vor {n} Woche", "", "", "vor {n} Wochen"],
        ("es", Minute) => ["hace {n} minuto", "", "", "hace {n} minutos"],
        ("es", Hour) => ["hace {n} hora", "", "", "hace {n} horas"],
        ("es", Day) => ["hace {n} día", "", "", "hace {n} días"],
        ("es", Week) => ["hace {n} semana", "", "", "hace {n} semanas"],
        ("fi", Minute) => ["{n} minuutti sitten", "", "", "{n} minuuttia sitten"],
        ("fi", Hour) => ["{n} tunti sitten", "", "", "{n} tuntia sitten"],
        ("fi", Day) => ["{n} päivä sitten", "", "", "{n} päivää sitten"],
        ("fi", Week) => ["{n} viikko sitten", "", "", "{n} viikkoa sitten"],
        ("fr", Minute) => ["il y a {n} minute", "", "", "il y a {n} minutes"],
        ("fr", Hour) => ["il y a {n} heure", "", "", "il y a {n} heures"],
        ("fr", Day) => ["il y a {n} jour", "", "", "il y a {n} jours"],
        ("fr", Week) => ["il y a {n} semaine", "", "", "il y a {n} semaines"],
        ("it", Minute) => ["{n} minuto fa", "", "", "{n} minuti fa"],
        ("it", Hour) => ["{n} ora fa", "", "", "{n} ore fa"],
        ("it", Day) => ["{n} giorno fa", "", "", "{n} giorni fa"],
        ("it", Week) => ["{n} settimana fa", "", "", "{n} settimane fa"],
        ("pt", Minute) => ["há {n} minuto", "", "", "há {n} minutos"],
        ("pt", Hour) => ["há {n} hora", "", "", "há {n} horas"],
        ("pt", Day) => ["há {n} dia", "", "", "há {n} dias"],
        ("pt", Week) => ["há {n} semana", "", "", "há {n} semanas"],
        ("ru", Minute) => ["{n} минуту назад", "{n} минуты назад", "{n} минут назад", "{n} минуты назад"],
        ("ru", Hour) => ["{n} час назад", "{n} часа назад", "{n} часов назад", "{n} часа назад"],
        ("ru", Day) => ["{n} день назад", "{n} дня назад", "{n} дней назад", "{n} дня назад"],
        ("ru", Week) => ["{n} неделю назад", "{n} недели назад", "{n} недель назад", "{n} недели назад"],
        ("uk", Minute) => ["{n} хвилину тому", "{n} хвилини тому", "{n} хвилин тому", "{n} хвилини тому"],
        ("uk", Hour) => ["{n} годину тому", "{n} години тому", "{n} годин тому", "{n} години тому"],
        ("uk", Day) => ["{n} день тому", "{n} дні тому", "{n} днів тому", "{n} дня тому"],
        ("uk", Week) => ["{n} тиждень тому", "{n} тижні тому", "{n} тижнів тому", "{n} тижня тому"],
        ("ja", Minute) => ["", "", "", "{n} 分前"],
        ("ja", Hour) => ["", "", "", "{n} 時間前"],
        ("ja", Day) => ["", "", "", "{n} 日前"],
        ("ja", Week) => ["", "", "", "{n} 週間前"],
        ("zh", Minute) => ["", "", "", "{n}分钟前"],
        ("zh", Hour) => ["", "", "", "{n}小时前"],
        ("zh", Day) => ["", "", "", "{n}天前"],
        ("zh", Week) => ["", "", "", "{n}周前"],
        ("ko", Minute) => ["", "", "", "{n}분 전"],
        ("ko", Hour) => ["", "", "", "{n}시간 전"],
        ("ko", Day) => ["", "", "", "{n}일 전"],
        ("ko", Week) => ["", "", "", "{n}주 전"],
        ("vi", Minute) => ["", "", "", "{n} phút trước"],
        ("vi", Hour) => ["", "", "", "{n} giờ trước"],
        ("vi", Day) => ["", "", "", "{n} ngày trước"],
        ("vi", Week) => ["", "", "", "{n} tuần trước"],
        ("th", Minute) => ["", "", "", "{n} นาทีที่ผ่านมา"],
        ("th", Hour) => ["", "", "", "{n} ชั่วโมงที่ผ่านมา"],
        ("th", Day) => ["", "", "", "{n} วันที่ผ่านมา"],
        ("th", Week) => ["", "", "", "{n} สัปดาห์ที่ผ่านมา"],
        (_, Minute) => ["{n} minute ago", "", "", "{n} minutes ago"],
        (_, Hour) => ["{n} hour ago", "", "", "{n} hours ago"],
        (_, Day) => ["{n} day ago", "", "", "{n} days ago"],
        (_, Week) => ["{n} week ago", "", "", "{n} weeks ago"],
    }
}

/// numeric "auto"'s words for a span before now, where CLDR has them: one day back, two days back (English has none)
/// and one week back.
fn past_word(locale: &str, span: Span, n: u64) -> Option<&'static str> {
    let [yesterday, two_days, last_week] = match lang_of(locale) {
        "de" => ["gestern", "vorgestern", "letzte Woche"],
        "es" => ["ayer", "anteayer", "la semana pasada"],
        "fi" => ["eilen", "toissa päivänä", "viime viikolla"],
        "fr" => ["hier", "avant-hier", "la semaine dernière"],
        "it" => ["ieri", "l’altro ieri", "settimana scorsa"],
        "pt" => ["ontem", "anteontem", "semana passada"],
        "ru" => ["вчера", "позавчера", "на прошлой неделе"],
        "uk" => ["учора", "позавчора", "минулого тижня"],
        "ja" => ["昨日", "一昨日", "先週"],
        "zh" if locale == "zh-TW" => ["昨天", "前天", "上週"],
        "zh" => ["昨天", "前天", "上周"],
        "ko" => ["어제", "그저께", "지난주"],
        "vi" => ["Hôm qua", "Hôm kia", "tuần trước"],
        "th" => ["เมื่อวาน", "เมื่อวานซืน", "สัปดาห์ที่แล้ว"],
        _ => ["yesterday", "", "last week"],
    };
    match (span, n) {
        (Span::Day, 1) => Some(yesterday),
        (Span::Day, 2) => Some(two_days).filter(|w| !w.is_empty()),
        (Span::Week, 1) => Some(last_week),
        _ => None,
    }
}

/// formatTimestamp (MessageList): a time `ago` seconds before now as Intl.RelativeTimeFormat writes it with numeric
/// "auto", each count rounded as Math.round does: minutes under an hour, hours under a day, days under a week, then
/// weeks ("5 minutes ago", "yesterday", "last week"). None under 45 seconds, which the app's words say ("just now"), and
/// for a time after now, which a clock behind the server's gives: the source would write "in 1 minute".
pub fn time_ago(locale: &str, ago: f64) -> Option<String> {
    let round = |x: f64| (x + 0.5).floor();
    // The source's counts are negative, which Math.round takes up at a half.
    let seconds = round(-ago);
    if seconds > 0. || seconds.abs() < 45. {
        return None;
    }
    let minutes = round(seconds / 60.);
    let hours = round(minutes / 60.);
    let days = round(hours / 24.);
    let (count, span) = if minutes.abs() < 60. {
        (minutes, Span::Minute)
    } else if hours.abs() < 24. {
        (hours, Span::Hour)
    } else if days.abs() < 7. {
        (days, Span::Day)
    } else {
        (round(days / 7.), Span::Week)
    };
    let n = (-count) as u64;
    if let Some(word) = past_word(locale, span, n) {
        return Some(word.to_string());
    }
    let [one, few, many, other] = past_patterns(locale, span);
    let pattern = match category(lang_of(locale), n) {
        "one" if !one.is_empty() => one,
        "few" if !few.is_empty() => few,
        "many" if !many.is_empty() => many,
        _ => other,
    };
    Some(pattern.replace("{n}", &n.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_and_spans_read_as_intl_writes_them() {
        assert_eq!(unit_long("en", 30, Unit::Minute), "30 minutes");
        assert_eq!(unit_long("en", 1, Unit::Hour), "1 hour");
        assert_eq!(unit_long("es", 7, Unit::Day), "7 días");
        assert_eq!(unit_long("ru", 22, Unit::Hour), "22 часа");
        assert_eq!(unit_long("ru", 5, Unit::Day), "5 дней");
        assert_eq!(relative_future("en", 7, Unit::Day), "in 7 days");
        assert_eq!(relative_future("fr", 1, Unit::Day), "dans 1 jour");
        assert_eq!(relative_future("de", 7, Unit::Day), "in 7 Tagen");
    }

    // formatTimestamp (#335): when a message was edited, as Intl.RelativeTimeFormat with numeric "auto" writes it in
    // each language (these are Bun's Intl's), counted and rounded as the source does; the app's own words under 45 s.
    #[test]
    fn a_time_before_now_reads_as_the_sources_relative_time() {
        let cases: [(&str, f64, Option<&str>); 24] = [
            ("en", 30., None),
            ("en", -120., None),
            ("en", 45., Some("1 minute ago")),
            ("en", 300., Some("5 minutes ago")),
            ("en", 5400., Some("1 hour ago")),
            ("en", 86400., Some("yesterday")),
            ("en", 2. * 86400., Some("2 days ago")),
            ("de", 2. * 86400., Some("vorgestern")),
            ("en", 7. * 86400., Some("last week")),
            ("en", 21. * 86400., Some("3 weeks ago")),
            ("ru", 21. * 60., Some("21 минуту назад")),
            ("ru", 5. * 3600., Some("5 часов назад")),
            ("uk", 2. * 3600., Some("2 години тому")),
            ("ja", 3. * 86400., Some("3 日前")),
            ("zh-TW", 7. * 86400., Some("上週")),
            ("zh-CN", 7. * 86400., Some("上周")),
            ("fr", 3600., Some("il y a 1 heure")),
            ("pt-BR", 14. * 86400., Some("há 2 semanas")),
            ("ko", 300., Some("5분 전")),
            ("th", 300., Some("5 นาทีที่ผ่านมา")),
            ("vi", 86400., Some("Hôm qua")),
            ("fi", 2. * 86400., Some("toissa päivänä")),
            ("it", 2. * 86400., Some("l’altro ieri")),
            ("es-ES", 7. * 86400., Some("la semana pasada")),
        ];
        for (locale, ago, want) in cases {
            assert_eq!(time_ago(locale, ago).as_deref(), want, "{locale} {ago}");
        }
    }
}
