//! ChatInput's suggestions and its field: `@` a member, `#` a room, `:` an emoji, each at a word's start, ten at most,
//! over the box; Up and Down move through them, Enter or Tab picks, Escape closes.
use gpui::{
    AnyElement, App, Context, Entity, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, WeakEntity, div,  prelude::FluentBuilder, px, relative,
};

use crate::chat::emoji_data::{self, CustomEmoji};
use crate::chat::members::Member;
use crate::i18n::{Piece, rich, t, tv};
use crate::shell::AppView;
use crate::chat::context_menus::BoxOf;
use crate::theme::{Theme, faces, radius};
use crate::ui::{self, avatar::avatar, focus::FocusStop, message_box::MessageBox};

/// Which box a draft's key is: a thread's (`thread:<root id>`) or a chat's.
fn box_of(key: &str) -> BoxOf {
    if key.starts_with("thread:") { BoxOf::Thread } else { BoxOf::Chat(key.to_string()) }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Member { id: String, name: String, username: String, avatar: Option<String>, banner: Option<String>, offline: bool },
    Room { id: String, name: String, voice: bool },
    Emoji { text: String, name: String, attachment: Option<String> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Suggest {
    pub trigger: char,
    /// Where the query, its trigger included, starts in the raw text.
    pub start: usize,
    pub query: String,
    pub items: Vec<Item>,
    pub selected: usize,
}

/// The query a trigger starts at the end of `before`, at a word's start: the trigger's offset and the query.
pub fn query_at(before: &str, trigger: char, ok: impl Fn(char) -> bool) -> Option<(usize, String)> {
    let mut q_start = before.len();
    for (i, c) in before.char_indices().rev() {
        if ok(c) {
            q_start = i;
        } else {
            break;
        }
    }
    let t = before[..q_start].chars().next_back()?;
    if t != trigger {
        return None;
    }
    let t_at = q_start - t.len_utf8();
    let prev = before[..t_at].chars().next_back();
    if prev.is_some_and(|p| !p.is_whitespace()) {
        return None;
    }
    Some((t_at, before[q_start..].to_string()))
}

/// What the box suggests for the text before its caret (checkAutocomplete), in the source's order: a mention, a room,
/// an emoji with two letters or more.
pub fn compute(before: &str, members: &[Member], rooms: &[(String, String, bool)], emojis: &[CustomEmoji], space: Option<&str>) -> Option<Suggest> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    if !members.is_empty() {
        if let Some((start, query)) = query_at(before, '@', word) {
            let q = query.to_lowercase();
            let items: Vec<Item> = members
                .iter()
                .filter(|m| m.username.to_lowercase().starts_with(&q) || m.name.to_lowercase().starts_with(&q))
                .take(10)
                .map(|m| Item::Member { id: m.user_id.clone(), name: m.name.clone(), username: m.username.clone(), avatar: m.avatar.clone(), banner: m.banner.clone(), offline: m.status == 0 })
                .collect();
            return Some(Suggest { trigger: '@', start, query, items, selected: 0 });
        }
    }
    if !rooms.is_empty() {
        if let Some((start, query)) = query_at(before, '#', |c| word(c) || c == '-') {
            let q = query.to_lowercase();
            let mut named: Vec<&(String, String, bool)> = rooms.iter().collect();
            named.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
            let starts: Vec<&&(String, String, bool)> = named.iter().filter(|r| r.1.to_lowercase().starts_with(&q)).collect();
            let contains = named.iter().filter(|r| !r.1.to_lowercase().starts_with(&q) && r.1.to_lowercase().contains(&q));
            let items = starts.into_iter().chain(contains).take(10).map(|r| Item::Room { id: r.0.clone(), name: r.1.clone(), voice: r.2 }).collect();
            return Some(Suggest { trigger: '#', start, query, items, selected: 0 });
        }
    }
    if let Some((start, query)) = query_at(before, ':', |c| c.is_ascii_alphanumeric() || c == '_') {
        if query.chars().count() >= 2 {
            let custom = emoji_data::custom_suggestions(&query, emojis, space)
                .into_iter()
                .map(|e| Item::Emoji { text: format!("<:{}:>", e.id), name: e.name, attachment: Some(e.attachment_id) });
            let standard = emoji_data::search(&query).into_iter().map(|e| Item::Emoji { text: e.emoji.clone(), name: e.name.clone(), attachment: None });
            let items: Vec<Item> = custom.chain(standard).take(10).collect();
            return Some(Suggest { trigger: ':', start, query, items, selected: 0 });
        }
    }
    None
}

/// What a pick puts in place of its query: a mention and a room with a space after them, an emoji as it is.
pub fn insertion(item: &Item) -> String {
    match item {
        Item::Member { id, .. } => format!("<@{id}> "),
        Item::Room { id, .. } => format!("<#{id}> "),
        Item::Emoji { text, .. } => text.clone(),
    }
}

/// The menu over the box.
pub fn menu(s: &Suggest, room: &str, entity: &WeakEntity<AppView>, th: &Theme, cx: &App) -> Option<AnyElement> {
    if s.items.is_empty() {
        return None;
    }
    let key = match s.trigger {
        '@' => "chat_members_matching",
        '#' => "chat_rooms_matching",
        _ => "chat_emoji_matching",
    };
    let mut head = div().px(px(8.)).pt(px(6.)).pb(px(6.)).flex().flex_wrap().text_size(px(10.5)).line_height(px(10.5)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2);
    for p in rich(&tv(key, &[("query", s.query.clone().into())])) {
        head = match p {
            Piece::Plain(t) => head.child(t.to_uppercase().replace(' ', "\u{a0}")),
            Piece::Tag(_, t) => head.child(div().font_weight(FontWeight::BOLD).child(t.to_uppercase())),
        };
    }
    let mut list = div()
        .id(SharedString::from(format!("suggest-{room}")))
        .absolute()
        .bottom(relative(1.))
        .mb(px(6.))
        .left_0()
        .w(px(320.))
        .max_w_full()
        .max_h(px(300.))
        .overflow_y_scroll()
        .p(px(6.))
        .rounded(radius::PANEL)
        .bg(th.c.bg)
        .border_1()
        .border_color(th.c.line)
        .child(head);
    for (i, item) in s.items.iter().enumerate() {
        let lit = i == s.selected;
        let (r1, r2, r3, e1, e2, e3) = (room.to_string(), room.to_string(), room.to_string(), entity.clone(), entity.clone(), entity.clone());
        let mut row = div()
            .id(SharedString::from(format!("suggest-{room}-{i}")))
            .relative()
            .h(px(34.))
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .rounded(radius::TILE)
            .cursor_pointer()
            .when(lit, |d| d.bg(th.c.accent_tint))
            .on_hover(move |hovered, _, cx| {
                if *hovered {
                    let _ = e1.update(cx, |this, cx| {
                        if let Some(s) = this.room_views.get_mut(&r1).and_then(|v| v.suggest.as_mut()) {
                            if s.selected != i {
                                s.selected = i;
                                cx.notify();
                            }
                        }
                    });
                }
            })
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                let _ = e2.update(cx, |this, cx| this.pick_suggestion(&r2, Some(i), cx));
            });
        row = match item {
            Item::Member { name, username, avatar: a, banner, offline, .. } => {
                let row = row.overflow_hidden().children(banner.clone().map(|b| {
                    // MemberBanner: the member's banner behind the row, faint.
                    div().absolute().inset_0().opacity(if *offline { 0.25 } else { 0.4 }).overflow_hidden().child(crate::ui::picture::picture(b, 560., 44., ObjectFit::Cover).size_full())
                }));
                row.child(
                    div()
                        .relative()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(8.))
                        .child(avatar(SharedString::from(format!("sg-av-{name}")), a.clone(), name, 22.))
                        .child(div().ml(px(8.)).truncate().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(name.clone()))
                        .when(username != name, |d| d.child(div().ml_auto().flex_none().text_size(px(12.)).text_color(if banner.is_some() { th.c.ink } else { th.c.ink2 }).child(format!("@{username}")))),
                )
            }
            Item::Room { name, voice, .. } => row
                .child(ui::lucide(if *voice { "volume-2" } else { "hash" }, 16., th.c.ink2))
                .child(div().truncate().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(name.clone())),
            Item::Emoji { text, name, attachment } => {
                let glyph: AnyElement = match attachment {
                    Some(att) => crate::ui::picture::picture(format!("{}/attachments/{att}", crate::common::host_url()), 22., 22., ObjectFit::Contain).size(px(22.)).flex_none().object_fit(ObjectFit::Contain).into_any_element(),
                    None => crate::ui::twemoji::emoji_element(&text, 22.),
                };
                row.child(glyph).child(div().truncate().font_family(faces::MONO).text_size(px(12.5)).text_color(th.c.ink).child(format!(":{}:", name.replace(' ', "_"))))
            }
        };
        // An option's button is a tab stop, its press kept off the box's focus (onmousedown's preventDefault); its keyboard
        // click picks it and gives the box the focus back.
        list = list.child(row.on_click(ui::keyed_click(move |_, window, cx| {
            let _ = e3.update(cx, |this, cx| {
                this.pick_suggestion(&r3, Some(i), cx);
                this.focus_box_of(&box_of(&r3), window, cx);
            });
        })).focus_stop(radius::TILE, None));
    }
    let _ = cx;
    Some(list.into_any_element())
}

/// The box's text's padding in the field (the source's contenteditable's own): 12.4 px over and under its line, 6 px
/// beside it.
pub(crate) const TEXT_PADDING: gpui::Edges<gpui::Pixels> = gpui::Edges { top: px(12.4), right: px(6.), bottom: px(12.4), left: px(6.) };

/// ChatInput's takePress (desktop#803), from what holds the box: a press on the room round its text, which shows as the
/// field's own with no edge round it, goes into the text (MessageBox::take_press).
pub(crate) fn take_press(input: &Entity<MessageBox>, at: gpui::Point<gpui::Pixels>, window: &mut gpui::Window, cx: &mut App) {
    input.update(cx, |b, cx| b.take_press(at, TEXT_PADDING, window, cx));
}

/// Whether a press is on a box's padding, its `room` round what it holds: in its `bounds`, but not in what's inside
/// that room, as a press on the box itself rather than on what it holds.
pub(crate) fn on_padding(at: gpui::Point<gpui::Pixels>, bounds: gpui::Bounds<gpui::Pixels>, room: gpui::Edges<gpui::Pixels>) -> bool {
    bounds.contains(&at)
        && (at.x < bounds.left() + room.left || at.x > bounds.right() - room.right || at.y < bounds.top() + room.top || at.y > bounds.bottom() - room.bottom)
}

/// The field: +, the text, the pickers' button, then the microphone while the box is empty, or send.
/// The chat's box: +, the text, the emoji picker, then send (or, empty, a voice note). A thread's box (`thread`) has no
/// voice note: its send shows dim while there's nothing to send.
pub fn field(input: &Entity<MessageBox>, room: &str, has_files: bool, picker_open: bool, thread: bool, th: &Theme, cx: &mut Context<AppView>) -> AnyElement {
    let button = |id: &'static str, glyph: &'static str, label: String, th: &Theme| {
        let hover = th.c.hover;
        div()
            .id(id)
            .my(px(7.))
            .size(px(34.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(12.))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(ui::lucide(glyph, 18., th.c.ink2))
            .tooltip(ui::tooltip::tip(label, None))
    };
    let empty = input.read(cx).text().trim().is_empty() && !has_files;
    // A press on a button is the button's, not one round the text (takePress's `defaultPrevented`).
    let last: AnyElement = if empty && thread {
        div()
            .id("send")
            .my(px(7.))
            .size(px(34.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .on_mouse_down(gpui::MouseButton::Left, |_, window, _| window.prevent_default())
            .child(ui::lucide("arrow-up", 18., th.c.ink2))
            .into_any_element()
    } else if empty {
        let room = room.to_string();
        button("voice-note", "mic", t("chat_recording_start"), th)
            .on_mouse_down(gpui::MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(move |this, _, _, cx| this.start_recording(&room, cx)))
            .focus_stop(px(12.), None)
            .into_any_element()
    } else {
        let room = room.to_string();
        div()
            .id("send")
            .my(px(7.))
            .size(px(34.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(th.c.accent)
            .shadow(th.shadow.control.clone())
            .cursor_pointer()
            .on_mouse_down(gpui::MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |this, _, _, cx| this.send_from_box(&room, cx)))
            .child(ui::lucide("arrow-up", 18., th.c.on_accent))
            .tooltip(ui::tooltip::tip(t("chat_send"), None))
            .focus_stop(px(17.), None)
            .into_any_element()
    };
    let (r1, r2) = (room.to_string(), room.to_string());
    // The picker's button, where it's drawn: the picker opens over it, from the keyboard too.
    let smile_at = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::default()));
    let smile_noted = smile_at.clone();
    let smile = button("emoji", "smile-plus", t("chat_picker_all"), th)
        .relative()
        .child(gpui::canvas(move |b, _, _| smile_noted.set(b), |_, _, _, _| {}).absolute().size_full())
        .when(picker_open, |d| d.bg(th.c.accent_tint))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _: &gpui::ClickEvent, window, cx| {
            if this.picker.is_some() {
                this.close_picker(window, cx);
                return;
            }
            // side top, align end, 10 px off: the panel's bottom right over the button's top right.
            let at = smile_at.get();
            this.open_picker(crate::chat::picker::Target::Box(r1.clone()), crate::chat::picker::Tab::Emoji, gpui::point(at.right(), at.top() - px(10.)), window, cx);
        }))
        .focus_stop(px(12.), None);
    // The + button, where it's drawn: its menu opens over it.
    let plus_at = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::default()));
    let noted = plus_at.clone();
    let plus = button("attach", "plus", t("chat_add_menu"), th)
        .relative()
        .child(gpui::canvas(move |b, _, _| noted.set(b), |_, _, _, _| {}).absolute().size_full())
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
            this.plus_menu = Some((r2.clone(), plus_at.get()));
            cx.notify();
        }))
        .focus_stop(px(12.), None);
    // The field is flush with what holds it (desktop#803): no fill, shadow or line of its own, its buttons and its text
    // on the bar. With no edge, the room round its text shows as its own, so a press there goes into the text
    // (take_press): its own room by its buttons and its text's padding here, and the bar's padding and the strip under
    // it from the bar (a thread's box's padding from the thread). It shows no mark of the focus (#769): the caret alone
    // says where the focus is. With one line it is 48 px tall, as the profile row it stands beside across the sidebar's
    // edge: a line of its text (16 px at 1.45) with 12.4 px over and under, and its 34 px buttons with 7.
    let box_input = input.clone();
    div()
        .min_h(px(48.))
        .flex()
        .items_end()
        .px(px(4.))
        .on_mouse_down(gpui::MouseButton::Left, move |e, window, cx| take_press(&box_input, e.position, window, cx))
        .child(plus)
        .child(div().min_w_0().flex_1().px(TEXT_PADDING.left).py(TEXT_PADDING.top).font_family(faces::CONTENT).text_size(px(16.)).line_height(relative(1.45)).text_color(th.c.ink).child(input.clone()))
        .child(smile)
        .child(last)
        .into_any_element()
}

impl AppView {
    /// toggleSpoiler: a draft's file again, its name with or without SPOILER_.
    pub(crate) fn toggle_draft_spoiler(&mut self, key: &str, index: usize, cx: &mut Context<Self>) {
        if let Some(f) = self.room_views.get_mut(key).and_then(|v| v.files.get_mut(index)) {
            let shown = crate::chat::attachments::display_name(&f.name);
            f.name = if crate::chat::attachments::is_spoiler(&f.name) { shown } else { format!("SPOILER_{shown}") };
            cx.notify();
        }
    }

    /// removePendingFile: a file out of the draft.
    pub(crate) fn remove_draft_file(&mut self, key: &str, index: usize, cx: &mut Context<Self>) {
        if let Some(v) = self.room_views.get_mut(key) {
            if index < v.files.len() {
                v.files.remove(index);
            }
        }
        self.box_error.remove(key);
        cx.notify();
    }
}

/// The draft's files over the box: each one's name, size, spoiler switch and ×.
pub fn files_tray(room: &str, files: &[crate::store::messages::DraftFile], th: &Theme, cx: &mut Context<AppView>) -> Option<AnyElement> {
    if files.is_empty() {
        return None;
    }
    let mut row = div().flex().flex_wrap().gap(px(6.)).px(px(2.)).pb(px(8.));
    for (i, f) in files.iter().enumerate() {
        let name = crate::chat::attachments::display_name(&f.name);
        let spoiler = crate::chat::attachments::is_spoiler(&f.name);
        let (r1, r2, of1, of2) = (room.to_string(), room.to_string(), box_of(room), box_of(room));
        let small = |id: String, glyph: &'static str, lit: bool, th: &Theme| {
            let hover = th.c.hover;
            div()
                .id(SharedString::from(id))
                .size(px(24.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .cursor_pointer()
                .when(lit, |d| d.bg(th.c.accent_tint))
                .when(!lit, |d| d.hover(move |s| s.bg(hover)))
                .child(ui::lucide(glyph, 14., if lit { th.c.accent_text } else { th.c.ink2 }))
                .focus_stop(px(6.), None)
        };
        row = row.child(
            div()
                .h(px(32.))
                .max_w(px(240.))
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(10.))
                .pr(px(4.))
                .rounded(px(12.))
                .bg(th.c.card)
                .shadow(th.shadow.raised.clone())
                .child(div().truncate().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(name.clone()))
                .child(div().flex_none().text_size(px(11.)).text_color(th.c.ink2).child(crate::i18n::chat_file_size(f.bytes.len() as u64)))
                .on_mouse_down(gpui::MouseButton::Right, crate::chat::context_menus::draft_file_menu(cx.entity().downgrade(), room.to_string(), i))
                .child(
                    small(format!("spoil-{room}-{i}"), if spoiler { "eye-off" } else { "eye" }, spoiler, th)
                        .tooltip(ui::tooltip::tip(t(if spoiler { "chat_file_spoiler_remove" } else { "chat_file_spoiler_mark" }), None))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.toggle_draft_spoiler(&r1, i, cx);
                            this.focus_box_of(&of1, window, cx);
                        }))
                        // The file's menu on the menu key too, as the source's strip picks the file its contextmenu came from.
                        .menu(crate::chat::context_menus::draft_file_menu(cx.entity().downgrade(), room.to_string(), i)),
                )
                .child(
                    small(format!("unfile-{room}-{i}"), "x", false, th)
                        .tooltip(ui::tooltip::tip(tv("chat_file_remove", &[("name", name.into())]), None))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.remove_draft_file(&r2, i, cx);
                            this.focus_box_of(&of2, window, cx);
                        }))
                        .menu(crate::chat::context_menus::draft_file_menu(cx.entity().downgrade(), room.to_string(), i)),
                ),
        );
    }
    Some(row.into_any_element())
}

impl AppView {
    /// The + menu: Attach files, Sticker (always: the default stickers are for anyone), GIF.
    pub(crate) fn plus_menu_view(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (room, button) = self.plus_menu.clone()?;
        // The sticker and GIF pickers open with their bottom right 372 px right of the button's left edge, 10 px over its
        // top.
        let at = gpui::point(button.origin.x + px(372.), button.origin.y - px(10.));
        let mut items = vec![];
        let r = room.clone();
        items.push(ui::menu::menu_item("plus-files", Some("paperclip"), t("chat_add_files"), None, false, false, cx.listener(move |this, _, _, cx| {
            this.plus_menu = None;
            this.attach_files(&r, cx);
        }), cx));
        let r = room.clone();
        items.push(ui::menu::menu_item("plus-sticker", Some("sticker"), t("chat_add_sticker"), None, false, false, cx.listener(move |this, _, window, cx| {
            this.plus_menu = None;
            this.open_picker(crate::chat::picker::Target::Box(r.clone()), crate::chat::picker::Tab::Sticker, at, window, cx);
        }), cx));
        let r = room.clone();
        items.push(ui::menu::menu_item("plus-gif", Some("image-play"), t("chat_add_gif"), None, false, false, cx.listener(move |this, _, window, cx| {
            this.plus_menu = None;
            this.open_picker(crate::chat::picker::Target::Box(r.clone()), crate::chat::picker::Tab::Gif, at, window, cx);
        }), cx));
        let entity = cx.entity().downgrade();
        Some(
            // ChatInput's Menu: over the button, its start at the button's, 6 px up.
            ui::menu::menu_panel(ui::floating::Anchor::new(button, ui::floating::Side::Top, ui::floating::Align::Start, px(6.)), items, move |_, cx| {
                let _ = entity.update(cx, |this, cx| {
                    this.plus_menu = None;
                    cx.notify();
                });
            }, cx)
            .into_any_element(),
        )
    }

    /// The file dialog's files go into the room's draft, after those it has. Its box stays while the dialog is open
    /// (`picking`), so a chat left meanwhile keeps them.
    pub(crate) fn attach_files(&mut self, room: &str, cx: &mut Context<Self>) {
        if let Some(v) = self.room_views.get_mut(room) {
            v.picking = true;
        }
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
        let room = room.to_string();
        cx.spawn(async move |this, cx| {
            let paths = match paths.await {
                Ok(Ok(Some(paths))) => paths,
                _ => vec![],
            };
            let files: Vec<crate::store::messages::DraftFile> = cx
                .background_executor()
                .spawn(async move {
                    paths
                        .into_iter()
                        .filter_map(|p| {
                            let bytes = std::fs::read(&p).ok()?;
                            let name = p.file_name()?.to_string_lossy().to_string();
                            Some(crate::store::messages::DraftFile { content_type: crate::store::messages::content_type_of(&name), name, bytes })
                        })
                        .collect()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(v) = this.room_views.get_mut(&room) {
                    v.picking = false;
                    v.files.extend(files);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triggers_start_only_at_a_words_start() {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        assert_eq!(query_at("hi @bo", '@', word), Some((3, "bo".into())));
        assert_eq!(query_at("@", '@', word), Some((0, "".into())));
        assert_eq!(query_at("mail@bo", '@', word), None);
        assert_eq!(query_at("at 10:30", ':', |c| c.is_ascii_alphanumeric()), None);
        assert_eq!(query_at("so :fi", ':', |c| c.is_ascii_alphanumeric() || c == '_'), Some((3, "fi".into())));
        let s = compute("so :joy", &[], &[], &[], None).unwrap();
        assert!(matches!(&s.items[0], Item::Emoji { text, .. } if text == "😂"));
        assert!(compute("so :j", &[], &[], &[], None).is_none());
        let rooms = vec![("r1".into(), "releases".into(), false), ("r2".into(), "general".into(), false), ("r3".into(), "pre-release".into(), false)];
        let s = compute("see #rel", &[], &rooms, &[], None).unwrap();
        assert_eq!(s.items.iter().map(|i| match i { Item::Room { name, .. } => name.as_str(), _ => "" }).collect::<Vec<_>>(), vec!["releases", "pre-release"]);
    }

    // desktop#803: a box's padding is the room round what it holds. A press there is on the box itself, one inside
    // what's left is on what it holds, and one outside it isn't the box's.
    #[test]
    fn a_press_on_a_boxs_padding_is_on_the_box_itself() {
        let bounds = gpui::Bounds::from_corners(gpui::point(px(0.), px(0.)), gpui::point(px(400.), px(120.)));
        let room = gpui::Edges { top: px(0.), right: px(28.), bottom: px(20.), left: px(28.) };
        let on = |x: f32, y: f32| on_padding(gpui::point(px(x), px(y)), bounds, room);
        assert!(on(10., 50.) && on(390., 50.), "beside what it holds");
        assert!(on(200., 110.) && on(5., 115.), "under it, the strip and the corners");
        assert!(!on(200., 50.) && !on(28., 100.), "on what it holds");
        assert!(!on(200., 130.) && !on(-5., 50.), "outside the box");
        assert_eq!(TEXT_PADDING, gpui::Edges { top: px(12.4), right: px(6.), bottom: px(12.4), left: px(6.) });
    }

    // desktop#803: the field is flush with what holds it, no fill, well or line of its own, and keeps its 48 px. A
    // press on its own room or its text's padding goes into the text; one on a button is the button's: + and the
    // picker's stop it, and send, the microphone and a thread's dim send keep it from the text's room.
    #[test]
    fn the_field_is_flush_and_a_press_round_its_text_goes_into_it() {
        let composer = include_str!("composer.rs").replace("\r\n", "\n");
        let field = &composer[composer.find("pub fn field(").unwrap()..composer.find("impl AppView").unwrap()];
        assert!(field.contains("    div()\n        .min_h(px(48.))\n        .flex()\n        .items_end()\n        .px(px(4.))\n        .on_mouse_down(gpui::MouseButton::Left, move |e, window, cx| take_press(&box_input, e.position, window, cx))\n        .child(plus)"));
        for card in ["padding_fill", ".border_1()", ".rounded(px(17.))", ".m(px(-1.))", "th.c.card", "th.c.line"] {
            assert!(!field.contains(card), "{card}");
        }
        assert!(field.contains(".child(div().min_w_0().flex_1().px(TEXT_PADDING.left).py(TEXT_PADDING.top)"));
        assert_eq!(field.matches(".on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())").count(), 2);
        assert_eq!(field.matches(".on_mouse_down(gpui::MouseButton::Left, |_, window, _| window.prevent_default())").count(), 2);
        assert!(field.contains("window.prevent_default();\n                cx.stop_propagation();"));
        let take = &composer[composer.find("pub(crate) fn take_press(").unwrap()..composer.find("pub(crate) fn on_padding(").unwrap()];
        assert!(take.contains("input.update(cx, |b, cx| b.take_press(at, TEXT_PADDING, window, cx));"));
    }
}
