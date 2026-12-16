//! Who's typing outside the open chat (stores' `typingNow`, lib/typing.ts, TypingMark.svelte): a chat's mark on its
//! tabs and rows while someone types there, three dots at the mark's size so nothing beside it moves, or a microphone
//! while all of them record a voice note; and the sentence a chat's row and tooltips say it with.
use std::collections::HashMap;
use std::time::Duration;

use gpui::{Animation, AnyElement, Context, Hsla, IntoElement, ParentElement, SharedString, Styled, div, px};

use crate::i18n::tv;
use crate::motion::Moving;
use crate::shell::AppView;
use crate::store::state::{State, TYPING_TIMEOUT_MS, Typer};
use crate::ui;

/// typersAt: who shows as typing or recording in a chat now, until their notice is TYPING_TIMEOUT old.
pub fn typers_at(st: &State, chat: &str, now: u128) -> Vec<Typer> {
    st.typing.get(chat).map(|l| l.iter().filter(|t| now.saturating_sub(t.at) < TYPING_TIMEOUT_MS && Some(t.user_id.as_str()) != st.me()).cloned().collect()).unwrap_or_default()
}

/// ownTyping: the chats the user is typing or recording in, and when they last did. The members list alone reads it, for
/// their own row (#509): it's apart from the others' notices, and from the state, which a change copies whole while a
/// view holds it, as one on every key would.
#[derive(Debug, Default)]
pub struct OwnTyping(HashMap<String, (bool, u128)>);

impl OwnTyping {
    /// noteOwnTyping: the user typed in a chat, or recorded another second there. Whether what shows changes.
    pub fn note(&mut self, chat: &str, recording: bool, now: u128) -> bool {
        let shown = self.recording(chat, now);
        self.0.insert(chat.to_string(), (recording, now));
        shown != Some(recording)
    }

    /// endOwnTyping: their message came.
    pub fn end(&mut self, chat: &str) {
        self.0.remove(chat);
    }

    /// Whether they're recording there rather than typing, until TYPING_TIMEOUT after the last of it.
    pub fn recording(&self, chat: &str, now: u128) -> Option<bool> {
        self.0.get(chat).filter(|(_, at)| now.saturating_sub(*at) < TYPING_TIMEOUT_MS).map(|(recording, _)| *recording)
    }
}

/// When the next notice anywhere ends, the user's own typing too, which redraws the marks.
pub fn next_end(st: &State, own: &OwnTyping, now: u128) -> Option<u128> {
    let last = st.typing.values().flatten().map(|t| t.at).chain(own.0.values().map(|(_, at)| *at));
    last.map(|at| at + TYPING_TIMEOUT_MS).filter(|end| *end > now).min()
}

/// Who a sentence names: one or two people by name, as a list in the app's language; more are "several people".
fn named(list: &[&Typer]) -> (i64, String) {
    let names: Vec<String> = list.iter().take(2).map(|t| t.name.clone()).collect();
    (list.len() as i64, crate::i18n::format_conjunction(&names))
}

fn phrase(key: &str, list: &[&Typer]) -> String {
    let (count, names) = named(list);
    tv(key, &[("count", count.into()), ("names", names.into())])
}

/// typingSentence: what a chat's row says of those typing and recording there; None with nobody.
pub fn typing_sentence(typers: &[Typer]) -> Option<String> {
    if typers.is_empty() {
        return None;
    }
    let typing: Vec<&Typer> = typers.iter().filter(|t| !t.recording).collect();
    let recording: Vec<&Typer> = typers.iter().filter(|t| t.recording).collect();
    Some(match (typing.is_empty(), recording.is_empty()) {
        (false, false) => tv("chat_typing_and_recording", &[("typing", phrase("chat_typing", &typing).into()), ("recording", phrase("chat_recording", &recording).into())]),
        (false, true) => tv("chat_typing_still", &[("typing", phrase("chat_typing", &typing).into())]),
        _ => phrase("chat_recording", &recording),
    })
}

/// TypingMark: three 4 px dots bouncing in turn (typing-bounce, 1.2 s, each 0.2 s after the one before), or the danger
/// microphone, pulsing, while all of them record; `size` square.
pub fn typing_mark(key: &str, typers: &[Typer], size: f32, ink: Hsla, danger: Hsla) -> AnyElement {
    let all_recording = typers.iter().all(|t| t.recording);
    let mark = div().size(px(size)).flex_none().flex().items_center().justify_center().gap(px(1.));
    if all_recording {
        return mark
            .child(div().child(ui::lucide("mic", size, danger)).moving(SharedString::from(format!("typing-mic-{key}")), Animation::new(Duration::from_millis(2000)).repeat(), move |d, t| d.opacity(0.5 + 0.5 * (std::f32::consts::TAU * t).cos().abs())))
            .into_any_element();
    }
    let dot = |i: usize| {
        div().size(px(4.)).rounded_full().bg(ink).moving(SharedString::from(format!("typing-dot-{key}-{i}")), Animation::new(Duration::from_millis(1200)).repeat(), move |d, t| {
            // ease-in-out up to -4 px at 30 %, back by 60 %, resting after; each dot 0.2 s later.
            let p = (t + 1. - i as f32 / 6.) % 1.;
            let up = if p < 0.3 { p / 0.3 } else if p < 0.6 { 1. - (p - 0.3) / 0.3 } else { 0. };
            let e = up * up * (3. - 2. * up);
            d.mt(px(-4. * e)).opacity(0.5 + 0.5 * e)
        })
    };
    mark.child(dot(0)).child(dot(1)).child(dot(2)).into_any_element()
}

impl AppView {
    /// noteOwnTyping: the user typed in a chat, or recorded another second of a voice note there.
    pub(crate) fn note_own_typing(&mut self, chat: &str, recording: bool, cx: &mut Context<Self>) {
        if crate::store::store(cx).update(cx, |s, _| s.own_typing.note(chat, recording, crate::common::now_ms())) {
            cx.notify();
        }
    }

    /// The marks follow the notices as they end, which no event says: one redraw when the next ends.
    pub(crate) fn keep_typing_marks(&mut self, st: &State, cx: &mut Context<Self>) {
        let now = crate::common::now_ms();
        let Some(end) = next_end(st, &crate::store::store(cx).read(cx).own_typing, now) else { return };
        if self.typing_redraw_at.is_some_and(|at| at <= end && at > now) {
            return;
        }
        self.typing_redraw_at = Some(end);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis((end.saturating_sub(now)) as u64 + 20)).await;
            let _ = this.update(cx, |this, cx| {
                this.typing_redraw_at = None;
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typer(name: &str, recording: bool) -> Typer {
        Typer { user_id: name.into(), name: name.into(), recording, at: 0 }
    }

    #[test]
    fn a_row_says_who_types_and_who_records() {
        assert_eq!(typing_sentence(&[]), None);
        let one = typing_sentence(&[typer("Ana", false)]).unwrap();
        assert!(one.contains("Ana"), "{one}");
        let both = typing_sentence(&[typer("Ana", false), typer("Ben", true)]).unwrap();
        assert!(both.contains("Ana") && both.contains("Ben"), "{both}");
    }

    // #509: the user's own typing showed nowhere. It shows until TYPING_TIMEOUT after their last key, whose end draws the
    // app again as the others' do.
    #[test]
    fn ones_own_typing_shows_until_it_gets_old() {
        let mut own = OwnTyping::default();
        assert!(own.note("r", false, 1_000));
        assert!(!own.note("r", false, 5_000), "another key changes nothing");
        assert!(own.note("r", true, 6_000), "a recording shows its microphone");
        assert_eq!((own.recording("r", 10_999), own.recording("r", 11_000), own.recording("other", 6_000)), (Some(true), None, None));
        assert!(own.note("r", true, 11_000), "it shows again");
        let mut st = State::default();
        assert_eq!(next_end(&st, &own, 12_000), Some(16_000));
        st.typing.insert("c".into(), vec![Typer { at: 10_000, ..typer("Ana", false) }]);
        assert_eq!(next_end(&st, &own, 12_000), Some(15_000));
        own.end("r");
        assert_eq!(own.recording("r", 12_000), None);
    }

    // MemberList.test.ts: nothing but the members list reads it, which a key in the box and each second of a recording
    // keep up.
    #[test]
    fn only_the_members_list_shows_ones_own_typing() {
        let mut files = vec![];
        crate::ui::menu::tests::sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let with = |what: &str| {
            let mut names: Vec<String> = files.iter().filter(|(_, text)| text.split("mod tests {").next().unwrap_or_default().contains(what)).map(|(path, _)| path.file_name().unwrap().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        };
        assert_eq!(with("own_typing.recording("), ["members.rs"]);
        assert_eq!(with("this.note_own_typing(&room_id, false, cx);"), ["view.rs"]);
        assert_eq!(with("this.note_own_typing(&room, true, cx);"), ["recording.rs"]);
    }
}
