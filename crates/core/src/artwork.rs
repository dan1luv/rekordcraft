//! Cover art: decoding, square thumbnails as JPEG.

use anyhow::Result;
use image::imageops::FilterType;

/// Decode any supported picture and return a `size`×`size` JPEG (centre-cropped).
pub fn thumbnail_jpeg(bytes: &[u8], size: u32) -> Result<Vec<u8>> {
    let img = image::load_from_memory(bytes)?;
    let thumb = img.resize_to_fill(size, size, FilterType::Lanczos3).to_rgb8();
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88);
    enc.encode_image(&thumb)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn makes_square_jpeg() {
        let img = image::RgbImage::from_fn(300, 200, |x, y| image::Rgb([x as u8, y as u8, 128]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let jpg = super::thumbnail_jpeg(&png, 80).unwrap();
        let back = image::load_from_memory(&jpg).unwrap();
        assert_eq!((back.width(), back.height()), (80, 80));
    }
}
