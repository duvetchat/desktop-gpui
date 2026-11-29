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
}
