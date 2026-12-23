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

/// A picture as rekordbox keeps a playlist's: whole, a JPEG of at most `max` pixels a side.
/// One that is so already is left as it is.
pub fn whole_jpeg(bytes: &[u8], max: u32) -> Result<Vec<u8>> {
    let img = image::load_from_memory(bytes)?;
    let fits = img.width() <= max && img.height() <= max;
    if fits && image::guess_format(bytes)? == image::ImageFormat::Jpeg {
        return Ok(bytes.to_vec());
    }
    let img = if fits { img } else { img.resize(max, max, FilterType::Lanczos3) };
    jpeg(&img.to_rgb8())
}

/// The whole picture on a black `size`×`size` square, as rekordbox's small ones of a playlist.
pub fn boxed_jpeg(bytes: &[u8], size: u32) -> Result<Vec<u8>> {
    let img = image::load_from_memory(bytes)?.resize(size, size, FilterType::Lanczos3).to_rgb8();
    let mut square = image::RgbImage::new(size, size);
    image::imageops::overlay(&mut square, &img, i64::from((size - img.width()) / 2), i64::from((size - img.height()) / 2));
    jpeg(&square)
}

fn jpeg(img: &image::RgbImage) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88).encode_image(img)?;
    Ok(out)
}

/// MD5 in hex (RFC 1321): the `Hash` rekordbox's library keeps of a picture's file.
pub(crate) fn md5_hex(bytes: &[u8]) -> String {
    const TURNS: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];
    let mut msg = bytes.to_vec();
    msg.push(0x80);
    msg.resize((msg.len() + 8).next_multiple_of(64), 0);
    let end = msg.len() - 8;
    msg[end..].copy_from_slice(&(bytes.len() as u64 * 8).to_le_bytes());
    let mut h = [0x6745_2301u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    for block in msg.as_chunks::<64>().0 {
        let word = |k: usize| u32::from_le_bytes([block[k * 4], block[k * 4 + 1], block[k * 4 + 2], block[k * 4 + 3]]);
        let [mut a, mut b, mut c, mut d] = h;
        for i in 0..64usize {
            let (f, k) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let sine = (((i + 1) as f64).sin().abs() * 4_294_967_296.0) as u32;
            let sum = a.wrapping_add(f).wrapping_add(sine).wrapping_add(word(k));
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(sum.rotate_left(TURNS[i / 16][i % 4]));
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d]) {
            *x = x.wrapping_add(y);
        }
    }
    h.iter().flat_map(|x| x.to_le_bytes()).map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn md5_of_known_texts() {
        assert_eq!(super::md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(super::md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        // 55, 56, 63, 64 and 80 bytes: around the edges of a block.
        for (n, hash) in [(55, "ef1772b6dff9a122358552954ad0df65"), (56, "3b0c8ac703f828b04c6c197006d17218"), (63, "b06521f39153d618550606be297466d5"), (64, "014842d480b571495a4a0363793f7367"), (80, "b15af9cdabbaea0516866a33d8fd0f98")] {
            assert_eq!(super::md5_hex(&vec![b'a'; n]), hash, "{n}");
        }
    }

    #[test]
    fn whole_pictures_keep_their_shape() {
        let png = |w, h| {
            let mut b = Vec::new();
            image::RgbImage::from_pixel(w, h, image::Rgb([200; 3])).write_to(&mut std::io::Cursor::new(&mut b), image::ImageFormat::Png).unwrap();
            b
        };
        let size = |b: &[u8]| image::load_from_memory(b).map(|i| (i.width(), i.height())).unwrap();
        let big = super::whole_jpeg(&png(1200, 1600), 800).unwrap();
        assert_eq!(size(&big), (600, 800));
        assert_eq!(super::whole_jpeg(&big, 800).unwrap(), big, "a JPEG that fits stays the same file");
        assert_eq!(size(&super::whole_jpeg(&png(30, 40), 800).unwrap()), (30, 40));
        let small = image::load_from_memory(&super::boxed_jpeg(&big, 80).unwrap()).unwrap().to_rgb8();
        assert_eq!(small.dimensions(), (80, 80));
        assert!(small.get_pixel(1, 40)[0] < 20 && small.get_pixel(40, 1)[0] > 180, "black at the sides only");
    }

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
