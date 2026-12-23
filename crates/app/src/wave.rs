//! High-resolution waveform of the loaded track, drawn like rekordbox's own: the detail view
//! takes its peaks straight from the decoded audio (one value per pixel, so single kick cycles
//! show), and its colour from low / mid / high band energies computed once at load time.

use rekordcraft_engine::stems::Stems;
use std::sync::Arc;

/// Band envelope frames per second.
pub const FPS: f64 = 600.0;

/// One envelope frame: peak of the signal, and RMS of the low, mid and high bands.
#[derive(Clone, Copy, Default)]
pub struct Frame {
    pub peak: f32,
    pub low: f32,
    pub mid: f32,
    pub high: f32,
}

pub struct WaveData {
    /// Stereo interleaved samples (shared with the player).
    pub samples: Arc<Vec<f32>>,
    pub rate: u32,
    pub frames: Vec<Frame>,
    /// Loudest band levels, for scaling the 3-band view.
    pub max_band: [f32; 3],
    /// Typical loud peak (a high percentile, so a lone click doesn't shrink the rest).
    pub loud_peak: f32,
    /// STEMS: drawn with these parts only.
    pub parts: Option<(Arc<Stems>, [bool; 4])>,
}

/// RBJ biquad.
#[derive(Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn new(rate: f32, hz: f32, high: bool) -> Self {
        let w = std::f32::consts::TAU * hz / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * std::f32::consts::FRAC_1_SQRT_2);
        let a0 = 1.0 + alpha;
        let (b0, b1, b2) = if high { ((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0) } else { ((1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0) };
        Biquad { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: -2.0 * cos / a0, a2: (1.0 - alpha) / a0, z1: 0.0, z2: 0.0 }
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Crossovers between the bands (Hz).
const LOW_HZ: f32 = 200.0;
const HIGH_HZ: f32 = 4_000.0;

/// The envelope frames of `n` samples, read by `at` (left and right).
pub fn envelope(n: usize, rate: u32, at: impl Fn(usize) -> [f32; 2]) -> Vec<Frame> {
    let hop = (f64::from(rate) / FPS).max(1.0);
    let r = rate as f32;
    // Two passes of each filter (24 dB/oct) keep the bands apart.
    let mut lp = [Biquad::new(r, LOW_HZ, false); 2];
    let mut hp = [Biquad::new(r, HIGH_HZ, true); 2];
    // The mid band is its own band-pass: subtracting the other two leaks bass through their
    // phase shift.
    let mut bp = [Biquad::new(r, LOW_HZ, true), Biquad::new(r, LOW_HZ, true), Biquad::new(r, HIGH_HZ, false), Biquad::new(r, HIGH_HZ, false)];
    let mut frames = Vec::with_capacity((n as f64 / hop) as usize + 1);
    let (mut acc, mut cnt, mut next) = ([0f32; 4], 0u32, hop);
    for i in 0..n {
        let [l, r] = at(i);
        let x = 0.5 * (l + r);
        let l0 = lp[0].run(x);
        let low = lp[1].run(l0);
        let h0 = hp[0].run(x);
        let high = hp[1].run(h0);
        let mid = bp.iter_mut().fold(x, |v, f| f.run(v));
        acc[0] = acc[0].max(l.abs().max(r.abs()));
        acc[1] += low * low;
        acc[2] += mid * mid;
        acc[3] += high * high;
        cnt += 1;
        if i as f64 + 1.0 >= next {
            let c = cnt.max(1) as f32;
            frames.push(Frame { peak: acc[0], low: (acc[1] / c).sqrt(), mid: (acc[2] / c).sqrt(), high: (acc[3] / c).sqrt() });
            acc = [0.0; 4];
            cnt = 0;
            next += hop;
        }
    }
    frames
}

pub fn compute(samples: Arc<Vec<f32>>, rate: u32) -> WaveData {
    let frames = envelope(samples.len() / 2, rate, |i| [samples[i * 2], samples[i * 2 + 1]]);
    let max_peak = frames.iter().map(|f| f.peak).fold(0.0, f32::max).max(1e-4);
    let pct = |get: fn(&Frame) -> f32| {
        let mut v: Vec<f32> = frames.iter().map(get).collect();
        v.sort_by(f32::total_cmp);
        v.get(v.len() * 995 / 1000).copied().unwrap_or(1.0).max(1e-4)
    };
    let loud_peak = pct(|f| f.peak).min(max_peak);
    let max_band = [pct(|f| f.low), pct(|f| f.mid), pct(|f| f.high)];
    WaveData { samples, rate, frames, max_band, loud_peak, parts: None }
}

/// Samples only, with no envelope frames: for players that draw no waveform.
pub fn bare(samples: Arc<Vec<f32>>, rate: u32) -> WaveData {
    WaveData { samples, rate, frames: Vec::new(), max_band: [1.0; 3], loud_peak: 1.0, parts: None }
}

impl WaveData {
    pub fn duration_s(&self) -> f64 {
        (self.samples.len() / 2) as f64 / f64::from(self.rate.max(1))
    }

    /// Left and right of sample `i`.
    pub fn at(&self, i: usize) -> [f32; 2] {
        let mix = [self.samples[i * 2], self.samples[i * 2 + 1]];
        match &self.parts {
            Some((stems, on)) => stems.sounding(i, mix, *on),
            None => mix,
        }
    }

    /// Largest absolute sample between two times (seconds), straight from the audio when the
    /// span is short, from the envelope frames otherwise.
    pub fn peak(&self, t0: f64, t1: f64) -> f32 {
        if t1 <= 0.0 || t0 >= self.duration_s() {
            return 0.0;
        }
        let r = f64::from(self.rate);
        let (a, b) = ((t0.max(0.0) * r) as usize, ((t1 * r) as usize).min(self.samples.len() / 2));
        if b <= a {
            return 0.0;
        }
        if b - a <= 4 * (r / FPS) as usize {
            (a..b).fold(0.0, |m, i| self.at(i).iter().fold(m, |m, x| m.max(x.abs())))
        } else {
            let (fa, fb) = self.frame_range(t0, t1);
            self.frames[fa..fb].iter().fold(0.0, |m, f| m.max(f.peak))
        }
    }

    fn frame_range(&self, t0: f64, t1: f64) -> (usize, usize) {
        let n = self.frames.len();
        let a = ((t0.max(0.0) * FPS) as usize).min(n);
        let b = ((t1 * FPS).ceil() as usize).clamp(a + 1, n.max(a + 1)).min(n);
        (a.min(b), b)
    }

    /// Mean band levels between two times.
    pub fn bands(&self, t0: f64, t1: f64) -> [f32; 3] {
        let (a, b) = self.frame_range(t0, t1);
        if b <= a {
            return [0.0; 3];
        }
        let mut s = [0f32; 3];
        for f in &self.frames[a..b] {
            s[0] += f.low;
            s[1] += f.mid;
            s[2] += f.high;
        }
        let n = (b - a) as f32;
        s.map(|x| x / n)
    }

    /// RMS-like body level between two times, for the brighter core of the overview.
    pub fn body(&self, t0: f64, t1: f64) -> f32 {
        let [l, m, h] = self.bands(t0, t1);
        (l * l + m * m + h * h).sqrt() * std::f32::consts::SQRT_2
    }
}

/// Display height (0–1) of a peak against the track's loudest: a power curve, so quiet parts
/// stay low and kicks reach the edges as in rekordbox.
pub fn height(peak: f32, max_peak: f32) -> f32 {
    (peak / max_peak).clamp(0.0, 1.0).powf(1.5)
}
