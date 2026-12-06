//! The pickers behind the message box's smile (EmojiPicker, GifPicker, StickerPicker, under ui/Segmented's tabs) and
//! a message's Add reaction (the emoji picker alone): 372 × 440 panels over the window, on the floating card.
use gpui::{
    AnyElement, App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement, Pixels, Point,
    SharedString, StatefulInteractiveElement, Styled, Window, div,  prelude::FluentBuilder, px,
};
use serde_json::Value;

use crate::chat::emoji_data::{self, CATEGORIES, CustomEmoji};
use crate::i18n::{t, tv};
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{Theme, faces, radius, theme};
use crate::ui::{self, LitHover, focus::FocusStop, text_input::{InputEvent, TextInput}};

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// The room's message box: an emoji goes into its text, a GIF and a sticker send at once.
    Box(String),
    /// A message's reaction; `from`, the list and the button of the message's bar it was opened from, Add reaction, which
    /// gets the focus back as it closes, as bits-ui's popover gives it to its trigger (#316).
    Reaction { room: String, message: String, from: Option<(gpui::EntityId, usize)> },
    /// The custom status dialog's emoji (desktop#694), drawn over the dialog.
    Status,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Emoji,
    Gif,
    Sticker,
}

/// One of KLIPY's GIFs: the one a pick sends, the smaller one the grid shows, and its title.
#[derive(Clone, Debug, PartialEq)]
pub struct Gif {
    pub url: String,
    pub preview: String,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub description: String,
}

#[derive(Clone, Debug, Default)]
pub struct Gifs {
    pub loading: bool,
    pub error: Option<&'static str>,
    pub list: Vec<Gif>,
    pub request: u64,
}

pub struct Picker {
    pub target: Target,
    pub tab: Tab,
    pub search: Entity<TextInput>,
    pub category: usize,
    /// Where it opens: the button's corner, its own bottom right there.
    pub at: Point<Pixels>,
    pub gifs: Gifs,
    /// The recent emoji, ranked as the picker opens: the order holds while it's open.
    pub recent: Vec<String>,
}

/// The GIF picker asks KLIPY with the app's key, as the source and the mobile app do.
const KLIPY_KEY: &str = "wrQpsWVVgJF6SQwLGINJ4D8uEJsya3rB0gmmwKF3SgN5SdkGZH3z6r2L0z2JJqUF";
const PER_PAGE: u32 = 20;

/// gifsUrl: KLIPY's trending GIFs while the query is blank, else its search.
pub fn gifs_url(query: &str) -> String {
    let q = query.trim();
    if q.is_empty() {
        format!("https://api.klipy.com/api/v1/{KLIPY_KEY}/gifs/trending?per_page={PER_PAGE}")
    } else {
        let enc: String = q.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
        format!("https://api.klipy.com/api/v1/{KLIPY_KEY}/gifs/search?q={enc}&per_page={PER_PAGE}")
    }
}

/// parseGifs: each item's medium GIF to send (else its large one) and its small one to show (else extra-small, else
/// medium); ads and items without both are left out, as a URL with whitespace is.
pub fn parse_gifs(json: &Value) -> Vec<Gif> {
    let gif_of = |file: &Value, size: &str| -> Option<(String, Option<f32>, Option<f32>)> {
        let g = &file[size]["gif"];
        let url = crate::chat::embeds::web_url(g["url"].as_str())?;
        if url.chars().any(char::is_whitespace) {
            return None;
        }
        let dim = |v: &Value| v.as_f64().filter(|d| d.is_finite() && *d > 0.).map(|d| d as f32);
        Some((url, dim(&g["width"]), dim(&g["height"])))
    };
    json["data"]["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["type"].as_str() == Some("gif"))
        .filter_map(|item| {
            let file = &item["file"];
            let sent = gif_of(file, "md").or_else(|| gif_of(file, "hd"))?;
            let preview = gif_of(file, "sm").or_else(|| gif_of(file, "xs")).or_else(|| gif_of(file, "md"))?;
            Some(Gif { url: sent.0, preview: preview.0, width: preview.1, height: preview.2, description: item["title"].as_str().unwrap_or("").to_string() })
        })
        .collect()
}

/// PickerGroup: one Space's emojis or stickers, as a picker shows them, under the Space's name and icon. `current` marks
/// the Space the user is writing in, whose emojis the emoji picker shows as it opens, under Recently used.
#[derive(Clone, Debug, PartialEq)]
pub struct PickerGroup<T> {
    pub space: crate::model::Space,
    pub items: Vec<T>,
    pub current: bool,
}

/// pickerGroups: each Space with items, the current one first (marked as it), then the pinned, then the gateway's
/// order; each group's items by name.
pub fn groups<T: Clone>(spaces: &[crate::model::Space], pinned: &[String], current: Option<&str>, items: impl Fn(&str) -> Vec<T>, name: impl Fn(&T) -> String) -> Vec<PickerGroup<T>> {
    let mut ids: Vec<String> = vec![];
    for id in current.map(str::to_string).into_iter().chain(pinned.iter().cloned()).chain(spaces.iter().map(|s| s.id.clone())) {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids.into_iter()
        .filter_map(|id| {
            let space = spaces.iter().find(|s| s.id == id)?.clone();
            let mut list = items(&id);
            if list.is_empty() {
                return None;
            }
            list.sort_by(|a, b| name(a).to_lowercase().cmp(&name(b).to_lowercase()));
            Some(PickerGroup { current: current == Some(id.as_str()), space, items: list })
        })
        .collect()
}

/// What the emoji picker's grid shows while nothing is searched, on its tab `active` (EmojiPicker's showingRecent,
/// shownGroup, hereGroup and shownCategory).
#[derive(Debug, PartialEq)]
enum Shown<'a, T> {
    /// Recently used, and under it the emojis of the Space the user is writing in when it has some: they show as the
    /// picker opens, with no tab to find first and nothing to search.
    Recent(Option<&'a PickerGroup<T>>),
    /// A Space's tab. Without anything used lately the current Space's tab is the first, and shows already.
    Space(&'a PickerGroup<T>),
    /// The dataset's category at this index.
    Category(usize),
}

/// Recently used comes first while it has something to show, then the Spaces' tabs, then the dataset's categories.
fn shown<T>(groups: &[PickerGroup<T>], has_recent: bool, active: usize) -> Shown<'_, T> {
    let recent_tabs = usize::from(has_recent);
    if has_recent && active == 0 {
        return Shown::Recent(groups.iter().find(|g| g.current));
    }
    match active.checked_sub(recent_tabs).and_then(|i| groups.get(i)) {
        Some(group) => Shown::Space(group),
        None => Shown::Category(active.saturating_sub(recent_tabs + groups.len()).min(CATEGORIES.len() - 1)),
    }
}

/// A Space's stickers, as the lists give them.
#[derive(Clone, Debug, PartialEq)]
pub struct Sticker {
    pub id: String,
    pub name: String,
    pub attachment_id: String,
}

fn stickers_of(st: &crate::store::state::State, space: &str) -> Vec<Sticker> {
    st.stickers
        .get(space)
        .into_iter()
        .flatten()
        .filter_map(|s| Some(Sticker { id: s["id"].as_str()?.into(), name: s["name"].as_str().unwrap_or("").into(), attachment_id: s["attachment_id"].as_str()?.into() }))
        .collect()
}

fn attachment_src(id: &str) -> String {
    format!("{}/attachments/{id}", crate::common::host_url())
}

/// A grid cell: the emoji, 22 px, which a click picks; its menu on a right-click (emoji_menu).
fn cell(id: String, glyph: AnyElement, title: String, on_pick: impl Fn(&mut Window, &mut App) + 'static, on_menu: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static, th: &Theme) -> AnyElement {
    let hover = th.c.hover;
    div()
        .id(SharedString::from(id))
        .h(px(36.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::TILE)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(move |_, window, cx| on_pick(window, cx))
        .child(glyph)
        .tooltip(ui::tooltip::tip(title, None))
        // A button: a tab stop, its menu from the menu key too (the grid's contextmenu reads the focused cell).
        .focus_stop(radius::TILE, None)
        .menu(on_menu)
        .into_any_element()
}

/// An emoji's menu in the emoji picker (#753): Copy it, as a reaction's Copy does, and Open the Space a custom one comes
/// from (pickerEmojiMenu).
fn emoji_menu(view: gpui::WeakEntity<AppView>, menu: crate::chat::context_menus::PickerEmojiMenu) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
    crate::chat::context_menus::on_right_click(view, move |_, _, cx| {
        use crate::chat::context_menus::Item;
        let mut items = vec![Item::copy("copy", t(if menu.custom { "media_reaction_copy_name" } else { "media_reaction_copy" }), menu.text.clone())];
        if let Some(from) = menu.space.as_ref().and_then(|id| store(cx).read(cx).state.space(id).cloned()) {
            items.push(Item::new("arrow-up-right", tv("shell_menu_open_space", &[("name", from.name.clone().into())]), move |this, _, cx| this.open_place(&from.id, None, crate::shell::pane::OpenHow::Here, cx)));
        }
        vec![items]
    })
}

/// A sticker's menu in the picker (#445): Send, as its click, and the Space a Space's sticker comes from.
fn sticker_menu(view: gpui::WeakEntity<AppView>, sticker: String, space: Option<String>) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
    crate::chat::context_menus::on_right_click(view, move |_, _, cx| {
        use crate::chat::context_menus::Item;
        let send = sticker.clone();
        let mut items = vec![Item::new("send-horizontal", t("chat_send"), move |this, window, cx| this.pick_sticker(send.clone(), window, cx))];
        if let Some(from) = space.as_ref().and_then(|id| store(cx).read(cx).state.space(id).cloned()) {
            items.push(Item::new("arrow-up-right", tv("shell_menu_open_space", &[("name", from.name.clone().into())]), move |this, _, cx| this.open_place(&from.id, None, crate::shell::pane::OpenHow::Here, cx)));
        }
        vec![items]
    })
}

fn emoji_glyph(code: &str, custom: Option<&CustomEmoji>) -> AnyElement {
    match custom {
        Some(ce) => crate::ui::picture::picture(attachment_src(&ce.attachment_id), 22., 22., ObjectFit::Contain).size(px(22.)).into_any_element(),
        None => crate::ui::twemoji::emoji_element(code, 22.),
    }
}

fn grid(cells: Vec<AnyElement>, cols: usize, gap: f32) -> AnyElement {
    let mut col = div().flex().flex_col().gap(px(gap));
    let mut it = cells.into_iter().peekable();
    while it.peek().is_some() {
        let mut row = div().flex().gap(px(gap));
        let mut n = 0;
        for c in it.by_ref().take(cols) {
            row = row.child(div().flex_1().min_w_0().child(c));
            n += 1;
        }
        for _ in n..cols {
            row = row.child(div().flex_1());
        }
        col = col.child(row);
    }
    col.into_any_element()
}

fn overline(text: String, th: &Theme) -> AnyElement {
    div().px(px(4.)).pt(px(12.)).pb(px(6.)).truncate().text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(text.to_uppercase()).into_any_element()
}

/// PickerSearch: the sunk field at the panel's top. Its margins are the picker's 12 px less the card's 1 px border
/// (#800).
fn search_field(input: &Entity<TextInput>, th: &Theme) -> AnyElement {
    div()
        .mx(px(11.))
        .mt(px(11.))
        .mb(px(8.))
        .h(px(34.))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(10.))
        .rounded(radius::CONTROL)
        .bg(th.c.field)
        .child(ui::lucide("search", 14., th.c.ink2))
        .child(div().flex_1().min_w_0().text_size(px(13.)).text_color(th.c.ink).child(input.clone()))
        .into_any_element()
}

fn panel(th: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id("picker-panel")
        .occlude()
        .relative()
        .w(px(372.))
        .h(px(440.))
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(px(20.))
        // FLOATING_CARD (#808), its edge a border inside its box: what's in it takes 1 px less padding (#800).
        .bg(th.c.card)
        .shadow(th.shadow.float.clone())
        .border_1()
        .border_color(th.c.line)
        .text_color(th.c.ink)
}

impl AppView {
    /// Opens the picker for the box or a reaction, at a button's corner.
    pub(crate) fn open_picker(&mut self, target: Target, tab: Tab, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = match tab {
            Tab::Emoji => t("media_emoji_search"),
            Tab::Gif => t("media_gif_search"),
            Tab::Sticker => t("media_sticker_search"),
        };
        let search = cx.new(|cx| TextInput::new(cx, placeholder));
        cx.subscribe_in(&search, window, |this, input, ev: &InputEvent, _, cx| {
            if let InputEvent::Changed = ev {
                if this.picker.as_ref().is_some_and(|p| p.tab == Tab::Gif) {
                    // handleInput: KLIPY is asked half a second after the last key.
                    let q = input.read(cx).text().to_string();
                    let id = this.picker.as_mut().map(|p| {
                        p.gifs.request += 1;
                        p.gifs.request
                    });
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                        let _ = this.update(cx, |this, cx| {
                            if this.picker.as_ref().map(|p| p.gifs.request) == id {
                                this.load_gifs(q, cx);
                            }
                        });
                    })
                    .detach();
                }
                cx.notify();
            }
        })
        .detach();
        gpui::Focusable::focus_handle(search.read(cx), cx).focus(window);
        self.picker = Some(Picker { target, tab, search, category: 0, at, gifs: Gifs::default(), recent: crate::chat::recent_emoji::recent_emoji() });
        if tab == Tab::Gif {
            self.load_gifs(String::new(), cx);
        }
        cx.notify();
    }

    fn switch_picker_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.picker.as_ref() else { return };
        if p.tab == tab {
            return;
        }
        let (target, at) = (p.target.clone(), p.at);
        self.open_picker(target, tab, at, window, cx);
    }

    pub(crate) fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.picker.take() {
            match &p.target {
                Target::Box(room) => {
                    if let Some(v) = self.room_views.get(room) {
                        gpui::Focusable::focus_handle(v.input.read(cx), cx).focus(window);
                    }
                }
                Target::Reaction { room, message, from: Some((region, button)) } => self.focus_list_at(*region, room, message, Some(*button), window),
                _ => {}
            }
            cx.notify();
        }
    }

    /// loadGifs: KLIPY's answer, 10 s at most; an answer a newer request replaced shows nothing.
    fn load_gifs(&mut self, query: String, cx: &mut Context<Self>) {
        let Some(p) = self.picker.as_mut() else { return };
        p.gifs.request += 1;
        let id = p.gifs.request;
        p.gifs.loading = true;
        p.gifs.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let url = gifs_url(&query);
            let got = cx
                .background_executor()
                .spawn(async move {
                    let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(10)).build();
                    match agent.get(&url).call() {
                        Ok(res) => res.into_json::<Value>().map_err(|_| "media_gif_load_failed"),
                        Err(ureq::Error::Transport(t)) if t.kind() == ureq::ErrorKind::Io && t.to_string().contains("timed out") => Err("media_gif_timeout"),
                        Err(_) => Err("media_gif_load_failed"),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(p) = this.picker.as_mut().filter(|p| p.gifs.request == id) else { return };
                p.gifs.loading = false;
                match got {
                    Ok(json) => p.gifs.list = parse_gifs(&json),
                    Err(e) => p.gifs.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// An emoji's pick: a use of it, then into the box at its caret, or a reaction.
    fn pick_emoji(&mut self, code: String, window: &mut Window, cx: &mut Context<Self>) {
        crate::chat::recent_emoji::emoji_used(&code);
        let Some(p) = self.picker.as_ref() else { return };
        match p.target.clone() {
            Target::Box(room) => {
                if let Some(v) = self.room_views.get(&room) {
                    let input = v.input.clone();
                    input.update(cx, |i, cx| i.insert(&code, cx));
                }
            }
            Target::Reaction { room, message, .. } => {
                let m = store(cx).read(cx).state.room_messages.get(&room).and_then(|l| l.messages.iter().find(|m| m.id == message).cloned());
                if let Some(m) = m {
                    crate::chat::actions::react(&room, &m, &code, cx);
                }
            }
            Target::Status => {
                self.close_picker(window, cx);
                self.status_emoji_picked(&code, window, cx);
                return;
            }
        }
        self.close_picker(window, cx);
    }

    /// A GIF's pick sends its link, replying as the box's next message would (in a thread, to the thread).
    pub(crate) fn pick_gif(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Target::Box(key)) = self.picker.as_ref().map(|p| p.target.clone()) {
            let reply = self.take_box_reply(&key);
            let room = self.box_room(&key);
            store(cx).update(cx, |s, cx| s.send_room_message(&room, crate::store::messages::Outgoing { content: url, reply_to: reply, ..Default::default() }, cx));
        }
        self.close_picker(window, cx);
    }

    /// A sticker's pick sends it (a Space's sticker's attachment ID, or a default sticker's ID); in a thread, as a reply
    /// to the thread.
    fn pick_sticker(&mut self, sticker: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Target::Box(key)) = self.picker.as_ref().map(|p| p.target.clone()) {
            let in_thread = self.room_views.get(&key).is_some_and(|v| v.thread.is_some());
            let reply = if in_thread { self.take_box_reply(&key) } else { None };
            let room = self.box_room(&key);
            store(cx).update(cx, |s, cx| s.send_room_message(&room, crate::store::messages::Outgoing { sticker: Some(sticker), reply_to: reply, ..Default::default() }, cx));
        }
        self.close_picker(window, cx);
    }

    /// The open picker, over the window; the custom status dialog's draws it over the dialog itself.
    pub(crate) fn picker_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.picker.as_ref().is_some_and(|p| p.target == Target::Status) {
            return None;
        }
        self.picker_panel(window, cx)
    }

    /// The picker itself, at its button's corner.
    pub(crate) fn picker_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.picker.as_ref()?;
        let (tab_now, target, at) = (p.tab, p.target.clone(), p.at);
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let in_room = match &target {
            Target::Box(key) => self.box_room(key),
            Target::Reaction { room, .. } => room.clone(),
            Target::Status => String::new(),
        };
        let current = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == in_room)).map(|s| s.id.clone());
        let pinned: Vec<String> = self.pins.spaces.clone();
        let customs = emoji_data::custom_emojis(&st);
        let emoji_groups = groups(&st.spaces, &pinned, current.as_deref(), |id| customs.iter().filter(|e| e.space_id == id).cloned().collect(), |e: &CustomEmoji| e.name.clone());
        let sticker_groups = groups(&st.spaces, &pinned, current.as_deref(), |id| stickers_of(&st, id), |s: &Sticker| s.name.clone());
        let for_box = matches!(target, Target::Box(_));
        let body = match tab_now {
            Tab::Emoji => self.emoji_panel(&emoji_groups, &th, cx),
            Tab::Gif => self.gif_panel(&th, cx),
            Tab::Sticker => self.sticker_panel(&sticker_groups, &th, cx),
        };
        let mut col = div().flex().flex_col().gap(px(8.));
        if for_box {
            // ui/Segmented's sm tabs: Emoji, GIFs and Stickers, always there, as the default stickers are for anyone.
            let tabs = vec![(Tab::Emoji, t("chat_picker_emoji")), (Tab::Gif, t("chat_picker_gifs")), (Tab::Sticker, t("chat_picker_stickers"))];
            // Its arrows, Home and End move the focus and the pick among the tabs (RadioGroup's keys).
            let (stops, view, order) = (ui::focus::Stops::default(), cx.entity().downgrade(), tabs.iter().map(|(tab, _)| *tab).collect::<Vec<_>>());
            let mut track = div().relative().flex().w(px(372.)).p(px(3.)).rounded(radius::CONTROL).bg(th.c.seg_track).on_key_down(ui::focus::radio_keys(&stops, false, move |i, window, cx| {
                let _ = view.update(cx, |this, cx| this.switch_picker_tab(order[i], window, cx));
            }));
            for (i, (tab, label)) in tabs.into_iter().enumerate() {
                let chosen = tab == tab_now;
                let hover_ink = th.c.ink;
                track = track.child(
                    div()
                        .id(SharedString::from(format!("picker-tab-{label}")))
                        .flex_1()
                        .h(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(8.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if chosen { th.c.ink } else { th.c.ink2 })
                        .cursor_pointer()
                        .when(chosen, |d| d.bg(th.c.seg_thumb).shadow(th.shadow.control.clone()))
                        .lit_hover(move |s| if chosen { s } else { s.text_color(hover_ink) })
                        .on_click(cx.listener(move |this, _, window, cx| this.switch_picker_tab(tab, window, cx)))
                        .child(label)
                        // A radio group (RadioGroup): its picked option is its one stop, its ring square as its item's box.
                        .focus_stop(px(0.), None)
                        .tab_stop(chosen)
                        .listed(&stops, i),
                );
            }
            col = col.child(track);
        }
        col = col.child(body);
        // Over the window at the button's corner, its bottom right there, kept 10 px inside the window (Popover's
        // collisionPadding). An absolute layer of the root, not a deferred one: GPUI draws no image in a deferred layer.
        let size = window.viewport_size();
        let (w, h) = (px(372.), px(if for_box { 440. + 30. + 8. } else { 440. }));
        let left = (at.x - w).max(px(10.)).min(size.width - w - px(10.));
        let top = (at.y - h).max(px(10.)).min(size.height - h - px(10.));
        let picker = div()
            .id("picker")
            .absolute()
            .left(left)
            .top(top)
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                // A menu over it (a sticker's, a GIF's) takes the press first.
                if !this.a_menu_is_open() {
                    this.close_picker(window, cx);
                }
            }))
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.close_picker(window, cx);
                }
            }))
            .child(col);
        // Its Popover keeps the focus (#267): Tab goes round its own stops, and the focus goes back as it closes to what
        // had it before.
        Some(crate::ui::focus::scope(picker, crate::ui::focus::Opens::First).into_any_element())
    }

    fn emoji_panel(&mut self, emoji_groups: &[PickerGroup<CustomEmoji>], th: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = self.picker.as_ref().expect("open");
        let query = p.search.read(cx).text().trim().to_lowercase();
        let custom_by_id: std::collections::HashMap<String, CustomEmoji> = emoji_groups.iter().flat_map(|g| g.items.iter().map(|e| (e.id.clone(), e.clone()))).collect();
        // recentToShow: a custom emoji only while a group holds it.
        let recent: Vec<String> = p
            .recent
            .iter()
            .filter(|c| match c.strip_prefix("<:").and_then(|r| r.strip_suffix(":>")) {
                Some(id) => custom_by_id.contains_key(id),
                None => true,
            })
            .take(crate::chat::recent_emoji::RECENT_SHOWN)
            .cloned()
            .collect();
        let recent_tabs = usize::from(!recent.is_empty());
        let category_offset = recent_tabs + emoji_groups.len();
        let active = p.category;
        let entity = cx.entity().downgrade();
        let pick = |code: String, _: &mut Context<Self>| {
            let e = entity.clone();
            move |_: &(), w: &mut Window, a: &mut App| {
                let _ = e.update(a, |this, cx| this.pick_emoji(code.clone(), w, cx));
            }
        };
        let menu = |code: &str, custom: Option<&CustomEmoji>| emoji_menu(entity.clone(), crate::chat::context_menus::picker_emoji_menu(code, custom));
        // A Space's emojis under its name: its tab's grid, and the current Space's section under Recently used.
        let space_emojis = |group: &PickerGroup<CustomEmoji>, cx: &mut Context<Self>| {
            let mut cells: Vec<AnyElement> = vec![];
            for ce in &group.items {
                let code = format!("<:{}:>", ce.id);
                let f = pick(code.clone(), cx);
                cells.push(cell(format!("pk-{code}"), emoji_glyph(&code, Some(ce)), format!(":{}:", ce.name), move |w, a| f(&(), w, a), menu(&code, Some(ce)), th));
            }
            (group.space.name.clone(), cells)
        };
        let mut panel = panel(th).child(search_field(&p.search, th));
        // The grid's sections, each a heading over its cells: one, or two while Recently used has the current Space's
        // emojis under it.
        let mut sections: Vec<(String, Vec<AnyElement>)> = vec![];
        if !query.is_empty() {
            let mut cells: Vec<AnyElement> = vec![];
            for ce in emoji_groups.iter().flat_map(|g| g.items.iter()).filter(|ce| ce.name.to_lowercase().contains(&query)) {
                let code = format!("<:{}:>", ce.id);
                let f = pick(code.clone(), cx);
                cells.push(cell(format!("pk-{code}"), emoji_glyph(&code, Some(ce)), format!(":{}:", ce.name), move |w, a| f(&(), w, a), menu(&code, Some(ce)), th));
            }
            for e in emoji_data::search(&query) {
                let f = pick(e.emoji.clone(), cx);
                cells.push(cell(format!("pk-{}", e.emoji), emoji_glyph(&e.emoji, None), e.name.clone(), move |w, a| f(&(), w, a), menu(&e.emoji, None), th));
            }
            if !cells.is_empty() {
                sections.push((t("media_search_results"), cells));
            }
        } else {
            // The tabs: Recently used, each Space's, then the dataset's categories.
            let mut tabs = div().flex_none().flex().items_center().gap(px(2.)).px(px(9.)).pb(px(6.)).border_b_1().border_color(th.c.line).overflow_hidden();
            let tab = |id: String, i: usize, glyph: AnyElement, title: String, cx: &mut Context<Self>| {
                let chosen = active == i;
                let hover = th.c.hover;
                div()
                    .id(SharedString::from(id))
                    .h(px(28.))
                    .w(px(30.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(chosen, |d| d.bg(th.c.accent_tint))
                    .when(!chosen, |d| d.opacity(0.7).hover(move |s| s.bg(hover).opacity(1.)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(p) = this.picker.as_mut() {
                            p.category = i;
                            cx.notify();
                        }
                    }))
                    .child(glyph)
                    .tooltip(ui::tooltip::tip(title, None))
                    .focus_stop(px(8.), None)
            };
            if recent_tabs > 0 {
                tabs = tabs.child(tab("pk-tab-recent".into(), 0, ui::lucide("clock", 17., th.c.ink).into_any_element(), t("media_emoji_recent"), cx));
            }
            for (i, group) in emoji_groups.iter().enumerate() {
                let space = &group.space;
                let icon = crate::shell::sidebar::space_icon(space.icon.as_deref().and_then(|ic| crate::common::avatar_url(Some(ic))), &space.name, 18., th);
                tabs = tabs.child(tab(format!("pk-tab-{}", space.id), i + recent_tabs, icon, space.name.clone(), cx));
            }
            for (i, (label, icon)) in CATEGORIES.iter().enumerate() {
                let glyph = crate::ui::twemoji::emoji_element(icon, 18.);
                tabs = tabs.child(tab(format!("pk-tab-{label}"), i + category_offset, glyph, t(label), cx));
            }
            panel = panel.child(tabs);
            match shown(emoji_groups, recent_tabs > 0, active) {
                Shown::Recent(here) => {
                    let mut cells: Vec<AnyElement> = vec![];
                    for code in &recent {
                        let custom = code.strip_prefix("<:").and_then(|r| r.strip_suffix(":>")).and_then(|id| custom_by_id.get(id));
                        let title = custom.map(|c| format!(":{}:", c.name)).or_else(|| emoji_data::all().find(|e| &e.emoji == code).map(|e| e.name.clone())).unwrap_or_else(|| code.clone());
                        let f = pick(code.clone(), cx);
                        cells.push(cell(format!("pk-r-{code}"), emoji_glyph(code, custom), title, move |w, a| f(&(), w, a), menu(code, custom), th));
                    }
                    sections.push((t("media_emoji_recent"), cells));
                    if let Some(group) = here {
                        sections.push(space_emojis(group, cx));
                    }
                }
                Shown::Space(group) => sections.push(space_emojis(group, cx)),
                Shown::Category(i) => {
                    let mut cells: Vec<AnyElement> = vec![];
                    for e in &emoji_data::categories()[i] {
                        let f = pick(e.emoji.clone(), cx);
                        cells.push(cell(format!("pk-{}", e.emoji), emoji_glyph(&e.emoji, None), e.name.clone(), move |w, a| f(&(), w, a), menu(&e.emoji, None), th));
                    }
                    sections.push((t(CATEGORIES[i].0), cells));
                }
            }
        }
        let mut body = div().id("picker-grid").flex_1().min_h_0().overflow_y_scroll().px(px(7.)).pt(px(2.)).pb(px(7.));
        if !query.is_empty() && sections.is_empty() {
            body = body.child(div().py(px(32.)).text_center().text_size(px(13.)).text_color(th.c.ink2).child(tv("media_picker_no_results", &[("query", query.clone().into())])));
        } else {
            for (heading, cells) in sections {
                body = body.child(overline(heading, th)).child(grid(cells, 8, 2.));
            }
        }
        panel.child(body).into_any_element()
    }

    fn gif_panel(&mut self, th: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = self.picker.as_ref().expect("open");
        let gifs = p.gifs.clone();
        let mut body = div().id("gif-grid").flex_1().min_h_0().overflow_y_scroll().px(px(9.)).pt(px(2.)).pb(px(9.));
        if gifs.loading && gifs.list.is_empty() {
            body = body.child(div().size_full().flex().items_center().justify_center().child(ui::spinner("gif-spin", 24., th.c.line, th.c.ink2)));
        } else if let Some(err) = gifs.error {
            body = body.child(
                div()
                    .mt(px(24.))
                    .px(px(12.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .text_size(px(13.))
                    .text_color(th.c.danger)
                    .child(t(err))
                    .child(div().mt(px(12.)).child(ui::button("gif-retry", t("media_gif_retry"), ui::Variant::Secondary, ui::Size::Sm, false, cx).on_click(cx.listener(|this, _, _, cx| {
                        let q = this.picker.as_ref().map(|p| p.search.read(cx).text().to_string()).unwrap_or_default();
                        this.load_gifs(q, cx);
                    })))),
            );
        } else if gifs.list.is_empty() {
            body = body.child(div().mt(px(24.)).text_center().text_size(px(13.)).text_color(th.c.ink2).child(t("media_gif_empty")));
        } else {
            // columns-2: two columns, each GIF in the shorter one, as CSS columns balance them.
            let (mut left, mut right) = (div().flex_1().flex().flex_col().gap(px(6.)), div().flex_1().flex().flex_col().gap(px(6.)));
            let (mut lh, mut rh) = (0f32, 0f32);
            let col_w = (372. - 20. - 6.) / 2.;
            for (i, g) in gifs.list.iter().enumerate() {
                let h = match (g.width, g.height) {
                    (Some(w), Some(h)) => col_w * h / w,
                    _ => col_w,
                };
                let url = g.url.clone();
                let accent = th.c.accent;
                let tile = div()
                    .id(SharedString::from(format!("gif-{i}")))
                    .relative()
                    .w(px(col_w))
                    .h(px(h))
                    .rounded(px(12.))
                    .bg(th.c.secondary_fill)
                    .overflow_hidden()
                    .cursor_pointer()
                    .hover(move |s| s.border_2().border_color(accent))
                    .on_click(cx.listener({
                        let url = url.clone();
                        move |this, _, window, cx| this.pick_gif(url.clone(), window, cx)
                    }))
                    .child(crate::ui::picture::picture(g.preview.clone(), col_w, h, ObjectFit::Cover).w(px(col_w)).h(px(h)).rounded(px(12.)))
                    // A button, its ring the accent's outline inside its edge, as its hover's; its right-click offers Send
                    // first, as its click, then its picture's items (the default menu's, #445), from the menu key too.
                    .focus_stop(px(12.), None)
                    .ring_inside(px(0.))
                    .menu(crate::chat::default_menu::target_menu(
                        cx.entity().downgrade(),
                        crate::chat::default_menu::MenuTarget { lead: Some(crate::chat::default_menu::Lead::Send(url.clone())), media: Some(crate::chat::default_menu::Media { video: false, src: g.preview.clone(), decrypted: false }), ..Default::default() },
                    ));
                if lh <= rh {
                    left = left.child(tile);
                    lh += h + 6.;
                } else {
                    right = right.child(tile);
                    rh += h + 6.;
                }
            }
            body = body
                .child(div().flex().gap(px(6.)).child(left).child(right))
                .child(div().pt(px(10.)).pb(px(2.)).text_center().text_size(px(12.)).text_color(th.c.ink2).child(t("media_gif_attribution")));
        }
        panel(th)
            // 1 px less padding above, inside the card's border, and 1 px more under it for the search field's 11 px
            // margin (#800).
            .child(div().flex_none().px(px(15.)).pt(px(13.)).pb(px(1.)).text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).child(t("media_gif_picker")))
            .child(search_field(&p.search, th))
            .child(body)
            .into_any_element()
    }

    /// StickerPicker: the default stickers first, a section for each pack, then the stickers of every Space the user is
    /// in, a section for each Space with stickers; a search looks in all of them, a default sticker's tags too.
    fn sticker_panel(&mut self, sticker_groups: &[PickerGroup<Sticker>], th: &Theme, cx: &mut Context<Self>) -> AnyElement {
        use crate::chat::default_stickers as defaults;
        defaults::want_manifest();
        let packs = defaults::manifest().map(|m| m.packs).unwrap_or_default();
        let p = self.picker.as_ref().expect("open");
        let query = p.search.read(cx).text().trim().to_lowercase();
        let mut body = div().id("sticker-grid").flex_1().min_h_0().overflow_y_scroll().px(px(7.)).pt(px(2.)).pb(px(7.));
        let filtered: Vec<(crate::model::Space, Vec<Sticker>)> = sticker_groups
            .iter()
            .map(|g| (g.space.clone(), g.items.iter().filter(|x| query.is_empty() || x.name.to_lowercase().contains(&query)).cloned().collect::<Vec<_>>()))
            .filter(|(_, l)| !l.is_empty())
            .collect();
        let filtered_packs: Vec<defaults::Pack> = packs
            .iter()
            .map(|p| defaults::Pack { stickers: p.stickers.iter().filter(|s| defaults::matches(s, &query)).cloned().collect(), ..p.clone() })
            .filter(|p| !p.stickers.is_empty())
            .collect();
        if sticker_groups.is_empty() && packs.is_empty() && defaults::loading() {
            // The default packs on their way: it says it has no stickers only once they came.
            body = body.child(div().size_full());
        } else if sticker_groups.is_empty() && packs.is_empty() {
            body = body.child(div().size_full().flex().flex_col().items_center().justify_center().gap(px(8.)).text_color(th.c.ink2).child(ui::lucide("sticker", 32., th.c.ink2)).child(div().text_size(px(12.)).child(t("media_sticker_empty"))));
        } else if filtered.is_empty() && filtered_packs.is_empty() {
            body = body.child(div().py(px(32.)).text_center().text_size(px(13.)).text_color(th.c.ink2).child(tv("media_picker_no_results", &[("query", query.clone().into())])));
        } else {
            for pack in filtered_packs {
                body = body.child(
                    div().flex().items_center().gap(px(6.)).px(px(4.)).pt(px(12.)).pb(px(6.)).text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(ui::lucide("sticker", 14., th.c.ink2)).child(div().truncate().child(pack.name.to_uppercase())),
                );
                let hover = th.c.hover;
                let cells: Vec<AnyElement> = pack
                    .stickers
                    .iter()
                    .map(|s| {
                        let id = s.id.clone();
                        div()
                            .id(SharedString::from(format!("dstk-{}", s.id)))
                            .h(px(112.))
                            .p(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(12.))
                            .cursor_pointer()
                            .hover(move |st| st.bg(hover))
                            .on_click(cx.listener(move |this, _, window, cx| this.pick_sticker(id.clone(), window, cx)))
                            .child(defaults::sticker_image(&s.id, 100., th))
                            .focus_stop(px(12.), None)
                            .menu(sticker_menu(cx.entity().downgrade(), s.id.clone(), None))
                            .into_any_element()
                    })
                    .collect();
                body = body.child(grid(cells, 3, 4.));
            }
            for (space, items) in filtered {
                let icon = crate::shell::sidebar::space_icon(space.icon.as_deref().and_then(|ic| crate::common::avatar_url(Some(ic))), &space.name, 16., th);
                body = body.child(
                    div().flex().items_center().gap(px(6.)).px(px(4.)).pt(px(12.)).pb(px(6.)).text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(icon).child(div().truncate().child(space.name.to_uppercase())),
                );
                let hover = th.c.hover;
                let cells: Vec<AnyElement> = items
                    .into_iter()
                    .map(|s| {
                        let att = s.attachment_id.clone();
                        div()
                            .id(SharedString::from(format!("stk-{}", s.id)))
                            .h(px(112.))
                            .p(px(6.))
                            .rounded(px(12.))
                            .cursor_pointer()
                            .hover(move |st| st.bg(hover))
                            .on_click(cx.listener(move |this, _, window, cx| this.pick_sticker(att.clone(), window, cx)))
                            .child(crate::ui::picture::picture(attachment_src(&s.attachment_id), 100., 100., ObjectFit::Contain).size_full())
                            .tooltip(ui::tooltip::tip(s.name.clone(), None))
                            .focus_stop(px(12.), None)
                            .menu(sticker_menu(cx.entity().downgrade(), s.attachment_id.clone(), Some(space.id.clone())))
                            .into_any_element()
                    })
                    .collect();
                body = body.child(grid(cells, 3, 4.));
            }
        }
        panel(th).child(search_field(&p.search, th)).child(body).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn gifs_parse_as_the_source_reads_them() {
        let json = json!({"data": {"data": [
            {"type": "gif", "title": "Cat", "file": {"md": {"gif": {"url": "https://k.example/md.gif"}}, "sm": {"gif": {"url": "https://k.example/sm.gif", "width": 100, "height": 50}}}},
            {"type": "ad", "file": {}},
            {"type": "gif", "file": {"hd": {"gif": {"url": "https://k.example/hd.gif"}}, "xs": {"gif": {"url": "https://k.example/xs.gif"}}}},
            {"type": "gif", "file": {"hd": {"gif": {"url": "https://k.example/hd2.gif"}}}},
            {"type": "gif", "file": {"md": {"gif": {"url": "javascript:x"}}}},
        ]}});
        let gifs = parse_gifs(&json);
        assert_eq!(gifs.len(), 2);
        assert_eq!(gifs[0].preview, "https://k.example/sm.gif");
        assert_eq!(gifs[0].height, Some(50.));
        assert_eq!(gifs[1].url, "https://k.example/hd.gif");
        assert!(gifs_url("cat dog").ends_with("search?q=cat%20dog&per_page=20"));
    }

    fn space(id: &str) -> crate::model::Space {
        crate::model::Space { id: id.into(), name: format!("Space {id}"), ..Default::default() }
    }

    fn group(id: &str, current: bool) -> PickerGroup<String> {
        PickerGroup { space: space(id), items: vec![format!("{id}-emoji")], current }
    }

    // space-emojis.test.ts: the pickers group the user's emojis by Space, the one they write in first.
    #[test]
    fn only_the_current_spaces_group_is_marked_as_it() {
        let spaces = [space("a"), space("b"), space("c"), space("d")];
        let pinned = ["d".to_string(), "b".to_string()];
        let of = |current| groups(&spaces, &pinned, current, |id| vec![id.to_string()], |s: &String| s.clone());
        assert_eq!(of(Some("c")).iter().map(|g| g.current).collect::<Vec<_>>(), [true, false, false, false]);
        assert!(!of(None).iter().any(|g| g.current));
    }

    // EmojiPicker.test.ts: in a Space, its emojis show as the picker opens, under Recently used and under its name: no
    // tab to find first, and nothing to search. Another Space's stay behind their tab.
    #[test]
    fn the_current_spaces_emojis_show_under_recently_used_as_the_picker_opens() {
        let here = [group("a", false), group("b", true)];
        assert_eq!(shown(&here, true, 0), Shown::Recent(Some(&here[1])));
        assert_eq!(shown(&here, true, 1), Shown::Space(&here[0]));
        assert_eq!(shown(&here, true, 3), Shown::Category(0));
    }

    #[test]
    fn in_a_conversation_or_a_space_with_no_emojis_only_recently_used_shows() {
        let elsewhere = [group("a", false), group("b", false)];
        assert_eq!(shown(&elsewhere, true, 0), Shown::Recent(None));
        assert_eq!(shown::<String>(&[], true, 0), Shown::Recent(None));
    }

    // Without anything used lately the current Space's tab is the first, and shows already.
    #[test]
    fn without_anything_used_lately_the_current_spaces_tab_shows_first() {
        let here = [group("b", true), group("a", false)];
        assert_eq!(shown(&here, false, 0), Shown::Space(&here[0]));
        assert_eq!(shown(&here, false, 2), Shown::Category(0));
    }

    // MessageList's reaction picker is bits-ui's popover, which gives the focus back to its trigger as it closes: the
    // picker a message's bar opened (its Add reaction, by a click or the keys) closes back onto that button, keyed, in
    // the list it was opened from (#316). The menu's own More reactions has no bar to go back to.
    #[test]
    fn the_bars_reaction_picker_gives_the_focus_back_to_its_add_button() {
        let picker = include_str!("picker.rs").replace("\r\n", "\n");
        let close = &picker[picker.find("pub(crate) fn close_picker(").unwrap()..picker.find("/// loadGifs").unwrap()];
        assert!(close.contains("Target::Reaction { room, message, from: Some((region, button)) } => self.focus_list_at(*region, room, message, Some(*button), window),"));
        let actions = include_str!("actions.rs").replace("\r\n", "\n");
        let press = &actions[actions.find("pub(crate) fn press_bar(").unwrap()..actions.find("/// onReply").unwrap()];
        assert!(press.contains("Target::Reaction { room: room.to_string(), message: m.id.clone(), from }"));
        assert!(actions.contains("Target::Reaction { room: r.clone(), message: id.clone(), from: None }"));
    }
}
