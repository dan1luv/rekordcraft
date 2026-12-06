//! Length of an MP3 the way rekordbox measures it for the USB export.
//!
//! Measured on rekordbox 7.3's exports (53 files): the length in samples is the number of
//! MPEG frames times the samples per frame. Which frames count depends on the first frame:
//! - no `Xing`/`Info` header: every frame in the file;
//! - a `Xing`/`Info` header written by LAME (`LAME` tag after it): every frame, the header
//!   frame included;
//! - a `Xing`/`Info` header from another encoder (ffmpeg's `Lavc`/`Lavf`, or none named): every
//!   frame but the header frame. (Usually the count stored in the header, but some ffmpeg
//!   versions count the header frame there too; rekordbox does not.)

use std::path::Path;

const BITRATES_V1: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
const BITRATES_V2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

/// A Layer III frame header: (sample rate, samples per frame, frame length in bytes, side info length).
fn header(h: u32) -> Option<(u32, u32, usize, usize)> {
    if (h >> 21) & 0x7ff != 0x7ff {
        return None;
    }
    let ver = (h >> 19) & 3; // 3 = MPEG-1, 2 = MPEG-2, 0 = MPEG-2.5
    let layer = (h >> 17) & 3; // 1 = Layer III
    let bri = ((h >> 12) & 15) as usize;
    let sri = ((h >> 10) & 3) as usize;
    if ver == 1 || layer != 1 || bri == 0 || bri == 15 || sri == 3 {
        return None;
    }
    let rates: [u32; 3] = match ver {
        3 => [44_100, 48_000, 32_000],
        2 => [22_050, 24_000, 16_000],
        _ => [11_025, 12_000, 8_000],
    };
    let rate = rates[sri];
    let mono = (h >> 6) & 3 == 3;
    let pad = ((h >> 9) & 1) as usize;
    let (bitrate, spf, coef, side) = if ver == 3 {
        (BITRATES_V1[bri], 1152, 144, if mono { 17 } else { 32 })
    } else {
        (BITRATES_V2[bri], 576, 72, if mono { 9 } else { 17 })
    };
    let len = (coef * bitrate * 1000 / rate) as usize + pad;
    Some((rate, spf, len, side))
}

/// An MP3's length as rekordbox writes it to the drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Length {
    /// Samples the waveforms and beat grid cover.
    pub samples: u64,
    pub rate: u32,
    /// The total in the last slot of `PVBR`: the frame count of a non-LAME `Xing`/`Info`
    /// header when there is one (even when it counts the header frame), else `samples`.
    pub vbr_samples: u64,
}

/// The length of an MP3, or `None` if this is not an MP3 we can read.
pub fn total_samples(path: &Path) -> Option<Length> {
    // PCM data in a WAV or AIFF is full of bytes that look like frame headers.
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp3")) {
        return None;
    }
    let b = std::fs::read(path).ok()?;
    total_samples_of(&b)
}

pub fn total_samples_of(b: &[u8]) -> Option<Length> {
    if [&b"RIFF"[..], b"FORM", b"fLaC", b"OggS"].iter().any(|m| b.starts_with(m)) || b.get(4..8) == Some(b"ftyp") {
        return None;
    }
    let mut o = 0usize;
    if b.len() > 10 && &b[..3] == b"ID3" {
        let size = (usize::from(b[6]) << 21) | (usize::from(b[7]) << 14) | (usize::from(b[8]) << 7) | usize::from(b[9]);
        o = 10 + size + if b[5] & 0x10 != 0 { 10 } else { 0 };
    }
    let mut frames: u64 = 0;
    let mut first: Option<(u32, u32)> = None; // (rate, samples per frame)
    let mut xing = false;
    let mut lame = false;
    let mut header_frames: Option<u64> = None;
    while o + 4 <= b.len() {
        let h = u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let Some((rate, spf, len, side)) = header(h) else {
            o += 1;
            continue;
        };
        if first.is_none() {
            first = Some((rate, spf));
            let tag = b.get(o + 4 + side..o + 8 + side);
            if matches!(tag, Some(b"Xing") | Some(b"Info")) {
                xing = true;
                let word = |at: usize| b.get(at..at + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]));
                if word(o + 8 + side).is_some_and(|f| f & 1 != 0) {
                    header_frames = word(o + 12 + side).map(u64::from);
                }
                // LAME's extension follows the Xing data, at most a few dozen bytes on.
                lame = b.get(o + 4 + side..(o + len).min(b.len())).is_some_and(|f| f.windows(4).any(|w| w == b"LAME"));
            }
        }
        frames += 1;
        o += len.max(1);
    }
    let (rate, spf) = first?;
    let counted = if xing && !lame { frames.saturating_sub(1) } else { frames };
    let vbr = match header_frames {
        Some(n) if !lame => n,
        _ => counted,
    };
    Some(Length { samples: counted * u64::from(spf), rate, vbr_samples: vbr * u64::from(spf) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames of silence: MPEG-1 Layer III, 128 kbps, 44.1 kHz, stereo (417 bytes each).
    fn frames(n: usize, first: Option<&[u8]>) -> Vec<u8> {
        let mut out = Vec::new();
        for i in 0..n {
            let mut f = vec![0u8; 417];
            f[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
            if i == 0 {
                if let Some(x) = first {
                    f[4 + 32..4 + 32 + x.len()].copy_from_slice(x);
                }
            }
            out.extend(f);
        }
        out
    }

    fn xing(count: u32, encoder: &[u8]) -> Vec<u8> {
        let mut x = b"Info".to_vec();
        x.extend(1u32.to_be_bytes());
        x.extend(count.to_be_bytes());
        x.extend([0u8; 100]);
        x.extend(encoder);
        x
    }

    #[test]
    fn counts_like_rekordbox() {
        let len = |f: u64, v: u64| Some(Length { samples: f * 1152, rate: 44_100, vbr_samples: v * 1152 });
        assert_eq!(total_samples_of(&frames(10, None)), len(10, 10));
        // LAME: every frame, the Info frame too.
        assert_eq!(total_samples_of(&frames(10, Some(&xing(9, b"LAME3.100")))), len(10, 10));
        // ffmpeg: every frame but the Info frame; PVBR takes the header's count.
        assert_eq!(total_samples_of(&frames(10, Some(&xing(9, b"Lavc59.37")))), len(9, 9));
        assert_eq!(total_samples_of(&frames(10, Some(&xing(10, b"Lavc57.24")))), len(9, 10));
        // A WAV whose samples happen to look like frame headers is not an MP3.
        let mut wav = b"RIFF\0\0\0\0WAVE".to_vec();
        wav.extend(frames(10, None));
        assert_eq!(total_samples_of(&wav), None);
    }
}
