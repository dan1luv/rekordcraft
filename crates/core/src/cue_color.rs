//! The colours of single cues, as rekordbox numbers them.
//!
//! A hot cue's colour ([`crate::anlz::Cue::color`]) is a place in a table of 62 (from 1), which
//! `djmdCue.ColorTableIndex` and the drive's `PCP2` both hold; 0 is the slot's own colour. The
//! menu offers [`PICKER`]'s sixteen. The players' lamps have purer shades of the same hues: `PCP2` has
//! those next to the number. A memory cue has one of the eight colour labels (1–8, as tracks
//! have); `djmdCue.Color` holds it less one.

/// The colours on screen, from number 1.
const SCREEN: [u32; 62] = [
    0x305aff, 0x5073ff, 0x508cff, 0x50a0ff, 0x50b4ff, 0x50b0f2, 0x50aee8, 0x45acdb,
    0x00e0ff, 0x19daf0, 0x32d2e6, 0x21b4b9, 0x20aaa0, 0x1fa392, 0x19a08c, 0x14a584,
    0x14aa7d, 0x10b176, 0x30d26e, 0x37de5a, 0x3ceb50, 0x28e214, 0x7dc13d, 0x8cc832,
    0x9bd723, 0xa5e116, 0xa5dc0a, 0xaad208, 0xb4c805, 0xb4be04, 0xbab404, 0xc3af04,
    0xe1aa00, 0xffa000, 0xff9600, 0xff8c00, 0xff7500, 0xe0641b, 0xe0461e, 0xe0301e,
    0xe02823, 0xe62828, 0xff376f, 0xff2d6f, 0xff127b, 0xf51e8c, 0xeb2da0, 0xe637b4,
    0xde44cf, 0xde448d, 0xe630b4, 0xe619dc, 0xe600ff, 0xdc00ff, 0xcc00ff, 0xb432ff,
    0xb93cff, 0xc542ff, 0xaa5aff, 0xaa72ff, 0x8272ff, 0x6473ff,
];

/// The colours written for players, from number 1.
const DEVICE: [u32; 62] = [
    0x0000ff, 0x001cff, 0x0038ff, 0x0054ff, 0x0070ff, 0x008cff, 0x00a8ff, 0x00c4ff,
    0x00e0ff, 0x00ffff, 0x00ffe8, 0x00ffd1, 0x00ffba, 0x00ffa3, 0x00ff8c, 0x00ff75,
    0x00ff5e, 0x00ff47, 0x00ff30, 0x00ff1a, 0x00ff00, 0x1aff00, 0x33ff00, 0x4dff00,
    0x66ff00, 0x80ff00, 0x99ff00, 0xb3ff00, 0xccff00, 0xe6ff00, 0xffff00, 0xffe800,
    0xffd100, 0xffba00, 0xffa300, 0xff8c00, 0xff7500, 0xff5e00, 0xff4700, 0xff3000,
    0xff1a00, 0xff0000, 0xff0017, 0xff002e, 0xff0045, 0xff005c, 0xff0073, 0xff008a,
    0xff00a1, 0xff00b8, 0xff00cf, 0xff00e6, 0xff00ff, 0xe600ff, 0xcc00ff, 0xb300ff,
    0x9900ff, 0x8000ff, 0x6600ff, 0x4d00ff, 0x3300ff, 0x1a00ff,
];

/// The colours the hot cue menu offers, four to a row.
pub const PICKER: [u8; 16] = [49, 56, 60, 62, 1, 5, 9, 14, 18, 22, 26, 30, 32, 38, 42, 45];

/// The colours rekordbox gives a hot cue and a hot loop that have none of their own.
const DEFAULT_CUE: u32 = 0x28e214;
const DEFAULT_LOOP: u32 = 0xff8c00;

/// The most a cue's colour can be: hot cues have a table, memory cues the eight labels.
pub fn valid(hot_cue: u32, color: u8) -> u8 {
    let most = if hot_cue > 0 { SCREEN.len() as u8 } else { 8 };
    if color <= most { color } else { 0 }
}

/// Hot cue colour `n` as shown (0xRRGGBB); `None` for 0 and numbers past the table.
pub fn screen(n: u8) -> Option<u32> {
    SCREEN.get(usize::from(n).checked_sub(1)?).copied()
}

/// Hot cue colour `n` as written for players.
pub fn device(n: u8) -> Option<u32> {
    DEVICE.get(usize::from(n).checked_sub(1)?).copied()
}

/// The number of a colour in a rekordbox xml, 0 for the ones rekordbox writes for a hot cue
/// or loop without a colour of its own, and for any other.
pub fn from_xml(rgb: u32, is_loop: bool) -> u8 {
    if rgb == if is_loop { DEFAULT_LOOP } else { DEFAULT_CUE } {
        return 0;
    }
    SCREEN.iter().position(|c| *c == rgb).map_or(0, |i| i as u8 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_colours() {
        assert_eq!((screen(0), screen(1), screen(62), screen(63)), (None, Some(0x305aff), Some(0x6473ff), None));
        assert_eq!(device(42), Some(0xff0000));
        assert!(PICKER.iter().all(|n| screen(*n).is_some()));
        assert_eq!((from_xml(0xe62828, false), from_xml(0x28e214, false), from_xml(0xff8c00, true), from_xml(0x123456, false)), (42, 0, 0, 0));
        assert_eq!((valid(1, 42), valid(0, 42), valid(0, 8), valid(1, 200)), (42, 0, 8, 0));
    }
}
