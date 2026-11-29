//! Full-colour SVG drawn as an image. GPUI 0.2.2's own `ImageFormat::Svg` hands tiny-skia's premultiplied RGBA
//! straight to a renderer that wants straight BGRA, which swaps red and blue and squares every translucent pixel's
//! alpha. So SVGs are rasterised here with the same resvg, made straight BGRA, and given to GPUI as a RenderImage,
//! kept by their text so a frame doesn't raster them again.
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

use gpui::{Img, ImageSource, RenderImage, img};
use resvg::{tiny_skia, usvg};

/// Rastered at twice the drawing's size, so it stays sharp on a HiDPI display and when drawn larger.
const OVERSAMPLE: f32 = 2.0;
const CACHE_MAX: usize = 256;

fn cache() -> &'static Mutex<HashMap<u64, Arc<RenderImage>>> {
    static C: OnceLock<Mutex<HashMap<u64, Arc<RenderImage>>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn key(svg: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    svg.hash(&mut h);
    h.finish()
}

/// The SVG as straight-alpha BGRA, or None when it doesn't parse.
pub fn raster(svg: &str) -> Option<Arc<RenderImage>> {
    let k = key(svg);
    if let Some(hit) = cache().lock().ok().and_then(|c| c.get(&k).cloned()) {
        return Some(hit);
    }
    let tree = match usvg::Tree::from_data(svg.as_bytes(), &usvg::Options::default()) {
        Ok(t) => t,
        Err(err) => {
            log::error!("svg image: {err}");
            return None;
        }
    };
    let size = tree.size();
    let (w, h) = ((size.width() * OVERSAMPLE).ceil() as u32, (size.height() * OVERSAMPLE).ceil() as u32);
    let mut pixmap = tiny_skia::Pixmap::new(w.max(1), h.max(1))?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(OVERSAMPLE, OVERSAMPLE), &mut pixmap.as_mut());
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for p in pixmap.pixels() {
        let c = p.demultiply();
        data.extend_from_slice(&[c.blue(), c.green(), c.red(), c.alpha()]);
    }
    let buffer = image::ImageBuffer::from_raw(pixmap.width(), pixmap.height(), data)?;
    let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(buffer)]));
    if let Ok(mut c) = cache().lock() {
        if c.len() >= CACHE_MAX {
            c.clear();
        }
        c.insert(k, image.clone());
    }
    Some(image)
}

pub fn svg_image(svg: &str) -> Img {
    match raster(svg) {
        Some(image) => img(ImageSource::Render(image)),
        None => img(ImageSource::Render(Arc::new(RenderImage::new(smallvec::SmallVec::new())))),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn straight_bgra() {
        let img = super::raster(r##"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"><rect width="1" height="1" fill="#7a6ad8" fill-opacity="0.5"/></svg>"##).unwrap();
        let px = img.as_bytes(0).unwrap();
        // blue, green, red, alpha: the colour as written, not darkened by its alpha.
        // (demultiplying rounds by a step at most)
        for (got, want) in px[..3].iter().zip([0xd8u8, 0x6a, 0x7a]) {
            assert!((*got as i32 - want as i32).abs() <= 1, "{got} vs {want}");
        }
        assert!((px[3] as i32 - 128).abs() <= 1);
    }
}
