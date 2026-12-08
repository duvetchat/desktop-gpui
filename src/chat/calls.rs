//! lib/call-notices.ts, lib/call-history.ts, CallHistory and CallHistoryPopover: the user's calls, the newest first, from
//! the call notices of the conversations they're in (`GET /api/users/@me/calls`, 50 a page), in a popover from the
//! sidebar's History button. Each row names the conversation as the DM list does, says the notice's own sentence (red,
//! with a missed phone, for a call the user missed), when it rang, and offers Call or Join. The list follows the call
//! notices that come and go and the conversations the user leaves; a new gateway session forgets it.
use std::collections::HashSet;

use gpui::{
    AnyElement, AppContext, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder, px, relative,
};
use serde::Deserialize;
use serde_json::Value;

use crate::i18n::{Piece, rich, t, tv};
use crate::model::Conversation;
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{faces, theme};
use crate::ui::{self, avatar::avatar, focus::FocusStop};

/// What a call button does in its conversation (callBackAction), as the call history's rows and a call notice's menu
/// offer it: call the conversation, or join the call going on there, as its banner does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallBack {
    Call,
    Join,
}

/// callBackAction: join the call going on there, or call it. Nothing while the user is in a call, places one or one
/// rings them, as the conversation's own call button; nor while their own call there still rings the others from
/// another device (callingFromAnotherDevice), which has nothing to join until someone answers.
pub fn call_back_action(conversation: &str, with_calls: &HashSet<String>, own_ringing: &HashSet<String>, call: Option<&crate::store::calls::ActiveCall>) -> Option<CallBack> {
    if call.is_some() || crate::store::calls::calling_from_another_device(conversation, own_ringing, call) {
        return None;
    }
    Some(if with_calls.contains(conversation) { CallBack::Join } else { CallBack::Call })
}

/// CALLS_PAGE_SIZE.
pub const CALLS_PAGE_SIZE: usize = 50;
/// MessageType.Call.
pub const MESSAGE_TYPE_CALL: u8 = 3;

/// A call notice's call: who got into it (its caller first), when it started ringing and when it ended.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct CallNotice {
    pub participants: Vec<String>,
    pub started_at: String,
    pub ended_at: String,
}

/// callNoticeSeen: whether the user saw a call, as the API counts it for its notice (decision 143): they were in it (its
/// participants: its caller, and whoever joined its voice), or answered it from one of their devices, accepting or
/// declining it, which their sessions hear as CALL_ACCEPTED or CALL_DECLINED with their own ID.
pub fn call_notice_seen(call: &CallNotice, me: &str, answered: bool) -> bool {
    answered || call.participants.iter().any(|p| p == me)
}

/// newestBesidesNotice: the newest message the client knows of in a conversation, a call notice that just came aside: what
/// its list has loaded, but those being sent, and what it knows of without having loaded it (`known`, which can be the
/// notice itself).
pub fn newest_besides_notice(notice: &str, listed: &[crate::chat::model::GatewayMessage], known: Option<&str>) -> Option<String> {
    listed.iter().filter(|m| !m.is_pending()).map(|m| m.id.as_str()).chain(known).filter(|id| !id.is_empty() && *id != notice).max().map(str::to_string)
}

/// readAfterCallNotice: a conversation's read state, as (unread, read position), once one of its call notices comes, as the
/// API leaves the user's. The notice's ID is minted as its call ends, so the API can post it after newer messages.
/// - A call the user saw leaves the conversation read up to the notice: the read position moves to it, unless it's further
///   on already, and it stays unread only for a newer message (`newest`, the notice aside: newest_besides_notice).
/// - One they missed makes it unread, as any message does, unless the read position is past the notice already.
pub fn read_after_call_notice(unread: bool, last_read: Option<&str>, notice: &str, seen: bool, newest: Option<&str>) -> (bool, Option<String>) {
    if !seen {
        return (unread || notice > last_read.unwrap_or(""), last_read.map(str::to_string));
    }
    let read_to = match last_read {
        Some(r) if r > notice => r,
        _ => notice,
    };
    (unread && newest.is_some_and(|n| n > read_to), Some(read_to.to_string()))
}

/// A conversation's call notice, as the API lists it (a DirectMessage of type 3).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Notice {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: u8,
    pub conversation_id: Option<String>,
    pub author_id: String,
    /// The caller, as the API gives a message's author, and their alias in the conversation.
    pub user: Option<Value>,
    pub member_alias: Option<String>,
    pub call: Option<CallNotice>,
}

impl Notice {
    pub fn is_call(&self) -> bool {
        self.kind == MESSAGE_TYPE_CALL && self.call.is_some() && self.conversation_id.is_some()
    }

    /// authorLabel: the caller's alias in the conversation, else their own alias, else their username.
    fn caller_name(&self) -> String {
        if let Some(a) = self.member_alias.as_ref().filter(|a| !a.is_empty()) {
            return a.clone();
        }
        let a = self.user.as_ref();
        a.and_then(|a| a["alias"].as_str().filter(|s| !s.is_empty()))
            .or_else(|| a.and_then(|a| a["username"].as_str()))
            .unwrap_or("")
            .to_string()
    }
}

/// LoadedCalls: the pages loaded so far, where the next starts, and whether one may follow.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoadedCalls {
    pub calls: Vec<Notice>,
    pub before: Option<String>,
    pub more: bool,
}

impl LoadedCalls {
    pub fn empty() -> Self {
        LoadedCalls { calls: vec![], before: None, more: true }
    }

    /// withCall: the notice in its place by ID; one the list has stays as it is.
    pub fn with_call(&mut self, notice: Notice) {
        if self.calls.iter().any(|c| c.id == notice.id) {
            return;
        }
        let at = self.calls.iter().position(|c| c.id < notice.id).unwrap_or(self.calls.len());
        self.calls.insert(at, notice);
    }

    /// withPage: each call notice in its place but those that went meanwhile; the next page starts before this one's
    /// last, and there's one only when this one was full and went further back than the list had.
    pub fn with_page(&mut self, page: &[Notice], count: usize, gone: &Gone) {
        for n in page {
            if n.is_call() && !gone.ids.contains(&n.id) && !gone.conversations.contains(n.conversation_id.as_deref().unwrap_or("")) {
                self.with_call(n.clone());
            }
        }
        let last = page.last().map(|n| n.id.clone());
        let further = last.as_ref().is_some_and(|l| self.before.as_ref().is_none_or(|b| l < b));
        if further {
            self.before = last;
        }
        self.more = further && page.len() >= count;
    }
}

/// What went while a page was on its way: the notices deleted, the conversations the user left.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gone {
    pub ids: HashSet<String>,
    pub conversations: HashSet<String>,
}

/// callNoticeCase's sentences: its message key, whether the reader missed the call.
pub fn call_notice_key(call: &CallNotice, caller: &str, me: Option<&str>, before_joining: bool) -> (&'static str, bool) {
    let mine = me == Some(caller);
    if !call.participants.iter().any(|p| p != caller) {
        if mine {
            return ("chat_call_notice_you_unanswered", false);
        }
        return if before_joining { ("chat_call_notice_unanswered", false) } else { ("chat_call_notice_missed_unanswered", true) };
    }
    if mine || me.is_some_and(|m| call.participants.iter().any(|p| p == m)) || before_joining {
        return (if mine { "chat_call_notice_you_started" } else { "chat_call_notice_started" }, false);
    }
    ("chat_call_notice_missed", true)
}

/// callDuration: "a few seconds" under a minute, then minutes, then hours and minutes.
pub fn call_duration(call: &CallNotice) -> String {
    let ms = match (crate::i18n::parse_rfc3339(&call.started_at), crate::i18n::parse_rfc3339(&call.ended_at)) {
        (Some(a), Some(b)) => (b - a) * 1000,
        _ => 0,
    };
    let minutes = (ms.max(0) / 60_000) as usize;
    if minutes < 1 {
        return t("chat_call_duration_seconds");
    }
    if minutes < 60 {
        return tv("chat_call_duration_minutes", &[("minutes", minutes.into())]);
    }
    let hours = minutes / 60;
    if minutes % 60 == 0 {
        tv("chat_call_duration_hours", &[("hours", hours.into())])
    } else {
        tv("chat_call_duration_hours_minutes", &[("hours", hours.into()), ("minutes", (minutes % 60).into())])
    }
}

/// callNotice: what a call notice says to the reader, the caller's name in its `<b>` (which the list's noticeName sets
/// apart), and whether they missed the call. A notice older than the reader's membership of its conversation (both
/// UUIDv7s) is from before they joined.
pub fn call_notice(n: &Notice, me: Option<&str>, joined: Option<&str>) -> Option<(String, bool)> {
    let call = n.call.as_ref().filter(|_| n.kind == MESSAGE_TYPE_CALL)?;
    let before = joined.is_some_and(|j| n.id.as_str() < j);
    let (key, missed) = call_notice_key(call, &n.author_id, me, before);
    Some((tv(key, &[("name", n.caller_name().into()), ("duration", call_duration(call).into())]), missed))
}

/// callNoticeSentence: the notice's whole sentence for the reader as words, the caller's name as the rest, and whether
/// they missed the call.
pub fn call_notice_line(n: &Notice, me: Option<&str>, joined: Option<&str>) -> Option<(String, bool)> {
    let (text, missed) = call_notice(n, me, joined)?;
    let words: String = rich(&text).into_iter().map(|p| match p {
        Piece::Plain(s) | Piece::Tag(_, s) => s,
    }).collect();
    Some((words, missed))
}

/// A row of the history: a call, in its conversation, as the user saw it.
#[derive(Clone, Debug, PartialEq)]
pub struct CallRow {
    pub id: String,
    pub conversation_id: String,
    pub title: String,
    pub group: bool,
    pub avatar: Option<String>,
    pub line: String,
    pub missed: bool,
    pub at: String,
}

/// callRow: a call notice's row for the user, in its conversation (None: one this client doesn't know).
pub fn call_row(n: &Notice, conv: Option<&Conversation>, me: Option<&str>) -> Option<CallRow> {
    let joined = conv.and_then(|c| c.members.iter().find(|m| Some(m.user_id.as_str()) == me)).map(|m| m.id.as_str());
    let (line, missed) = call_notice_line(n, me, joined)?;
    let call = n.call.as_ref()?;
    let other = conv.and_then(|c| crate::shell::pane::other_member(c, me));
    Some(CallRow {
        id: n.id.clone(),
        conversation_id: n.conversation_id.clone()?,
        title: conv.map(|c| crate::shell::pane::conversation_title(c, me)).unwrap_or_else(|| t("call_unknown_chat")),
        group: other.is_none(),
        avatar: other.and_then(|o| crate::common::avatar_url(o.user.avatar.as_deref())),
        line,
        missed,
        at: call.started_at.clone(),
    })
}

/// callTime: its time today, "Yesterday", the weekday within a week, then the date (with the year when it isn't
/// this one).
pub fn call_time(iso: &str, now: i64) -> String {
    let Some(at) = crate::i18n::parse_rfc3339(iso) else { return String::new() };
    let day = |s: i64| {
        let (y, m, d) = crate::i18n::local_date(s);
        crate::i18n::local_midnight(y, m, d)
    };
    let days = ((day(now) - day(at)) as f64 / 86_400.).round() as i64;
    if days == 0 {
        return crate::chat::groups::short_clock_time(iso);
    }
    if days == 1 {
        return t("call_history_yesterday");
    }
    let (y, m, d) = crate::i18n::local_date(at);
    if (2..7).contains(&days) {
        return crate::i18n::weekday_short(&crate::i18n::locale(), weekday(y, m, d));
    }
    crate::i18n::format_short_date(&crate::i18n::locale(), (y, m, d), y != crate::i18n::local_date(now).0)
}

/// The day of the week, 0 for Sunday (Sakamoto's).
fn weekday(y: i32, m: u32, d: u32) -> u32 {
    let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    ((y + y / 4 - y / 100 + y / 400 + t[(m - 1) as usize] + d as i32).rem_euclid(7)) as u32
}

/// The history's popover: open, loading, failed.
#[derive(Default)]
pub struct CallsPopover {
    pub loading: bool,
    pub failed: bool,
}

impl AppView {
    /// callBack: what a row of the call history, or a call notice's menu, does with its call button: joins the call
    /// going on in the conversation, as its banner does, or calls it; nothing while call_back_action says so.
    pub(crate) fn call_back(&mut self, conversation: &str, cx: &mut Context<Self>) {
        let st = store(cx).read(cx).state.clone();
        match call_back_action(conversation, &st.conversations_with_calls, &st.own_calls_ringing, st.active_call.as_ref()) {
            Some(CallBack::Join) => {
                let members: Vec<String> = st.conversations.iter().find(|c| c.id == conversation).map(|c| c.members.iter().map(|m| m.user_id.clone()).collect()).unwrap_or_default();
                let id = conversation.to_string();
                store(cx).update(cx, |s, cx| {
                    s.join_conversation_call(&id, members);
                    cx.notify();
                });
            }
            Some(CallBack::Call) => self.start_conversation_call(conversation, false, cx),
            None => {}
        }
    }

    pub(crate) fn toggle_calls(&mut self, cx: &mut Context<Self>) {
        self.calls_popover = match self.calls_popover {
            Some(_) => None,
            None => Some(CallsPopover::default()),
        };
        if self.calls_popover.is_some() && store(cx).read(cx).state.call_history.is_none() {
            self.load_calls(cx);
        }
        cx.notify();
    }

    /// loadCalls: the next page, or the first; one at a time.
    pub(crate) fn load_calls(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.calls_popover.as_mut() else { return };
        if p.loading {
            return;
        }
        p.loading = true;
        p.failed = false;
        let (before, epoch) = store(cx).update(cx, |s, _| {
            let st = s.state_mut();
            let list = st.call_history.get_or_insert_with(LoadedCalls::empty);
            st.calls_on_the_way = Some(Gone::default());
            (list.before.clone(), st.calls_epoch)
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let path = match &before {
                Some(b) => format!("/api/users/@me/calls?limit={CALLS_PAGE_SIZE}&before={b}"),
                None => format!("/api/users/@me/calls?limit={CALLS_PAGE_SIZE}"),
            };
            let res = cx.background_spawn(async move { crate::api::request("GET", &path, None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                let ok = store(cx).update(cx, |s, cx| {
                    let st = s.state_mut();
                    let gone = st.calls_on_the_way.take().unwrap_or_default();
                    let page = match &res {
                        Ok(v) => serde_json::from_value::<Vec<Notice>>(v.clone()).ok(),
                        Err(_) => None,
                    };
                    let Some(page) = page else { return false };
                    if st.calls_epoch == epoch {
                        if let Some(list) = st.call_history.as_mut() {
                            list.with_page(&page, CALLS_PAGE_SIZE, &gone);
                        }
                    }
                    cx.notify();
                    true
                });
                if let Err(e) = &res {
                    log::warn!("[Calls] Failed to load: {e}");
                }
                if let Some(p) = this.calls_popover.as_mut() {
                    p.loading = false;
                    p.failed = !ok;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn calls_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pop = self.calls_popover.as_ref()?;
        let (loading, failed) = (pop.loading, pop.failed);
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let me = st.me().map(str::to_string);
        let list = st.call_history.clone();
        let rows: Vec<(CallRow, Option<Conversation>)> = list
            .as_ref()
            .map(|l| {
                l.calls
                    .iter()
                    .filter_map(|n| {
                        let conv = st.conversations.iter().find(|c| Some(&c.id) == n.conversation_id.as_ref()).cloned();
                        call_row(n, conv.as_ref(), me.as_deref()).map(|r| (r, conv))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let more = list.as_ref().is_none_or(|l| l.more);
        // The next page as the list's end comes into view: here, once its rows are drawn, while more may follow.
        if !loading && !failed && list.is_some() && more && !rows.is_empty() {
            cx.defer_in(window, |this, _, cx| this.load_calls(cx));
        }
        let placeholder = |mood: crate::auth_form::Mood, title: String, line: String, retry: bool, cx: &mut Context<Self>| {
            div()
                .flex()
                .flex_col()
                .items_center()
                .px(px(24.))
                .py(px(40.))
                .child(crate::auth::mascot::mascot(mood, 0., th.mode, px(88.)))
                .child(div().mt(px(12.)).font_family(faces::SERIF).text_size(px(17.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(title))
                .child(div().mt(px(4.)).max_w(px(288.)).text_size(px(13.)).text_color(th.c.ink2).text_center().child(line))
                .when(retry, |d| d.child(ui::button("calls-retry", t("call_history_try_again"), ui::Variant::Secondary, ui::Size::Sm, false, cx).mt(px(16.)).on_click(cx.listener(|this, _, _, cx| this.load_calls(cx)))))
                .into_any_element()
        };
        let body: AnyElement = if failed && rows.is_empty() {
            placeholder(crate::auth_form::Mood::Shy, t("call_history_load_failed"), t("call_history_load_failed_line"), true, cx)
        } else if list.is_none() || (rows.is_empty() && more) {
            let mut col = div().flex().flex_col();
            for i in 0..4usize {
                col = col.child(
                    div()
                        .id(("calls-skeleton", i))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .py(px(6.))
                        .pr(px(6.))
                        .pl(px(8.))
                        .child(div().size(px(32.)).flex_none().rounded_full().bg(th.c.secondary_fill))
                        .child(div().flex_1().flex().flex_col().gap(px(6.)).child(div().h(px(12.)).w(px(112.)).rounded(px(4.)).bg(th.c.secondary_fill)).child(div().h(px(10.)).w(px(192.)).rounded(px(4.)).bg(th.c.secondary_fill))),
                );
            }
            col.into_any_element()
        } else if rows.is_empty() {
            placeholder(crate::auth_form::Mood::Peek, t("call_history_empty"), t("call_history_empty_line"), false, cx)
        } else {
            let mut col = div().flex().flex_col();
            for (row, conv) in rows {
                let ink = if row.missed { th.c.danger } else { th.c.ink };
                let line_ink = if row.missed { th.c.danger } else { th.c.ink2 };
                let action = conv.as_ref().and_then(|_| call_back_action(&row.conversation_id, &st.conversations_with_calls, &st.own_calls_ringing, st.active_call.as_ref()));
                let hover = th.c.hover;
                let face: AnyElement = if row.group {
                    crate::shell::sidebar::group_mark(32., &th)
                } else {
                    avatar(gpui::SharedString::from(format!("call-av-{}", row.id)), row.avatar.clone(), &row.title, 32.)
                };
                let (cid, nid) = (row.conversation_id.clone(), row.id.clone());
                let tip = if action == Some(CallBack::Join) { t("call_history_join_tip") } else { t("call_history_call_tip") };
                // Its menu (#445): Open the chat, as its click, its call button's Call or Join, and Copy message link, of
                // the call's notice. The row's on a right-click, and its buttons' on the menu key too, as the source's list
                // opens the menu of the row the event came from (pickRow).
                let menu = |cx: &mut Context<Self>| {
                    let (cid, nid) = (row.conversation_id.clone(), row.id.clone());
                    crate::chat::context_menus::on_right_click(cx.entity().downgrade(), move |_, _, cx| {
                        use crate::chat::context_menus::{Item, message_in, message_link_url};
                        let st = store(cx).read(cx).state.clone();
                        let known = st.conversations.iter().any(|c| c.id == cid);
                        let action = known.then(|| call_back_action(&cid, &st.conversations_with_calls, &st.own_calls_ringing, st.active_call.as_ref())).flatten();
                        let open = cid.clone();
                        let mut items = vec![Item::new("message-circle", t("call_card_open_chat"), move |this, _, cx| {
                            this.calls_popover = None;
                            this.open_conversation(&open, crate::shell::pane::OpenHow::Here, cx);
                        })];
                        if let Some(action) = action {
                            let back = cid.clone();
                            items.push(Item::new("phone", t(if action == CallBack::Join { "call_history_join_tip" } else { "call_history_call_tip" }), move |this, _, cx| this.call_back(&back, cx)));
                        }
                        items.push(Item::copy("link", t("chat_copy_link"), message_link_url(&message_in("", &cid, &nid))));
                        vec![items]
                    })
                };
                col = col.child(
                    div()
                        .id(gpui::SharedString::from(format!("call-{}", row.id)))
                        .on_mouse_down(gpui::MouseButton::Right, menu(cx))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .py(px(6.))
                        .pr(px(6.))
                        .pl(px(8.))
                        .rounded(px(12.))
                        .hover(move |s| s.bg(hover))
                        .child(
                            div()
                                .id(gpui::SharedString::from(format!("call-open-{}", row.id)))
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    // Its conversation, at the notice once conversations show their messages (phase 8).
                                    this.calls_popover = None;
                                    let _ = &nid;
                                    this.open_conversation(&cid, crate::shell::pane::OpenHow::Here, cx);
                                }))
                                .child(face)
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .gap(px(1.))
                                        .child(div().truncate().text_size(px(13.5)).line_height(relative(1.25)).font_weight(FontWeight::SEMIBOLD).text_color(ink).child(row.title.clone()))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .flex()
                                                .items_center()
                                                .gap(px(4.))
                                                .text_size(px(11.5))
                                                .line_height(relative(1.25))
                                                .text_color(line_ink)
                                                .child(ui::lucide(if row.missed { "phone-missed" } else { "phone" }, 12., line_ink).flex_none())
                                                .child(div().truncate().child(row.line.clone())),
                                        ),
                                )
                                .child(
                                    div()
                                        .id(gpui::SharedString::from(format!("call-time-{}", row.id)))
                                        .flex_none()
                                        .text_size(px(11.5))
                                        .text_color(th.c.ink2)
                                        .tooltip(ui::tooltip::tip(crate::chat::pins::short_date_time(&row.at), None))
                                        .child(call_time(&row.at, (crate::common::now_ms() / 1000) as i64)),
                                )
                                // A <button> (rounded-lg).
                                .focus_stop(px(8.), None)
                                .menu(menu(cx)),
                        )
                        .child({
                            let cid = row.conversation_id.clone();
                            ui::icon_button(gpui::SharedString::from(format!("call-back-{}", row.id)), "phone", ui::Size::Md, action.is_none(), false, cx.listener(move |this, _, _, cx| this.call_back(&cid, cx)), cx)
                            .tooltip(ui::tooltip::tip(tip, None))
                            .menu(menu(cx))
                        }),
                );
            }
            if more {
                col = col.child(if failed {
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(12.))
                        .py(px(12.))
                        .child(div().text_size(px(13.)).text_color(th.c.ink2).child(t("call_history_more_failed")))
                        .child(ui::button("calls-more-retry", t("call_history_try_again"), ui::Variant::Secondary, ui::Size::Sm, false, cx).on_click(cx.listener(|this, _, _, cx| this.load_calls(cx))))
                        .into_any_element()
                } else {
                    div().py(px(12.)).text_center().text_size(px(12.)).text_color(th.c.ink2).child(t("call_history_loading_more")).into_any_element()
                });
            }
            col.into_any_element()
        };
        let vp = window.viewport_size();
        let max_h = (f32::from(vp.height) * 0.72).min(560.);
        // Beside its row under Friends (side right, align start, 8 px off), kept 10 px inside the window, on the row's left
        // where there's no room on its right.
        let at = ui::floating::Anchor::new(self.calls_trigger.get(), ui::floating::Side::Right, ui::floating::Align::Start, px(8.));
        let panel = div()
            .id("calls-popover")
            .relative()
            .w(px(360.))
            .max_h(px(max_h))
            .occlude()
            .flex()
            .flex_col()
            .rounded(px(20.))
            // FLOATING_CARD (#808), its edge a border inside its box: what's in it takes 1 px less padding (#800).
            .bg(th.c.card)
            .shadow(th.shadow.float.clone())
            .border_1()
            .border_color(th.c.line)
            // A press on its row is the row's, which closes it, and a row's menu over it takes the press first.
            .on_mouse_down_out(cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                if this.calls_trigger.get().contains(&ev.position) || this.a_menu_is_open() {
                    return;
                }
                this.calls_popover = None;
                cx.notify();
            }))
            // Esc closes it, as a Popover's does.
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.calls_popover = None;
                    cx.notify();
                }
            }))
            .child(div().flex_none().px(px(15.)).pt(px(13.)).pb(px(10.)).font_family(faces::SERIF).text_size(px(19.)).line_height(relative(1.2)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(t("call_history_title")))
            .child(div().id("calls-scroll").min_h_0().flex_1().overflow_y_scroll().px(px(7.)).pb(px(7.)).child(body));
        Some(
            // float-in and fade-in, and float-out once it's closed (#400). Its Popover keeps the focus (#267).
            gpui::deferred(ui::floating::floating(at).child(crate::motion::surface(crate::motion::Surface::Float, "calls-popover-shown", crate::ui::focus::scope(panel, crate::ui::focus::Opens::First))))
                .with_priority(1)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // callNoticeSeen, newestBesidesNotice and readAfterCallNotice: a call the user saw leaves its conversation read up to
    // its notice, unread only for a newer message; one they missed is news, unless they read past it.
    #[test]
    fn a_seen_calls_notice_leaves_its_conversation_read() {
        let call = CallNotice { participants: vec!["bob".into(), "me".into()], ..Default::default() };
        assert!(call_notice_seen(&call, "me", false));
        assert!(!call_notice_seen(&call, "carol", false));
        assert!(call_notice_seen(&call, "carol", true));
        let msg = |id: &str, nonce: Option<&str>| serde_json::from_value::<crate::chat::model::GatewayMessage>(serde_json::json!({"id": id, "nonce": nonce, "author_id": "bob"})).unwrap();
        let listed = [msg("m1", None), msg("m4", None), msg("zz", Some("zz"))];
        assert_eq!(newest_besides_notice("m4", &listed, Some("m4")).as_deref(), Some("m1"));
        assert_eq!(newest_besides_notice("m3", &listed, Some("m3")).as_deref(), Some("m4"));
        assert_eq!(newest_besides_notice("m3", &[], Some("m3")), None);
        // Seen: read up to the notice, unread only for a newer message.
        assert_eq!(read_after_call_notice(true, Some("m1"), "m3", true, Some("m2")), (false, Some("m3".into())));
        assert_eq!(read_after_call_notice(true, Some("m1"), "m3", true, Some("m4")), (true, Some("m3".into())));
        assert_eq!(read_after_call_notice(false, Some("m5"), "m3", true, Some("m4")), (false, Some("m5".into())));
        assert_eq!(read_after_call_notice(false, None, "m3", true, None), (false, Some("m3".into())));
        // Missed: news, unless read past it.
        assert_eq!(read_after_call_notice(false, Some("m1"), "m3", false, None), (true, Some("m1".into())));
        assert_eq!(read_after_call_notice(false, Some("m5"), "m3", false, None), (false, Some("m5".into())));
        assert_eq!(read_after_call_notice(false, None, "m3", false, None), (true, None));
    }

    fn notice(id: &str, conv: &str, caller: &str, participants: &[&str]) -> Notice {
        Notice {
            id: id.into(),
            kind: MESSAGE_TYPE_CALL,
            conversation_id: Some(conv.into()),
            author_id: caller.into(),
            user: Some(serde_json::json!({ "username": caller })),
            member_alias: None,
            call: Some(CallNotice { participants: participants.iter().map(|s| s.to_string()).collect(), started_at: "2026-11-29T10:00:00Z".into(), ended_at: "2026-11-29T10:05:30Z".into() }),
        }
    }

    #[test]
    fn a_call_back_joins_the_call_going_on_or_calls_but_never_during_a_call() {
        use crate::store::calls::{ActiveCall, CallState};
        let none = HashSet::new();
        let going: HashSet<String> = ["c".to_string()].into_iter().collect();
        assert_eq!(call_back_action("c", &none, &none, None), Some(CallBack::Call));
        assert_eq!(call_back_action("c", &going, &none, None), Some(CallBack::Join));
        // In a call, placing one or rung: nothing.
        let call = ActiveCall { conversation_id: "d".into(), initiator_id: "me".into(), initiator_name: "Me".into(), initiator_avatar: None, state: CallState::Connected, member_ids: vec![], video: false };
        assert_eq!(call_back_action("c", &going, &none, Some(&call)), None);
        // The user's own call there still ringing from another device has nothing to join yet.
        assert_eq!(call_back_action("c", &going, &going, None), None);
    }

    #[test]
    fn a_notice_says_what_the_reader_saw() {
        let n = notice("b", "c", "ana", &["ana", "me"]);
        assert_eq!(call_notice_line(&n, Some("me"), None), Some(("ana started a call that lasted 5 minutes.".into(), false)));
        let missed = notice("b", "c", "ana", &["ana", "bo"]);
        assert_eq!(call_notice_line(&missed, Some("me"), None).unwrap().1, true);
        let unanswered = notice("b", "c", "me", &["me"]);
        assert_eq!(call_notice_line(&unanswered, Some("me"), None).unwrap().0, "You started a call. No one answered.");
        // Before the reader joined: no red phone.
        assert_eq!(call_notice_line(&missed, Some("me"), Some("c-later")).unwrap().1, false);
    }

    // #370: a call's notice says its sentence with the caller's name in its <b>, which the list draws in the first ink at
    // 500 (noticeName); the call history's line keeps its words alone.
    #[test]
    fn a_notices_sentence_keeps_the_callers_name_apart() {
        let n = notice("b", "c", "ana", &["ana", "me"]);
        let (line, missed) = call_notice(&n, Some("me"), None).unwrap();
        assert_eq!(rich(&line), vec![Piece::Tag("b".into(), "ana".into()), Piece::Plain(" started a call that lasted 5 minutes.".into())]);
        assert!(!missed);
        let (line, missed) = call_notice(&notice("b", "c", "ana", &["ana", "bo"]), Some("me"), None).unwrap();
        assert_eq!(rich(&line)[1], Piece::Tag("b".into(), "ana".into()));
        assert!(missed);
        assert_eq!(call_notice_line(&n, Some("me"), None).unwrap().0, "ana started a call that lasted 5 minutes.");
        // Its row: the notices' box (its ring and lit tint with it), the name apart, and only the phone red when missed.
        let view = include_str!("view.rs").replace("\r\n", "\n");
        let row = &view[view.find("fn call_notice_row(").unwrap()..view.find("/// What keyboard navigation draws").unwrap()];
        assert!(row.contains("crate::chat::calls::call_notice(n, me, joined.as_deref())"));
        assert!(row.contains("notice_shell(row, th)"));
        assert!(row.contains("ui::lucide(if missed { \"phone-missed\" } else { \"phone\" }, 14., if missed { th.c.danger } else { th.c.ink2 })"));
        assert!(row.contains("crate::settings::recipes::rich_text(&line, FontWeight::MEDIUM, Some(th.c.ink))"));
        assert_eq!(row.matches("th.c.danger").count(), 1, "the phone alone");
        assert!(view.contains("return col.child(notice_row(call_notice_row(row, room, th, cx), row, room, space_id, entity, th, cx)).into_any_element();"));
    }

    #[test]
    fn pages_keep_their_order_and_stop_when_the_api_ignores_the_cursor() {
        let mut l = LoadedCalls::empty();
        let page: Vec<Notice> = (0..50).rev().map(|i| notice(&format!("{i:03}"), "c", "ana", &["ana"])).collect();
        l.with_page(&page, 50, &Gone::default());
        assert_eq!(l.before.as_deref(), Some("000"));
        assert!(l.more);
        l.with_page(&page, 50, &Gone::default());
        assert!(!l.more);
        l.with_call(notice("100", "c", "ana", &["ana"]));
        assert_eq!(l.calls[0].id, "100");
    }

    #[test]
    fn what_went_meanwhile_stays_out() {
        let mut l = LoadedCalls::empty();
        let gone = Gone { ids: ["b".to_string()].into(), conversations: ["x".to_string()].into() };
        l.with_page(&[notice("b", "c", "a", &["a"]), notice("a", "x", "a", &["a"])], 50, &gone);
        assert!(l.calls.is_empty());
    }

    #[test]
    fn weekdays() {
        assert_eq!(weekday(2026, 11, 29), 0);
        assert_eq!(weekday(2026, 11, 30), 1);
    }
}
