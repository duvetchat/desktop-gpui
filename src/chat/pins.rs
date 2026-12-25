//! PinnedMessages (the pane bar's pin button and its list, the last pinned first, each with Jump and, for whoever
//! can pin, ×) and MessagePreview, the card a pin, a search result and a thread's message share: the message
//! smaller, its text clamped to six lines with Show more, its media in 320 × 240.
use gpui::{
    AnyElement, App, AppContext, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, Point, SharedString,
    StatefulInteractiveElement, Styled, WeakEntity, Window, div, prelude::FluentBuilder, px, relative,
};

use crate::chat::embeds::Place;
use crate::chat::markdown::{Names, Tone};
use crate::chat::model::{GatewayMessage, flags, kind};
use crate::i18n::t;
use crate::model::Space;
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{Theme, faces, radius, theme};
use crate::ui::{self, LitHover, avatar::avatar, focus::FocusStop};

pub struct PinsPanel {
    pub room: String,
    pub at: Point<Pixels>,
    pub loading: bool,
    pub failure: Option<String>,
    pub list: Vec<GatewayMessage>,
}

/// Each chat's pins button, by the chat's ID, where it was last drawn (pins_button_place).
pub(crate) type PinsButtons = std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, gpui::Bounds<Pixels>>>>;

/// What a chat's pins button draws to note where it is: the list opens under it, whoever asks.
pub(crate) fn pins_button_place(buttons: &PinsButtons, chat: &str) -> gpui::Canvas<()> {
    let (buttons, chat) = (buttons.clone(), chat.to_string());
    gpui::canvas(move |at, _, _| {
        buttons.borrow_mut().insert(chat, at);
    }, |_, _, _, _| {})
    .absolute()
    .size_full()
}

/// Where the pins list opens, its top right corner: under the chat's pins button as last drawn, whoever asks, as the
/// bar's PinnedMessages takes the source's pinsPanelRequest (a pin notice's link and its menu's Pinned messages, #438);
/// at `press` for a chat whose button isn't drawn.
fn pins_anchor(buttons: &std::collections::HashMap<String, gpui::Bounds<Pixels>>, chat: &str, press: Point<Pixels>) -> Point<Pixels> {
    buttons.get(chat).map(|b| gpui::point(b.right(), b.bottom())).unwrap_or(press)
}

/// formatShortDateTime: the date in the locale's short form, then the time.
pub fn short_date_time(iso: &str) -> String {
    match crate::i18n::parse_rfc3339(iso) {
        Some(secs) => {
            let d = crate::i18n::local_date(secs);
            let (y, m, day) = d;
            let date = if crate::i18n::locale().starts_with("en") { format!("{m}/{day}/{:02}", y % 100) } else { crate::i18n::format_date_numeric(&crate::i18n::locale(), d) };
            format!("{date}, {}", crate::chat::groups::clock_time(iso))
        }
        None => String::new(),
    }
}

/// Whether a text likely passes six lines at the preview's width (about 52 characters a line): the clamp's Show more.
pub fn clamps(text: &str) -> bool {
    text.split('\n').map(|l| l.chars().count().div_ceil(52).max(1)).sum::<usize>() > 6
}

/// MessageText's note in a preview (`media_edited_marker`): that the message was edited.
fn edited_marker() -> String {
    crate::i18n::tv("media_edited_marker", &[("edited", t("chat_message_edited").into())])
}

/// MessagePreview: avatar, name, tag and date, then what the message holds, smaller.
#[allow(clippy::too_many_arguments)]
pub fn preview(m: &GatewayMessage, space: Option<&Space>, room: &str, names: &Names, expanded: bool, seen: &crate::chat::embeds::Seen, entity: &WeakEntity<AppView>, th: &Theme, cx: &App) -> AnyElement {
    let (author, av, is_bot) = crate::chat::view::author_of(m, space);
    // The chat's members, a Space's or a conversation's: the name's colour, and the custom status whose emoji goes after
    // it, the member's, else the one their message brought, as the chat's list shows it (author_status, #845).
    let st = &store(cx).read(cx).state;
    let members = match space {
        Some(s) => crate::chat::members::space_members(s, st),
        None => st.conversations.iter().find(|c| c.id == room).map(|c| crate::chat::members::conversation_members(c, st)).unwrap_or_default(),
    };
    let color = members.iter().find(|x| Some(&x.user_id) == m.author_id.as_ref()).and_then(crate::chat::members::name_color);
    let (status_text, status_emoji) = crate::chat::view::author_status(m, &members);
    let link = crate::chat::context_menus::message_in(space.map(|s| s.id.as_str()).unwrap_or(""), room, &m.id);
    let place = Place { room: None, message: &m.id, link: Some(link), compact: true, entity, seen };
    let mut body = div().flex().flex_col().flex_1().min_w_0();
    body = body.child(
        div()
            .flex()
            .items_baseline()
            .gap(px(6.))
            .child(div().truncate().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(color.unwrap_or(th.c.ink)).child(author.clone()))
            .when(is_bot, |d| d.child(div().flex_none().px(px(4.)).py(px(3.)).rounded(px(4.)).bg(th.c.accent).text_size(px(9.)).line_height(px(9.)).font_weight(FontWeight::BOLD).text_color(th.c.on_accent).child(if m.webhook_id.is_some() { t("people_tag_webhook") } else { t("people_tag_bot") })))
            // Their custom status's emoji (#845), centred on the line as in the source (self-center).
            .children(crate::chat::markdown::status_emoji_after_name(SharedString::from(format!("pv-se-{}", m.id)), status_text.as_deref(), status_emoji.as_deref(), &names.emojis, 14.).map(|mut e| {
                e.style().align_self = Some(gpui::AlignItems::Center);
                e
            }))
            .child(div().flex_none().text_size(px(11.)).text_color(th.c.ink2).child(short_date_time(&m.created_at))),
    );
    let text = m.content.clone().unwrap_or_default();
    let f = m.flags.unwrap_or(0);
    if m.kind == kind::VOICE || m.only_sticker() {
        body = body.children(crate::chat::attachments::attachments(m, &place, th, cx));
    } else if f & flags::IS_COMPONENTS_V2 != 0 {
        body = body.child(crate::chat::embeds::components(m.components.as_deref().unwrap_or(&[]), &place, th, cx));
    } else {
        if !text.is_empty() && !m.preview_replaces_text() {
            let long = clamps(&text);
            body = body.child(
                div()
                    .font_family(faces::CONTENT)
                    .text_size(px(14.))
                    .line_height(relative(1.43))
                    .text_color(th.c.ink)
                    .when(long && !expanded, |d| d.max_h(px(14. * 1.43 * 6.)).overflow_hidden())
                    // A preview's note says it was edited, not when.
                    .child(crate::chat::markdown::render_noted(&text, names, 14., th.c.ink, Tone::Page, th, m.edited().then(edited_marker), cx)),
            );
            if long {
                let (e, id, ink) = (entity.clone(), m.id.clone(), th.c.ink);
                // A <button>, as wide as its words (self-start): the row round it leaves it its own width, and its ring
                // round them.
                body = body.child(div().flex().child(
                    div()
                        .id(SharedString::from(format!("more-{}", m.id)))
                        .mt(px(2.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.c.ink2)
                        .cursor_pointer()
                        .lit_hover(move |s| s.text_color(ink).underline())
                        .on_click(move |_, _, cx| {
                            let _ = e.update(cx, |this, cx| {
                                if !this.expanded_previews.remove(&id) {
                                    this.expanded_previews.insert(id.clone());
                                }
                                cx.notify();
                            });
                        })
                        .child(t(if expanded { "chat_message_show_less" } else { "chat_message_show_more" }))
                        .focus_stop(px(0.), None),
                ));
            }
        }
        // MessageCards: the cards of the text's Duvet links, then its link previews.
        body = body.children(crate::chat::duvet_cards::cards(&text, &place, names, th, cx));
        for (i, e) in m.embeds.iter().flatten().enumerate() {
            body = body.children(crate::chat::embeds::embed_card(e, &format!("pe{i}"), &place, th, cx));
        }
        body = body.children(crate::chat::attachments::attachments(m, &place, th, cx));
        if let Some(list) = m.components.as_ref().filter(|l| !l.is_empty()) {
            body = body.child(crate::chat::embeds::components(list, &place, th, cx));
        }
    }
    if let Some(reactions) = m.reactions.as_ref().filter(|r| !r.is_empty()) {
        body = body.child(crate::chat::view::reactions_row(reactions, &m.id, room, false, entity, th, cx));
    }
    // MessageReference: a reply's quote, or a forward's label.
    let reference = match (&m.referenced_message, &m.forwarded_from) {
        (Some(r), _) => Some(crate::chat::view::reference_line(r, names, Tone::Page, th)),
        (None, Some(from)) => Some(crate::chat::view::forwarded_line(from, th, cx)),
        (None, None) => None,
    };
    div()
        .flex()
        .flex_col()
        .children(reference.map(|line| crate::chat::view::with_reference_menu(line, m, space.map(|s| s.id.as_str()).unwrap_or(""), room, entity, cx)))
        .child(div().flex().items_start().gap(px(10.)).child(div().mt(px(2.)).flex_none().child(avatar(SharedString::from(format!("pv-av-{}", m.id)), av, &author, 32.))).child(body))
        .into_any_element()
}

impl AppView {
    /// Opens a room's pins below the button, and loads them.
    pub(crate) fn open_pins(&mut self, room: &str, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.pins_panel.as_ref().is_some_and(|p| p.room == room) {
            self.pins_panel = None;
            cx.notify();
            return;
        }
        let at = pins_anchor(&self.pins_buttons.borrow(), room, at);
        self.pins_panel = Some(PinsPanel { room: room.to_string(), at, loading: true, failure: None, list: vec![] });
        self.load_pins(cx);
    }

    pub(crate) fn load_pins(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.pins_panel.as_mut() else { return };
        p.loading = true;
        p.failure = None;
        let room = p.room.clone();
        let path = format!("{}/pins", store(cx).read(cx).chat_base(&room));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let got = cx.background_spawn(async move { crate::api::request("GET", &path, None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(p) = this.pins_panel.as_mut().filter(|p| p.room == room) else { return };
                p.loading = false;
                match got.and_then(|v| Ok(serde_json::from_value::<Vec<GatewayMessage>>(v)?)) {
                    Ok(list) => p.list = list,
                    Err(e) => p.failure = Some(crate::api::api_error(&e, &t("chat_pins_load_failed"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A pin's Jump: the list closes and the chat goes to the message.
    fn jump_to_pin(&mut self, room: &str, id: &str, cx: &mut Context<Self>) {
        self.pins_panel = None;
        let (r, id) = (room.to_string(), id.to_string());
        store(cx).update(cx, |s, cx| s.jump_to(&r, &id, cx));
        cx.notify();
    }

    fn unpin(&mut self, room: &str, id: &str, cx: &mut Context<Self>) {
        let path = format!("{}/pins/{id}", store(cx).read(cx).chat_base(room));
        if let Some(p) = self.pins_panel.as_mut() {
            p.list.retain(|m| m.id != id);
        }
        cx.notify();
        cx.background_spawn(async move {
            if let Err(e) = crate::api::request("DELETE", &path, None, crate::api::ANSWER_MS) {
                log::warn!("{}", crate::api::api_error(&e, &t("chat_unpin_failed")));
            }
        })
        .detach();
    }

    /// The pins list, under its button (side bottom, align end, 8 px off), the room's chat behind it.
    pub(crate) fn pins_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.pins_panel.as_ref()?;
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let room = p.room.clone();
        let space = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == room)).cloned();
        // A conversation's pins: every member may unpin, and its pins draw as the list does, their text this device's
        // core's (a pin the conversation doesn't draw isn't listed, #575).
        let conversation = st.conversations.iter().find(|c| c.id == room).cloned();
        let can_pin = conversation.is_some() || space.as_ref().and_then(|s| s.rooms.iter().find(|r| r.id == room).map(|r| crate::permissions::has_permission(s, r, crate::permissions::flag::PIN_MESSAGES))).unwrap_or(false);
        let shown_list: Vec<GatewayMessage> = match &conversation {
            Some(c) => {
                let mut list = p.list.clone();
                crate::chat::conversation::with_held_text(c, &mut list, st.me());
                list
            }
            None => p.list.clone(),
        };
        let place = if conversation.is_some() { "chat" } else { "room" };
        let names = Names {
            users: match &conversation {
                Some(c) => c.members.iter().map(|m| (m.user_id.clone(), m.user.alias.clone().filter(|a| !a.is_empty()).unwrap_or_else(|| m.user.username.clone()))).collect(),
                None => space.as_ref().map(|s| crate::chat::members::space_members(s, &st).into_iter().map(|m| (m.user_id, m.name)).collect()).unwrap_or_default(),
            },
            rooms: st.spaces.iter().flat_map(|sp| crate::permissions::mentionable_rooms(sp).into_iter().map(|r| (r.id.clone(), r.name.clone())).collect::<Vec<_>>()).collect(),
            emojis: crate::chat::emoji_data::custom_emojis(&st).into_iter().map(|e| (e.id, e.name)).collect(),
            colors: Default::default(),
            hits: vec![],
            on_click: Some(crate::chat::view::text_clicks(space.as_ref().map(|s| s.id.clone()), cx.entity().downgrade())),
            on_menu: Some(crate::chat::context_menus::part_menu(cx.entity().downgrade(), crate::chat::context_menus::PartsOf { space: space.as_ref().map(|s| s.id.clone()), mention_room: None, conversation: conversation.as_ref().map(|c| c.id.clone()) })),
            inert_mentions: false,
            duvet: true,
        };
        let entity = cx.entity().downgrade();
        let seen = crate::chat::embeds::Seen::of(self);
        let mut list = div().id("pins-list").flex().flex_col().gap(px(2.)).overflow_y_scroll().px(px(5.)).pb(px(7.));
        if let Some(f) = &p.failure {
            list = list.child(div().px(px(8.)).py(px(32.)).text_center().text_size(px(12.)).text_color(th.c.danger).child(f.clone()));
        } else if shown_list.is_empty() {
            let words = if p.loading { t("chat_pins_loading") } else { crate::i18n::tv("chat_pins_empty", &[("place", place.into())]) };
            list = list.child(div().px(px(8.)).py(px(32.)).text_center().text_size(px(12.)).text_color(th.c.ink2).child(words));
        }
        for m in &shown_list {
            let hover = th.c.hover;
            let (r1, r2, id1, id2) = (room.clone(), room.clone(), m.id.clone(), m.id.clone());
            let group = SharedString::from(format!("pin-{}", m.id));
            // A pin's menu (#445): Jump, Copy message link, Copy text and Unpin, as its buttons and its message's menu;
            // its text's parts have their own. Its link names the room in its Space, or the conversation (linkOf).
            let menu = {
                use crate::chat::context_menus::{Item, message_in, message_link_url};
                let link = message_in(if conversation.is_some() { "" } else { space.as_ref().map(|s| s.id.as_str()).unwrap_or("") }, &room, &m.id);
                let (r, id, text) = (room.clone(), m.id.clone(), m.text());
                crate::chat::context_menus::on_right_click(cx.entity().downgrade(), move |_, _, _| {
                    let (r1, r2, id1, id2) = (r.clone(), r.clone(), id.clone(), id.clone());
                    let mut own = vec![Item::new("message-square-share", t("chat_pins_jump"), move |this, _, cx| this.jump_to_pin(&r1, &id1, cx)), Item::copy("link", t("chat_copy_link"), message_link_url(&link))];
                    if !text.is_empty() {
                        own.push(Item::copy("copy", t("chat_copy_text"), text.clone()));
                    }
                    let unpin = if can_pin { vec![Item::new("pin-off", t("chat_unpin"), move |this, _, cx| this.unpin(&r2, &id2, cx)).danger()] } else { vec![] };
                    vec![own, unpin]
                })
            };
            // Its buttons show while the keys put the focus in the row too (group-focus-within), so Tab goes on from its
            // Show more to them.
            let (row_focus, focus_in) = ui::focus::keyed_within(SharedString::from(format!("pin-focus-{}", m.id)), window, cx);
            list = list.child(
                div()
                    .id(group.clone())
                    .group(group.clone())
                    .track_focus(&row_focus)
                    .relative()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .p(px(8.))
                    .rounded(px(12.))
                    .hover(move |s| s.bg(hover))
                    .when(focus_in, |d| d.bg(hover))
                    .on_mouse_down(gpui::MouseButton::Right, menu)
                    .child(preview(m, space.as_ref(), &room, &names, self.expanded_previews.contains(&m.id), &seen, &entity, &th, cx))
                    .child(
                        div()
                            .absolute()
                            .top(px(6.))
                            .right(px(6.))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .invisible()
                            .group_hover(group.clone(), |s| s.visible())
                            .when(focus_in, |d| d.visible())
                            .child(
                                div()
                                    .id(SharedString::from(format!("jump-{}", m.id)))
                                    .h(px(22.))
                                    .px(px(8.))
                                    .flex()
                                    .items_center()
                                    .rounded(radius::CHIP)
                                    .bg(th.c.card)
                                    .shadow(th.shadow.raised.clone())
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.c.accent_text)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| this.jump_to_pin(&r1, &id1, cx)))
                                    .child(t("chat_pins_jump"))
                                    .focus_stop(radius::CHIP, None),
                            )
                            .when(can_pin, |d| {
                                d.child(
                                    div()
                                        .id(SharedString::from(format!("unpin-{}", m.id)))
                                        .size(px(22.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(radius::CHIP)
                                        .bg(th.c.card)
                                        .shadow(th.shadow.raised.clone())
                                        .cursor_pointer()
                                        .tooltip(ui::tooltip::tip(t("chat_unpin"), None))
                                        .on_click(cx.listener(move |this, _, _, cx| this.unpin(&r2, &id2, cx)))
                                        .child(ui::lucide("x", 14., th.c.ink2))
                                        .focus_stop(radius::CHIP, None),
                                )
                            }),
                    ),
            );
        }
        let size = window.viewport_size();
        let w = px(360.).min(size.width - px(20.));
        let max_h = px(560.).min(size.height * 0.72);
        let left = (p.at.x - w).max(px(10.));
        // Never past the window's bottom, where it was cut off (#438).
        let top = (p.at.y + px(8.)).min(size.height - max_h - px(10.));
        let count = p.list.len();
        let panel = div()
            .id("pins-panel")
            .absolute()
            .left(left)
            .top(top)
            .w(w)
            .max_h(max_h)
            .occlude()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(20.))
            // FLOATING_CARD (#808), its edge a border inside its box: what's in it takes 1 px less padding (#800).
            .bg(th.c.card)
            .shadow(th.shadow.float.clone())
            .border_1()
            .border_color(th.c.line)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                // A menu over the list takes the press first.
                if this.a_menu_is_open() {
                    return;
                }
                this.pins_panel = None;
                cx.notify();
            }))
            // Esc closes it, as a Popover's does.
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.pins_panel = None;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .px(px(15.))
                    .pt(px(13.))
                    .pb(px(6.))
                    .child(div().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(t("chat_pins_title")))
                    .when(count > 0, |d| d.child(div().text_size(px(12.)).text_color(th.c.ink2).child(count.to_string()))),
            )
            .child(list);
        // float-in and fade-in, and float-out once it's closed (#400). Its Popover keeps the focus (#267).
        Some(crate::motion::surface(crate::motion::Surface::Float, "pins-panel-shown", crate::ui::focus::scope(panel, crate::ui::focus::Opens::First)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_texts_clamp() {
        assert!(!clamps("short"));
        assert!(clamps("a\nb\nc\nd\ne\nf\ng"));
        assert!(clamps(&"word ".repeat(80)));
    }

    // desktop#845: a preview (a pin, a search result, a thread's message) puts its author's custom status's emoji after
    // their name and tag, before its date, from the chat's members, a Space's or a conversation's, else the message's.
    #[test]
    fn a_previews_author_has_their_status_emoji_after_their_name() {
        let src = include_str!("pins.rs").replace("\r\n", "\n");
        let fun = &src[src.find("pub fn preview(").unwrap()..];
        let fun = &fun[..fun.find("let text = m.content.clone().unwrap_or_default();").unwrap()];
        let at = |s: &str| fun.find(s).unwrap();
        let (tag, emoji, date) = (at("people_tag_webhook"), at("status_emoji_after_name("), at("short_date_time(&m.created_at)"));
        assert!(tag < emoji && emoji < date);
        assert!(fun.contains("None => st.conversations.iter().find(|c| c.id == room).map(|c| crate::chat::members::conversation_members(c, st)).unwrap_or_default(),"));
        assert!(fun.contains("let (status_text, status_emoji) = crate::chat::view::author_status(m, &members);"));
        assert!(fun.contains("&names.emojis, 14.).map(|mut e| {\n                e.style().align_self = Some(gpui::AlignItems::Center);"));
    }

    /// The pins list opens under the chat's pins button as it was last drawn, whoever asks: the bar's button, and a pin
    /// notice's link and its menu's Pinned messages, which handed it their press and opened it there, cut off at the
    /// window's bottom (#438). A chat whose button isn't drawn opens it at the press, and the list never goes past the
    /// window's bottom.
    #[test]
    fn the_pins_list_opens_under_the_chats_pins_button() {
        let button = gpui::Bounds::new(gpui::point(px(900.), px(60.)), gpui::size(px(30.), px(30.)));
        let buttons = std::collections::HashMap::from([("room".to_string(), button)]);
        let press = gpui::point(px(400.), px(1000.));
        assert_eq!(pins_anchor(&buttons, "room", press), gpui::point(px(930.), px(90.)));
        assert_eq!(pins_anchor(&buttons, "other", press), press);
        let file = include_str!("pins.rs").replace("\r\n", "\n");
        assert!(file.contains("let at = pins_anchor(&self.pins_buttons.borrow(), room, at);"));
        assert!(file.contains("let top = (p.at.y + px(8.)).min(size.height - max_h - px(10.));"));
        // The bar's buttons, a room's and a conversation's, note their place.
        let panes = include_str!("../shell/panes.rs").replace("\r\n", "\n");
        assert!(panes.contains("let place = crate::chat::pins::pins_button_place(&self.pins_buttons, &room_id);"));
        assert!(panes.contains(".tooltip(ui::tooltip::tip(t(\"chat_pins_title\"), None))\n                    .child(place)"));
        let conversation = include_str!("conversation.rs").replace("\r\n", "\n");
        assert!(conversation.contains("let place = crate::chat::pins::pins_button_place(&self.pins_buttons, &id);"));
        assert!(conversation.contains(".tooltip(ui::tooltip::tip(t(\"chat_pins_title\"), None))\n            .child(place),"));
    }
}
