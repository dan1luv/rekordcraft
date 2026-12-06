//! High-resolution waveform of the loaded track, drawn like rekordbox's own: the detail view
//! takes its peaks straight from the decoded audio (one value per pixel, so single kick cycles
//! show), and its colour from low / mid / high band energies computed once at load time.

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
    /// Peak of the low, mid and high band signals (for the detail height).
    pub band_peak: [f32; 3],
}

pub struct WaveData {
    /// Stereo interleaved samples (shared with the player).
    pub samples: Arc<Vec<f32>>,
    pub rate: u32,
    pub frames: Vec<Frame>,
    /// Loudest peak of the track, for scaling.
    pub max_peak: f32,
    /// Loudest band levels, for scaling the 3-band view.
    pub max_band: [f32; 3],
    /// Typical loud band peaks, for weighing the bands in the detail height.
    pub peak_band: [f32; 3],
    /// Loudest detail level, so the loudest moment just reaches the edges.
    pub max_level: f32,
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

pub fn compute(samples: Arc<Vec<f32>>, rate: u32) -> WaveData {
    let n = samples.len() / 2;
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
    let mut bpk = [0f32; 3];
    for i in 0..n {
        let x = 0.5 * (samples[i * 2] + samples[i * 2 + 1]);
        let l0 = lp[0].run(x);
        let low = lp[1].run(l0);
        let h0 = hp[0].run(x);
        let high = hp[1].run(h0);
        let mid = bp.iter_mut().fold(x, |v, f| f.run(v));
        acc[0] = acc[0].max(samples[i * 2].abs().max(samples[i * 2 + 1].abs()));
        acc[1] += low * low;
        acc[2] += mid * mid;
        acc[3] += high * high;
        bpk[0] = bpk[0].max(low.abs());
        bpk[1] = bpk[1].max(mid.abs());
        bpk[2] = bpk[2].max(high.abs());
        cnt += 1;
        if i as f64 + 1.0 >= next {
            let c = cnt.max(1) as f32;
            frames.push(Frame { peak: acc[0], low: (acc[1] / c).sqrt(), mid: (acc[2] / c).sqrt(), high: (acc[3] / c).sqrt(), band_peak: bpk });
            acc = [0.0; 4];
            bpk = [0.0; 3];
            cnt = 0;
            next += hop;
        }
    }
    let max_peak = frames.iter().map(|f| f.peak).fold(0.0, f32::max).max(1e-4);
    let pct = |get: fn(&Frame) -> f32| {
        let mut v: Vec<f32> = frames.iter().map(get).collect();
        v.sort_by(f32::total_cmp);
        v.get(v.len() * 995 / 1000).copied().unwrap_or(1.0).max(1e-4)
    };
    let max_band = [pct(|f| f.low), pct(|f| f.mid), pct(|f| f.high)];
    let peak_band = [pct(|f| f.band_peak[0]), pct(|f| f.band_peak[1]), pct(|f| f.band_peak[2])];
    let max_level = frames.iter().map(|f| frame_level(f, peak_band)).fold(0.0, f32::max).max(1e-4);
    WaveData { samples, rate, frames, max_peak, max_band, peak_band, max_level }
}

/// Samples only, with no envelope frames: for players that draw no waveform.
pub fn bare(samples: Arc<Vec<f32>>, rate: u32) -> WaveData {
    WaveData { samples, rate, frames: Vec::new(), max_peak: 1.0, max_band: [1.0; 3], peak_band: [1.0; 3], max_level: 1.0 }
}

/// Raw level of one frame for the detail height: the band signals' peaks, bass weighing
/// most (each band against its own loudness). Peaks rather than energy, so at close zoom the
/// kick's cycles show as rekordbox's jagged edge.
fn frame_level(f: &Frame, max_band: [f32; 3]) -> f32 {
    let l = f.band_peak[0] / max_band[0];
    let m = 0.26 * f.band_peak[1] / max_band[1];
    let h = 0.2 * f.band_peak[2] / max_band[2];
    (l * l + m * m + h * h).sqrt()
}

impl WaveData {
    /// Height of the detail waveform between two times (0–1): the loudest short-window level.
    /// Energy rather than peak, so a kick keeps its body while sharp hi-hats stay low, as in
    /// rekordbox.
    pub fn level(&self, t0: f64, t1: f64) -> f32 {
        if t1 <= 0.0 || t0 >= self.duration_s() {
            return 0.0;
        }
        let (a, b) = self.frame_range(t0, t1);
        let l = self.frames[a..b].iter().map(|f| frame_level(f, self.peak_band)).fold(0.0, f32::max);
        (l / self.max_level).min(1.0).powf(0.85)
    }

    pub fn duration_s(&self) -> f64 {
        (self.samples.len() / 2) as f64 / f64::from(self.rate.max(1))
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
            self.samples[a * 2..b * 2].iter().fold(0.0, |m, x| m.max(x.abs()))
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

/// rekordbox's RGB colouring: bass red, mids green, highs blue, saturated so the strongest
/// band names the colour.
pub fn rgb(bands: [f32; 3]) -> eframe::egui::Color32 {
    // The upper bands carry less energy for the same loudness.
    let w = [bands[0], bands[1] * 1.1, bands[2] * 2.8];
    let top = w[0].max(w[1]).max(w[2]);
    if top <= 1e-6 {
        return eframe::egui::Color32::from_gray(120);
    }
    let c = |x: f32| (255.0 * (x / top).powf(2.2)) as u8;
    eframe::egui::Color32::from_rgb(c(w[0]), c(w[1]), c(w[2]))
}
