//! MessageAttachments: a message's voice note, sticker or files. Pictures and videos fit in 360 × 380; two pictures
//! or more tile as one grid, each cropped to its tile; a SPOILER_ file hides under a cover until a click.
//!
//! A voice note plays in the app (chat/voice_notes.rs); an audio file's and a video's play buttons still hand the file to
//! the system.
use gpui::{AppContext as _, AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement, SharedString, StatefulInteractiveElement, Styled, StyledImage, div,  prelude::FluentBuilder, px, relative};

use crate::motion::Moving;
use crate::chat::embeds::Place;
use crate::chat::model::{Attachment, GatewayMessage, kind};
use crate::i18n::{chat_file_size, t, tv};
use crate::theme::{Theme, radius};
use crate::ui::{self, LitHover};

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
    if a.sealed.is_some() {
        return crate::e2e::decrypted::src_of(&a.id);
    }
    format!("{}{}", crate::common::host_url(), a.url.clone().unwrap_or_else(|| format!("/attachments/{}", a.id)))
}

fn revealed(place: &Place, id: &str, _: &App) -> bool {
    place.seen.revealed.contains(&format!("{}:att-{id}", place.message))
}

fn cover(place: &Place, id: &str, round: gpui::Pixels) -> AnyElement {
    crate::chat::embeds::spoiler_cover(place, &format!("att-{id}"), round)
}

/// The author's name as a voice note's bar shows it: "" for one the app doesn't know.
fn author_of(m: &GatewayMessage) -> String {
    if let Some(u) = &m.user {
        return u.name().to_string();
    }
    m.webhook_author.as_ref().and_then(|w| w.get("username")).and_then(|u| u.as_str()).unwrap_or_default().to_string()
}

/// The room's name, "" where there's none (a conversation), `None` for a room the app doesn't know.
fn room_name(place: &Place, cx: &App) -> Option<String> {
    let Some(room) = place.room else { return Some(String::new()) };
    let st = &crate::store::store(cx).read(cx).state;
    st.spaces.iter().flat_map(|s| s.rooms.iter()).find(|r| r.id == room).map(|r| r.name.clone())
}

/// VoiceNotePlayer: play or pause, the note's bars (lit up to where it is, a press on them seeks), its time, and its
/// speed, which a click steps on. Its bars are made up from its URL until its analysis is in. A message's preview (the
/// pins, the search results, a thread) has the chat's player, menu and speed included, as MessageAttachments draws it
/// without `compact` there too: only Settings' list of files has the compact one.
fn voice_note(a: &Attachment, m: &GatewayMessage, place: &Place, th: &Theme, cx: &App) -> AnyElement {
    use crate::chat::voice_notes as vn;
    let src = src_of(a);
    let id = a.id.clone();
    let now = vn::note().filter(|n| n.attachment_id == id);
    let analysis = vn::analysis(&id, &src, vn::BAR_COUNT);
    let bars = analysis.as_ref().map(|a| a.bars.clone()).unwrap_or_else(|| crate::audio::decode::fallback_bars(&src, vn::BAR_COUNT));
    let duration = now.as_ref().filter(|n| n.duration > 0.).map(|n| n.duration).or(analysis.as_ref().map(|a| a.duration)).unwrap_or(0.);
    let playing = now.as_ref().is_some_and(|n| n.playing);
    let current = now.as_ref().map(|n| n.current).unwrap_or(0.);
    let progress = if duration > 0. { current / duration } else { 0. };
    let lit = playing || current > 0.;
    let author = author_of(m);
    let channel = room_name(place, cx);
    let play = {
        let (id, src, author, channel, link) = (id.clone(), src.clone(), author.clone(), channel.clone(), place.link.clone());
        move |at: Option<f64>| vn::play(&id, &src, &author, channel.as_deref(), None, link.clone(), at)
    };
    let size = 34.;
    let button = {
        let play = play.clone();
        div()
            .id(SharedString::from(format!("vn-{}", a.id)))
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
            .tooltip(ui::tooltip::tip(if playing { t("media_pause") } else { t("media_play") }, None))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                play(None);
            })
            .child(ui::lucide(if playing { "pause-filled" } else { "play-filled" }, 16., th.c.on_accent))
    };
    // The line seeks where it's pressed, from its own bounds.
    let bounds = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::<gpui::Pixels>::default()));
    let mut line = div()
        .id(SharedString::from(format!("vn-line-{}", a.id)))
        .relative()
        .flex()
        .flex_1()
        .min_w_0()
        .h(px(24.))
        .items_center()
        .gap(px(2.))
        .rounded(px(6.))
        .cursor_pointer()
        .child({
            let bounds = bounds.clone();
            gpui::canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().size_full()
        })
        .on_mouse_down(gpui::MouseButton::Left, {
            let play = play.clone();
            move |ev, _, cx| {
                cx.stop_propagation();
                if duration <= 0. {
                    return;
                }
                let b = bounds.get();
                let ratio = (f32::from(ev.position.x - b.origin.x) / f32::from(b.size.width).max(1.)).clamp(0., 1.) as f64;
                play(Some(ratio * duration));
            }
        });
    let n = bars.len().max(1);
    for (i, h) in bars.iter().enumerate() {
        let on = i as f64 / n as f64 <= progress && lit;
        line = line.child(div().flex_1().min_h(px(4.)).h(relative(*h)).rounded_full().bg(th.c.accent_text).opacity(if on { 1. } else { 0.3 }));
    }
    let time = div().flex_none().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(crate::audio::decode::format_duration(if lit { current } else { duration }));
    let mut player = div().bg(th.c.card).shadow(th.shadow.raised.clone()).flex().items_center().child(button).child(line).child(time);
    // A right-click offers its play button and its speed, as their buttons do (#445). Speed keeps the menu open, so each
    // press steps to the next.
    {
        let (id, play) = (id.clone(), play.clone());
        player = player.on_mouse_down(
            gpui::MouseButton::Right,
            crate::chat::context_menus::on_right_click(place.entity.clone(), move |_, _, _| {
                use crate::chat::context_menus::Item;
                let playing = vn::note().is_some_and(|n| n.attachment_id == id && n.playing);
                let (play, rid) = (play.clone(), id.clone());
                let rate = vn::rate_of(&id);
                vec![vec![
                    Item::new(if playing { "pause" } else { "play" }, t(if playing { "media_pause" } else { "media_play" }), move |_, _, _| play(None)),
                    Item::new("gauge", tv("media_playback_speed", &[("rate", crate::i18n::Arg::Num(rate as f64))]), move |_, _, _| vn::cycle_rate(&rid)).keeps_open(),
                ]]
            }),
        );
    }
    player = player.w(px(300.)).max_w_full().gap(px(10.)).rounded(px(18.)).py(px(7.)).pl(px(7.)).pr(px(10.));
    let rate = vn::rate_of(&id);
    let hover = th.c.hover;
    let hover_ink = th.c.ink;
    let rid = id.clone();
    player = player.child(
        div()
            .id(SharedString::from(format!("vn-rate-{}", a.id)))
            .flex_none()
            .h(px(22.))
            .px(px(6.))
            .flex()
            .items_center()
            .rounded(radius::CHIP)
            .cursor_pointer()
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(th.c.ink2)
            .lit_hover(move |s| s.bg(hover).text_color(hover_ink))
            .tooltip(ui::tooltip::tip(tv("media_playback_speed", &[("rate", crate::i18n::Arg::Num(rate as f64))]), None))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                vn::cycle_rate(&rid);
            })
            .child(tv("media_playback_rate", &[("rate", crate::i18n::Arg::Num(rate as f64))])),
    );
    player.into_any_element()
}

/// AudioFilePlayer: the file's mark, its name (a click opens it, or saves a decrypted one: `name_click`) and size; then
/// play or pause, its 80 bars (lit up to where it is, a press on them seeks), how far it is of how long, its speed and
/// the volume. It plays in the app, as a voice note does, its name in the playback bar.
fn audio_file(a: &Attachment, name: &str, m: &GatewayMessage, place: &Place, th: &Theme, cx: &App) -> AnyElement {
    use crate::chat::voice_notes as vn;
    const BARS: usize = 80;
    let src = src_of(a);
    let id = a.id.clone();
    let now = vn::note().filter(|n| n.attachment_id == id);
    let analysis = vn::analysis(&id, &src, BARS);
    let bars = analysis.as_ref().map(|a| a.bars.clone()).unwrap_or_else(|| crate::audio::decode::fallback_bars(&src, BARS));
    let duration = now.as_ref().filter(|n| n.duration > 0.).map(|n| n.duration).or(analysis.as_ref().map(|a| a.duration)).unwrap_or(0.);
    let playing = now.as_ref().is_some_and(|n| n.playing);
    let current = now.as_ref().map(|n| n.current).unwrap_or(0.);
    let progress = if duration > 0. { current / duration } else { 0. };
    let lit = playing || current > 0.;
    let author = author_of(m);
    let channel = room_name(place, cx);
    let play = {
        let (id, src, author, channel, name, link) = (id.clone(), src.clone(), author.clone(), channel.clone(), name.to_string(), place.link.clone());
        move |at: Option<f64>| vn::play(&id, &src, &author, channel.as_deref(), Some(&name), link.clone(), at)
    };
    let button = {
        let play = play.clone();
        div()
            .id(SharedString::from(format!("af-{}", a.id)))
            .size(px(30.))
            .flex_none()
            .rounded_full()
            .bg(th.c.accent)
            .shadow(th.shadow.control.clone())
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.opacity(0.94))
            .tooltip(ui::tooltip::tip(if playing { t("media_pause") } else { t("media_play") }, None))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                play(None);
            })
            .child(ui::lucide(if playing { "pause-filled" } else { "play-filled" }, 14., th.c.on_accent))
    };
    let bounds = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::<gpui::Pixels>::default()));
    let mut line = div()
        .id(SharedString::from(format!("af-line-{}", a.id)))
        .relative()
        .flex()
        .flex_1()
        .min_w_0()
        .h(px(24.))
        .items_center()
        .gap(px(1.))
        .rounded(px(6.))
        .cursor_pointer()
        .child({
            let bounds = bounds.clone();
            gpui::canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().size_full()
        })
        .on_mouse_down(gpui::MouseButton::Left, {
            let play = play.clone();
            move |ev, _, cx| {
                cx.stop_propagation();
                if duration <= 0. {
                    return;
                }
                let b = bounds.get();
                let ratio = (f32::from(ev.position.x - b.origin.x) / f32::from(b.size.width).max(1.)).clamp(0., 1.) as f64;
                play(Some(ratio * duration));
            }
        });
    let n = bars.len().max(1);
    for (i, h) in bars.iter().enumerate() {
        let on = i as f64 / n as f64 <= progress && lit;
        line = line.child(div().flex_1().min_h(px(2.)).h(relative(*h)).rounded_full().bg(th.c.accent_text).opacity(if on { 1. } else { 0.3 }));
    }
    let times = format!("{}/{}", crate::audio::decode::format_duration(if lit { current } else { 0. }), crate::audio::decode::format_duration(duration));
    let rate = vn::rate_of(&id);
    let (hover, hover_ink) = (th.c.hover, th.c.ink);
    let rid = id.clone();
    let rate_button = div()
        .id(SharedString::from(format!("af-rate-{}", a.id)))
        .flex_none()
        .h(px(22.))
        .px(px(6.))
        .flex()
        .items_center()
        .rounded(radius::CHIP)
        .cursor_pointer()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(th.c.ink2)
        .lit_hover(move |s| s.bg(hover).text_color(hover_ink))
        .tooltip(ui::tooltip::tip(tv("media_playback_speed", &[("rate", crate::i18n::Arg::Num(rate as f64))]), None))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            vn::cycle_rate(&rid);
        })
        .child(tv("media_playback_rate", &[("rate", crate::i18n::Arg::Num(rate as f64))]));
    let volume = ui::volume::volume_control(&format!("af-volume-{}", a.id), vn::volume(), 96., std::rc::Rc::new(|v, _, _| vn::set_volume(v)), cx);
    // A right-click offers its play button, its link and its download, as its play button and its name do (#445); a
    // decrypted file has no link to hand out (Review Focus 6), and its download saves its bytes.
    let menu = {
        let (id, play, src) = (id.clone(), play.clone(), src.clone());
        let save = a.sealed.as_ref().map(|sealed| std::rc::Rc::new(save_sealed(sealed, place)));
        crate::chat::context_menus::on_right_click(place.entity.clone(), move |_, _, _| {
            use crate::chat::context_menus::Item;
            let playing = vn::note().is_some_and(|n| n.attachment_id == id && n.playing);
            let play = play.clone();
            let mut items = vec![Item::new(if playing { "pause" } else { "play" }, t(if playing { "media_pause" } else { "media_play" }), move |_, _, _| play(None))];
            match save.clone() {
                Some(save) => items.push(Item::new("download", t("shell_menu_download"), move |_, window, cx| save(&gpui::ClickEvent::default(), window, cx))),
                None => {
                    let open = src.clone();
                    items.push(Item::copy("link", t("shell_menu_copy_link"), src.clone()));
                    items.push(Item::new("download", t("shell_menu_download"), move |_, _, cx| cx.open_url(&open)));
                }
            }
            vec![items]
        })
    };
    div()
        .on_mouse_down(gpui::MouseButton::Right, menu)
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
                        .child({
                            let name_el = div()
                                .id(SharedString::from(format!("af-name-{}", a.id)))
                                .truncate()
                                .text_size(px(13.5))
                                .line_height(relative(1.25))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.c.ink)
                                .cursor_pointer()
                                .map(|d| match name_click(a) {
                                    NameClick::Save(sealed) => d.on_click(save_sealed(sealed, place)),
                                    NameClick::Open(src) => d.on_click(move |_, _, cx| cx.open_url(&src)),
                                })
                                .child(name.to_string());
                            // An <a>: the base layer underlines it. A decrypted file's is a button, underlined under the
                            // pointer alone.
                            if a.sealed.is_some() { name_el.lit_hover(|s| s.underline()).into_any_element() } else { name_el.underline().into_any_element() }
                        })
                        .child(div().text_size(px(11.5)).line_height(relative(1.25)).text_color(th.c.ink2).child(crate::i18n::format_file_size(a.size_bytes))),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(button)
                .child(line)
                .child(div().flex_none().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(times))
                .child(rate_button)
                .child(volume),
        )
        .into_any_element()
}

/// What a click on an audio file's name does, as AudioFilePlayer's name: a decrypted file's is a button that saves its
/// bytes (saveFile), as nothing can open its `sealed:` source; any other's is an <a> that opens the file at its URL.
#[derive(Debug, PartialEq)]
enum NameClick<'a> {
    Save(&'a crate::chat::model::SealedAttachment),
    Open(String),
}

fn name_click(a: &Attachment) -> NameClick<'_> {
    match a.sealed.as_deref() {
        Some(sealed) => NameClick::Save(sealed),
        None => NameClick::Open(src_of(a)),
    }
}

/// A Space's sticker's picture, as the API serves its attachment.
fn sticker_src(attachment: &str) -> String {
    format!("{}/attachments/{attachment}", crate::common::host_url())
}

/// What a Space's sticker's click does, as its menu's View: ImagePreview of its picture, with no name and no size
/// (onPreview of its URL alone).
pub(crate) fn sticker_view(attachment: &str) -> crate::chat::default_menu::Lead {
    crate::chat::default_menu::Lead::View { src: sticker_src(attachment), alt: String::new(), size: None }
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

/// A picture's right-click (#445): View first, as its click, then the default menu's items; a conversation's picture
/// only once this device opened it, which then offers Copy image alone, as bytes (data-decrypted). Its thumbnail meanwhile
/// is a picture with nothing to offer (leftToDefault: no menu at all), and what shows without one is the message's.
/// Under its spoiler's cover it has none (inert), and the message's own menu opens.
fn picture_menu(place: &Place, a: &Attachment, hidden: bool) -> impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut App) + 'static {
    use crate::chat::default_menu::{Lead, Media, MenuTarget, target_menu};
    let (entity, src, alt) = (place.entity.clone(), src_of(a), display_name(&a.filename));
    let size = a.width.zip(a.height).map(|(w, h)| (w as f32, h as f32));
    let sealed = a.sealed.as_ref().map(|s| (s.file.id.clone(), sealed_thumbnail(s).is_some()));
    move |ev, window, cx| {
        if hidden {
            return;
        }
        if let Some((id, thumbnail)) = &sealed {
            if !matches!(crate::e2e::decrypted::state(id), Some(crate::e2e::decrypted::State::Ready { image: Some(_), .. })) {
                if *thumbnail {
                    cx.stop_propagation();
                }
                return;
            }
        }
        let target = MenuTarget { media: Some(Media { video: false, src: src.clone(), decrypted: sealed.is_some() }), lead: Some(Lead::View { src: src.clone(), alt: alt.clone(), size }), ..Default::default() };
        target_menu(entity.clone(), target)(ev, window, cx)
    }
}

/// A conversation's picture's thumbnail, the one inside its message: a JPEG or a PNG whose header says 320 px a side at
/// most.
fn sealed_thumbnail(sealed: &crate::chat::model::SealedAttachment) -> Option<std::sync::Arc<gpui::Image>> {
    let bytes = sealed.file.thumbnail.as_deref().and_then(crate::e2e::cbor::canonical_bytes).filter(|b| crate::e2e::files::thumbnail_drawn(b))?;
    let fmt = if crate::e2e::files::sniff_type(&bytes) == "image/png" { gpui::ImageFormat::Png } else { gpui::ImageFormat::Jpeg };
    Some(std::sync::Arc::new(gpui::Image::from_bytes(fmt, bytes)))
}

fn picture(a: &Attachment, fit: ObjectFit, round: gpui::Pixels, hidden: bool, (bw, bh): (f32, f32), th: &Theme) -> AnyElement {
    if let Some(sealed) = a.sealed.as_ref() {
        return sealed_picture(sealed, fit, round, hidden, (bw, bh), th);
    }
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

/// What a sealed file's failure says (SealedFile's failure): altered, a download that failed, or unavailable.
fn sealed_failure(reason: crate::e2e::files::FileFailure) -> String {
    use crate::e2e::files::FileFailure::*;
    t(match reason {
        Hash => "e2e_file_altered",
        Download => "e2e_file_download_failed",
        _ => "e2e_file_unavailable",
    })
}

/// A conversation's picture (SealedFile): opened by itself as it shows, its thumbnail meanwhile (the one inside its
/// message, a JPEG or a PNG whose header says 320 px a side at most), then the picture its own bytes are; a failure says
/// why. Bytes that aren't a picture's are no picture.
fn sealed_picture(sealed: &crate::chat::model::SealedAttachment, fit: ObjectFit, round: gpui::Pixels, hidden: bool, (bw, bh): (f32, f32), th: &Theme) -> AnyElement {
    use crate::e2e::decrypted::{State, open, state};
    open(&sealed.openable());
    let base = div().relative().size_full().rounded(round).bg(th.c.secondary_fill).when(matches!(fit, ObjectFit::Cover), |d| d.overflow_hidden());
    match state(&sealed.file.id) {
        Some(State::Ready { image: Some(image), .. }) => base.child(crate::ui::picture::picture_bytes(image, bw, bh, fit).size_full().rounded(round).when(hidden, |i| i.opacity(0.))).into_any_element(),
        Some(State::Failed(reason)) => base.flex().items_center().justify_center().p(px(12.)).text_center().text_size(px(12.5)).text_color(th.c.ink2).child(sealed_failure(reason)).into_any_element(),
        Some(State::Ready { image: None, .. }) => base.flex().items_center().justify_center().text_size(px(12.5)).text_color(th.c.ink2).child(t("e2e_file_unavailable")).into_any_element(),
        _ => {
            match sealed_thumbnail(sealed) {
                Some(image) => base.child(crate::ui::picture::picture_bytes(image, bw, bh, fit).size_full().rounded(round).opacity(if hidden { 0. } else { 0.6 })).into_any_element(),
                None => base.flex().items_center().justify_center().child(ui::spinner(SharedString::from(format!("sealed-{}", sealed.file.id)), 18., th.c.line, th.c.ink2)).into_any_element(),
            }
        }
    }
}

/// A conversation's file to save (SealedFile's "file"): opened on a click, then saved to the Downloads folder as its
/// cleaned name, never opened; the card says how far it is or why it failed.
fn save_sealed(sealed: &crate::chat::model::SealedAttachment, place: &Place) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut App) + 'static {
    let (file, name, entity) = (sealed.openable(), sealed.file.name.clone(), place.entity.clone());
    move |_, _, cx| {
        let (file, name, entity) = (file.clone(), name.clone(), entity.clone());
        cx.spawn(async move |cx| {
            let saved = cx
                .background_spawn(async move {
                    let bytes = crate::e2e::decrypted::bytes_blocking(&file).map_err(|r| sealed_failure(r))?;
                    let dir = dirs::download_dir().unwrap_or_else(std::env::temp_dir);
                    let mut path = dir.join(&name);
                    let (stem, ext) = match name.rsplit_once('.') {
                        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
                        _ => (name.clone(), String::new()),
                    };
                    let mut n = 1;
                    while path.exists() {
                        path = dir.join(format!("{stem} ({n}){ext}"));
                        n += 1;
                    }
                    std::fs::write(&path, bytes.as_ref()).map_err(|e| e.to_string())?;
                    Ok::<_, String>(path)
                })
                .await;
            let _ = entity.update(cx, |this, cx| match saved {
                Ok(path) => cx.reveal_path(&path),
                Err(words) => this.toast(words, crate::ui::toast::Kind::Error, cx),
            });
        })
        .detach();
    }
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
            .child(div().id(SharedString::from(format!("tile-{}", a.id))).size_full().cursor_pointer().on_click(opens(place, a)).on_mouse_down(gpui::MouseButton::Right, picture_menu(place, a, hidden)).child(picture(a, ObjectFit::Cover, px(4.), hidden, (tw, th_), th)))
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
                .map(|d| match a.sealed.as_ref() {
                    Some(sealed) => d.on_click(save_sealed(sealed, place)),
                    // Its menu opens it and copies its link, as its card's link does (#445); a conversation's file, saved
                    // as bytes and never opened (Review Focus 6), has none.
                    None => {
                        let (open, link) = (src.clone(), src.clone());
                        d.on_mouse_down(
                            gpui::MouseButton::Right,
                            crate::chat::context_menus::on_right_click(place.entity.clone(), move |_, _, _| {
                                let open = open.clone();
                                vec![vec![
                                    crate::chat::context_menus::Item::new("external-link", t("shell_menu_open"), move |_, _, cx| cx.open_url(&open)),
                                    crate::chat::context_menus::Item::copy("link", t("shell_menu_copy_link"), link.clone()),
                                ]]
                            }),
                        )
                        .on_click(move |_, _, cx| cx.open_url(&src))
                    }
                })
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
pub fn attachments(m: &GatewayMessage, place: &Place, th: &Theme, cx: &App) -> Option<AnyElement> {
    let atts: Vec<&Attachment> = m.attachments.iter().flatten().collect();
    if m.kind == kind::VOICE {
        return Some(match atts.iter().find(|a| a.content_type.starts_with("audio/")) {
            // Its upload under way: the player's shape, pulsing, and "Sending…".
            Some(a) if a.pending => {
                let pulse = |d: Div, id: &'static str| d.moving(id, gpui::Animation::new(std::time::Duration::from_millis(2000)).repeat(), |d, t| d.opacity(1. - 0.5 * (1. - (2. * t - 1.).abs())));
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
                    .child(pulse(div().size(px(34.)).flex_none().rounded_full().bg(th.c.secondary_fill), "vn-sending-dot"))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .gap(px(6.))
                            .child(pulse(div().h(px(20.)).rounded(px(4.)).bg(th.c.secondary_fill), "vn-sending-bar"))
                            .child(div().text_size(px(11.)).text_color(th.c.ink2).child(t("chat_voice_note_sending"))),
                    )
                    .into_any_element()
            }
            Some(a) if a.deleted_at.is_none() => voice_note(a, m, place, th, cx),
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
    // One of the default stickers: its own animated picture, for the theme. Its right-click copies its name (#445).
    if let Some(id) = m.default_sticker_id.as_ref() {
        let (entity, sticker) = (place.entity.clone(), id.clone());
        let menu = move |ev: &gpui::MouseDownEvent, window: &mut gpui::Window, cx: &mut App| {
            // Its picture has nothing of the message's (leftToDefault), and only its name, when it has one; its box while
            // it loads, or once it's given up, is the message's.
            let Some(name) = crate::chat::default_stickers::drawn_name(&sticker) else { return };
            if name.is_empty() {
                cx.stop_propagation();
                return;
            }
            crate::chat::default_menu::target_menu(entity.clone(), crate::chat::default_menu::MenuTarget { sticker: Some((name, None)), ..Default::default() })(ev, window, cx)
        };
        return Some(div().flex_none().on_mouse_down(gpui::MouseButton::Right, menu).child(crate::chat::default_stickers::sticker_image(id, 136., th)).into_any_element());
    }
    // A Space's sticker: its click shows it whole, as its right-click's View does, and its right-click offers View, its
    // name and its Space (while it's one of the user's Spaces'), then its picture's items (#445).
    if let Some(sticker) = m.sticker_attachment_id.as_ref() {
        let src = sticker_src(sticker);
        let (entity, attachment, shown) = (place.entity.clone(), sticker.clone(), src.clone());
        let menu = move |ev: &gpui::MouseDownEvent, window: &mut gpui::Window, cx: &mut App| {
            use crate::chat::default_menu::{Media, MenuTarget, target_menu};
            let found = crate::chat::context_menus::sticker_of(&attachment, &crate::store::store(cx).read(cx).state.stickers).filter(|(name, _)| !name.is_empty());
            let target = MenuTarget { media: Some(Media { video: false, src: shown.clone(), decrypted: false }), lead: Some(sticker_view(&attachment)), sticker: found.map(|(name, space)| (name, Some(space))), ..Default::default() };
            target_menu(entity.clone(), target)(ev, window, cx)
        };
        let (view, clicked) = (place.entity.clone(), sticker.clone());
        return Some(
            div()
                .id(SharedString::from(format!("sticker-{}", m.id)))
                .size(px(136.))
                .flex_none()
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    if let crate::chat::default_menu::Lead::View { src, alt, size } = sticker_view(&clicked) {
                        let _ = view.update(cx, |this, cx| this.open_preview(src, alt, size, cx));
                    }
                })
                .on_mouse_down(gpui::MouseButton::Right, menu)
                .child(crate::ui::picture::picture(src, 136., 136., ObjectFit::Contain).size(px(136.)).object_fit(ObjectFit::Contain))
                .into_any_element(),
        );
    }
    if atts.is_empty() {
        return None;
    }
    let (max_w, max_h) = if place.compact { (320., 240.) } else { (360., 380.) };
    let pictures: Vec<&Attachment> = atts.iter().copied().filter(|a| crate::settings::files::is_image(&a.content_type) && !a.pending && a.deleted_at.is_none()).collect();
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
        } else if crate::settings::files::is_image(&a.content_type) {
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
                    .child(div().id(SharedString::from(format!("pic-{}", a.id))).size_full().cursor_pointer().on_click(opens(place, a)).on_mouse_down(gpui::MouseButton::Right, picture_menu(place, a, hidden)).child(picture(a, ObjectFit::Contain, radius::CARD, hidden, (w, h), th)))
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
                    .on_mouse_down(gpui::MouseButton::Right, crate::chat::default_menu::media_menu(place.entity.clone(), true, src.clone()))
                    // preload's default: its first picture loads as it shows.
                    .child(crate::media::element::video(crate::media::element::VideoSpec { key: format!("file-{}", a.id), url: src, poster: None, preload: !hidden && a.sealed.is_none(), muted: false, fit: ObjectFit::Contain, radius: radius::CARD, size: (w, h) }, false, th, cx))
                    .when(hidden, |d| d.child(cover(place, &a.id, radius::CARD))),
            );
        } else if a.content_type.starts_with("audio/") {
            col = col.child(div().relative().max_w(px(350.)).child(audio_file(a, &name, m, place, th, cx)).when(hidden, |d| d.child(cover(place, &a.id, px(18.)))));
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

    /// MessageAttachments draws VoiceNotePlayer without `compact` in the chat and in a message's preview alike (the
    /// pins, the search results, a thread): the player reads nothing of a preview's place, and keeps its menu and speed.
    #[test]
    fn a_previews_voice_note_has_the_chats_player() {
        let file = include_str!("attachments.rs").replace("\r\n", "\n");
        let player = &file[file.find("fn voice_note(").unwrap()..file.find("/// AudioFilePlayer").unwrap()];
        assert!(!player.contains("place.compact"), "a preview's voice note has a player of its own");
        assert!(player.contains("on_right_click("), "the voice note player has no menu");
        assert!(player.contains("vn::cycle_rate("), "the voice note player has no speed");
    }

    /// AudioFilePlayer's name is an <a>, which the base layer underlines, but a decrypted file's: a button, underlined
    /// under the pointer alone (hover:underline).
    #[test]
    fn a_decrypted_audio_files_name_underlines_under_the_pointer_alone() {
        let file = include_str!("attachments.rs").replace("\r\n", "\n");
        let player = &file[file.find("fn audio_file(").unwrap()..file.find("/// A Space's sticker's picture").unwrap()];
        assert!(player.contains("if a.sealed.is_some() { name_el.lit_hover(|s| s.underline()).into_any_element() } else { name_el.underline().into_any_element() }"));
    }

    /// #308: a decrypted audio file's name saves its bytes, as AudioFilePlayer's button does (saveFile): its `sealed:`
    /// source is nothing a click could open. Any other's opens the file at its URL, as its <a> does.
    #[test]
    fn a_decrypted_audio_files_name_saves_it() {
        let file = crate::e2e::files::ShownFile { id: "f".into(), key: "k".into(), sha256: "h".into(), name: "song.ogg".into(), said: "audio/ogg".into(), size: 3, width: None, height: None, duration_ms: None, waveform: None, thumbnail: None, thumbnail_ref: None };
        let sealed = Attachment { id: "f".into(), content_type: "audio/ogg".into(), sealed: Some(Box::new(crate::chat::model::SealedAttachment { file, url: None, thumbnail_url: None })), ..Default::default() };
        assert!(matches!(name_click(&sealed), NameClick::Save(s) if s.file.name == "song.ogg"));
        let plain = Attachment { id: "f".into(), content_type: "audio/ogg".into(), url: Some("/attachments/f".into()), ..Default::default() };
        assert_eq!(name_click(&plain), NameClick::Open(format!("{}/attachments/f", crate::common::host_url())));
    }
}
