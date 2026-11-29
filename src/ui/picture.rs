//! Pictures drawn at the size they're shown. GPUI hands an `img`'s whole decoded picture to the GPU, which shrinks it
//! with one bilinear sample per pixel and no mipmaps: a 1024 px avatar in a 32 px circle took one texel in 32 and drew
//! grainy, jagged edges, where a browser filters the whole area. `picture` asks for the box the picture fills, in the
//! window's pixels, and its loader shrinks every frame to it with a Catmull-Rom filter before GPUI sees it; a picture
//! already smaller is left as it is. The bytes are fetched once for every size they're shown at (`Fetched`).
use std::collections::{HashMap, VecDeque};
use std::io::Cursor;
use std::sync::{Arc, LazyLock, Mutex};

use futures::AsyncReadExt;
use gpui::{App, Asset, ImageCacheError, ImageSource, Img, ObjectFit, RenderImage, SharedString, Window, img};
use image::{AnimationDecoder, DynamicImage, Frame, ImageFormat, RgbaImage, imageops::FilterType};
use smallvec::SmallVec;

/// How a picture fills its box, which decides the size it's shrunk to: covered, it keeps the larger of the two ratios
/// (what's cut off is never drawn), contained, the smaller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fit {
    Cover,
    Contain,
}

/// A picture's source and the box it's drawn in, in device pixels.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Sized {
    pub src: SharedString,
    pub width: u32,
    pub height: u32,
    pub fit: Fit,
}

/// The size a `width`×`height` picture is shrunk to for a `box_w`×`box_h` box: never larger than it is.
pub fn shrunk_size(width: u32, height: u32, box_w: u32, box_h: u32, fit: Fit) -> (u32, u32) {
    if width == 0 || height == 0 || box_w == 0 || box_h == 0 {
        return (width, height);
    }
    let (rw, rh) = (box_w as f64 / width as f64, box_h as f64 / height as f64);
    let ratio = match fit {
        Fit::Cover => rw.max(rh),
        Fit::Contain => rw.min(rh),
    };
    if ratio >= 1. {
        return (width, height);
    }
    (((width as f64 * ratio).ceil() as u32).max(1), ((height as f64 * ratio).ceil() as u32).max(1))
}

/// The bytes of the pictures loaded lately, so one shown at two sizes is fetched once: 64 MiB at most, the oldest
/// going first.
struct Fetched {
    bytes: HashMap<SharedString, Arc<Vec<u8>>>,
    order: VecDeque<SharedString>,
    total: usize,
}

const FETCHED_MAX: usize = 64 * 1024 * 1024;

static FETCHED: LazyLock<Mutex<Fetched>> = LazyLock::new(|| Mutex::new(Fetched { bytes: HashMap::new(), order: VecDeque::new(), total: 0 }));

fn fetched(src: &SharedString) -> Option<Arc<Vec<u8>>> {
    FETCHED.lock().ok()?.bytes.get(src).cloned()
}

fn keep_fetched(src: SharedString, bytes: Arc<Vec<u8>>) {
    let Ok(mut f) = FETCHED.lock() else { return };
    if f.bytes.contains_key(&src) || bytes.len() > FETCHED_MAX {
        return;
    }
    f.total += bytes.len();
    f.order.push_back(src.clone());
    f.bytes.insert(src, bytes);
    while f.total > FETCHED_MAX {
        let Some(old) = f.order.pop_front() else { break };
        if let Some(b) = f.bytes.remove(&old) {
            f.total -= b.len();
        }
    }
}

/// Each frame shrunk to the box, in BGRA as GPUI draws it.
pub fn shrink_frames(bytes: &[u8], box_w: u32, box_h: u32, fit: Fit) -> anyhow::Result<SmallVec<[Frame; 1]>> {
    let format = image::guess_format(bytes)?;
    let frames: Vec<Frame> = match format {
        ImageFormat::Gif => image::codecs::gif::GifDecoder::new(Cursor::new(bytes))?.into_frames().collect::<Result<_, _>>()?,
        ImageFormat::WebP => {
            let mut decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))?;
            if decoder.has_animation() {
                let _ = decoder.set_background_color(image::Rgba([0, 0, 0, 0]));
                decoder.into_frames().collect::<Result<_, _>>()?
            } else {
                vec![Frame::new(DynamicImage::from_decoder(decoder)?.into_rgba8())]
            }
        }
        _ => vec![Frame::new(image::load_from_memory_with_format(bytes, format)?.into_rgba8())],
    };
    Ok(frames
        .into_iter()
        .map(|frame| {
            let (left, top, delay) = (frame.left(), frame.top(), frame.delay());
            let buffer = frame.into_buffer();
            let (w, h) = shrunk_size(buffer.width(), buffer.height(), box_w, box_h, fit);
            let mut out: RgbaImage = if (w, h) == buffer.dimensions() { buffer } else { image::imageops::resize(&buffer, w, h, FilterType::CatmullRom) };
            for pixel in out.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            Frame::from_parts(out, left, top, delay)
        })
        .collect())
}

pub enum PictureLoader {}

impl Asset for PictureLoader {
    type Source = Sized;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(source: Self::Source, cx: &mut App) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
        let client = cx.http_client();
        async move {
            let bytes = match fetched(&source.src) {
                Some(b) => b,
                None => {
                    let mut response = client.get(source.src.as_ref(), ().into(), true).await.map_err(ImageCacheError::from)?;
                    let mut body = Vec::new();
                    response.body_mut().read_to_end(&mut body).await?;
                    if !response.status().is_success() {
                        return Err(anyhow::anyhow!("{} answered {}", source.src, response.status()).into());
                    }
                    let body = Arc::new(body);
                    keep_fetched(source.src.clone(), body.clone());
                    body
                }
            };
            // Decoding and shrinking are the CPU's: a picture of many frames takes a moment.
            let frames = shrink_frames(&bytes, source.width, source.height, source.fit)?;
            Ok(Arc::new(RenderImage::new(frames)))
        }
    }
}

/// An `img` of a URL drawn in a `width`×`height` box (logical pixels), shrunk to it as it loads. A source that isn't
/// a URL (an embedded asset) is drawn as `img` draws it.
pub fn picture(src: impl Into<SharedString>, width: f32, height: f32, fit: ObjectFit) -> Img {
    let src: SharedString = src.into();
    if !(src.starts_with("http://") || src.starts_with("https://")) {
        return img(src).object_fit(fit);
    }
    let fit_mode = if matches!(fit, ObjectFit::Cover | ObjectFit::Fill) { Fit::Cover } else { Fit::Contain };
    let load = move |window: &mut Window, cx: &mut App| {
        let scale = window.scale_factor();
        let source = Sized { src: src.clone(), width: (width * scale).ceil().max(1.) as u32, height: (height * scale).ceil().max(1.) as u32, fit: fit_mode };
        window.use_asset::<PictureLoader>(&source, cx)
    };
    img(ImageSource::Custom(Arc::new(load))).object_fit(fit)
}

use gpui::StyledImage;

/// A picture picked on this device (its bytes, as the crop editor holds them) and the box it's drawn in.
#[derive(Clone, Hash)]
pub struct SizedBytes {
    pub image: Arc<gpui::Image>,
    pub width: u32,
    pub height: u32,
    pub fit: Fit,
}

pub enum BytesLoader {}

impl Asset for BytesLoader {
    type Source = SizedBytes;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(source: Self::Source, _cx: &mut App) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
        async move {
            let frames = shrink_frames(&source.image.bytes, source.width, source.height, source.fit)?;
            Ok(Arc::new(RenderImage::new(frames)))
        }
    }
}

/// `picture` for a picture's bytes. While it's shrunk, the picture shows as `img` draws it.
pub fn picture_bytes(image: Arc<gpui::Image>, width: f32, height: f32, fit: ObjectFit) -> Img {
    let fit_mode = if matches!(fit, ObjectFit::Cover | ObjectFit::Fill) { Fit::Cover } else { Fit::Contain };
    let whole = image.clone();
    let load = move |window: &mut Window, cx: &mut App| {
        let scale = window.scale_factor();
        let source = SizedBytes { image: image.clone(), width: (width * scale).ceil().max(1.) as u32, height: (height * scale).ceil().max(1.) as u32, fit: fit_mode };
        window.use_asset::<BytesLoader>(&source, cx)
    };
    img(ImageSource::Custom(Arc::new(load))).object_fit(fit).with_loading(move || {
        let fit = if fit_mode == Fit::Cover { ObjectFit::Cover } else { ObjectFit::Contain };
        img(ImageSource::Image(whole.clone())).size_full().object_fit(fit).into_any_element()
    })
}

use gpui::{IntoElement, Styled};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cover_keeps_the_larger_ratio() {
        // A 1024 square avatar in a 32 px circle.
        assert_eq!(shrunk_size(1024, 1024, 32, 32, Fit::Cover), (32, 32));
        // A 600×240 banner covering a 224×40 row: the width decides.
        assert_eq!(shrunk_size(600, 240, 224, 40, Fit::Cover), (224, 90));
        // Contained in a square, the long side fits.
        assert_eq!(shrunk_size(600, 240, 100, 100, Fit::Contain), (100, 40));
    }

    #[test]
    fn a_small_picture_stays_as_it_is() {
        assert_eq!(shrunk_size(16, 16, 32, 32, Fit::Cover), (16, 16));
        assert_eq!(shrunk_size(600, 240, 1200, 40, Fit::Cover), (600, 240));
    }

    #[test]
    fn frames_shrink_and_turn_bgra() {
        let mut png = Vec::new();
        let red = RgbaImage::from_pixel(64, 64, image::Rgba([255, 0, 0, 255]));
        image::codecs::png::PngEncoder::new(&mut png).write_image(&red, 64, 64, image::ExtendedColorType::Rgba8).unwrap();
        let frames = shrink_frames(&png, 16, 16, Fit::Cover).unwrap();
        let buf = frames[0].buffer();
        assert_eq!(buf.dimensions(), (16, 16));
        // Red in BGRA: blue's place holds 255.
        assert_eq!(buf.get_pixel(8, 8).0, [0, 0, 255, 255]);
    }

    use image::ImageEncoder;
}
