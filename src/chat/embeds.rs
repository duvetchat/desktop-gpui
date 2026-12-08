//! EmbedCard and MessageComponents: a message's link previews and a bot's (or a linked page's) components, as the
//! message list draws them. Link buttons open their URL; the other buttons send an interaction and wait for the
//! bot (sendComponentInteraction), the component showing the typing dots while it has its 3 s.
use std::collections::HashSet;

use gpui::{
    AnyElement, App, Div, FontWeight, Hsla, InteractiveElement, IntoElement, ObjectFit, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, WeakEntity, div,  prelude::FluentBuilder, px, relative, rgb, rgba,
};
use serde_json::{Value, json};

use crate::motion::Moving;
use crate::chat::markdown::{Names, Tone, render_at};
use crate::i18n::t;
use crate::shell::AppView;
use crate::theme::{Theme, faces, radius};
use crate::ui::{self, LitHover};

/// What the components of one message wait on: the custom IDs whose interaction is out, and why the last failed.
#[derive(Default, Clone)]
pub struct Waits {
    pub pending: HashSet<String>,
    pub failure: Option<(String, String)>,
}

/// Where a message's media and controls are drawn: its room (none in a preview, which sends no interaction), its
/// ID, and the smaller sizes of a preview.
pub struct Place<'a> {
    pub room: Option<&'a str>,
    pub message: &'a str,
    /// The message, as the players' bar jumps to it (#445).
    pub link: Option<crate::chat::context_menus::MessageLink>,
    pub compact: bool,
    pub entity: &'a WeakEntity<AppView>,
    /// What the view holds for it, read once by the caller: AppView can't be read while it renders.
    pub seen: &'a Seen,
}

/// The spoilers a click revealed and the components waiting on a bot, as the view holds them.
#[derive(Clone, Default)]
pub struct Seen {
    pub revealed: HashSet<String>,
    pub waits: std::collections::HashMap<String, Waits>,
    /// The select open (its message, key and what's chosen in it), and what each preview's select chose.
    pub open_select: Option<(String, String, Vec<String>)>,
    pub select_shown: std::collections::HashMap<String, Vec<String>>,
    /// The link card whose Copy link took its page a moment ago ("<message>:<card>").
    pub copied_link: Option<String>,
    /// Each invite card's join ("<message>:<code>").
    pub joins: std::collections::HashMap<String, crate::chat::duvet_cards::CardJoin>,
}

impl Seen {
    pub fn of(view: &AppView) -> Seen {
        Seen {
            revealed: view.revealed.clone(),
            waits: view.component_waits.clone(),
            open_select: view.component_select.as_ref().map(|s| (s.message.clone(), s.key.clone(), s.chosen.clone())),
            select_shown: view.select_shown.clone(),
            copied_link: view.link_copied.clone(),
            joins: view.card_joins.clone(),
        }
    }
}

mod component {
    pub const ACTION_ROW: u64 = 1;
    pub const BUTTON: u64 = 2;
    pub const STRING_SELECT: u64 = 3;
    pub const USER_SELECT: u64 = 5;
    pub const ROLE_SELECT: u64 = 6;
    pub const MENTIONABLE_SELECT: u64 = 7;
    pub const ROOM_SELECT: u64 = 8;
    pub const SECTION: u64 = 9;
    pub const TEXT_DISPLAY: u64 = 10;
    pub const THUMBNAIL: u64 = 11;
    pub const MEDIA_GALLERY: u64 = 12;
    pub const FILE: u64 = 13;
    pub const SEPARATOR: u64 = 14;
    pub const CONTAINER: u64 = 17;
}

mod style {
    pub const PRIMARY: u64 = 1;
    pub const SECONDARY: u64 = 2;
    pub const SUCCESS: u64 = 3;
    pub const DANGER: u64 = 4;
    pub const LINK: u64 = 5;
}

/// webUrl: only an http(s) URL is a link or a picture, whatever a page or a bot sent.
pub fn web_url(url: Option<&str>) -> Option<String> {
    let u = url?.trim();
    let lower = u.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://")).then(|| u.to_string())
}

/// A file the message carries comes as a signed path on the API's host; any other media is a full URL.
fn media_src(m: &Value) -> String {
    let url = m["url"].as_str().unwrap_or("");
    if url.starts_with('/') { format!("{}{url}", crate::common::host_url()) } else { web_url(Some(url)).unwrap_or_default() }
}

fn is_video(m: &Value) -> bool {
    match m["content_type"].as_str() {
        Some(ct) => ct.starts_with("video/"),
        None => {
            let path = m["url"].as_str().unwrap_or("").split('?').next().unwrap_or("").to_ascii_lowercase();
            path.ends_with(".mp4") || path.ends_with(".webm") || path.ends_with(".mov")
        }
    }
}

fn hex(color: u64) -> Hsla {
    rgb((color & 0xff_ffff) as u32).into()
}

/// mosaicRows: a gallery's rows of up to three, the first taking what's left over the threes; four go two by two.
pub fn mosaic_rows(count: usize) -> Vec<usize> {
    if count == 4 {
        return vec![2, 2];
    }
    let first = if count % 3 == 0 { 3 } else { count % 3 };
    let mut rows = vec![first];
    rows.extend(std::iter::repeat_n(3, count.saturating_sub(first) / 3));
    rows
}

/// fit: media of a known size scaled into the box, never up.
/// A card's picture: at most 256 px tall (max-h-64).
const CARD_IMAGE_MAX_H: f32 = 256.;

/// How tall a card's picture of `w`×`h` shows at the card's width: its own ratio, at most 256 px (past it, cropped).
pub fn card_image_height(w: f32, h: f32, card_w: f32) -> f32 {
    (card_w * h / w).min(CARD_IMAGE_MAX_H)
}

pub fn fit(width: f64, height: f64, max_w: f64, max_h: f64) -> (f32, f32) {
    let scale = (max_w / width).min(max_h / height).min(1.);
    ((width * scale).round() as f32, (height * scale).round() as f32)
}

fn open(url: String) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut App) + 'static {
    move |_, _, cx| cx.open_url(&url)
}

/// A right-click on a card opens and copies the page it previews, as its floating buttons do (#445); its pictures, its
/// video and its links keep the default menu, which takes their right-clicks first.
fn card_menu(place: &Place, mark: String, url: String) -> impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut App) + 'static {
    crate::chat::context_menus::on_right_click(place.entity.clone(), move |_, _, _| {
        let (open, copy, mark) = (url.clone(), url.clone(), mark.clone());
        vec![vec![
            crate::chat::context_menus::Item::new("external-link", t("shell_menu_open_link"), move |_, _, cx| cx.open_url(&open)),
            crate::chat::context_menus::Item::new("copy", t("shell_menu_copy_link"), move |this, _, cx| this.copy_card_link(mark.clone(), copy.clone(), cx)),
        ]]
    })
}

/// The group a card's floating buttons show over (group/embed).
const CARD_GROUP: &str = "embed";

/// EmbedCard's floating buttons, on the floating card over the embed's right edge while the embed is pointed at: Copy
/// link, a check for 1.2 s after a copy, and Open link.
fn card_actions(place: &Place, mark: &str, url: String, th: &Theme) -> AnyElement {
    let (ink, ink_hover, hover) = (th.c.ink2, th.c.ink, th.c.hover);
    let button = |id: String, icon: &'static str, tip: String| {
        let group = SharedString::from(id.clone());
        div()
            .id(SharedString::from(id))
            .group(group.clone())
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .tooltip(ui::tooltip::tip(tip, None))
            // The card under them takes no press of theirs: a bare picture would open.
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(ui::lucide(icon, 14., ink).group_hover(group, move |s| s.text_color(ink_hover)))
    };
    let copied = place.seen.copied_link.as_deref() == Some(mark);
    let (copy_id, open_id) = (format!("card-copy-{mark}"), format!("card-open-{mark}"));
    let (entity, mark, copy) = (place.entity.clone(), mark.to_string(), url.clone());
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .right(px(8.))
        .flex()
        .items_center()
        .invisible()
        .group_hover(CARD_GROUP, |s| s.visible())
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .gap(px(2.))
                // FLOATING_CARD (#808), its edge a border inside its box and its padding 1 px less (#800).
                .p(px(1.))
                .rounded_full()
                .bg(th.c.card)
                .shadow(th.shadow.float.clone())
                .border_1()
                .border_color(th.c.line)
                .child(button(copy_id, if copied { "check" } else { "copy" }, t("shell_menu_copy_link")).on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let _ = entity.update(cx, |this, cx| this.copy_card_link(mark.clone(), copy.clone(), cx));
                }))
                .child(button(open_id, "external-link", t("shell_menu_open_link")).on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.open_url(&url);
                })),
        )
        .into_any_element()
}

impl AppView {
    /// copyLink: the card's page on the clipboard, and its Copy link a check for 1.2 s.
    pub(crate) fn copy_card_link(&mut self, mark: String, url: String, cx: &mut gpui::Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(url));
        self.link_copied = Some(mark);
        self.link_copy_round += 1;
        let round = self.link_copy_round;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(1200)).await;
            let _ = this.update(cx, |this, cx| {
                if this.link_copy_round == round {
                    this.link_copied = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

/// A picture's or a video's default menu (Open, Copy image, Copy link), for one from the network.
fn media_menu(place: &Place, video: bool, src: String) -> impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut App) + 'static {
    crate::chat::default_menu::media_menu(place.entity.clone(), video, src)
}

fn waits_of(place: &Place, _: &App) -> Waits {
    place.seen.waits.get(place.message).cloned().unwrap_or_default()
}

fn revealed(place: &Place, key: &str, _: &App) -> bool {
    place.seen.revealed.contains(&format!("{}:{key}", place.message))
}

/// onPreview: a picture's click shows it whole.
fn preview_on(place: &Place, src: String, size: Option<(f32, f32)>) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut App) + 'static {
    let entity = place.entity.clone();
    move |_, _, cx| {
        let _ = entity.update(cx, |this, cx| this.open_preview(src.clone(), String::new(), size, cx));
    }
}

/// SpoilerCover: the scrim over a spoiler until a click reveals it.
pub(crate) fn spoiler_cover(place: &Place, key: &str, round: gpui::Pixels) -> AnyElement {
    let entity = place.entity.clone();
    let full = format!("{}:{key}", place.message);
    div()
        .id(SharedString::from(format!("spoiler-{full}")))
        .absolute()
        .inset_0()
        .rounded(round)
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x11111366))
        .hover(|s| s.bg(rgba(0x1111134d)))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            let _ = entity.update(cx, |this, cx| {
                this.revealed.insert(full.clone());
                cx.notify();
            });
        })
        .child(
            div()
                .rounded(px(8.))
                .px(px(10.))
                .py(px(4.))
                .bg(rgba(0x1111138c))
                .text_color(rgb(0xf2f1ee))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(t("media_spoiler").to_uppercase()),
        )
        .into_any_element()
}

/// A picture of the card: its own corners, as GPUI clips an image only by its own radius.
fn picture(src: String, fit_mode: ObjectFit, round: gpui::Pixels, (w, h): (f32, f32)) -> crate::ui::picture::Picture {
    crate::ui::picture::picture(src, w, h, fit_mode).rounded(round)
}

/// A `<video controls>` in a message: its player keyed by the message and where in it, played in the app.
#[allow(clippy::too_many_arguments)]
fn video_el(key: String, src: String, poster: Option<String>, preload: bool, muted: bool, fit: ObjectFit, round: gpui::Pixels, size: (f32, f32), th: &Theme, cx: &App) -> AnyElement {
    crate::media::element::video(crate::media::element::VideoSpec { key, url: src, poster, preload, muted, fit, radius: round, size }, false, th, cx)
}

/// MessageComponents: the components top to bottom, then why the last interaction failed.
pub fn components(list: &[Value], place: &Place, th: &Theme, cx: &App) -> AnyElement {
    let waits = waits_of(place, cx);
    let mut col = div().flex().flex_col().gap(px(8.)).max_w(px(600.)).min_w_0();
    for (i, c) in list.iter().enumerate() {
        col = col.child(node(c, &format!("{i}"), place, &waits, th, cx));
    }
    if let Some((text, _detail)) = waits.failure {
        col = col.child(div().flex().items_center().gap(px(6.)).text_size(px(14.)).text_color(th.c.danger).child(ui::lucide("circle-alert", 16., th.c.danger)).child(text));
    }
    col.into_any_element()
}

fn node(c: &Value, key: &str, place: &Place, waits: &Waits, th: &Theme, cx: &App) -> AnyElement {
    let kind = c["type"].as_u64().unwrap_or(0);
    let children = |c: &Value| -> Vec<AnyElement> {
        c["components"].as_array().map(|a| a.iter().enumerate().map(|(i, ch)| node(ch, &format!("{key}.{i}"), place, waits, th, cx)).collect()).unwrap_or_default()
    };
    match kind {
        component::CONTAINER => {
            let hidden = c["spoiler"].as_bool() == Some(true) && !revealed(place, key, cx);
            div()
                .relative()
                .w_full()
                .min_w_0()
                .rounded(radius::CARD)
                .bg(th.c.card)
                .shadow(th.shadow.raised.clone())
                .px(px(14.))
                .py(px(12.))
                .when_some(c["accent_color"].as_u64(), |d, color| {
                    // Its accent, as a bar down its left edge inside its round corners.
                    d.child(div().absolute().top_0().bottom_0().left_0().w(px(3.)).rounded_l(radius::CARD).bg(hex(color)))
                })
                .child(div().flex().flex_col().gap(px(8.)).min_w_0().when(hidden, |d| d.opacity(0.)).children(children(c)))
                .when(hidden, |d| d.child(spoiler_cover(place, key, radius::CARD)))
                .into_any_element()
        }
        component::ACTION_ROW => div().flex().flex_wrap().gap(px(8.)).children(children(c)).into_any_element(),
        component::SECTION => {
            let accessory = &c["accessory"];
            div()
                .flex()
                .min_w_0()
                .gap(px(16.))
                .child(div().flex().flex_col().flex_grow().flex_shrink().min_w_0().gap(px(4.)).children(children(c)))
                .when(!accessory.is_null(), |d| {
                    if accessory["type"].as_u64() == Some(component::THUMBNAIL) {
                        d.child(thumbnail(accessory, &format!("{key}.a"), place, th, cx))
                    } else {
                        d.child(div().flex_none().flex().flex_col().justify_center().child(node(accessory, &format!("{key}.a"), place, waits, th, cx)))
                    }
                })
                .into_any_element()
        }
        component::TEXT_DISPLAY => div()
            .min_w_0()
            .font_family(faces::CONTENT)
            .text_size(px(15.))
            .line_height(relative(1.4))
            .text_color(th.c.ink)
            .child(render_at(c["content"].as_str().unwrap_or(""), &Names::default(), 15., th.c.ink, Tone::Page, th))
            .into_any_element(),
        component::THUMBNAIL => thumbnail(c, key, place, th, cx),
        component::MEDIA_GALLERY => gallery(c["items"].as_array().map(Vec::as_slice).unwrap_or(&[]), key, place, th, cx),
        component::FILE if c["file"].is_object() => {
            let hidden = c["spoiler"].as_bool() == Some(true) && !revealed(place, key, cx);
            let name = c["name"].as_str().map(str::to_string).unwrap_or_else(|| t("chat_file_unnamed"));
            let name_line = |underline: bool| div().truncate().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).when(underline, |d| d.underline()).child(name.clone());
            div()
                .relative()
                .w(px(300.))
                .max_w_full()
                .child(
                    ui::lit(div().id(SharedString::from(format!("cfile-{}-{key}", place.message))))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .p(px(10.))
                        .rounded(radius::CARD)
                        .bg(th.c.secondary_fill)
                        .cursor_pointer()
                        .when(!hidden, |d| d.on_mouse_down(gpui::MouseButton::Right, crate::chat::default_menu::link_target_menu(place.entity.clone(), media_src(&c["file"]))))
                        .on_click(open(media_src(&c["file"])))
                        .when(hidden, |d| d.opacity(0.))
                        .child(ui::lucide("file-text", 24., th.c.accent_text))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .child(ui::lit_part(name_line(false), name_line(true)))
                                .children(c["size"].as_u64().map(|s| div().text_size(px(12.)).text_color(th.c.ink2).child(crate::i18n::format_file_size(s)))),
                        ),
                )
                .when(hidden, |d| d.child(spoiler_cover(place, key, radius::CARD)))
                .into_any_element()
        }
        component::SEPARATOR => div()
            .when(c["spacing"].as_u64() == Some(2), |d| d.py(px(8.)))
            .when(c["divider"].as_bool() != Some(false), |d| d.child(div().h(px(1.)).w_full().bg(th.c.line)))
            .into_any_element(),
        component::BUTTON => button(c, key, place, waits, th),
        component::STRING_SELECT | component::USER_SELECT | component::ROLE_SELECT | component::MENTIONABLE_SELECT | component::ROOM_SELECT => {
            let waiting = c["custom_id"].as_str().is_some_and(|id| waits.pending.contains(id));
            // Open, it shows what's chosen in it so far.
            let open = place.seen.open_select.as_ref().filter(|(m, k, _)| m == place.message && k == key).map(|(_, _, chosen)| chosen);
            let shown = open.or_else(|| place.seen.select_shown.get(&format!("{}:{key}", place.message)));
            crate::chat::component_select::field(c, key, place.room, place.message, place.entity, waiting, shown, open.is_some(), th, cx)
        }
        _ => div().into_any_element(),
    }
}

fn emoji(e: &Value, th: &Theme) -> Option<AnyElement> {
    if let Some(id) = e["id"].as_str().filter(|id| crate::common::is_uuid(id)) {
        return Some(crate::ui::picture::picture(format!("{}/emojis/{id}", crate::common::host_url()), 20., 20., ObjectFit::Contain).size(px(20.)).flex_none().into_any_element());
    }
    let name = e["name"].as_str()?;
    // renderEmoji's Twemoji, 1.375em of the button's 13 px.
    let _ = th;
    Some(crate::ui::twemoji::emoji_element(name, 18.))
}

/// A button: Link opens its URL with the external mark; the others send their interaction, the dots while they wait.
fn button(c: &Value, key: &str, place: &Place, waits: &Waits, th: &Theme) -> AnyElement {
    let st = c["style"].as_u64().unwrap_or(style::SECONDARY);
    let (bg, ink, shadow) = match st {
        style::PRIMARY => (th.c.accent, th.c.on_accent, th.shadow.control.clone()),
        style::SUCCESS => (th.c.alive, th.c.on_alive, th.shadow.control.clone()),
        style::DANGER => (th.c.danger, th.c.on_danger, th.shadow.control.clone()),
        _ => (th.c.secondary_fill, th.c.accent_text, vec![]),
    };
    let disabled = c["disabled"].as_bool() == Some(true);
    let custom_id = c["custom_id"].as_str().map(str::to_string);
    let waiting = custom_id.as_ref().is_some_and(|id| waits.pending.contains(id));
    let label = c["label"].as_str().map(str::to_string);
    let href = web_url(c["url"].as_str());
    let mut b = div()
        .id(SharedString::from(format!("cbtn-{}-{key}", place.message)))
        .relative()
        .h(px(34.))
        .max_w_full()
        .min_w(px(60.))
        .flex()
        .items_center()
        .justify_center()
        .px(px(14.))
        .rounded(radius::CONTROL)
        .bg(bg)
        .shadow(shadow)
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink);
    let inner = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .min_w_0()
        .when(waiting, |d| d.invisible())
        .children(emoji(&c["emoji"], th))
        .children(label.map(|l| div().truncate().child(l)))
        .when(st == style::LINK, |d| d.child(div().opacity(0.8).child(ui::lucide("external-link", 14., ink))));
    b = b.child(inner);
    if waiting {
        let dots = (0..3).map(|i| {
            div()
                .size(px(6.))
                .rounded_full()
                .bg(ink)
                .moving(
                    SharedString::from(format!("cbtn-dot-{i}")),
                    gpui::Animation::new(std::time::Duration::from_millis(1400)).repeat(),
                    move |d, delta| {
                        let phase = (delta - i as f32 * 0.143).rem_euclid(1.);
                        let up = if phase < 0.3 { (phase / 0.3 * std::f32::consts::PI).sin() } else { 0. };
                        d.mt(px(-4. * up))
                    },
                )
        });
        b = b.child(div().absolute().inset_0().flex().items_center().justify_center().gap(px(4.)).children(dots));
    }
    if disabled {
        return b.opacity(0.45).into_any_element();
    }
    b = b.cursor_pointer().hover(|s| s.opacity(0.94));
    if st == style::LINK {
        if let Some(href) = href {
            b = b.on_mouse_down(gpui::MouseButton::Right, crate::chat::default_menu::link_target_menu(place.entity.clone(), href.clone())).on_click(open(href));
        }
    } else if let (Some(room), Some(id)) = (place.room, custom_id) {
        let (room, message, entity) = (room.to_string(), place.message.to_string(), place.entity.clone());
        let kind = c["type"].as_u64().unwrap_or(component::BUTTON);
        b = b.on_click(move |_, _, cx| {
            let _ = entity.update(cx, |this, cx| this.interact(&room, &message, &id, kind, None, cx));
        });
    }
    b.into_any_element()
}

fn thumbnail(c: &Value, key: &str, place: &Place, _th: &Theme, cx: &App) -> AnyElement {
    let Some(media) = c.get("media").filter(|m| m.is_object()) else { return div().into_any_element() };
    let hidden = c["spoiler"].as_bool() == Some(true) && !revealed(place, key, cx);
    let side = if place.compact { 64. } else { 84. };
    div()
        .relative()
        .flex_none()
        .size(px(side))
        .overflow_hidden()
        .when(!hidden, |d| d.on_mouse_down(gpui::MouseButton::Right, media_menu(place, false, media_src(media))))
        .child(picture(media_src(media), ObjectFit::Cover, radius::CARD, (side, side)).size_full().when(hidden, |i| i.opacity(0.)))
        .when(hidden, |d| d.child(spoiler_cover(place, key, radius::CARD)))
        .into_any_element()
}

fn gallery(items: &[Value], key: &str, place: &Place, th: &Theme, cx: &App) -> AnyElement {
    let (max_w, max_h) = if place.compact { (320., 240.) } else { (550., 350.) };
    let item_at = |i: usize, alone: bool| gallery_item(&items[i], &format!("{key}.{i}"), alone, max_w, max_h, place, th, cx);
    match items.len() {
        0 => div().into_any_element(),
        1 => div().flex().child(item_at(0, true)).into_any_element(),
        3 => {
            // A 3:2 grid: the first takes two columns and both rows, the others stack beside it.
            let w = max_w as f32;
            let h = w * 2. / 3.;
            let cell = (w - 8.) / 3.;
            div()
                .flex()
                .gap(px(4.))
                .w(px(w))
                .max_w_full()
                .h(px(h))
                .child(div().w(px(cell * 2. + 4.)).h_full().child(item_at(0, false)))
                .child(div().flex_1().flex().flex_col().gap(px(4.)).child(div().flex_1().child(item_at(1, false))).child(div().flex_1().child(item_at(2, false))))
                .into_any_element()
        }
        n => {
            let w = max_w as f32;
            let mut col = div().flex().flex_col().gap(px(4.)).w(px(w)).max_w_full();
            let mut start = 0;
            for size in mosaic_rows(n) {
                let cell_w = (w - 4. * (size as f32 - 1.)) / size as f32;
                let cell_h = if size == 1 { cell_w * 9. / 16. } else { cell_w };
                let mut row = div().flex().gap(px(4.));
                for i in start..start + size {
                    row = row.child(div().flex_1().min_w_0().h(px(cell_h)).child(item_at(i, false)));
                }
                col = col.child(row);
                start += size;
            }
            col.into_any_element()
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn gallery_item(item: &Value, key: &str, alone: bool, max_w: f64, max_h: f64, place: &Place, th: &Theme, cx: &App) -> AnyElement {
    let media = &item["media"];
    let hidden = item["spoiler"].as_bool() == Some(true) && !revealed(place, key, cx);
    let src = media_src(media);
    let size = match (media["width"].as_f64(), media["height"].as_f64()) {
        (Some(w), Some(h)) if alone && w > 0. && h > 0. => Some(fit(w, h, max_w, max_h)),
        _ if alone => Some((max_w as f32, max_h as f32)),
        _ => None,
    };
    let mode = if alone { ObjectFit::Contain } else { ObjectFit::Cover };
    let natural = media["width"].as_f64().zip(media["height"].as_f64()).map(|(w, h)| (w as f32, h as f32));
    let inner: AnyElement = if is_video(media) {
        // An attachment's media loads its first picture as it shows (preload's default); another host's waits for its play.
        let box_size = size.unwrap_or((max_w as f32, max_h as f32));
        let preload = src.contains("/attachments/");
        div()
            .size_full()
            .on_mouse_down(gpui::MouseButton::Right, crate::chat::default_menu::media_menu(place.entity.clone(), true, src.clone()))
            .child(video_el(format!("media-{}-{key}", place.message), src, None, preload, false, mode, radius::CARD, box_size, th, cx))
            .into_any_element()
    } else {
        div()
            .id(SharedString::from(format!("gal-{}-{key}", place.message)))
            .size_full()
            .cursor_pointer()
            .on_click(preview_on(place, src.clone(), natural))
                .on_mouse_down(gpui::MouseButton::Right, crate::chat::default_menu::media_menu(place.entity.clone(), false, src.clone()))
            .child(picture(src, mode, radius::CARD, size.unwrap_or((max_w as f32, max_h as f32))).size_full().when(hidden, |i| i.opacity(0.)))
            .into_any_element()
    };
    div()
        .relative()
        .max_w_full()
        .when(!alone, |d| d.overflow_hidden())
        .map(|mut d| match size {
            // Its width and shape, so a narrower column keeps the picture's proportions (aspect-ratio).
            Some((w, h)) => {
                d.style().aspect_ratio = Some(w / h);
                d.w(px(w))
            }
            None => d.size_full(),
        })
        .child(inner)
        .when(hidden, |d| d.child(spoiler_cover(place, key, radius::CARD)))
        .into_any_element()
}

/// The embed's colour bar: one colour, or the gradient's first (GPUI draws a two-stop gradient only).
fn bar_color(embed: &Value) -> Option<gpui::Background> {
    let c = &embed["color"];
    let from = c["color_from"].as_u64()?;
    Some(match c["color_to"].as_u64() {
        None => hex(from).into(),
        Some(to) => gpui::linear_gradient(180., gpui::linear_color_stop(hex(from), 0.), gpui::linear_color_stop(hex(to), 1.)),
    })
}

fn is_tiktok(e: &Value) -> bool {
    e["provider"].as_str() == Some("TikTok") && e["video"]["url"].is_string()
}

/// isDirectVideo: a video file by its type or, without one, its URL.
fn is_direct_video(video: &Value) -> bool {
    if let Some(ct) = video["content_type"].as_str() {
        return ct.starts_with("video/");
    }
    let url = video["url"].as_str().unwrap_or("");
    let path = url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    path.ends_with(".mp4") || path.ends_with(".webm") || path.ends_with(".mov") || url.contains("mime_type=video_mp4") || url.contains("mime_type=video_webm")
}

/// webEmbed: the embed with its URLs kept only where they're http(s).
fn web_embed(e: &Value) -> Value {
    let mut out = e.clone();
    let keep = |v: &mut Value, field: &str| {
        if let Some(u) = v.get(field).and_then(Value::as_str)
            && web_url(Some(u)).is_none()
        {
            v.as_object_mut().map(|o| o.remove(field));
        }
    };
    keep(&mut out, "url");
    for media in ["image", "thumbnail", "video"] {
        if let Some(m) = out.get_mut(media) {
            if m["url"].as_str().and_then(|u| web_url(Some(u))).is_none() {
                *m = Value::Null;
            }
        }
    }
    if let Some(a) = out.get_mut("author") {
        keep(a, "url");
        keep(a, "icon_url");
    }
    out
}

/// EmbedCard.
pub fn embed_card(raw: &Value, key: &str, place: &Place, th: &Theme, cx: &App) -> Option<AnyElement> {
    let card = web_embed(raw);
    let compact = place.compact;
    let kind = card["type"].as_str().unwrap_or("");
    let s = |f: &str| card[f].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let footer_text = [card["footer"]["text"].as_str().map(str::to_string), card["timestamp"].as_str().and_then(short_date_time)].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" • ");
    let image = card["image"]["url"].as_str().map(str::to_string);
    let video = card["video"]["url"].as_str().map(str::to_string);
    let thumb = card["thumbnail"]["url"].as_str().map(str::to_string);
    let url = s("url");
    let mark = format!("{}:{key}", place.message);
    // Whichever shape the card takes, it has the card's menu and its floating buttons while it has a page to open
    // (#445), the buttons its last child, drawn over the rest.
    let card_root = |d: Div| {
        let d = d.relative().group(CARD_GROUP);
        match url.clone() {
            Some(u) => d.on_mouse_down(gpui::MouseButton::Right, card_menu(place, mark.clone(), u)),
            None => d,
        }
    };
    let actions = || url.clone().map(|u| card_actions(place, &mark, u, th));

    // The linked page's own card, drawn as a message's components.
    if let Some(list) = card["components"].as_array().filter(|l| !l.is_empty()) {
        let sub = Place { room: None, message: place.message, link: place.link.clone(), compact, entity: place.entity, seen: place.seen };
        let _ = key;
        return Some(card_root(div().w_full().max_w(px(432.))).child(components(list, &sub, th, cx)).children(actions()).into_any_element());
    }
    if kind == "sticker" {
        let src = image?;
        return Some(card_root(div().size(px(136.))).child(picture(src.clone(), ObjectFit::Contain, px(0.), (136., 136.)).size(px(136.)).on_mouse_down(gpui::MouseButton::Right, media_menu(place, false, src))).children(actions()).into_any_element());
    }
    let (fit_w, fit_h) = if compact { (320., 240.) } else { (550., 350.) };
    let bare = !is_tiktok(&card)
        && (kind == "gifv" || kind == "image" || (s("title").is_none() && s("description").is_none() && card["author"].is_null() && footer_text.is_empty() && card["fields"].as_array().is_none_or(|f| f.is_empty()) && (image.is_some() || video.is_some())));
    if bare {
        if let Some(v) = video {
            // preload none: the video is asked for only when it's played, as its host sees each request.
            let poster = thumb.clone().or(image.clone());
            let el = video_el(format!("embed-{}-{key}", place.message), v.clone(), poster, false, kind == "gifv", ObjectFit::Contain, radius::CARD, (fit_w, fit_w * 9. / 16.), th, cx);
            return Some(card_root(div().w(px(fit_w)).h(px(fit_w * 9. / 16.)).max_h(px(fit_h)).rounded(radius::CARD).shadow(th.shadow.raised.clone())).child(div().size_full().on_mouse_down(gpui::MouseButton::Right, media_menu(place, true, v)).child(el)).children(actions()).into_any_element());
        }
        let src = image?;
        let (w, h) = match (card["image"]["width"].as_f64(), card["image"]["height"].as_f64()) {
            (Some(w), Some(h)) if w > 0. && h > 0. => fit(w, h, fit_w as f64, fit_h as f64),
            _ => (fit_w, fit_h),
        };
        let natural = card["image"]["width"].as_f64().zip(card["image"]["height"].as_f64()).map(|(w, h)| (w as f32, h as f32));
        // The card's menu takes what the picture leaves: its picture's is the default menu's.
        return Some(
            card_root(div())
                .id(SharedString::from(format!("bare-{}-{key}", place.message)))
                .rounded(radius::CARD)
                .shadow(th.shadow.raised.clone())
                .w(px(w))
                .h(px(h))
                .max_w_full()
                .cursor_pointer()
                .on_click(preview_on(place, src.clone(), natural))
                .child(div().size_full().on_mouse_down(gpui::MouseButton::Right, media_menu(place, false, src.clone())).child(picture(src, ObjectFit::Contain, radius::CARD, (w, h)).size_full()))
                .children(actions())
                .into_any_element(),
        );
    }
    let title = s("title");
    let description = s("description");
    if !is_tiktok(&card) && title.is_none() && description.is_none() && video.is_none() && image.is_none() {
        return None;
    }
    let tiktok = is_tiktok(&card);
    let mut root = card_root(div())
        .flex()
        .flex_col()
        .max_w_full()
        .w(px(if tiktok { 320. } else if compact { 320. } else { 380. }))
        .rounded(radius::CARD)
        .bg(th.c.card)
        .shadow(th.shadow.raised.clone());
    let bar = if tiktok { Some(gpui::Background::from(Hsla::from(rgb(0xfe2c55)))) } else { bar_color(&card) };
    if let Some(bar) = bar {
        root = root.child(div().absolute().top_0().bottom_0().left_0().w(px(3.)).rounded_l(radius::CARD).bg(bar));
    }
    let title_el = |t: String| {
        let d = div().line_clamp(2).text_size(px(14.5)).line_height(relative(1.3)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(t);
        match url.clone() {
            Some(u) => d.id(SharedString::from(format!("etitle-{}-{key}", place.message))).cursor_pointer().lit_hover(|s| s.underline()).on_mouse_down(gpui::MouseButton::Right, crate::chat::default_menu::link_target_menu(place.entity.clone(), u.clone())).on_click(open(u)).into_any_element(),
            None => d.into_any_element(),
        }
    };
    if tiktok {
        let mut head = div().flex().flex_col().gap(px(4.)).px(px(14.)).pt(px(12.)).pb(px(10.));
        if let Some(p) = s("provider") {
            head = head.child(div().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(p));
        }
        if let Some(t) = title {
            head = head.child(title_el(t));
        }
        root = root.child(head);
        if let Some(v) = video {
            root = root.child(player_poster(v, image.or(thumb), 320. * 16. / 9., place, th));
        }
        return Some(root.children(actions()).into_any_element());
    }
    let fields = card["fields"].as_array().cloned().unwrap_or_default();
    if !card["author"].is_null() || title.is_some() || description.is_some() || !fields.is_empty() || !footer_text.is_empty() || thumb.is_some() {
        let mut text = div().flex().flex_col().flex_1().min_w_0().gap(px(4.));
        if let Some(name) = card["author"]["name"].as_str() {
            let author_url = card["author"]["url"].as_str().map(str::to_string);
            let name_el = div().truncate().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(name.to_string()).id(SharedString::from(format!("eauthor-{}-{key}", place.message)));
            let name_el = match author_url {
                Some(u) => name_el.cursor_pointer().lit_hover(|s| s.underline()).on_mouse_down(gpui::MouseButton::Right, crate::chat::default_menu::link_target_menu(place.entity.clone(), u.clone())).on_click(open(u)).into_any_element(),
                None => name_el.into_any_element(),
            };
            text = text.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .children(card["author"]["icon_url"].as_str().map(|icon| div().flex_none().on_mouse_down(gpui::MouseButton::Right, media_menu(place, false, icon.to_string())).child(crate::ui::picture::picture(icon.to_string(), 16., 16., ObjectFit::Cover).size(px(16.)).rounded_full())))
                    .child(name_el),
            );
        }
        if let Some(t) = title {
            text = text.child(title_el(t));
        }
        if let Some(d) = description {
            text = text.child(div().line_clamp(3).font_family(faces::CONTENT).text_size(px(13.)).line_height(relative(1.45)).text_color(th.c.ink2).child(render_at(&d, &Names::default(), 13., th.c.ink2, Tone::Page, th)));
        }
        if !fields.is_empty() {
            let mut wrap = div().mt(px(2.)).flex().flex_wrap().gap_x(px(16.)).gap_y(px(4.));
            for f in &fields {
                wrap = wrap.child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .when(f["inline"].as_bool() != Some(true), |d| d.w_full())
                        .child(div().text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(f["name"].as_str().unwrap_or("").to_uppercase()))
                        .child(div().font_family(faces::CONTENT).text_size(px(13.)).child(render_at(f["value"].as_str().unwrap_or(""), &Names::default(), 13., th.c.ink, Tone::Page, th))),
                );
            }
            text = text.child(wrap);
        }
        if !footer_text.is_empty() {
            text = text.child(div().mt(px(2.)).text_size(px(11.)).text_color(th.c.ink2).child(footer_text));
        }
        root = root.child(
            div()
                .flex()
                .gap(px(12.))
                .px(px(14.))
                .py(px(12.))
                .child(text)
                .children(thumb.clone().map(|src| div().size(px(64.)).flex_none().overflow_hidden().on_mouse_down(gpui::MouseButton::Right, media_menu(place, false, src.clone())).child(picture(src, ObjectFit::Cover, radius::ROW, (64., 64.)).size_full()))),
        );
    }
    let bottom_round = |d: Div| d.rounded_b(radius::CARD);
    if let Some(v) = video {
        if is_direct_video(&card["video"]) {
            let poster = image.clone().or(thumb.clone());
            let card_w = if compact { 320. } else { 380. };
            root = root.child(bottom_round(div().w_full().h(px(214.)).on_mouse_down(gpui::MouseButton::Right, media_menu(place, true, v.clone())).child(video_el(format!("embed-{}-{key}", place.message), v, poster, false, true, ObjectFit::Contain, px(0.), (card_w, 214.), th, cx))));
        } else {
            root = root.child(player_poster(v, image.or(thumb), 214., place, th));
        }
    } else if let Some(src) = image {
        let natural = card["image"]["width"].as_f64().zip(card["image"]["height"].as_f64()).map(|(w, h)| (w as f32, h as f32));
        // The card's width, the picture's own ratio, cropped (object-cover) only past 256 px (max-h-64 w-full): its
        // height is known up front when the embed has the picture's size, else the picture sets it as it loads.
        let card_w = if compact { 320. } else { 380. };
        let shown = crate::ui::picture::picture(src.clone(), card_w, CARD_IMAGE_MAX_H, ObjectFit::Cover).w(px(card_w)).max_h(px(CARD_IMAGE_MAX_H)).rounded_b(radius::CARD);
        let shown = match natural.filter(|(w, h)| *w > 0. && *h > 0.) {
            Some((w, h)) => shown.h(px(card_image_height(w, h, card_w))),
            None => shown,
        };
        root = root.child(
            div()
                .id(SharedString::from(format!("cardimg-{}-{key}", place.message)))
                .w_full()
                .cursor_pointer()
                .on_click(preview_on(place, src.clone(), natural))
                .on_mouse_down(gpui::MouseButton::Right, crate::chat::default_menu::media_menu(place.entity.clone(), false, src.clone()))
                .child(shown),
        );
    }
    Some(root.children(actions()).into_any_element())
}

/// EmbedPlayer before its click: the poster with a play mark, which here opens the player's page in the browser,
/// as the packaged app does for a page it can't frame; so its right-click is that link's and its poster's (the default
/// menu's).
fn player_poster(url: String, poster: Option<String>, height: f32, place: &Place, th: &Theme) -> AnyElement {
    use crate::chat::default_menu::{Media, MenuTarget, target_menu};
    let target = MenuTarget { link: Some(url.clone()), media: poster.clone().map(|src| Media { video: false, src, decrypted: false }), ..Default::default() };
    div()
        .on_mouse_down(gpui::MouseButton::Right, target_menu(place.entity.clone(), target))
        .relative()
        .w_full()
        .h(px(height))
        .rounded_b(radius::CARD)
        .bg(gpui::black())
        .overflow_hidden()
        .children(poster.map(|p| crate::ui::picture::picture(p, 560., height, ObjectFit::Cover).absolute().inset_0().size_full()))
        .child(
            div().absolute().inset_0().flex().items_center().justify_center().child(
                div()
                    .id(SharedString::from(format!("player-{url}")))
                    .size(px(56.))
                    .rounded_full()
                    .bg(rgba(0x1111138c))
                    // Its edge, white at 12%, a border inside its round, which frames it (#800).
                    .border_1()
                    .border_color(gpui::hsla(0., 0., 1., 0.12))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(open(url))
                    .child(ui::lucide("play", 24., th.c.ink)),
            ),
        )
        .into_any_element()
}

/// formatShortDateTime: "10/21/26, 3:02 AM", the footer's date.
fn short_date_time(iso: &str) -> Option<String> {
    let secs = crate::i18n::parse_rfc3339(iso)?;
    let (y, m, d) = crate::i18n::local_date(secs);
    let date = format!("{m}/{d}/{:02}", y % 100);
    Some(format!("{date}, {}", crate::chat::groups::clock_time(iso)))
}

/// The name and avatar of a room message's author, an ephemeral one's too, as a modal it opens heads with them
/// (authorLabel).
pub fn message_author(room: &str, message: &str, cx: &gpui::App) -> (String, Option<String>) {
    let st = &crate::store::store(cx).read(cx).state;
    let author = st
        .room_messages
        .get(room)
        .and_then(|l| l.messages.iter().find(|m| m.id == message))
        .or_else(|| st.ephemeral.get(room).and_then(|l| l.iter().find(|m| m.id == message)))
        .map(|m| m.author());
    let space = st.spaces.iter().find(|s| s.rooms.iter().any(|r| r.id == room));
    let user = author.and_then(|a| space.and_then(|s| s.users.iter().find(|u| u.id == a)));
    match user {
        Some(u) => (u.alias.clone().unwrap_or_else(|| u.username.clone()), crate::common::avatar_url(u.avatar.as_deref())),
        None => (t("shell_unknown_person"), None),
    }
}

impl AppView {
    /// interact: sends a component's interaction, its custom ID pending until the bot's first response or 3 s.
    pub(crate) fn interact(&mut self, room: &str, message: &str, custom_id: &str, kind: u64, values: Option<Vec<String>>, cx: &mut gpui::Context<Self>) {
        let w = self.component_waits.entry(message.to_string()).or_default();
        if w.pending.contains(custom_id) {
            return;
        }
        w.pending.insert(custom_id.to_string());
        w.failure = None;
        cx.notify();
        let mut data = json!({ "custom_id": custom_id, "component_type": kind });
        if let Some(v) = values {
            data["values"] = json!(v);
        }
        let body = json!({ "type": 3, "room_id": room, "message_id": message, "data": data });
        let (message, custom_id) = (message.to_string(), custom_id.to_string());
        let room = room.to_string();
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { crate::api::post("/api/interactions", Some(&body)) }).await;
            let _ = this.update(cx, |this, cx| {
                // A modal it answers with opens, from the message's bot.
                if let Ok(answer) = &res {
                    let from = crate::chat::embeds::message_author(&room, &message, cx);
                    this.modal_answer(answer, &room, Some(&message), from, cx);
                }
                let w = this.component_waits.entry(message).or_default();
                w.pending.remove(&custom_id);
                if let Err(e) = res {
                    let status = e.downcast_ref::<crate::api::ApiError>().map(|a| a.status).unwrap_or(0);
                    let text = t(if status == 504 { "chat_interaction_no_response" } else { "chat_interaction_failed" });
                    w.failure = Some((text.clone(), crate::api::api_error(&e, &text)));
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

    #[test]
    fn a_cards_picture_keeps_its_ratio_up_to_256_px() {
        // GitHub's 1200×600 card at the card's 380 px: 190 tall, whole.
        assert_eq!(card_image_height(1200., 600., 380.), 190.);
        // A tall picture stops at 256, cropped.
        assert_eq!(card_image_height(600., 1200., 380.), 256.);
        assert_eq!(card_image_height(1360., 480., 320.), 320. * 480. / 1360.);
    }

    #[test]
    fn mosaics_and_fits() {
        assert_eq!(mosaic_rows(2), vec![2]);
        assert_eq!(mosaic_rows(4), vec![2, 2]);
        assert_eq!(mosaic_rows(5), vec![2, 3]);
        assert_eq!(mosaic_rows(7), vec![1, 3, 3]);
        assert_eq!(fit(1360., 480., 550., 350.), (550., 194.));
        assert_eq!(fit(100., 50., 550., 350.), (100., 50.));
        assert_eq!(web_url(Some("javascript:alert(1)")), None);
        assert!(is_direct_video(&json!({"url": "https://x.example/a.MP4?x=1"})));
    }

    #[test]
    fn every_shape_of_a_link_card_floats_its_copy_and_open_link() {
        // The buttons are the page's alone: an http(s) one (card.url, after webEmbed).
        assert_eq!(web_embed(&json!({"url": "https://example.com/a"}))["url"], "https://example.com/a");
        assert!(web_embed(&json!({"url": "javascript:alert(1)"}))["url"].is_null());
        // Each shape the card takes (its components, a sticker, a bare video, a bare picture, TikTok's card and the card)
        // starts from the card's root, with its menu and the buttons' group (TikTok's card and the card share theirs),
        // and ends with the buttons, over the rest.
        let src = include_str!("embeds.rs");
        let body = &src[src.find("pub fn embed_card(").unwrap()..src.find("/// EmbedPlayer before its click").unwrap()];
        assert_eq!(body.matches("card_root(div()").count(), 5);
        assert_eq!(body.matches(".children(actions())").count(), 6);
    }
}
