//! ImagePreview: a picture whole over the app, on the viewer's dark scrim, with its toolbar (zoom in and out, rotate,
//! reset, close), the wheel's zoom, a drag that moves it, and its keys (+, -, 0, [ and ], Esc).
//!
//! GPUI draws no rotated raster image: a quarter turn rotates the picture's own pixels, decoded once per turn.
use std::sync::Arc;

use gpui::{
    AnyElement, Context, FontWeight, ImageSource, InteractiveElement, IntoElement, MouseButton, ObjectFit, ParentElement,
    Pixels, Point, RenderImage, SharedString, StatefulInteractiveElement, Styled, StyledImage, Window, div, img, prelude::FluentBuilder,
    px, rgba,
};

use crate::i18n::t;
use crate::shell::AppView;
use crate::theme::theme;
use crate::ui::{self, focus::FocusStop};

pub struct Preview {
    pub src: String,
    pub alt: String,
    /// The picture's size, when known; else it fills 90% of the window, contained.
    pub size: Option<(f32, f32)>,
    pub scale: f32,
    /// Quarter turns clockwise, 0 to 3.
    pub turns: u8,
    pub offset: Point<Pixels>,
    pub drag: Option<(Point<Pixels>, Point<Pixels>)>,
    /// The picture turned, as it was decoded for `turns`.
    pub turned: Option<(u8, Arc<RenderImage>)>,
}

/// Turns RGBA pixels a quarter turn clockwise `turns` times, as BGRA for GPUI.
pub fn turned(bytes: &[u8], turns: u8) -> Option<Arc<RenderImage>> {
    let decoded = image::load_from_memory(bytes).ok()?;
    let img = match turns % 4 {
        1 => decoded.rotate90(),
        2 => decoded.rotate180(),
        3 => decoded.rotate270(),
        _ => decoded,
    };
    let mut rgba = img.into_rgba8();
    for p in rgba.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(rgba)])))
}

impl AppView {
    pub(crate) fn open_preview(&mut self, src: String, alt: String, size: Option<(f32, f32)>, cx: &mut Context<Self>) {
        self.preview = Some(Preview { src, alt, size, scale: 1., turns: 0, offset: Point::default(), drag: None, turned: None });
        cx.notify();
    }

    fn zoom(&mut self, by: f32, cx: &mut Context<Self>) {
        if let Some(p) = self.preview.as_mut() {
            p.scale = (p.scale * by).clamp(0.25, 8.);
            cx.notify();
        }
    }

    fn reset_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.preview.as_mut() {
            p.scale = 1.;
            p.turns = 0;
            p.offset = Point::default();
            cx.notify();
        }
    }

    /// A quarter turn: the picture's bytes, fetched and decoded turned.
    fn turn(&mut self, right: bool, cx: &mut Context<Self>) {
        let Some(p) = self.preview.as_mut() else { return };
        p.turns = if right { (p.turns + 1) % 4 } else { (p.turns + 3) % 4 };
        let (src, turns) = (p.src.clone(), p.turns);
        cx.notify();
        if turns == 0 {
            return;
        }
        let client = cx.http_client();
        cx.spawn(async move |this, cx| {
            let bytes = async {
                let mut res = client.get(&src, ().into(), true).await.ok()?;
                let mut body = Vec::new();
                futures::AsyncReadExt::read_to_end(res.body_mut(), &mut body).await.ok()?;
                Some(body)
            }
            .await;
            let Some(bytes) = bytes else { return };
            let image = cx.background_executor().spawn(async move { turned(&bytes, turns) }).await;
            let _ = this.update(cx, |this, cx| {
                if let (Some(p), Some(image)) = (this.preview.as_mut(), image) {
                    if p.src == src && p.turns == turns {
                        p.turned = Some((turns, image));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn preview_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.preview.as_ref()?;
        let th = theme(cx).clone();
        let vp = window.viewport_size();
        let (max_w, max_h) = (f32::from(vp.width) * 0.9, f32::from(vp.height) * 0.9);
        let (w, h) = match p.size {
            Some((w, h)) if p.turns % 2 == 1 => (h, w),
            Some(s) => s,
            None => (max_w, max_h),
        };
        let fit = (max_w / w).min(max_h / h).min(1.);
        let (bw, bh) = (w * fit * p.scale, h * fit * p.scale);
        let (fw, fh) = (w * fit, h * fit);
        // The viewer's picture moves whatever motion is picked (data-own-motion, #399).
        let picture: crate::ui::picture::Picture = match (&p.turned, p.turns) {
            (Some((t, image)), turns) if *t == turns && turns != 0 => img(ImageSource::Render(image.clone())).id("preview-turned").into(),
            // A conversation's picture: the bytes this device's core opened.
            _ if p.src.starts_with("sealed:") => match crate::e2e::decrypted::image_of_src(&p.src) {
                Some(image) => crate::ui::picture::picture_bytes(image, fw, fh, ObjectFit::Contain),
                None => img(ImageSource::from(SharedString::from(""))).id("preview-sealed").into(),
            },
            // Zoomed past the fitted box, the picture whole; the fitted one shows while it loads.
            _ if p.scale > 1. => {
                let src = p.src.clone();
                img(ImageSource::from(SharedString::from(p.src.clone())))
                    .with_loading(move || crate::ui::picture::picture(src.clone(), fw, fh, ObjectFit::Contain).own_motion().size_full().into_any_element())
                    .id("preview-whole")
                    .into()
            }
            _ => crate::ui::picture::picture(p.src.clone(), fw, fh, ObjectFit::Contain),
        };
        let picture = picture.own_motion();
        let left = (f32::from(vp.width) - bw) / 2. + f32::from(p.offset.x);
        let top = (f32::from(vp.height) - bh) / 2. + f32::from(p.offset.y);
        let ink = rgba(0xf2f1eeff);
        let tool = |id: &'static str, glyph: &'static str, tip: String| {
            div()
                .id(id)
                .p(px(6.))
                .rounded(px(8.))
                .cursor_pointer()
                .hover(|s| s.bg(rgba(0xffffff1f)))
                .tooltip(ui::tooltip::tip(tip, None))
                .child(ui::lucide(glyph, 16., ink.into()).opacity(0.8))
                .focus_stop(px(8.), None)
        };
        let toolbar = div()
            .absolute()
            .top(px(16.))
            .right(px(16.))
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(4.))
            .rounded(px(12.))
            .bg(rgba(0x1111138c))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(tool("pv-zoom-in", "zoom-in", t("media_image_zoom_in")).on_click(cx.listener(|this, _, _, cx| this.zoom(1.3, cx))))
            .child(tool("pv-zoom-out", "zoom-out", t("media_image_zoom_out")).on_click(cx.listener(|this, _, _, cx| this.zoom(1. / 1.3, cx))))
            .child(tool("pv-left", "rotate-ccw", t("media_image_rotate_left")).on_click(cx.listener(|this, _, _, cx| this.turn(false, cx))))
            .child(tool("pv-right", "rotate-cw", t("media_image_rotate_right")).on_click(cx.listener(|this, _, _, cx| this.turn(true, cx))))
            .child(tool("pv-reset", "undo", t("media_image_reset")).on_click(cx.listener(|this, _, _, cx| this.reset_preview(cx))))
            .child(div().mx(px(2.)).h(px(20.)).w(px(1.)).bg(rgba(0xffffff26)))
            .child(tool("pv-close", "x", t("media_image_close")).on_click(cx.listener(|this, _, _, cx| {
                this.preview = None;
                cx.notify();
            })));
        let label = (p.scale != 1.).then(|| {
            div()
                .absolute()
                .bottom(px(16.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(div().px(px(10.)).py(px(4.)).rounded(px(8.)).bg(rgba(0x1111138c)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(ink).child(format!("{}%", (p.scale * 100.).round())))
        });
        let focus = self.preview_focus.clone();
        // The focus comes in from outside; a tool that took it (Tab, a press) keeps it.
        if !focus.contains_focused(window, cx) {
            focus.focus(window);
        }
        let _ = th;
        // Over every sheet (Settings' Attachments open it too), under the toasts; the whole viewer comes and goes as its
        // backdrop does (scrim-in, scrim-out). It keeps the focus as a Dialog's content does (#267): Tab goes round its
        // tools, and the focus goes back as it closes to what had it before.
        let viewer = div()
            .id("image-preview")
            .track_focus(&focus)
            .absolute()
            .top_0()
            .left_0()
            .w(vp.width)
            .h(vp.height)
            .occlude()
            .bg(rgba(0x08080cf0))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.preview = None;
                cx.notify();
            }))
            .on_scroll_wheel(cx.listener(|this, ev: &gpui::ScrollWheelEvent, _, cx| {
                let dy = ev.delta.pixel_delta(px(16.)).y;
                this.zoom(if dy > px(0.) { 1.15 } else { 1. / 1.15 }, cx);
            }))
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                if let Some(p) = this.preview.as_mut() {
                    if let Some((start, from)) = p.drag {
                        if ev.pressed_button == Some(MouseButton::Left) {
                            p.offset = gpui::point(from.x + ev.position.x - start.x, from.y + ev.position.y - start.y);
                        } else {
                            p.drag = None;
                        }
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                if let Some(p) = this.preview.as_mut() {
                    p.drag = None;
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                match ev.keystroke.key.as_str() {
                    "escape" => this.preview = None,
                    "+" | "=" => this.zoom(1.3, cx),
                    "-" => this.zoom(1. / 1.3, cx),
                    "0" => this.reset_preview(cx),
                    "]" | "right" => this.turn(true, cx),
                    "[" | "left" => this.turn(false, cx),
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .child(
                div()
                    .id("pv-image")
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(bw))
                    .h(px(bh))
                    .cursor_grab()
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if let Some(p) = this.preview.as_mut() {
                            p.drag = Some((ev.position, p.offset));
                        }
                    }))
                    .child(picture.w(px(bw)).h(px(bh)).object_fit(ObjectFit::Contain)),
            )
            .child(toolbar)
            .children(label);
        let scope = div().id("image-preview-scope").absolute().top_0().left_0().w(vp.width).h(vp.height).child(viewer);
        Some(gpui::deferred(crate::motion::surface(crate::motion::Surface::Scrim, "image-preview-shown", crate::ui::focus::scope(scope, crate::ui::focus::Opens::First)))
            .with_priority(1050)
            .into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quarter_turn_swaps_the_sides() {
        let mut buf = Vec::new();
        let rgba = image::RgbaImage::from_pixel(4, 2, image::Rgba([1, 2, 3, 255]));
        image::DynamicImage::ImageRgba8(rgba).write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png).unwrap();
        let r = turned(&buf, 1).unwrap();
        let s = r.size(0);
        assert_eq!((s.width.0, s.height.0), (2, 4));
    }
}
