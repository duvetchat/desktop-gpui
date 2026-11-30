//! Pictures drawn at the size they're shown. GPUI hands an `img`'s whole decoded picture to the GPU, which shrinks it
//! with one bilinear sample per pixel and no mipmaps: a 1024 px avatar in a 32 px circle took one texel in 32 and drew
//! grainy, jagged edges, where a browser filters the whole area. `picture` asks for the box the picture fills, in the
//! window's pixels, and its loader shrinks every frame to it with a Catmull-Rom filter before GPUI sees it; a picture
//! already smaller is left as it is. The bytes are fetched once for every size they're shown at (`Fetched`).
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, LazyLock, Mutex};

use futures::AsyncReadExt;
use gpui::{App, Asset, ImageCacheError, ImageSource, Img, InteractiveElement as _, ObjectFit, RenderImage, SharedString, Window, img};
use image::{Frame, RgbaImage};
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
    picture_shrink::shrunk_size(width, height, box_w, box_h, fit == Fit::Cover)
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

/// Whether a picture's bytes are kept, so drawing it fetches nothing (chat::default_stickers fetches its own).
pub fn is_fetched(src: &SharedString) -> bool {
    fetched(src).is_some()
}

/// Keeps a picture's bytes fetched elsewhere, which drawing it then takes (chat::default_stickers).
pub fn keep_fetched(src: SharedString, bytes: Arc<Vec<u8>>) {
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

/// Each frame shrunk to the box, in BGRA as GPUI draws it (picture-shrink, built optimized).
pub fn shrink_frames(bytes: &[u8], box_w: u32, box_h: u32, fit: Fit) -> anyhow::Result<SmallVec<[Frame; 1]>> {
    Ok(picture_shrink::shrink_frames(bytes, box_w, box_h, fit == Fit::Cover)?.into_iter().collect())
}

pub enum PictureLoader {}

impl Asset for PictureLoader {
    type Source = Sized;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(source: Self::Source, cx: &mut App) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
        let client = cx.http_client();
        async move {
            let res = load_picture(&source, client).await;
            // A picture that doesn't load says why, as a browser's console would: its address without the query (an
            // attachment's signature) and the reason.
            if let Err(e) = &res {
                log::warn!("[picture] {} wasn't drawn: {e}", source.src.split('?').next().unwrap_or(""));
            }
            res
        }
    }
}

async fn load_picture(source: &Sized, client: std::sync::Arc<dyn gpui::http_client::HttpClient>) -> Result<Arc<RenderImage>, ImageCacheError> {
    {
        {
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
            // An SVG (a large emoji's Twemoji) is rastered at the box's size; anything else is decoded and shrunk, the
            // CPU's work: a picture of many frames takes a moment.
            let frames = if is_svg(&bytes) { svg_frames(&bytes, source.width, source.height)? } else { shrink_frames(&bytes, source.width, source.height, source.fit)? };
            Ok(Arc::new(RenderImage::new(frames)))
        }
    }
}

/// Whether the bytes are an SVG's text.
fn is_svg(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_ascii_lowercase();
    head.trim_start().starts_with("<svg") || (head.trim_start().starts_with("<?xml") && head.contains("<svg"))
}

/// An SVG rastered to fit a `box_w`×`box_h` box, as one straight-alpha BGRA frame (GPUI's own SVG path swaps red and
/// blue: ui/svg_image.rs).
pub fn svg_frames(bytes: &[u8], box_w: u32, box_h: u32) -> anyhow::Result<SmallVec<[Frame; 1]>> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default())?;
    let size = tree.size();
    let k = (box_w as f32 / size.width()).min(box_h as f32 / size.height());
    let (w, h) = (((size.width() * k).ceil() as u32).max(1), ((size.height() * k).ceil() as u32).max(1));
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or_else(|| anyhow::anyhow!("an SVG of {w}x{h}"))?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut pixmap.as_mut());
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for p in pixmap.pixels() {
        let c = p.demultiply();
        data.extend_from_slice(&[c.blue(), c.green(), c.red(), c.alpha()]);
    }
    let buffer = RgbaImage::from_raw(w, h, data).ok_or_else(|| anyhow::anyhow!("an SVG's pixels"))?;
    Ok(smallvec::smallvec![Frame::new(buffer)])
}

/// Which of an animated picture's frames shows now, from the time since the app started and the frames' delays.
pub fn animated_frame(image: &RenderImage, frames: usize) -> usize {
    static START: LazyLock<std::time::Instant> = LazyLock::new(std::time::Instant::now);
    let delays: Vec<u128> = (0..frames).map(|i| std::time::Duration::from(image.delay(i)).as_millis().max(20)).collect();
    let total: u128 = delays.iter().sum();
    let mut t = START.elapsed().as_millis() % total.max(1);
    for (i, d) in delays.iter().enumerate() {
        if t < *d {
            return i;
        }
        t -= d;
    }
    0
}

/// An `img` of a URL drawn in a `width`×`height` box (logical pixels), shrunk to it as it loads. A source that isn't
/// a URL (an embedded asset) is drawn as `img` draws it.
///
/// It carries an id made of its source, as GPUI plays an animated picture's frames only for an `img` with one (an
/// animated avatar, banner, emoji or sticker plays, as in the source). Two pictures of one source side by side share
/// their frame, which is the same frame either way.
pub fn picture(src: impl Into<SharedString>, width: f32, height: f32, fit: ObjectFit) -> gpui::Stateful<Img> {
    let src: SharedString = src.into();
    let id = gpui::ElementId::Name(format!("picture:{src}").into());
    if !(src.starts_with("http://") || src.starts_with("https://")) {
        return img(src).object_fit(fit).id(id);
    }
    let fit_mode = if matches!(fit, ObjectFit::Cover | ObjectFit::Fill) { Fit::Cover } else { Fit::Contain };
    let load = move |window: &mut Window, cx: &mut App| {
        let scale = window.scale_factor();
        let source = Sized { src: src.clone(), width: (width * scale).ceil().max(1.) as u32, height: (height * scale).ceil().max(1.) as u32, fit: fit_mode };
        window.use_asset::<PictureLoader>(&source, cx)
    };
    img(ImageSource::Custom(Arc::new(load))).object_fit(fit).id(id)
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
pub fn picture_bytes(image: Arc<gpui::Image>, width: f32, height: f32, fit: ObjectFit) -> gpui::Stateful<Img> {
    let fit_mode = if matches!(fit, ObjectFit::Cover | ObjectFit::Fill) { Fit::Cover } else { Fit::Contain };
    let whole = image.clone();
    let id = gpui::ElementId::Name(format!("picture-bytes:{}", image.id()).into());
    let load = move |window: &mut Window, cx: &mut App| {
        let scale = window.scale_factor();
        let source = SizedBytes { image: image.clone(), width: (width * scale).ceil().max(1.) as u32, height: (height * scale).ceil().max(1.) as u32, fit: fit_mode };
        window.use_asset::<BytesLoader>(&source, cx)
    };
    img(ImageSource::Custom(Arc::new(load))).object_fit(fit).with_loading(move || {
        let fit = if fit_mode == Fit::Cover { ObjectFit::Cover } else { ObjectFit::Contain };
        img(ImageSource::Image(whole.clone())).size_full().object_fit(fit).into_any_element()
    })
    .id(id)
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
