//! Auto gain: how much a track is to be turned up or down to sound as loud as the others.
//!
//! rekordbox's Auto Gain (`djmdMixerParam` in its library) brings a track's integrated
//! loudness (ITU-R BS.1770: K-weighted, in 400 ms blocks, gated at −70 LUFS and at 10 LU under
//! the mean) to −10 LUFS: on 48 tracks of a rekordbox collection its gains are within 0.13 dB
//! of that on average, 0.95 dB at most.

use anyhow::Result;
use std::path::Path;

/// The loudness tracks are brought to.
pub const TARGET_LUFS: f64 = -10.0;

/// A second-order filter on two channels.
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [[f64; 2]; 2],
}

impl Biquad {
    fn run(&mut self, channel: usize, x: f64) -> f64 {
        let z = &mut self.z[channel];
        let y = self.b[0] * x + z[0];
        z[0] = self.b[1] * x - self.a[0] * y + z[1];
        z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// The two stages of BS.1770's K-weighting at any sample rate: a high shelf, then a high-pass.
fn k_weighting(rate: f64) -> [Biquad; 2] {
    let stage = |f0: f64, q: f64, b: &dyn Fn(f64) -> [f64; 3]| {
        let k = (std::f64::consts::PI * f0 / rate).tan();
        let a0 = 1.0 + k / q + k * k;
        Biquad { b: b(k).map(|x| x / a0), a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0], z: [[0.0; 2]; 2] }
    };
    let (q, vh) = (0.7071752369554196, 10f64.powf(3.999843853973347 / 20.0));
    let vb = vh.powf(0.4996667741545416);
    let shelf = stage(1681.974450955533, q, &|k| [vh + vb * k / q + k * k, 2.0 * (k * k - vh), vh - vb * k / q + k * k]);
    let mut high_pass = stage(38.13547087602444, 0.5003270373238773, &|_| [0.0; 3]);
    high_pass.b = [1.0, -2.0, 1.0];
    [shelf, high_pass]
}

fn lufs(power: f64) -> f64 {
    -0.691 + 10.0 * power.log10()
}

/// Measures the loudness of audio fed to it block by block.
#[derive(Default)]
pub struct Meter {
    filters: Option<[Biquad; 2]>,
    /// Power of each 100 ms.
    steps: Vec<f64>,
    sum: f64,
    count: u32,
}

impl Meter {
    pub fn push(&mut self, buf: &[f32], channels: usize, rate: u32) {
        let filters = self.filters.get_or_insert_with(|| k_weighting(f64::from(rate)));
        for frame in buf.chunks_exact(channels) {
            // A mono track sounds from both speakers.
            for c in 0..2 {
                let x = f64::from(frame[c.min(channels - 1)]);
                let y = filters[0].run(c, x);
                self.sum += filters[1].run(c, y).powi(2);
            }
            self.count += 1;
            if self.count >= rate / 10 {
                self.steps.push(self.sum / f64::from(self.count));
                (self.sum, self.count) = (0.0, 0);
            }
        }
    }

    /// The integrated loudness, or `None` for silence and tracks under 400 ms.
    pub fn integrated(&self) -> Option<f64> {
        let mean = |v: &[f64]| (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64);
        let blocks: Vec<f64> = self.steps.windows(4).map(|w| w.iter().sum::<f64>() / 4.0).filter(|p| lufs(*p) > -70.0).collect();
        let gate = lufs(mean(&blocks)?) - 10.0;
        let loud: Vec<f64> = blocks.into_iter().filter(|p| lufs(*p) > gate).collect();
        mean(&loud).map(lufs)
    }

    /// The auto gain in dB.
    pub fn auto_gain(&self) -> Option<f32> {
        self.integrated().map(|l| (TARGET_LUFS - l) as f32)
    }
}

/// The auto gain of a file, in dB; 0 for a silent one.
pub fn auto_gain(path: &Path) -> Result<f32> {
    let mut meter = Meter::default();
    crate::analysis::decode_file(path, |buf, channels, rate| meter.push(buf, channels, rate))?;
    Ok(meter.auto_gain().unwrap_or(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(db: f64, seconds: f64, rate: u32) -> Vec<f32> {
        let amp = 10f64.powf(db / 20.0);
        (0..(seconds * f64::from(rate)) as usize)
            .flat_map(|i| [(amp * (std::f64::consts::TAU * 1000.0 * i as f64 / f64::from(rate)).sin()) as f32; 2])
            .collect()
    }

    #[test]
    fn a_1_khz_sine_reads_as_ebu_tech_3341_asks() {
        for rate in [44_100, 48_000] {
            let mut m = Meter::default();
            m.push(&sine(-23.0, 20.0, rate), 2, rate);
            let l = m.integrated().unwrap();
            assert!((l + 23.0).abs() < 0.1, "{l} at {rate}");
            assert!((m.auto_gain().unwrap() - 13.0).abs() < 0.1);
        }
        // Quiet parts are gated out (test 3: −36, −23, −36 LUFS).
        let mut m = Meter::default();
        for (db, s) in [(-36.0, 10.0), (-23.0, 60.0), (-36.0, 10.0)] {
            m.push(&sine(db, s, 48_000), 2, 48_000);
        }
        assert!((m.integrated().unwrap() + 23.0).abs() < 0.1);
    }

    #[test]
    fn silence_has_no_loudness() {
        let mut m = Meter::default();
        m.push(&[0.0; 2 * 44_100], 2, 44_100);
        assert_eq!(m.integrated(), None);
        assert_eq!(Meter::default().auto_gain(), None);
    }
}
