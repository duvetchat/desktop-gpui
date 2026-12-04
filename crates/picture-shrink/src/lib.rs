//! A picture's frames decoded and shrunk to the box they're drawn in, each in BGRA as GPUI draws it.
//!
//! Its own crate so it's always built optimized: the image crate's decoders and filters are generic, so they're
//! compiled in the crate that calls them, and in the app's unoptimized debug build a 60-frame animated avatar took
//! about 20 s to come out (a frame's filter alone 140 ms), its default face showing all along.
use std::io::Cursor;

use image::{AnimationDecoder, DynamicImage, Frame, ImageFormat, RgbaImage, imageops::FilterType};

/// The size a `width`×`height` picture is shrunk to for a `box_w`×`box_h` box: covered, it keeps the larger of the
/// two ratios (what's cut off is never drawn), contained, the smaller; never larger than it is.
pub fn shrunk_size(width: u32, height: u32, box_w: u32, box_h: u32, cover: bool) -> (u32, u32) {
    if width == 0 || height == 0 || box_w == 0 || box_h == 0 {
        return (width, height);
    }
    let (rw, rh) = (box_w as f64 / width as f64, box_h as f64 / height as f64);
    let ratio = if cover { rw.max(rh) } else { rw.min(rh) };
    if ratio >= 1. {
        return (width, height);
    }
    (((width as f64 * ratio).ceil() as u32).max(1), ((height as f64 * ratio).ceil() as u32).max(1))
}

/// A frame shrunk to `w`×`h`: past twice that, first averaged down to twice it (an area average, many times faster),
/// then Catmull-Rom the rest of the way.
fn shrink(buffer: RgbaImage, w: u32, h: u32) -> RgbaImage {
    let (bw, bh) = buffer.dimensions();
    let picture = DynamicImage::ImageRgba8(buffer);
    let picture = if bw > w * 2 && bh > h * 2 { picture.thumbnail_exact(w * 2, h * 2) } else { picture };
    picture.resize_exact(w, h, FilterType::CatmullRom).into_rgba8()
}

/// A picture already decoded (a video's first picture) shrunk to the box as `shrink_frames` shrinks a frame, its
/// channels in the order they came (the filter treats each alike); one already smaller is left as it is.
pub fn shrink_pixels(buffer: RgbaImage, box_w: u32, box_h: u32, cover: bool) -> RgbaImage {
    let (w, h) = shrunk_size(buffer.width(), buffer.height(), box_w, box_h, cover);
    if (w, h) == buffer.dimensions() { buffer } else { shrink(buffer, w, h) }
}

/// Each frame shrunk to the box, in BGRA.
pub fn shrink_frames(bytes: &[u8], box_w: u32, box_h: u32, cover: bool) -> anyhow::Result<Vec<Frame>> {
    let format = image::guess_format(bytes)?;
    let frames: Vec<Frame> = match format {
        ImageFormat::Gif => image::codecs::gif::GifDecoder::new(Cursor::new(bytes))?.into_frames().collect::<Result<_, _>>()?,
        ImageFormat::WebP => {
            let mut decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))?;
            if decoder.has_animation() {
                // A frame's uncovered parts stay clear.
                decoder.set_background_color(image::Rgba([0, 0, 0, 0]))?;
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
            let (w, h) = shrunk_size(buffer.width(), buffer.height(), box_w, box_h, cover);
            let mut out = if (w, h) == buffer.dimensions() { buffer } else { shrink(buffer, w, h) };
            for pixel in out.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            Frame::from_parts(out, left, top, delay)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageEncoder;

    #[test]
    fn a_cover_keeps_the_larger_ratio() {
        // A 1024 square avatar in a 32 px circle.
        assert_eq!(shrunk_size(1024, 1024, 32, 32, true), (32, 32));
        // A 600×240 banner covering a 224×40 row: the width decides.
        assert_eq!(shrunk_size(600, 240, 224, 40, true), (224, 90));
        // Contained in a square, the long side fits.
        assert_eq!(shrunk_size(600, 240, 100, 100, false), (100, 40));
    }

    #[test]
    fn a_small_picture_stays_as_it_is() {
        assert_eq!(shrunk_size(16, 16, 32, 32, true), (16, 16));
        assert_eq!(shrunk_size(600, 240, 1200, 40, true), (600, 240));
    }

    #[test]
    fn frames_shrink_and_turn_bgra() {
        let mut png = Vec::new();
        let red = RgbaImage::from_pixel(64, 64, image::Rgba([255, 0, 0, 255]));
        image::codecs::png::PngEncoder::new(&mut png).write_image(&red, 64, 64, image::ExtendedColorType::Rgba8).unwrap();
        let frames = shrink_frames(&png, 16, 16, true).unwrap();
        let buf = frames[0].buffer();
        assert_eq!(buf.dimensions(), (16, 16));
        // Red in BGRA: blue's place holds 255.
        assert_eq!(buf.get_pixel(8, 8).0, [0, 0, 255, 255]);
    }

    #[test]
    fn every_frame_of_an_animation_comes_out_shrunk() {
        let mut gif = Vec::new();
        {
            let mut enc = image::codecs::gif::GifEncoder::new(&mut gif);
            let frames = (0..3u8).map(|i| Frame::new(RgbaImage::from_pixel(200, 200, image::Rgba([i * 80, 0, 0, 255]))));
            enc.encode_frames(frames).unwrap();
        }
        let frames = shrink_frames(&gif, 50, 50, true).unwrap();
        assert_eq!(frames.len(), 3);
        assert!(frames.iter().all(|f| f.buffer().dimensions() == (50, 50)));
    }
    #[test]
    fn a_decoded_picture_shrinks_to_its_box_with_its_channels_in_place() {
        // A video's first picture, 1280×720 in BGRA, in a 400×300 box it's contained in.
        let bgra = RgbaImage::from_pixel(1280, 720, image::Rgba([10, 20, 30, 255]));
        let out = shrink_pixels(bgra, 400, 300, false);
        assert_eq!(out.dimensions(), (400, 225));
        assert_eq!(out.get_pixel(200, 100).0, [10, 20, 30, 255]);
        // Smaller than its box, it stays as it is.
        let small = RgbaImage::from_pixel(320, 180, image::Rgba([1, 2, 3, 255]));
        assert_eq!(shrink_pixels(small, 640, 360, true).dimensions(), (320, 180));
    }
}

#[cfg(test)]
mod timing {
    /// PROBE_DIR=<folder with anim.gif and anim.webp> cargo test -p picture-shrink -- --ignored --nocapture
    #[test]
    #[ignore]
    fn animated_pictures_take_a_moment() {
        let Ok(dir) = std::env::var("PROBE_DIR") else { return };
        for f in ["anim.gif", "anim.webp"] {
            let bytes = std::fs::read(format!("{dir}/{f}")).unwrap();
            let t = std::time::Instant::now();
            let frames = super::shrink_frames(&bytes, 60, 60, true).unwrap();
            eprintln!("{f}: {} frames in {:?}", frames.len(), t.elapsed());
        }
    }
}
