//! lib/message-groups.ts: which messages join their author's group (the same author, no more than five minutes later,
//! on the same day; notices, replies, forwards, interactions' answers and the first unread message each start one), the day's
//! separator, and the times a row shows, in the system's clock.
use crate::chat::model::GatewayMessage;
use crate::i18n::{local_date, parse_rfc3339, t, tv};

/// How long after a message its author's next one still joins its group.
pub const GROUP_WINDOW_SECS: i64 = 5 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupShape {
    pub first: bool,
    pub last: bool,
    pub new_day: bool,
}

fn day_of(secs: i64) -> (i32, u32, u32) {
    local_date(secs)
}

/// A message still being sent has no date from the API yet: this device's clock stands in.
fn moment(m: &GatewayMessage) -> i64 {
    parse_rfc3339(&m.created_at).unwrap_or_else(|| (crate::common::now_ms() / 1000) as i64)
}

fn joins(previous: &GatewayMessage, was: i64, message: &GatewayMessage, is: i64) -> bool {
    if previous.is_notice() || message.is_notice() {
        return false;
    }
    // A reply, a forward and a bot's answer show what they're about above them, the first of a group.
    if message.referenced_message.is_some() || message.forwarded_from.is_some() || message.interaction_metadata.is_some() {
        return false;
    }
    if previous.author() != message.author() || author_name_of(previous) != author_name_of(message) {
        return false;
    }
    if previous.is_ephemeral() != message.is_ephemeral() {
        return false;
    }
    is - was <= GROUP_WINDOW_SECS && day_of(is) == day_of(was)
}

/// What a webhook's messages go by: each may carry its own name.
pub(crate) fn author_name_of(m: &GatewayMessage) -> String {
    m.webhook_author.as_ref().and_then(|w| w.get("username")).and_then(|v| v.as_str()).map(str::to_string).or_else(|| m.user.as_ref().map(|u| u.name().to_string())).unwrap_or_default()
}

/// groupShapes, for a list kept oldest first: each message's place in its group, and whether it's its day's first.
/// `unread_from` is the index of the first unread message, above which the "new messages" line sits.
pub fn group_shapes(oldest_first: &[GatewayMessage], unread_from: Option<usize>) -> Vec<GroupShape> {
    let moments: Vec<i64> = oldest_first.iter().map(moment).collect();
    let n = oldest_first.len();
    let joined: Vec<bool> = (0..n)
        .map(|i| {
            if i == 0 || unread_from == Some(i) {
                return false;
            }
            joins(&oldest_first[i - 1], moments[i - 1], &oldest_first[i], moments[i])
        })
        .collect();
    (0..n)
        .map(|i| GroupShape {
            first: !joined[i],
            last: i + 1 == n || !joined[i + 1],
            new_day: i == 0 || day_of(moments[i]) != day_of(moments[i - 1]),
        })
        .collect()
}

/// The hour and minute of a moment on this device.
fn local_clock(secs: i64) -> (u32, u32) {
    let tm = crate::local_time::local_tm(secs);
    (tm.tm_hour as u32, tm.tm_min as u32)
}

/// Whether the system's clock is 12-hour, as its first language writes it (clockFormat reads navigator.languages, which
/// follows LC_ALL, LANGUAGE and LANG, not LC_TIME): US English and the others that write 12 hours, or none set.
pub fn twelve_hour() -> bool {
    let tag = ["LC_ALL", "LANGUAGE", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty())).unwrap_or_default();
    let tag = tag.split([':', '.']).next().unwrap_or("").replace('-', "_");
    tag.is_empty() || matches!(tag.as_str(), "C" | "POSIX" | "en" | "en_US" | "en_CA" | "en_AU" | "en_PH" | "en_IN" | "es_MX" | "es_US" | "es_DO" | "ko" | "ko_KR" | "hi" | "hi_IN" | "ar")
}

/// formatClock: "9:14 AM", or "21:14" on a 24-hour system.
pub fn clock_time(iso: &str) -> String {
    let (h, m) = local_clock(parse_rfc3339(iso).unwrap_or(0));
    if twelve_hour() {
        let (hh, half) = match h {
            0 => (12, "AM"),
            1..=11 => (h, "AM"),
            12 => (12, "PM"),
            _ => (h - 12, "PM"),
        };
        format!("{hh}:{m:02}\u{202f}{half}")
    } else {
        format!("{h:02}:{m:02}")
    }
}

/// shortClockTime: the same without AM or PM, for a narrow gutter.
pub fn short_clock_time(iso: &str) -> String {
    let (h, m) = local_clock(parse_rfc3339(iso).unwrap_or(0));
    if twelve_hour() {
        let hh = match h {
            0 => 12,
            13..=23 => h - 12,
            _ => h,
        };
        format!("{hh}:{m:02}")
    } else {
        format!("{h:02}:{m:02}")
    }
}

fn now_secs() -> i64 {
    (crate::common::now_ms() / 1000) as i64
}

/// headTime: "Today at 9:14 AM" for a message of today, the time alone under an older day's separator.
pub fn head_time(iso: &str) -> String {
    let time = clock_time(iso);
    match parse_rfc3339(iso) {
        Some(s) if day_of(s) == day_of(now_secs()) => tv("chat_day_today_at", &[("time", time.into())]),
        _ => time,
    }
}

const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

fn weekday(y: i32, m: u32, d: u32) -> usize {
    // Sakamoto's method: 0 is Sunday.
    let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    ((y + y / 4 - y / 100 + y / 400 + t[(m - 1) as usize] + d as i32) % 7) as usize
}

fn days_between(a: (i32, u32, u32), b: (i32, u32, u32)) -> i64 {
    let civil = |(y, m, d): (i32, u32, u32)| {
        let (y, m) = if m <= 2 { (y as i64 - 1, m as i64 + 9) } else { (y as i64, m as i64 - 3) };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * m + 2) / 5 + d as i64 - 1;
        era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy
    };
    civil(a) - civil(b)
}

/// dayLabel: "Today", "Yesterday", the weekday for the five days before, then "Monday, November 10", with the year
/// when it isn't this one. The weekday and month are English's, as the app's words are until their locales are in.
pub fn day_label(iso: &str) -> String {
    let Some(s) = parse_rfc3339(iso) else { return String::new() };
    let day = day_of(s);
    let today = day_of(now_secs());
    let ago = days_between(today, day);
    if ago == 0 {
        return t("chat_day_today");
    }
    if ago == 1 {
        return t("chat_day_yesterday");
    }
    let wd = WEEKDAYS[weekday(day.0, day.1, day.2)];
    if ago > 1 && ago < 7 {
        return wd.to_string();
    }
    let month = MONTHS[(day.1 - 1) as usize];
    if day.0 == today.0 { format!("{wd}, {month} {}", day.2) } else { format!("{wd}, {month} {}, {}", day.2, day.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: &str, author: &str, at: &str) -> GatewayMessage {
        GatewayMessage { id: id.into(), author_id: Some(author.into()), created_at: at.into(), updated_at: at.into(), ..Default::default() }
    }

    #[test]
    fn groups_join_within_five_minutes_and_break_at_the_divider() {
        let list = vec![msg("1", "a", "2026-11-29T10:00:00Z"), msg("2", "a", "2026-11-29T10:04:00Z"), msg("3", "a", "2026-11-29T10:10:00Z"), msg("4", "b", "2026-11-29T10:11:00Z")];
        let s = group_shapes(&list, None);
        assert_eq!(s.iter().map(|g| g.first).collect::<Vec<_>>(), [true, false, true, true]);
        assert_eq!(s.iter().map(|g| g.last).collect::<Vec<_>>(), [false, true, true, true]);
        assert!(group_shapes(&list, Some(1))[1].first);
    }

    // #375: a forward's label says whose the words are.
    #[test]
    fn a_forward_starts_a_group_which_its_authors_next_message_goes_on() {
        let forward = GatewayMessage { forwarded_from: Some(Default::default()), ..msg("2", "a", "2026-11-29T10:01:00Z") };
        let list = vec![msg("1", "a", "2026-11-29T10:00:00Z"), forward, msg("3", "a", "2026-11-29T10:02:00Z")];
        assert_eq!(group_shapes(&list, None).iter().map(|g| g.first).collect::<Vec<_>>(), [true, true, false]);
    }

    #[test]
    fn weekdays_are_right() {
        assert_eq!(WEEKDAYS[weekday(2026, 11, 29)], "Sunday");
        assert_eq!(days_between((2026, 3, 1), (2026, 2, 28)), 1);
    }
}
