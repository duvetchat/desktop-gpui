//! MessageAttachments: a message's voice note, sticker or files. Pictures and videos fit in 360 × 380; two pictures
//! or more tile as one grid, each cropped to its tile; a SPOILER_ file hides under a cover until a click.
//!
//! GPUI plays no audio or video: the players draw as the source's do, and their play button hands the file to the
//! system (the voice phase brings playback in).
use gpui::{AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement, SharedString, StatefulInteractiveElement, Styled, StyledImage, div,  prelude::FluentBuilder, px, relative};

use crate::chat::embeds::Place;
use crate::chat::model::{Attachment, GatewayMessage, kind};
use crate::i18n::{chat_file_size, t, tv};
use crate::theme::{Theme, radius};
use crate::ui;

const PREFIX: &str = "SPOILER_";

pub fn is_spoiler(filename: &str) -> bool {
    filename.starts_with(PREFIX)
}

/// displayName: the name without its SPOILER_ prefixes, unless they're all of it.
pub fn display_name(filename: &str) -> String {
    let mut rest = filename;
    while let Some(r) = rest.strip_prefix(PREFIX) {
        rest = r;
    }
    if rest.is_empty() { filename.to_string() } else { rest.to_string() }
}

/// fileKind: the name's extension, as the card says it after the size.
pub fn file_kind(name: &str) -> String {
    match name.rfind('.') {
        Some(dot) if dot > 0 && dot < name.len() - 1 => name[dot + 1..].to_uppercase(),
        _ => String::new(),
    }
}

/// boxOf: a picture's or a video's box inside the bounds, with its shape.
pub fn box_of(a: &Attachment, max_w: f64, max_h: f64) -> (f32, f32) {
    let w = a.width.map(f64::from).unwrap_or(max_w);
    let h = a.height.map(f64::from).unwrap_or(max_h);
    let scale = (max_w / w).min(max_h / h).min(1.);
    (((w * scale).round()).min(max_w) as f32, ((h * scale).round()).min(max_h) as f32)
}

fn src_of(a: &Attachment) -> String {
    format!("{}{}", crate::common::host_url(), a.url.clone().unwrap_or_else(|| format!("/attachments/{}", a.id)))
}

fn revealed(place: &Place, id: &str, _: &App) -> bool {
    place.seen.revealed.contains(&format!("{}:att-{id}", place.message))
}

fn cover(place: &Place, id: &str, round: gpui::Pixels) -> AnyElement {
    crate::chat::embeds::spoiler_cover(place, &format!("att-{id}"), round)
}

/// The players' line: bars at rest, the waveform's place until playback decodes it.
fn bars(count: usize, height: f32, color: gpui::Hsla) -> Div {
    let mut d = div().flex().flex_1().min_w_0().items_center().gap(px(2.)).h(px(height));
    for i in 0..count {
        let h = 0.25 + 0.15 * ((i * 7 % 5) as f32 / 4.);
        d = d.child(div().flex_1().min_h(px(4.)).h(relative(h)).rounded_full().bg(color).opacity(0.3));
    }
    d
}

fn play_button(id: String, size: f32, icon: f32, src: String, th: &Theme) -> impl IntoElement {
    div()
        .id(SharedString::from(id))
        .size(px(size))
        .flex_none()
        .rounded_full()
        .bg(th.c.accent)
        .shadow(th.shadow.control.clone())
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.opacity(0.94))
        .on_click(move |_, _, cx| cx.open_url(&src))
        .child(ui::lucide("play", icon, th.c.on_accent))
}

/// VoiceNotePlayer.
fn voice_note(a: &Attachment, th: &Theme) -> AnyElement {
    div()
        .w(px(300.))
        .max_w_full()
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(px(18.))
        .py(px(7.))
        .pl(px(7.))
        .pr(px(10.))
        .bg(th.c.card)
        .shadow(th.shadow.raised.clone())
        .child(play_button(format!("vn-{}", a.id), 34., 16., src_of(a), th))
        .child(bars(40, 24., th.c.accent_text))
        .child(div().flex_none().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child("0:00"))
        .child(div().flex_none().h(px(22.)).px(px(6.)).flex().items_center().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(tv("media_playback_rate", &[("rate", crate::i18n::Arg::Num(1.))])))
        .into_any_element()
}

/// AudioFilePlayer.
fn audio_file(a: &Attachment, name: &str, th: &Theme) -> AnyElement {
    let src = src_of(a);
    div()
        .w(px(340.))
        .max_w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .p(px(10.))
        .rounded(px(18.))
        .bg(th.c.card)
        .shadow(th.shadow.raised.clone())
        .child(
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(10.))
                .child(div().size(px(34.)).flex_none().rounded(px(10.)).bg(th.c.secondary_fill).flex().items_center().justify_center().child(ui::lucide("music", 16., th.c.accent_text)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .id(SharedString::from(format!("af-name-{}", a.id)))
                                .truncate()
                                .text_size(px(13.5))
                                .line_height(relative(1.25))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.c.ink)
                                .cursor_pointer()
                                .hover(|s| s.underline())
                                .on_click({
                                    let src = src.clone();
                                    move |_, _, cx| cx.open_url(&src)
                                })
                                .child(name.to_string()),
                        )
                        .child(div().text_size(px(11.5)).line_height(relative(1.25)).text_color(th.c.ink2).child(crate::i18n::format_file_size(a.size_bytes))),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(play_button(format!("af-{}", a.id), 30., 14., src, th))
                .child(bars(48, 24., th.c.accent_text))
                .child(div().flex_none().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child("0:00/0:00"))
                .child(div().flex_none().h(px(22.)).px(px(6.)).flex().items_center().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink2).child(tv("media_playback_rate", &[("rate", crate::i18n::Arg::Num(1.))]))),
        )
        .into_any_element()
}

/// A picture in its box: the sunk frame it waits in, then its pixels, cropped or whole.
/// A picture's click: ImagePreview of it, whole (onPreview).
fn opens(place: &Place, a: &Attachment) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut App) + 'static {
    let (entity, src, alt) = (place.entity.clone(), src_of(a), display_name(&a.filename));
    let size = a.width.zip(a.height).map(|(w, h)| (w as f32, h as f32));
    move |_, _, cx| {
        let _ = entity.update(cx, |this, cx| this.open_preview(src.clone(), alt.clone(), size, cx));
    }
}

fn picture(a: &Attachment, fit: ObjectFit, round: gpui::Pixels, hidden: bool, (bw, bh): (f32, f32), th: &Theme) -> AnyElement {
    div()
        .relative()
        .size_full()
        .rounded(round)
        .bg(th.c.secondary_fill)
        // GPUI paints a cover-fit image past its box: the box clips it, square, as its masks have no corners.
        .when(matches!(fit, ObjectFit::Cover), |d| d.overflow_hidden())
        .child(crate::ui::picture::picture(src_of(a), bw, bh, fit).size_full().rounded(round).when(hidden, |i| i.opacity(0.)))
        .into_any_element()
}

/// The pictures' grid: two side by side, three as one large and two small, more in two columns of squares.
fn tiles(list: &[&Attachment], place: &Place, th: &Theme, cx: &App) -> AnyElement {
    // The grid is max-w-full: in a preview it takes what the card leaves (a 360 px list, its padding, the avatar).
    let w = if place.compact { 286f32 } else { 360f32 };
    let gap = 3f32;
    let tile = |a: &Attachment, tw: f32, th_: f32, cx: &App| {
        let hidden = is_spoiler(&a.filename) && !revealed(place, &a.id, cx);
        div()
            .relative()
            .w(px(tw))
            .h(px(th_))
            .child(div().id(SharedString::from(format!("tile-{}", a.id))).size_full().cursor_pointer().on_click(opens(place, a)).on_mouse_down(gpui::MouseButton::Right, crate::chat::default_menu::media_menu(place.entity.clone(), false, src_of(a))).child(picture(a, ObjectFit::Cover, px(4.), hidden, (tw, th_), th)))
            .when(hidden, |d| d.child(cover(place, &a.id, px(4.))))
    };
    let grid = match list.len() {
        2 => {
            let h = w / 2. * 1.15;
            let tw = (w - gap) / 2.;
            div().flex().gap(px(gap)).child(tile(list[0], tw, h, cx)).child(tile(list[1], tw, h, cx))
        }
        3 => {
            let h = w / 3. * 2.1;
            let big = (w - gap) * 2. / 3.;
            let small = w - gap - big;
            let half = (h - gap) / 2.;
            div().flex().gap(px(gap)).child(tile(list[0], big, h, cx)).child(div().flex().flex_col().gap(px(gap)).child(tile(list[1], small, half, cx)).child(tile(list[2], small, half, cx)))
        }
        _ => {
            let tw = (w - gap) / 2.;
            let mut col = div().flex().flex_col().gap(px(gap));
            for pair in list.chunks(2) {
                let mut row = div().flex().gap(px(gap));
                for a in pair {
                    row = row.child(tile(a, tw, tw, cx));
                }
                col = col.child(row);
            }
            col
        }
    };
    div().w(px(w)).max_w_full().rounded(radius::CARD).shadow(th.shadow.raised.clone()).child(grid).into_any_element()
}

/// A file's card: its icon, name, size and kind, and the download mark; a click opens it.
fn file_card(a: &Attachment, name: &str, hidden: bool, place: &Place, th: &Theme) -> AnyElement {
    let k = file_kind(name);
    let size = if k.is_empty() { chat_file_size(a.size_bytes) } else { tv("chat_file_size_kind", &[("size", chat_file_size(a.size_bytes).into()), ("kind", k.into())]) };
    let src = src_of(a);
    div()
        .relative()
        .w(px(300.))
        .max_w_full()
        .child(
            div()
                .id(SharedString::from(format!("file-{}", a.id)))
                .flex()
                .items_center()
                .gap(px(10.))
                .p(px(10.))
                .rounded(radius::CARD)
                .bg(th.c.card)
                .shadow(th.shadow.raised.clone())
                .hover(|s| s.shadow(th.shadow.lifted.clone()))
                .cursor_pointer()
                .on_click(move |_, _, cx| cx.open_url(&src))
                .when(hidden, |d| d.opacity(0.))
                .child(div().size(px(40.)).flex_none().rounded(radius::ROW).bg(th.c.secondary_fill).flex().items_center().justify_center().child(ui::lucide("file-text", 20., th.c.accent_text)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(div().truncate().text_size(px(13.5)).line_height(relative(1.25)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(name.to_string()))
                        .child(div().text_size(px(11.5)).line_height(relative(1.25)).text_color(th.c.ink2).child(size)),
                )
                .child(div().mr(px(4.)).child(ui::lucide("download", 16., th.c.ink2))),
        )
        .when(hidden, |d| d.child(cover(place, &a.id, radius::CARD)))
        .into_any_element()
}

/// MessageAttachments, as one column under the message's text.
/// A default sticker's picture for the theme's background: its SVG, by its file's name (the API serves it, kept an hour),
/// which picture rasters with resvg. resvg doesn't play CSS animations, so it's the sticker's still pose.
pub fn default_sticker_src(id: &str, th: &Theme) -> String {
    let theme = match th.mode {
        crate::theme::Mode::Dark => "dark",
        crate::theme::Mode::Light => "light",
    };
    format!("{}/stickers/{id}/{theme}.svg", crate::common::host_url())
}

pub fn attachments(m: &GatewayMessage, place: &Place, th: &Theme, cx: &App) -> Option<AnyElement> {
    let atts: Vec<&Attachment> = m.attachments.iter().flatten().collect();
    if m.kind == kind::VOICE {
        return Some(match atts.iter().find(|a| a.content_type.starts_with("audio/")) {
            Some(a) if a.deleted_at.is_none() => voice_note(a, th),
            _ => div()
                .h(px(48.))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(16.))
                .rounded(px(18.))
                .border_1()
                .border_dashed()
                .border_color(th.c.line)
                .text_color(th.c.ink2)
                .child(div().opacity(0.6).child(ui::lucide("trash-2", 16., th.c.ink2)))
                .child(div().text_size(px(12.)).italic().child(t("chat_voice_note_deleted")))
                .into_any_element(),
        });
    }
    if let Some(id) = m.default_sticker_id.as_ref() {
        return Some(crate::ui::picture::picture(default_sticker_src(id, th), 136., 136., ObjectFit::Contain).size(px(136.)).object_fit(ObjectFit::Contain).into_any_element());
    }
    if let Some(sticker) = m.sticker_attachment_id.as_ref() {
        return Some(crate::ui::picture::picture(format!("{}/attachments/{sticker}", crate::common::host_url()), 136., 136., ObjectFit::Contain).size(px(136.)).object_fit(ObjectFit::Contain).into_any_element());
    }
    if atts.is_empty() {
        return None;
    }
    let (max_w, max_h) = if place.compact { (320., 240.) } else { (360., 380.) };
    let pictures: Vec<&Attachment> = atts.iter().copied().filter(|a| a.content_type.starts_with("image/") && !a.pending && a.deleted_at.is_none()).collect();
    let tiled = if pictures.len() >= 2 { pictures } else { vec![] };
    let mut col = div().flex().flex_col().gap(px(4.)).max_w_full();
    if !tiled.is_empty() {
        col = col.child(tiles(&tiled, place, th, cx));
    }
    for a in atts {
        if tiled.iter().any(|t| t.id == a.id) {
            continue;
        }
        let name = display_name(&a.filename);
        let hidden = is_spoiler(&a.filename) && !revealed(place, &a.id, cx);
        if a.deleted_at.is_some() {
            let w = (a.width.map(f64::from).unwrap_or(200.)).min(max_w) as f32;
            let h = (a.height.map(f64::from).unwrap_or(48.)).min(max_h) as f32;
            col = col.child(
                div()
                    .w(px(w))
                    .h(px(h))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .rounded(radius::CARD)
                    .border_1()
                    .border_dashed()
                    .border_color(th.c.line)
                    .text_color(th.c.ink2)
                    .child(div().opacity(0.6).child(ui::lucide("trash-2", 18., th.c.ink2)))
                    .child(div().text_size(px(12.)).child(t("chat_attachment_deleted"))),
            );
        } else if a.content_type.starts_with("image/") {
            let (w, h) = box_of(a, max_w, max_h);
            col = col.child(
                div()
                    .relative()
                    .w(px(w))
                    .h(px(h))
                    .max_w_full()
                    .rounded(radius::CARD)
                    .bg(th.c.sunk)
                    .shadow(th.shadow.raised.clone())
                    .child(div().id(SharedString::from(format!("pic-{}", a.id))).size_full().cursor_pointer().on_click(opens(place, a)).on_mouse_down(gpui::MouseButton::Right, crate::chat::default_menu::media_menu(place.entity.clone(), false, src_of(a))).child(picture(a, ObjectFit::Contain, radius::CARD, hidden, (w, h), th)))
                    .when(hidden, |d| d.child(cover(place, &a.id, radius::CARD))),
            );
        } else if a.content_type.starts_with("video/") {
            let (w, h) = box_of(a, max_w, max_h);
            let src = src_of(a);
            col = col.child(
                div()
                    .relative()
                    .w(px(w))
                    .h(px(h))
                    .max_w_full()
                    .rounded(radius::CARD)
                    .bg(gpui::black())
                    .shadow(th.shadow.raised.clone())
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(gpui::MouseButton::Right, crate::chat::default_menu::media_menu(place.entity.clone(), true, src.clone()))
                    .child(play_button(format!("video-{}", a.id), 48., 22., src, th))
                    .when(hidden, |d| d.child(cover(place, &a.id, radius::CARD))),
            );
        } else if a.content_type.starts_with("audio/") {
            col = col.child(div().relative().max_w(px(350.)).child(audio_file(a, &name, th)).when(hidden, |d| d.child(cover(place, &a.id, px(18.)))));
        } else {
            col = col.child(file_card(a, &name, hidden, place, th));
        }
    }
    Some(col.into_any_element())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_kinds_and_boxes() {
        assert_eq!(display_name("SPOILER_SPOILER_cat.png"), "cat.png");
        assert_eq!(display_name("SPOILER_"), "SPOILER_");
        assert_eq!(file_kind("notes.tar.gz"), "GZ");
        assert_eq!(file_kind(".env"), "");
        let a = Attachment { width: Some(1920), height: Some(1080), ..Default::default() };
        assert_eq!(box_of(&a, 360., 380.), (360., 203.));
        let b = Attachment::default();
        assert_eq!(box_of(&b, 360., 380.), (360., 380.));
    }
}
