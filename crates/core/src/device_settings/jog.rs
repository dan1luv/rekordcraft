//! Custom jog image preparation for USB devices.
// Ported from rbxport (crates/rbl-devices/src/jog_image.rs).
// Copyright (c) 2026 Chris Le, GPL-2.0-or-later; used here under GPL-3.0-or-later.

/// Maximum source image size.
pub const MAX_SOURCE_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum stored JPEG size.
const MAX_JPEG_BYTES: u64 = 4 * 1024 * 1024;
pub const PATH: &str = "rekordbox_customimage.jpeg";

/// Validate and convert a chosen JPEG/PNG to the current writer's square,
/// black-matted JPEG, without upscaling images smaller than 800 pixels.
pub fn prepare(bytes: &[u8]) -> anyhow::Result<Vec<u8>> {
    let format = image::guess_format(bytes)?;
    if !matches!(format, image::ImageFormat::Jpeg | image::ImageFormat::Png) {
        return Err(anyhow::anyhow!("Choose a JPEG or PNG image."));
    }
    if bytes.len() as u64 > MAX_SOURCE_BYTES {
        return Err(anyhow::anyhow!(
            "The chosen image is too large (maximum 32 MiB).",
        ));
    }
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode()?;
    let rgba = decoded.into_rgba8();
    let (width, height) = rgba.dimensions();
    let side = width.max(height).min(800);
    if side == 0 {
        return Err(anyhow::anyhow!("The image is empty."));
    }
    let mut rgb = image::RgbImage::new(width, height);
    for (pixel, source) in rgb.pixels_mut().zip(rgba.pixels()) {
        for channel in 0..3 {
            pixel[channel] =
                u8::try_from((u16::from(source[channel]) * u16::from(source[3]) + 127) / 255)?;
        }
    }
    drop(rgba);
    let original_side = width.max(height);
    let square = if width == height {
        rgb
    } else {
        let mut square = image::RgbImage::new(original_side, original_side);
        image::imageops::replace(
            &mut square,
            &rgb,
            i64::from((original_side - width) / 2),
            i64::from((original_side - height) / 2),
        );
        square
    };
    let square = if original_side == side {
        square
    } else {
        image::imageops::resize(&square, side, side, image::imageops::FilterType::Lanczos3)
    };
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode_image(&square)?;
    Ok(out)
}

pub fn validate(bytes: &[u8]) -> anyhow::Result<()> {
    if bytes.len() as u64 > MAX_JPEG_BYTES {
        return Err(anyhow::anyhow!(
            "The stored image is too large (maximum 4 MiB).",
        ));
    }
    if image::guess_format(bytes)? != image::ImageFormat::Jpeg {
        return Err(anyhow::anyhow!("The stored image is not a JPEG."));
    }
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(800);
    limits.max_image_height = Some(800);
    limits.max_alloc = Some(4 * 1024 * 1024);
    reader.limits(limits);
    reader.decode()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
    fn png(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
        let image = DynamicImage::ImageRgba8(RgbaImage::from_pixel(width, height, Rgba(color)));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, ImageFormat::Png).unwrap();
        bytes.into_inner()
    }
    #[test]
    fn sizes_padding_and_alpha_match_the_jog_image_contract() {
        for (width, height, expected) in [
            (799, 799, 799),
            (800, 800, 800),
            (801, 801, 800),
            (640, 320, 640),
            (320, 640, 640),
            (1200, 600, 800),
            (600, 1200, 800),
        ] {
            let bytes = prepare(&png(width, height, [240, 80, 20, 255])).unwrap();
            assert_eq!(&bytes[..2], &[0xff, 0xd8]);
            let rgb = image::load_from_memory(&bytes).unwrap().to_rgb8();
            assert_eq!(rgb.dimensions(), (expected, expected));
            assert!(rgb.get_pixel(expected / 2, expected / 2)[0] > 220);
            if width != height {
                let corner = rgb.get_pixel(0, 0);
                assert!(
                    corner.0.iter().all(|&channel| channel < 5),
                    "{width}x{height}: {corner:?}"
                );
            }
        }
        for (alpha, red) in [(0, 0), (128, 120), (255, 240)] {
            let bytes = prepare(&png(32, 32, [240, 80, 20, alpha])).unwrap();
            let rgb = image::load_from_memory(&bytes).unwrap().to_rgb8();
            assert!((i16::from(rgb.get_pixel(16, 16)[0]) - red).abs() < 5);
        }
        assert!(prepare(b"not an image").is_err());
    }
    #[test]
    fn rejects_invalid_and_oversized_images() {
        assert!(validate(b"not an image").is_err());
        assert!(validate(&png(32, 32, [0; 4])).is_err());
        assert!(validate(&vec![0; MAX_JPEG_BYTES as usize + 1]).is_err());
        assert!(prepare(&png(4097, 1, [255, 0, 0, 255])).is_err());
        let prepared = prepare(&png(32, 16, [255, 0, 0, 255])).unwrap();
        validate(&prepared).unwrap();
        validate(&prepare(&prepared).unwrap()).unwrap();
    }
}
