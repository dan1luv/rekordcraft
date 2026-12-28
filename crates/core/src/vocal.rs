//! Where a track has vocals, as rekordbox keeps it: a level of 0–4 for every 1024 samples at
//! 22 050 Hz (46 ms), in the `PVDI` section of `ANLZ0000.2EX`.
//!
//! rekordbox finds them with a model of its own. Here the levels come from the track's vocal
//! part, separated from the rest by the STEMS engine: how loud it is against the whole track.
//! What a separation leaves of the other instruments in the vocal part is far below that, and
//! short sounds alone are not a voice.

use crate::phrase::MASK_KEY;

/// How long one level lasts.
pub const STEP_S: f64 = 1024.0 / 22_050.0;

/// The highest level: vocals for certain.
pub const MAX: u8 = 4;

/// The power of a sound in every [`STEP_S`], fed with interleaved samples.
pub struct Power {
    channels: usize,
    /// Frames in a step.
    step: f64,
    frame: u64,
    sum: f64,
    count: u32,
    out: Vec<f32>,
}

impl Power {
    pub fn new(channels: usize, rate: u32) -> Power {
        Power { channels: channels.max(1), step: STEP_S * f64::from(rate), frame: 0, sum: 0.0, count: 0, out: Vec::new() }
    }

    pub fn add(&mut self, interleaved: impl Iterator<Item = f32>) {
        let mut at = 0;
        for x in interleaved {
            self.sum += f64::from(x) * f64::from(x);
            self.count += 1;
            at += 1;
            if at == self.channels {
                at = 0;
                self.frame += 1;
                if self.frame as f64 >= (self.out.len() + 1) as f64 * self.step {
                    self.close();
                }
            }
        }
    }

    fn close(&mut self) {
        self.out.push((self.sum / f64::from(self.count.max(1))) as f32);
        (self.sum, self.count) = (0.0, 0);
    }

    pub fn finish(mut self) -> Vec<f32> {
        if self.count > 0 {
            self.close();
        }
        self.out
    }
}

/// How far below the track's own level (dB) the vocal part may be for the levels 4, 3, 2, 1.
const BELOW: [f32; 4] = [17.0, 20.0, 23.0, 26.0];
/// Steps on either side a level is measured over, so that the gaps between syllables do not count.
const REACH: usize = 6;
/// Steps the vocals have to last (about 0.6 s).
const SHORTEST: usize = 12;

/// The levels, from the [`Power`] of the vocal part and of the whole track.
pub fn levels(vocal: &[f32], track: &[f32]) -> Vec<u8> {
    // The track's own level: the mean power without the quiet places.
    let loudest = track.iter().copied().fold(0.0f32, f32::max);
    let loud: Vec<f32> = track.iter().copied().filter(|p| *p > loudest * 0.01).collect();
    if loud.is_empty() || loudest < 1e-7 {
        return vec![0; vocal.len()];
    }
    let own = loud.iter().sum::<f32>() / loud.len() as f32;
    let mut out: Vec<u8> = (0..vocal.len())
        .map(|i| {
            let near = &vocal[i.saturating_sub(REACH)..(i + REACH + 1).min(vocal.len())];
            let p = near.iter().sum::<f32>() / near.len() as f32;
            let below = 10.0 * (own / p.max(1e-12)).log10();
            BELOW.iter().position(|b| below <= *b).map_or(0, |k| MAX - k as u8)
        })
        .collect();
    let mut i = 0;
    while i < out.len() {
        let n = out[i..].iter().take_while(|l| (**l > 0) == (out[i] > 0)).count();
        if out[i] > 0 && n < SHORTEST + 2 * REACH {
            out[i..i + n].fill(0);
        }
        i += n;
    }
    out
}

/// Mask or unmask the levels of a `PVDI` section, as rekordbox does on a drive.
pub(crate) fn mask(levels: &mut [u8]) {
    // rekordbox's own key for it: each byte moved by 0xB0, read from the sixth on.
    for (x, k) in levels.iter_mut().zip(MASK_KEY.iter().cycle().skip(5)) {
        *x ^= k.wrapping_add(0xb0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_has_a_value_for_every_step() {
        for rate in [22_050, 44_100, 48_000, 96_000] {
            let mut p = Power::new(2, rate);
            // Ten seconds, in uneven blocks, the second half silent.
            let n = rate as usize * 10;
            let all: Vec<f32> = (0..n * 2).map(|i| if i < n { 0.5 } else { 0.0 }).collect();
            all.chunks(2 * 1_153).for_each(|c| p.add(c.iter().copied()));
            let v = p.finish();
            assert_eq!(v.len(), (10.0 / STEP_S).ceil() as usize, "{rate}");
            assert!((v[0] - 0.25).abs() < 1e-6 && v[100] == v[0] && v[110] == 0.0);
        }
    }

    #[test]
    fn a_voice_is_found_and_leftovers_are_not() {
        let track = vec![0.05f32; 400];
        // Leftovers 35 dB below the track, a voice 10 dB below it, and a click.
        let mut vocal = vec![0.05 * 10f32.powf(-3.5); 400];
        vocal[100..200].fill(0.005);
        vocal[300] = 0.05;
        let l = levels(&vocal, &track);
        assert_eq!(l.len(), 400);
        assert!(l[..90].iter().chain(&l[210..]).all(|x| *x == 0), "{l:?}");
        assert!(l[100..200].iter().all(|x| *x == MAX));
        // The pauses between words do not break it up.
        vocal[150..156].fill(0.0);
        assert!(levels(&vocal, &track)[100..200].iter().all(|x| *x > 0));
    }

    #[test]
    fn silence_has_no_vocals() {
        assert_eq!(levels(&[0.0; 5], &[0.0; 5]), [0; 5]);
        assert!(levels(&[], &[]).is_empty());
        assert_eq!(levels(&[0.0; 3], &[]), [0; 3]);
    }

    #[test]
    fn the_mask_is_its_own_undoing() {
        let levels: Vec<u8> = (0..100).map(|i| i % 5).collect();
        let mut m = levels.clone();
        mask(&mut m);
        // "n" + 0xB0, "-" + 0xB0 … over the first levels.
        assert_eq!(m[..3], [0x1e, 0xdd ^ 1, 0x1e ^ 2]);
        assert_ne!(m, levels);
        mask(&mut m);
        assert_eq!(m, levels);
    }
}
