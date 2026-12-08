//! MessageCards' first half (InviteEmbed, BotInviteEmbed, MessageLinkEmbed): under a message's text, the cards of its
//! Duvet links, whose previews the API leaves out for them: a Space's invites, then bots', then messages', each kind a
//! column of its own, before the message's link previews. A card is asked for the first time it's drawn, its skeleton
//! showing meanwhile, and kept for the gateway session (READY forgets them all); one that fails draws nothing, as the
//! source's. Each has its menu (#445): an invite's Join and Copy invite link, a bot's Add to Space and Copy invite link,
//! a message's Jump to message and Copy message link.
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

use gpui::{AnyElement, App, AppContext, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px, relative};

use crate::chat::context_menus::{Item, MessageLink, message_link_url, on_right_click};
use crate::chat::duvet_links::{DuvetLink, duvet_link_url, duvet_links_in};
use crate::chat::embeds::Place;
use crate::chat::markdown::{Names, Tone, render_at};
use crate::chat::model::GatewayMessage;
use crate::i18n::{t, tv};
use crate::motion::Moving;
use crate::settings::developer::BotUser;
use crate::shell::AppView;
use crate::shell::add_space::{InviteInfo, code_segment};
use crate::store::store;
use crate::theme::{Theme, faces, mix_alpha, radius};
use crate::ui;

/// An invite card's join (InviteEmbed's joining, joined and joinError), which the view keeps under "<message>:<code>".
#[derive(Clone, Debug, Default)]
pub struct CardJoin {
    pub joining: bool,
    pub joined: bool,
    pub error: Option<String>,
}

/// What a card shows: an invite's Space, a bot, a message.
#[derive(Clone)]
enum Found {
    Invite(InviteInfo),
    Bot(BotUser),
    Message(Box<GatewayMessage>),
}

/// A card's answer: on its way, come, or none (it failed, or the user isn't a bot), which draws no card.
#[derive(Clone)]
enum Load {
    Loading,
    Ready(Found),
    Failed,
}

/// The cards' answers, by their links' URLs.
fn loads() -> MutexGuard<'static, HashMap<String, Load>> {
    static LOADS: OnceLock<Mutex<HashMap<String, Load>>> = OnceLock::new();
    LOADS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// What a link names, from the API (getInvite, getBotUser, getMessageById, getDirectMessageById). It blocks: called off
/// the UI thread.
fn fetch(link: &DuvetLink) -> anyhow::Result<Found> {
    Ok(match link {
        DuvetLink::Invite(code) => Found::Invite(crate::api::get(&format!("/api/invites/{}", code_segment(code).ok_or_else(|| anyhow::anyhow!("no invite"))?))?),
        DuvetLink::Bot(bot) => {
            let user: BotUser = crate::api::get(&format!("/api/users/{bot}"))?;
            anyhow::ensure!(user.is_bot, "not a bot");
            Found::Bot(user)
        }
        DuvetLink::Message(m) => Found::Message(Box::new(crate::api::get(&match &m.conversation {
            Some(conversation) => format!("/api/users/@me/conversations/{conversation}/messages/{}", m.message),
            None => format!("/api/rooms/{}/messages/{}", m.room, m.message),
        })?)),
    })
}

/// A link's card as it stands, asked for the first time it's drawn: the windows draw again once its answer comes.
fn load(link: &DuvetLink) -> Load {
    let key = duvet_link_url(link);
    {
        let mut all = loads();
        if let Some(load) = all.get(&key) {
            return load.clone();
        }
        all.insert(key.clone(), Load::Loading);
    }
    let link = link.clone();
    std::thread::spawn(move || {
        let load = fetch(&link).map_or(Load::Failed, Load::Ready);
        loads().insert(key, load);
        crate::chat::default_stickers::redraw();
    });
    Load::Loading
}

/// Every card forgotten, each asked for again as it's next drawn (a new gateway session).
pub fn forget() {
    loads().clear();
}

/// MessageCards' Duvet half: the cards of the links in a message's text, its invites', then its bots', then its
/// messages', each kind a column (gap 8, 8 and 4).
pub fn cards(content: &str, place: &Place, names: &Names, th: &Theme, cx: &App) -> Vec<AnyElement> {
    let mut kinds: [Vec<AnyElement>; 3] = Default::default();
    for (i, link) in duvet_links_in(content).iter().enumerate() {
        let id = format!("duvet-card-{}-{i}", place.message);
        let (kind, card) = match link {
            DuvetLink::Invite(code) => (0, invite_card(&id, code, place, th)),
            DuvetLink::Bot(bot) => (1, bot_card(&id, bot, place, th)),
            DuvetLink::Message(m) => (2, message_card(&id, m, place, names, th, cx)),
        };
        kinds[kind].extend(card);
    }
    kinds.into_iter().zip([8., 8., 4.]).filter(|(cards, _)| !cards.is_empty()).map(|(cards, gap)| div().flex().flex_col().gap(px(gap)).children(cards).into_any_element()).collect()
}

/// MESSAGE_INVITE_CARD: an invite's or a bot's card, 320 px at most.
fn invite_frame(th: &Theme) -> Div {
    div().mt(px(8.)).max_w(px(320.)).p(px(16.)).border_1().border_color(th.c.line).rounded(radius::CARD).bg(th.c.card).shadow(th.shadow.raised.clone())
}

/// A skeleton's bar (`bg-duvet-ink/10`), `w` wide or the card's width.
fn bar(w: Option<f32>, h: f32, corners: f32, th: &Theme) -> Div {
    let d = div().h(px(h)).rounded(px(corners)).bg(mix_alpha(th.c.ink, 0.1));
    match w {
        Some(w) => d.w(px(w)).flex_none(),
        None => d.w_full(),
    }
}

/// An invite's or a bot's card while it loads: its title's bar, its picture's and its name's, then its button's, all
/// pulsing (animate-pulse).
fn invite_skeleton(id: &str, title: f32, picture: Div, lines: Vec<Div>, th: &Theme) -> AnyElement {
    let bars = div()
        .flex()
        .flex_col()
        .child(bar(Some(title), 12., 4., th).mb(px(12.)))
        .child(div().mb(px(16.)).flex().items_center().gap(px(12.)).child(picture).child(div().flex().flex_col().gap(px(6.)).children(lines)))
        .child(bar(None, 36., 6., th))
        // half its opacity and back, every 2 s.
        .moving(SharedString::from(format!("{id}-pulse")), gpui::Animation::new(std::time::Duration::from_secs(2)).repeat(), |d, delta| d.opacity((delta * std::f32::consts::TAU).cos() * 0.25 + 0.75));
    invite_frame(th).child(bars).into_any_element()
}

/// The card's title (`text-[13px] font-bold`, in the second ink).
fn card_title(words: String, th: &Theme) -> Div {
    div().mb(px(12.)).text_size(px(13.)).font_weight(FontWeight::BOLD).text_color(th.c.ink2).child(words)
}

/// An invite's and a bot's button, the card's width (`rounded-xl py-2 text-sm font-bold`).
fn card_button(id: String, words: String, fill: gpui::Hsla, ink: gpui::Hsla, th: &Theme) -> gpui::Stateful<Div> {
    div().id(SharedString::from(id)).w_full().flex().items_center().justify_center().py(px(8.)).rounded(px(12.)).bg(fill).text_color(ink).text_size(px(14.)).line_height(px(20.)).font_weight(FontWeight::BOLD).shadow(th.shadow.raised.clone()).child(words)
}

/// InviteEmbed: the invite's Space, its initial, name, description and members, then Join Space, which joins it; once
/// in, the card says so. A right-click joins while it offers to, and copies the invite's link.
fn invite_card(id: &str, code: &str, place: &Place, th: &Theme) -> Option<AnyElement> {
    let invite = match load(&DuvetLink::Invite(code.to_string())) {
        Load::Loading => {
            let picture = bar(Some(48.), 48., 12., th);
            return Some(invite_skeleton(id, 176., picture, vec![bar(Some(112.), 16., 4., th), bar(Some(80.), 12., 4., th)], th));
        }
        Load::Ready(Found::Invite(invite)) => invite,
        _ => return None,
    };
    let key = format!("{}:{code}", place.message);
    let join = place.seen.joins.get(&key).cloned().unwrap_or_default();
    let count = tv("media_invite_members", &[("count", invite.member_count.into())]);
    let mut card = invite_frame(th)
        .id(SharedString::from(id.to_string()))
        .child(card_title(t("media_invite_title"), th))
        .child(
            div()
                .mb(px(16.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(div().size(px(48.)).flex_none().flex().items_center().justify_center().rounded(px(12.)).bg(th.c.chosen).text_color(th.c.chosen_ink).shadow(th.shadow.raised.clone()).text_size(px(18.)).line_height(px(28.)).font_weight(FontWeight::BOLD).child(crate::shell::invite_modals::initial(&invite.space_name)))
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().truncate().text_size(px(14.)).line_height(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(invite.space_name.clone()))
                        .when(!invite.description.is_empty(), |d| d.child(div().line_clamp(2).text_ellipsis().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(invite.description.clone())))
                        .child(div().mt(px(2.)).flex().items_center().gap(px(6.)).child(div().size(px(8.)).flex_none().rounded_full().bg(th.c.alive)).child(div().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(count))),
                ),
        )
        .when_some(join.error.clone(), |d, error| d.child(div().mb(px(8.)).text_size(px(12.)).line_height(px(16.)).text_color(th.c.danger).child(error)));
    card = if join.joined {
        card.child(div().w_full().py(px(8.)).rounded(px(12.)).bg(th.c.chosen).text_color(th.c.chosen_ink).text_center().text_size(px(14.)).line_height(px(20.)).font_weight(FontWeight::BOLD).child(t("media_invite_joined")))
    } else {
        let words = if join.joining { t("media_invite_joining") } else { t("media_invite_join") };
        let button = card_button(format!("{id}-join"), words, th.c.accent, th.c.on_accent, th);
        card.child(if join.joining {
            button.opacity(0.5)
        } else {
            let (entity, key, code) = (place.entity.clone(), key.clone(), code.to_string());
            button.cursor_pointer().hover(|s| s.opacity(0.9)).on_click(move |_, _, cx| {
                let _ = entity.update(cx, |this, cx| this.join_card_invite(&key, &code, cx));
            })
        })
    };
    let code = code.to_string();
    let menu = on_right_click(place.entity.clone(), move |this, _, _| {
        let join = this.card_joins.get(&key).cloned().unwrap_or_default();
        let (key, link) = (key.clone(), code.clone());
        let mut items = vec![];
        if !join.joined && !join.joining {
            items.push(Item::new("log-in", t("media_invite_join"), move |this, _, cx| this.join_card_invite(&key, &link, cx)));
        }
        items.push(Item::copy("link", t("shell_menu_copy_invite_link"), duvet_link_url(&DuvetLink::Invite(code.clone()))));
        vec![items]
    });
    Some(card.on_mouse_down(gpui::MouseButton::Right, menu).into_any_element())
}

/// BotInviteEmbed: the bot, its avatar and name with its BOT badge, then Add to Space, which opens Add a bot to a Space.
/// A right-click does the same, and copies the bot invite's link.
fn bot_card(id: &str, bot: &str, place: &Place, th: &Theme) -> Option<AnyElement> {
    let user = match load(&DuvetLink::Bot(bot.to_string())) {
        Load::Loading => {
            let picture = bar(Some(48.), 48., 24., th);
            return Some(invite_skeleton(id, 144., picture, vec![bar(Some(96.), 16., 4., th)], th));
        }
        Load::Ready(Found::Bot(user)) => user,
        _ => return None,
    };
    let entity = place.entity.clone();
    let open = bot.to_string();
    let add = card_button(format!("{id}-add"), t("media_bot_invite_add"), th.c.accent, th.c.on_accent, th).cursor_pointer().hover(|s| s.opacity(0.9)).on_click(move |_, _, cx| {
        let _ = entity.update(cx, |this, cx| this.open_bot_invite(&open, cx));
    });
    let bot = bot.to_string();
    let menu = on_right_click(place.entity.clone(), move |_, _, _| {
        let add = bot.clone();
        vec![vec![
            Item::new("plus", t("media_bot_invite_add"), move |this, _, cx| this.open_bot_invite(&add, cx)),
            Item::copy("link", t("shell_menu_copy_invite_link"), duvet_link_url(&DuvetLink::Bot(bot.clone()))),
        ]]
    });
    Some(
        invite_frame(th)
            .id(SharedString::from(id.to_string()))
            .child(card_title(t("media_bot_invite_title"), th))
            .child(
                div()
                    .mb(px(16.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(div().flex_none().child(ui::avatar::avatar(SharedString::from(format!("{id}-avatar")), crate::common::avatar_url(user.avatar.as_deref()), &user.username, 48.)))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().truncate().text_size(px(14.)).line_height(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(user.username.clone()))
                            .child(div().flex_none().px(px(4.)).py(px(2.)).rounded(px(4.)).bg(th.c.accent).text_color(th.c.on_accent).text_size(px(10.)).line_height(relative(1.5)).font_weight(FontWeight::BOLD).child(t("media_bot_badge"))),
                    ),
            )
            .child(add)
            .on_mouse_down(gpui::MouseButton::Right, menu)
            .into_any_element(),
    )
}

/// formatDate's two-digit hour and minute: the clock's time, its hour on two digits ("09:14 AM").
fn two_digit_clock(iso: &str) -> String {
    let clock = crate::chat::groups::clock_time(iso);
    if clock.find(':') == Some(1) { format!("0{clock}") } else { clock }
}

/// MessageLinkEmbed: the message under where it is (its Space and room, or its conversation), its author, time and
/// text, three lines at most; a click jumps to it. A right-click jumps too, and copies its link.
fn message_card(id: &str, link: &MessageLink, place: &Place, names: &Names, th: &Theme, cx: &App) -> Option<AnyElement> {
    let frame = || div().w(px(380.)).max_w_full().rounded(radius::CARD).bg(th.c.card).shadow(th.shadow.raised.clone());
    let mut m = match load(&DuvetLink::Message(link.clone())) {
        Load::Loading => {
            return Some(
                frame()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(14.))
                    .py(px(12.))
                    .child(ui::spinner(SharedString::from(format!("{id}-loading")), 12., th.c.line, th.c.ink2))
                    .child(div().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(t("media_link_loading")))
                    .into_any_element(),
            );
        }
        Load::Ready(Found::Message(m)) => *m,
        _ => return None,
    };
    let st = &store(cx).read(cx).state;
    let small = |words: String| div().flex_none().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(words);
    let named = |words: String, widest: Option<f32>| div().truncate().when_some(widest, |d, w| d.max_w(px(w))).text_size(px(12.)).line_height(px(16.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(words);
    let mut head = div().min_w_0().flex().items_center().gap(px(6.)).px(px(14.)).pt(px(10.)).pb(px(8.)).border_b_1().border_color(th.c.line);
    let space = match &link.conversation {
        Some(conversation) => {
            // A conversation's text is this device's, read as the card draws, from its author as its members name them.
            let conv = st.conversations.iter().find(|c| &c.id == conversation);
            if let Some(c) = conv {
                let mut list = vec![m];
                crate::chat::conversation::with_held_text(c, &mut list, st.me());
                m = list.pop()?;
            }
            head = head.child(ui::lucide("message-square", 12., th.c.ink2)).child(named(conv.and_then(|c| c.name.clone()).unwrap_or_else(|| t("media_link_direct_message")), None));
            None
        }
        None => {
            let space = st.space(&link.space);
            if let Some(s) = space {
                head = head
                    .child(div().size(px(16.)).flex_none().flex().items_center().justify_center().rounded(px(4.)).bg(mix_alpha(th.c.ink, 0.15)).text_color(th.c.ink).text_size(px(9.)).line_height(px(9.)).font_weight(FontWeight::BOLD).child(crate::shell::invite_modals::initial(&s.name)))
                    .child(named(s.name.clone(), Some(100.)))
                    .child(small(">".into()));
            }
            head = match space.and_then(|s| s.rooms.iter().find(|r| r.id == link.room)) {
                Some(room) => head.child(small("#".into())).child(named(room.name.clone(), Some(90.))),
                None => head.child(small(t("media_link_unknown_room")).italic()),
            };
            space
        }
    };
    let (author, avatar, _) = crate::chat::view::author_of(&m, space);
    // Its text reads its rooms by their names, as the reader can view them, and nothing else of the chat's.
    let text_names = Names { rooms: names.rooms.clone(), ..Default::default() };
    let body = div()
        .flex()
        .items_start()
        .gap(px(10.))
        .px(px(14.))
        .py(px(10.))
        .child(div().mt(px(2.)).flex_none().child(ui::avatar::avatar(SharedString::from(format!("{id}-avatar")), avatar, &author, 28.)))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .child(div().mb(px(2.)).flex().items_baseline().gap(px(6.)).child(div().truncate().text_size(px(14.)).line_height(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(author.clone())).child(div().flex_none().text_size(px(10.)).text_color(th.c.ink2).child(two_digit_clock(&m.created_at))))
                // line-clamp-3: three of its 20 px lines.
                .child(div().max_h(px(60.)).overflow_hidden().font_family(faces::CONTENT).text_size(px(14.)).line_height(px(20.)).text_color(th.c.ink).child(render_at(&m.text(), &text_names, 14., th.c.ink, Tone::Bare, th))),
        );
    let (jump, entity) = (link.clone(), place.entity.clone());
    let lifted = th.shadow.lifted.clone();
    let link = link.clone();
    let menu = on_right_click(place.entity.clone(), move |_, _, _| {
        let jump = link.clone();
        vec![vec![
            Item::new("message-square-share", t("chat_jump_to_message"), move |this, _, cx| this.jump_to_link(&jump, cx)),
            Item::copy("link", t("chat_copy_link"), message_link_url(&link)),
        ]]
    });
    Some(
        frame()
            .id(SharedString::from(id.to_string()))
            .flex()
            .flex_col()
            .overflow_hidden()
            .cursor_pointer()
            .hover(move |s| s.shadow(lifted))
            .on_click(move |_, _, cx| {
                let _ = entity.update(cx, |this, cx| this.jump_to_link(&jump, cx));
            })
            .on_mouse_down(gpui::MouseButton::Right, menu)
            .child(head)
            .child(body)
            .into_any_element(),
    )
}

impl AppView {
    /// InviteEmbed's handleJoin: joins the invite's Space, which comes with the gateway's SPACE_CREATE; the card then
    /// says the user is in, or why not.
    pub(crate) fn join_card_invite(&mut self, key: &str, code: &str, cx: &mut Context<Self>) {
        let join = self.card_joins.entry(key.to_string()).or_default();
        if join.joining || join.joined {
            return;
        }
        join.joining = true;
        join.error = None;
        cx.notify();
        let (key, code) = (key.to_string(), code.to_string());
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::request("POST", &format!("/api/invites/{}/join", code_segment(&code).ok_or_else(|| anyhow::anyhow!("no invite"))?), None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                let join = this.card_joins.entry(key).or_default();
                join.joining = false;
                match res {
                    Ok(_) => join.joined = true,
                    Err(e) => join.error = Some(crate::api::api_error(&e, &t("media_invite_join_failed"))),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // formatDate(…, { hour: "2-digit", minute: "2-digit" }): a message card's time has its hour on two digits.
    #[test]
    fn a_message_cards_time_has_two_digits_for_its_hour() {
        let clock = two_digit_clock("2026-12-04T10:05:00Z");
        assert!(clock.find(':') == Some(2), "{clock}");
    }

    // MessageCards: a message's cards come as its links do, a column a kind, invites first, then bots, then messages,
    // and as the chat and the previews draw them, before the link previews; the inline chips' and buttons' clicks and
    // menus open what the link names (openDuvetLink).
    #[test]
    fn the_cards_come_before_the_link_previews_where_messages_are_drawn() {
        let src = |s: &str| s.replace("\r\n", "\n");
        let view = src(include_str!("view.rs"));
        let content = &view[view.find("fn message_content(").unwrap()..view.find("/// A reply's quote, or a command's line").unwrap()];
        let cards = content.find("body.extend(crate::chat::duvet_cards::cards(&content, &place, names, th, cx));").unwrap();
        assert!(cards < content.find("for (i, e) in m.embeds.iter().flatten().enumerate() {").unwrap());
        assert!(content.find("if let Some(by) = &m.shared_by {").unwrap() < cards);
        let pins = src(include_str!("pins.rs"));
        let cards = pins.find("body = body.children(crate::chat::duvet_cards::cards(&text, &place, names, th, cx));").unwrap();
        assert!(cards < pins.find("for (i, e) in m.embeds.iter().flatten().enumerate() {").unwrap());
        // MessageText draws Duvet's links in the chat and the previews (the pins, a thread, the search's results); a
        // bio and a notice draw them as links.
        assert!(view.contains("inert_mentions: false,\n            duvet: true,\n        });"));
        for file in [src(include_str!("pins.rs")), src(include_str!("thread.rs")), src(include_str!("search.rs"))] {
            assert!(file.contains("duvet: true,"));
        }
        assert!(src(include_str!("profile.rs")).contains("inert_mentions: true,\n                duvet: false,"));
        assert!(src(include_str!("../shell/notices.rs")).contains("inert_mentions: false,\n        duvet: false,"));
        assert!(view.contains("crate::chat::markdown::Target::Duvet(link) => {\n            let _ = view.update(cx, |this, cx| this.open_duvet_link(link, cx));"));
        let menus = src(include_str!("context_menus.rs"));
        assert!(menus.contains("Item::new(\"external-link\", crate::i18n::t(\"shell_menu_open\"), move |this, _, cx| this.open_duvet_link(&open, cx)),"));
        assert!(menus.contains("DuvetLink::Bot(bot) => self.open_bot_invite(bot, cx),\n            DuvetLink::Invite(code) => self.open_space_invite(code, cx),"));
        // The cards' answers go with the session, and the sheets are drawn and count as dialogs.
        assert!(src(include_str!("../store/mod.rs")).contains("crate::chat::duvet_cards::forget();"));
        let shell = src(include_str!("../shell/mod.rs"));
        assert!(shell.contains(".children(self.space_invite_view(window, cx))\n            .children(self.bot_invite_view(window, cx))"));
        assert!(shell.contains("|| self.space_invite.is_some()\n            || self.bot_invite.is_some()"));
    }
}
