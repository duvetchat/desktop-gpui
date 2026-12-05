//! ImageCropModal and lib/image-crop.ts: a sheet to pick a picture and frame it, dragged under a frame of the result's
//! aspect and zoomed with the wheel or the slider, then cut to the result's size. An animated GIF or WebP stays
//! animated, made a GIF; anything else becomes a WebP.
use std::cell::Cell;
use std::io::Cursor;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, AppContext, Bounds, Context, FontWeight, InteractiveElement, IntoElement, MouseButton, ObjectFit,
    ParentElement, Pixels, Point, StatefulInteractiveElement, Styled, StyledImage, Window, canvas, div, img,
    prelude::FluentBuilder, px, relative,
};

use super::account::Staged;
use crate::i18n::t;
use crate::shell::AppView;
use crate::theme::theme;
use crate::ui::{self, Size as UiSize, Variant, focus::FocusStop};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

/// The part of an image the frame shows, in the image's own pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crop {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// MAX_UPSCALE: how many pixels of the result one of the image may become at most.
const MAX_UPSCALE: f32 = 4.;
/// WHEEL_SPEED: the zoom's factor per pixel of a wheel's deltaY, as e^(-deltaY/500).
const WHEEL_SPEED: f32 = 1. / 500.;

/// frameSize: the largest frame of the aspect within bounds.
pub fn frame_size(aspect: f32, bounds: Size) -> Size {
    if aspect >= bounds.width / bounds.height {
        Size { width: bounds.width, height: bounds.width / aspect }
    } else {
        Size { width: bounds.height * aspect, height: bounds.height }
    }
}

/// coverCrop: the crop at zoom 1, the most of the image the aspect allows, from its middle.
pub fn cover_crop(image: Size, aspect: f32) -> Crop {
    let width = image.width.min(image.height * aspect);
    let height = width / aspect;
    Crop { x: (image.width - width) / 2., y: (image.height - height) / 2., width, height }
}

/// maxZoom: how far in the editor can zoom for a result of that size; 1 when the image is too small for any zoom.
pub fn max_zoom(image: Size, aspect: f32, output: Size) -> f32 {
    let cover = cover_crop(image, aspect);
    ((cover.width * MAX_UPSCALE) / output.width).min((cover.height * MAX_UPSCALE) / output.height).max(1.)
}

/// zoomOf: 1 for the cover crop, 2 for one half its width.
pub fn zoom_of(crop: Crop, image: Size, aspect: f32) -> f32 {
    if crop.width > 0. { cover_crop(image, aspect).width / crop.width } else { 1. }
}

fn within(crop: Crop, image: Size) -> Crop {
    Crop { x: crop.x.min(image.width - crop.width).max(0.), y: crop.y.min(image.height - crop.height).max(0.), ..crop }
}

/// zoomCrop: the crop at a zoom (1 at least), keeping the image's point at `focus` (fractions of the frame) where it
/// is, as far as the frame can without showing anything outside the image.
pub fn zoom_crop(crop: Crop, image: Size, aspect: f32, zoom: f32, focus: (f32, f32)) -> Crop {
    let cover = cover_crop(image, aspect);
    let width = cover.width / zoom.max(1.);
    let height = cover.height / zoom.max(1.);
    within(Crop { x: crop.x + focus.0 * (crop.width - width), y: crop.y + focus.1 * (crop.height - height), width, height }, image)
}

/// panCrop: the crop moved by dx, dy pixels of the image, as far as its edges let it.
pub fn pan_crop(crop: Crop, image: Size, dx: f32, dy: f32) -> Crop {
    within(Crop { x: crop.x + dx, y: crop.y + dy, ..crop }, image)
}

/// cropView: the image's scale under a frame of that size, and its top-left corner from the frame's.
pub fn crop_view(crop: Crop, frame: Size) -> (f32, f32, f32) {
    let scale = frame.width / crop.width;
    (scale, -crop.x * scale, -crop.y * scale)
}

/// wheelZoom: the zoom after a wheel's deltaY (up zooms in), between 1 and limit.
pub fn wheel_zoom(zoom: f32, delta_y: f32, limit: f32) -> f32 {
    (zoom * (-delta_y * WHEEL_SPEED).exp()).max(1.).min(limit)
}

/// zoomSlider: the slider's position, 0 to 1; each step multiplies the zoom by as much as any other.
pub fn zoom_slider(zoom: f32, limit: f32) -> f32 {
    if limit > 1. { zoom.ln() / limit.ln() } else { 0. }
}

/// sliderZoom: the zoom at a position of the slider.
pub fn slider_zoom(value: f32, limit: f32) -> f32 {
    limit.powf(value)
}

/// What a crop's result is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CropTarget {
    Avatar,
    Banner,
    /// A bot's, in Settings → Applications.
    BotAvatar,
    BotBanner,
    /// A Space's, in its Overview.
    SpaceIcon,
    SpaceBanner,
    /// A new emoji's or sticker's image, in a Space's settings.
    Emoji,
    Sticker,
    /// A webhook's avatar: the one being made, or the one being edited.
    WebhookNew,
    WebhookEdit,
}

pub struct Picked {
    pub bytes: Arc<Vec<u8>>,
    pub filename: String,
    pub image: Arc<gpui::Image>,
    pub size: Size,
}

pub struct ImageCrop {
    pub target: CropTarget,
    pub title: String,
    pub aspect: f32,
    pub round: bool,
    pub output: (u32, u32),
    pub picked: Option<Picked>,
    pub crop: Crop,
    pub drag: Option<(Point<Pixels>, Crop)>,
    pub processing: bool,
    pub error: Option<String>,
    view: Rc<Cell<Bounds<Pixels>>>,
    slider: Rc<Cell<Bounds<Pixels>>>,
    sliding: bool,
}

/// VIEW_WIDTH and FRAME_MARGIN: the editor's width, and the room around its frame.
const VIEW_WIDTH: f32 = 400.;
const FRAME_MARGIN: f32 = 32.;

impl ImageCrop {
    fn frame(&self) -> Size {
        frame_size(self.aspect, Size { width: VIEW_WIDTH - 2. * FRAME_MARGIN, height: 280. })
    }

    fn frame_left(&self) -> f32 {
        (VIEW_WIDTH - self.frame().width) / 2.
    }

    fn limit(&self) -> f32 {
        self.picked.as_ref().map(|p| max_zoom(p.size, self.aspect, Size { width: self.output.0 as f32, height: self.output.1 as f32 })).unwrap_or(1.)
    }
}

fn gpui_format(f: image::ImageFormat) -> Option<gpui::ImageFormat> {
    Some(match f {
        image::ImageFormat::Png => gpui::ImageFormat::Png,
        image::ImageFormat::Jpeg => gpui::ImageFormat::Jpeg,
        image::ImageFormat::Gif => gpui::ImageFormat::Gif,
        image::ImageFormat::WebP => gpui::ImageFormat::Webp,
        image::ImageFormat::Bmp => gpui::ImageFormat::Bmp,
        image::ImageFormat::Tiff => gpui::ImageFormat::Tiff,
        _ => return None,
    })
}

/// The file's picture: its format and size, read from its bytes.
fn read_picture(bytes: &[u8]) -> Option<(gpui::ImageFormat, Size)> {
    let reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let format = gpui_format(reader.format()?)?;
    let (w, h) = reader.into_dimensions().ok()?;
    Some((format, Size { width: w as f32, height: h as f32 }))
}

/// renamed: the file's name with another extension ("image" for a name that is only one).
fn renamed(name: &str, ext: &str) -> String {
    let stem = match name.rfind('.') {
        Some(i) => &name[..i],
        None => name,
    };
    format!("{}.{ext}", if stem.is_empty() { "image" } else { stem })
}

fn cut(frame: &image::RgbaImage, area: Crop, out: (u32, u32)) -> image::RgbaImage {
    let (x, y) = (area.x.round().max(0.) as u32, area.y.round().max(0.) as u32);
    let w = (area.width.round() as u32).clamp(1, frame.width().saturating_sub(x).max(1));
    let h = (area.height.round() as u32).clamp(1, frame.height().saturating_sub(y).max(1));
    let part = image::imageops::crop_imm(frame, x, y, w, h).to_image();
    image::imageops::resize(&part, out.0, out.1, image::imageops::FilterType::CatmullRom)
}

/// handleConfirm: the crop cut to the result's size. An animation of more than one frame stays one, as a GIF whose
/// frames keep their delays (at least 10 ms, else 100); anything else becomes a WebP.
pub fn crop_picture(bytes: &[u8], filename: &str, area: Crop, out: (u32, u32)) -> anyhow::Result<(Vec<u8>, String, String)> {
    use image::AnimationDecoder;
    let format = image::guess_format(bytes)?;
    let frames: Option<Vec<image::Frame>> = match format {
        image::ImageFormat::Gif => image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).ok().and_then(|d| d.into_frames().collect_frames().ok()),
        image::ImageFormat::WebP => image::codecs::webp::WebPDecoder::new(Cursor::new(bytes)).ok().filter(|d| d.has_animation()).and_then(|d| d.into_frames().collect_frames().ok()),
        _ => None,
    };
    if let Some(frames) = frames.filter(|f| f.len() > 1) {
        let mut gif = Vec::new();
        {
            let mut enc = image::codecs::gif::GifEncoder::new_with_speed(&mut gif, 10);
            enc.set_repeat(image::codecs::gif::Repeat::Infinite)?;
            for frame in frames {
                let (num, den) = frame.delay().numer_denom_ms();
                let mut ms = if den == 0 { 0 } else { num / den };
                if ms <= 10 {
                    ms = 100;
                }
                let cropped = cut(frame.buffer(), area, out);
                enc.encode_frame(image::Frame::from_parts(cropped, 0, 0, image::Delay::from_numer_denom_ms(ms, 1)))?;
            }
        }
        return Ok((gif, renamed(filename, "gif"), "image/gif".into()));
    }
    let still = image::load_from_memory(bytes)?.to_rgba8();
    let result = cut(&still, area, out);
    let mut webp = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut webp).encode(result.as_raw(), out.0, out.1, image::ExtendedColorType::Rgba8)?;
    Ok((webp, renamed(filename, "webp"), "image/webp".into()))
}

impl AppView {
    pub(crate) fn open_crop(&mut self, target: CropTarget, cx: &mut Context<Self>) {
        let (title, aspect, round, output) = match target {
            CropTarget::Avatar => (t("settings_avatar_change"), 1., true, (256, 256)),
            CropTarget::Banner => (t("settings_banner_change"), 5. / 2., false, (600, 240)),
            CropTarget::BotAvatar => (t("settings_bot_avatar_change"), 1., true, (256, 256)),
            CropTarget::BotBanner => (t("settings_bot_banner_change"), 5. / 2., false, (600, 240)),
            CropTarget::SpaceIcon => (t("space_overview_icon_crop"), 1., true, (256, 256)),
            CropTarget::SpaceBanner => (t("space_overview_banner_crop"), 5. / 2., false, (600, 240)),
            CropTarget::Emoji => (t("space_emoji_crop"), 1., false, (128, 128)),
            CropTarget::Sticker => (t("space_sticker_crop"), 1., false, (320, 320)),
            CropTarget::WebhookNew | CropTarget::WebhookEdit => (t("room_webhook_avatar_change"), 1., false, (256, 256)),
        };
        self.crop = Some(ImageCrop {
            target,
            title,
            aspect,
            round,
            output,
            picked: None,
            crop: Crop { x: 0., y: 0., width: 0., height: 0. },
            drag: None,
            processing: false,
            error: None,
            view: Default::default(),
            slider: Default::default(),
            sliding: false,
        });
        cx.notify();
    }

    fn choose_crop_file(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let read = cx
                .background_spawn(async move {
                    let bytes = std::fs::read(&path).ok()?;
                    let (format, size) = read_picture(&bytes)?;
                    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "image".into());
                    Some((bytes, format, size, name))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(c) = this.crop.as_mut() else { return };
                // A file that isn't a picture the editor can show is left unpicked, as an <img> that never loads.
                let Some((bytes, format, size, filename)) = read else { return };
                let image = Arc::new(gpui::Image::from_bytes(format, bytes.clone()));
                c.crop = cover_crop(size, c.aspect);
                c.picked = Some(Picked { bytes: Arc::new(bytes), filename, image, size });
                c.error = None;
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_crop(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.crop.as_mut() else { return };
        let Some(p) = c.picked.as_ref() else { return };
        if c.processing {
            return;
        }
        c.processing = true;
        let (bytes, filename, area, out, target) = (p.bytes.clone(), p.filename.clone(), c.crop, c.output, c.target);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crop_picture(&bytes, &filename, area, out) }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok((bytes, filename, content_type)) => {
                        let format = if content_type == "image/gif" { gpui::ImageFormat::Gif } else { gpui::ImageFormat::Webp };
                        let preview = Arc::new(gpui::Image::from_bytes(format, bytes.clone()));
                        let staged = Staged::Picture { bytes, filename, content_type, preview };
                        match target {
                            CropTarget::SpaceIcon | CropTarget::SpaceBanner => {
                                if let Some(f) = this.space_settings.as_mut().map(|s| &mut s.overview) {
                                    if target == CropTarget::SpaceIcon {
                                        f.icon = Some(staged);
                                    } else {
                                        f.banner = Some(staged);
                                    }
                                }
                            }
                            CropTarget::WebhookNew | CropTarget::WebhookEdit => {
                                if let Some(f) = this.hooks_form(if this.room_settings.is_some() { crate::space_settings::webhooks::Holder::Room } else { crate::space_settings::webhooks::Holder::Space }) {
                                    if target == CropTarget::WebhookNew {
                                        f.new_avatar = Some(staged);
                                    } else if let Some((_, _, a)) = f.editing.as_mut() {
                                        *a = Some(staged);
                                    }
                                }
                            }
                            CropTarget::Emoji | CropTarget::Sticker => {
                                if let Some(s) = this.space_settings.as_mut() {
                                    if target == CropTarget::Emoji {
                                        s.emojis.file = Some(staged);
                                    } else {
                                        s.stickers.file = Some(staged);
                                    }
                                }
                            }
                            _ => {
                                if let Some(s) = this.settings.as_mut() {
                                    match target {
                                        CropTarget::Avatar => s.account.avatar = Some(staged),
                                        CropTarget::Banner => s.account.banner = Some(staged),
                                        CropTarget::BotAvatar => s.dev.bot_avatar = Some(staged),
                                        _ => s.dev.bot_banner = Some(staged),
                                    }
                                }
                            }
                        }
                        this.crop = None;
                    }
                    Err(e) => {
                        log::warn!("[crop] {e}");
                        if let Some(c) = this.crop.as_mut() {
                            c.processing = false;
                            c.error = Some(e.to_string());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn crop_zoom_to(&mut self, zoom: f32, focus: (f32, f32), cx: &mut Context<Self>) {
        let Some(c) = self.crop.as_mut() else { return };
        let Some(size) = c.picked.as_ref().map(|p| p.size) else { return };
        c.crop = zoom_crop(c.crop, size, c.aspect, zoom, focus);
        cx.notify();
    }

    fn crop_slide(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(c) = self.crop.as_ref() else { return };
        let b = c.slider.get();
        if b.size.width <= px(0.) {
            return;
        }
        let value = (f32::from(x - b.origin.x) / f32::from(b.size.width)).clamp(0., 1.);
        let value = (value * 100.).round() / 100.;
        let zoom = slider_zoom(value, c.limit());
        self.crop_zoom_to(zoom, (0.5, 0.5), cx);
    }

    pub(crate) fn crop_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.crop.as_ref()?;
        let th = theme(cx).clone();
        let mut body: Vec<AnyElement> = vec![];
        let mut foot: Vec<AnyElement> = vec![];
        match c.picked.as_ref() {
            None => {
                let hover = th.c.hover_soft;
                body.push(
                    div()
                        .id("crop-choose")
                        .h(px(192.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .rounded(px(16.))
                        .border_2()
                        .border_dashed()
                        .border_color(th.c.line)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(|this, _, _, cx| this.choose_crop_file(cx)))
                        .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink).child(t("media_crop_choose")))
                        .child(div().mt(px(4.)).text_size(px(12.)).text_color(th.c.ink2).child(t("media_crop_formats")))
                        // The label's hidden file input is the stop: its own ring is clipped away (sr-only), and the
                        // label takes its hover's fill while the input has the focus (focus-within).
                        .focus(move |s| s.bg(hover))
                        .focus_stop(px(16.), None)
                        .mark(div())
                        .into_any_element(),
                );
            }
            Some(p) => {
                let frame = c.frame();
                let left = c.frame_left();
                let (scale, ox, oy) = crop_view(c.crop, frame);
                let view_h = frame.height + 2. * FRAME_MARGIN;
                // The frame's shadow, which dims the rest of the image: a ring as thick as the view is wide.
                let reach = VIEW_WIDTH;
                let corner = if c.round { frame.width / 2. } else { 6. };
                let view_bounds = c.view.clone();
                body.push(div().mt(px(-6.)).text_size(px(13.)).text_color(th.c.ink2).child(t("media_crop_hint")).into_any_element());
                body.push(
                    div()
                        .id("crop-view")
                        .relative()
                        .mx_auto()
                        .w(px(VIEW_WIDTH))
                        .h(px(view_h))
                        .overflow_hidden()
                        .rounded(px(16.))
                        .bg(th.c.sunk)
                        .cursor_grab()
                        .child(canvas(move |b, _, _| view_bounds.set(b), |_, _, _, _| {}).absolute().size_full())
                        .child(img(p.image.clone()).absolute().left(px(left + ox)).top(px(FRAME_MARGIN + oy)).w(px(p.size.width * scale)).h(px(p.size.height * scale)).object_fit(ObjectFit::Fill))
                        .child(
                            div()
                                .absolute()
                                .left(px(left - reach))
                                .top(px(FRAME_MARGIN - reach))
                                .w(px(frame.width + 2. * reach))
                                .h(px(frame.height + 2. * reach))
                                .rounded(px(corner + reach))
                                .border(px(reach))
                                .border_color(gpui::black().opacity(0.6)),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(left - 2.))
                                .top(px(FRAME_MARGIN - 2.))
                                .w(px(frame.width + 4.))
                                .h(px(frame.height + 4.))
                                .rounded(px(corner + 2.))
                                .border_2()
                                .border_color(gpui::white().opacity(0.4)),
                        )
                        .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                            if let Some(c) = this.crop.as_mut() {
                                c.drag = Some((ev.position, c.crop));
                            }
                            cx.notify();
                        }))
                        .on_scroll_wheel(cx.listener(move |this, ev: &gpui::ScrollWheelEvent, _, cx| {
                            let Some(c) = this.crop.as_ref() else { return };
                            let b = c.view.get();
                            let frame = c.frame();
                            let focus = (
                                (f32::from(ev.position.x - b.origin.x) - c.frame_left()) / frame.width,
                                (f32::from(ev.position.y - b.origin.y) - FRAME_MARGIN) / frame.height,
                            );
                            // A wheel's notch as a browser counts it, 100 px; down zooms out.
                            let delta_y = -f32::from(ev.delta.pixel_delta(px(100.)).y);
                            let Some(size) = c.picked.as_ref().map(|p| p.size) else { return };
                            let zoom = wheel_zoom(zoom_of(c.crop, size, c.aspect), delta_y, c.limit());
                            this.crop_zoom_to(zoom, focus, cx);
                        }))
                        .into_any_element(),
                );
                // The zoom slider, between its two magnifiers.
                let limit = c.limit();
                let value = zoom_slider(zoom_of(c.crop, p.size, c.aspect), limit).clamp(0., 1.);
                let enabled = limit > 1.;
                let slider_bounds = c.slider.clone();
                let track = div()
                    .id("crop-slider")
                    .relative()
                    .flex_1()
                    .h(px(14.))
                    .flex()
                    .items_center()
                    .when(!enabled, |d| d.opacity(0.45))
                    .when(enabled, |d| {
                        d.cursor_pointer().on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                            if let Some(c) = this.crop.as_mut() {
                                c.sliding = true;
                            }
                            this.crop_slide(ev.position.x, cx);
                        }))
                    })
                    .child(canvas(move |b, _, _| slider_bounds.set(b), |_, _, _, _| {}).absolute().size_full())
                    .child(div().w_full().h(px(6.)).rounded_full().bg(th.c.toggle_off).child(div().h_full().w(relative(value)).rounded_full().bg(th.c.accent)))
                    .child(div().absolute().top_0().left(relative(value)).ml(px(-7.)).size(px(14.)).rounded_full().bg(th.c.accent));
                body.push(
                    div()
                        .mx_auto()
                        .w(px(VIEW_WIDTH))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(ui::lucide("zoom-out", 16., th.c.ink2))
                        .child(track)
                        .child(ui::lucide("zoom-in", 16., th.c.ink2))
                        .into_any_element(),
                );
                if let Some(e) = &c.error {
                    body.push(div().text_size(px(12.5)).text_color(th.c.danger).child(e.clone()).into_any_element());
                }
                let processing = c.processing;
                foot.push(ui::button("crop-change", t("media_crop_change"), Variant::Quiet, UiSize::Md, false, cx).on_click(cx.listener(|this, _, _, cx| {
                    if let Some(c) = this.crop.as_mut() {
                        c.picked = None;
                        c.error = None;
                    }
                    cx.notify();
                })).into_any_element());
                let mut apply = ui::button("crop-apply", if processing { t("media_crop_processing") } else { t("media_crop_apply") }, Variant::Primary, UiSize::Md, processing, cx);
                if !processing {
                    apply = apply.on_click(cx.listener(|this, _, _, cx| this.apply_crop(cx)));
                }
                foot.push(apply.into_any_element());
            }
        }
        let view = cx.entity().downgrade();
        let sheet = ui::sheet::sheet(
            ui::sheet::SheetParts { title: c.title.clone().into(), description: None, body, foot, width: 520., lead: None, close_outside: true },
            move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.crop = None;
                    cx.notify();
                });
            },
            window,
            cx,
        );
        // Moves and the button's release anywhere in the window drive a drag, as pointer capture does.
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                    let Some(c) = this.crop.as_mut() else { return };
                    if ev.pressed_button != Some(MouseButton::Left) {
                        if c.drag.is_some() || c.sliding {
                            c.drag = None;
                            c.sliding = false;
                            cx.notify();
                        }
                        return;
                    }
                    if c.sliding {
                        this.crop_slide(ev.position.x, cx);
                        return;
                    }
                    if let (Some((start, from)), Some(size)) = (c.drag, c.picked.as_ref().map(|p| p.size)) {
                        let scale = c.frame().width / from.width;
                        let dx = f32::from(start.x - ev.position.x) / scale;
                        let dy = f32::from(start.y - ev.position.y) / scale;
                        c.crop = pan_crop(from, size, dx, dy);
                        cx.notify();
                    }
                }))
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                    if let Some(c) = this.crop.as_mut() {
                        c.drag = None;
                        c.sliding = false;
                    }
                    cx.notify();
                }))
                .child(sheet)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMG: Size = Size { width: 1000., height: 500. };

    #[test]
    fn the_cover_crop_is_the_widest_of_the_aspect_from_the_middle() {
        assert_eq!(cover_crop(IMG, 1.), Crop { x: 250., y: 0., width: 500., height: 500. });
        assert_eq!(cover_crop(IMG, 2.5), Crop { x: 0., y: 50., width: 1000., height: 400. });
        assert_eq!(frame_size(1., Size { width: 336., height: 280. }), Size { width: 280., height: 280. });
        assert_eq!(frame_size(2.5, Size { width: 336., height: 280. }), Size { width: 336., height: 134.4 });
    }

    #[test]
    fn zooming_keeps_the_focus_and_the_crop_inside_the_image() {
        let c = cover_crop(IMG, 1.);
        let z = zoom_crop(c, IMG, 1., 2., (0.5, 0.5));
        assert_eq!(z, Crop { x: 375., y: 125., width: 250., height: 250. });
        assert!((zoom_of(z, IMG, 1.) - 2.).abs() < 1e-5);
        let corner = zoom_crop(c, IMG, 1., 2., (0., 0.));
        assert_eq!((corner.x, corner.y), (250., 0.));
        assert_eq!(pan_crop(z, IMG, -1000., 1000.), Crop { x: 0., y: 250., width: 250., height: 250. });
        assert_eq!(max_zoom(IMG, 1., Size { width: 256., height: 256. }), 500. * 4. / 256.);
        assert_eq!(max_zoom(Size { width: 50., height: 50. }, 1., Size { width: 256., height: 256. }), 1.);
    }

    #[test]
    fn the_wheel_and_the_slider_stay_between_one_and_the_limit() {
        assert_eq!(wheel_zoom(1., 500., 4.), 1.);
        assert!((wheel_zoom(1., -500., 4.) - std::f32::consts::E).abs() < 1e-4);
        assert_eq!(wheel_zoom(3., -5000., 4.), 4.);
        assert!((slider_zoom(zoom_slider(2., 4.), 4.) - 2.).abs() < 1e-5);
        assert_eq!(zoom_slider(1., 1.), 0.);
    }

    #[test]
    fn a_still_picture_becomes_a_webp_of_the_result_size() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(40, 20, image::Rgba([200, 10, 10, 255])).write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let (bytes, name, kind) = crop_picture(&png, "me.png", Crop { x: 10., y: 0., width: 20., height: 20. }, (16, 16)).unwrap();
        assert_eq!((name.as_str(), kind.as_str()), ("me.webp", "image/webp"));
        let back = image::load_from_memory(&bytes).unwrap();
        assert_eq!((back.width(), back.height()), (16, 16));
        assert_eq!(renamed(".png", "gif"), "image.gif");
    }
}
