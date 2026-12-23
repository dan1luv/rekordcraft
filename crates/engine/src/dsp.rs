//! Mixer DSP: biquads, the 3-band EQ (a Linkwitz–Riley isolator), the one-knob filter and the
//! master limiter. Everything works on interleaved stereo in place and keeps its state between
//! buffers; nothing allocates.

use std::f64::consts::PI;

/// Transposed direct form II biquad, one per stereo channel.
#[derive(Clone, Copy, Default)]
pub struct Biquad {
    // f64: near the ends of the range (a few Hz, or close to Nyquist) f32 coefficients and
    // state are too coarse and the filter hisses and crackles.
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z: [[f64; 2]; 2],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    LowPass,
    HighPass,
    AllPass,
}

impl Biquad {
    pub fn new(shape: Shape, freq: f64, q: f64, rate: f64) -> Self {
        let mut b = Biquad::default();
        b.set(shape, freq, q, rate);
        b
    }

    /// RBJ cookbook coefficients; the state is kept so a moving cutoff does not click.
    pub fn set(&mut self, shape: Shape, freq: f64, q: f64, rate: f64) {
        let w = 2.0 * PI * (freq / rate).clamp(1e-5, 0.49);
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * q);
        let a0 = 1.0 + alpha;
        let (b0, b1, b2) = match shape {
            Shape::LowPass => ((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0),
            Shape::HighPass => ((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0),
            Shape::AllPass => (1.0 - alpha, -2.0 * c, 1.0 + alpha),
        };
        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = -2.0 * c / a0;
        self.a2 = (1.0 - alpha) / a0;
    }

    #[inline]
    pub fn tick(&mut self, ch: usize, x: f32) -> f32 {
        let z = &mut self.z[ch];
        let x = f64::from(x);
        let y = self.b0 * x + z[0];
        z[0] = self.b1 * x - self.a1 * y + z[1];
        z[1] = self.b2 * x - self.a2 * y;
        y as f32
    }

    pub fn reset(&mut self) {
        self.z = [[0.0; 2]; 2];
    }
}

const BUTTERWORTH_Q: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// A 4th-order Linkwitz–Riley low or high pass: two Butterworth biquads in a row.
#[derive(Clone, Copy, Default)]
struct Lr4 {
    a: Biquad,
    b: Biquad,
}

impl Lr4 {
    fn new(shape: Shape, freq: f64, rate: f64) -> Self {
        Lr4 { a: Biquad::new(shape, freq, BUTTERWORTH_Q, rate), b: Biquad::new(shape, freq, BUTTERWORTH_Q, rate) }
    }

    #[inline]
    fn tick(&mut self, ch: usize, x: f32) -> f32 {
        let y = self.a.tick(ch, x);
        self.b.tick(ch, y)
    }
}

/// Crossover points of the EQ, as Mixxx's defaults ([Mixer Profile] LoEQFrequency, HiEQFrequency).
pub const EQ_LOW_HZ: f64 = 246.0;
pub const EQ_HIGH_HZ: f64 = 2484.0;

/// Three-band isolator. The input splits at `lo` into low and rest (LR4), the rest at `hi`
/// into mid and high; the low band passes an all-pass at `hi` so all three stay in phase.
/// At unity gains the sum is an all-pass: the magnitude is flat. A gain of 0 kills the band.
pub struct Isolator {
    lo_lp: Lr4,
    lo_hp: Lr4,
    hi_lp: Lr4,
    hi_hp: Lr4,
    lo_ap: Biquad,
    /// Band gains applied now (eased towards the targets per frame).
    now: [f32; 3],
    rate: f64,
    freqs: (f64, f64),
}

impl Isolator {
    pub fn new(rate: f64) -> Self {
        let mut i = Isolator {
            lo_lp: Lr4::default(),
            lo_hp: Lr4::default(),
            hi_lp: Lr4::default(),
            hi_hp: Lr4::default(),
            lo_ap: Biquad::default(),
            now: [1.0; 3],
            rate: 0.0,
            freqs: (0.0, 0.0),
        };
        i.configure(rate, EQ_LOW_HZ, EQ_HIGH_HZ);
        i
    }

    pub fn configure(&mut self, rate: f64, lo: f64, hi: f64) {
        if (rate, (lo, hi)) == (self.rate, self.freqs) {
            return;
        }
        self.rate = rate;
        self.freqs = (lo, hi);
        self.lo_lp = Lr4::new(Shape::LowPass, lo, rate);
        self.lo_hp = Lr4::new(Shape::HighPass, lo, rate);
        self.hi_lp = Lr4::new(Shape::LowPass, hi, rate);
        self.hi_hp = Lr4::new(Shape::HighPass, hi, rate);
        self.lo_ap = Biquad::new(Shape::AllPass, hi, BUTTERWORTH_Q, rate);
    }

    /// The same settings with nothing played through yet.
    pub fn silent(&self) -> Self {
        Isolator { now: self.now, ..Isolator::new(self.rate) }
    }

    /// Whether the EQ is flat now and wants to stay flat: it can be skipped.
    pub fn is_flat(&self, gains: [f32; 3]) -> bool {
        gains == [1.0; 3] && self.now == [1.0; 3]
    }

    pub fn process(&mut self, buf: &mut [f32], gains: [f32; 3]) {
        let ease = 1.0 - (-1.0 / (self.rate as f32 * 0.005)).exp();
        for fr in buf.chunks_exact_mut(2) {
            for (n, t) in self.now.iter_mut().zip(gains) {
                *n += (t - *n) * ease;
                if (*n - t).abs() < 1e-5 {
                    *n = t;
                }
            }
            for (ch, x) in fr.iter_mut().enumerate() {
                let low = self.lo_ap.tick(ch, self.lo_lp.tick(ch, *x));
                let rest = self.lo_hp.tick(ch, *x);
                let mid = self.hi_lp.tick(ch, rest);
                let high = self.hi_hp.tick(ch, rest);
                *x = low * self.now[0] + mid * self.now[1] + high * self.now[2];
            }
        }
    }
}

/// The lowest and highest corner of the filter knob (Mixxx's filter effect).
pub const FILTER_MIN_HZ: f64 = 13.0;
pub const FILTER_MAX_HZ: f64 = 22050.0;

/// One-knob filter (Mixxx's QuickEffect "Filter"): `super1` below 0.5 closes a low pass,
/// above it opens a high pass, 0.5 is dry.
pub struct Filter {
    lp: Biquad,
    hp: Biquad,
    /// Smoothed knob position, and the dry/wet mix (wet fades in as the knob leaves the centre).
    knob: f64,
    wet: f32,
    rate: f64,
}

/// Mixxx's log taper for the cutoff (ControlLogPotmeterBehavior with -40 dB).
fn log_param_to_value(p: f64, min: f64, max: f64) -> f64 {
    crate::control::Behavior::Log { min, max, min_db: -40.0 }.param_to_value(p.clamp(0.0, 1.0))
}

/// The cutoffs for a knob position: (low pass, high pass) in Hz, None when that side is open.
pub fn filter_cutoffs(knob: f64) -> (Option<f64>, Option<f64>) {
    // LinkedLeft / LinkedRight, as Mixxx's super knob drives the two parameters.
    let lp = (knob < 0.5).then(|| log_param_to_value(knob * 2.0, FILTER_MIN_HZ, FILTER_MAX_HZ));
    let hp = (knob > 0.5).then(|| log_param_to_value((knob - 0.5) * 2.0, FILTER_MIN_HZ, FILTER_MAX_HZ).max(FILTER_MIN_HZ));
    (lp, hp)
}

impl Filter {
    pub fn new(rate: f64) -> Self {
        Filter { lp: Biquad::default(), hp: Biquad::default(), knob: 0.5, wet: 0.0, rate }
    }

    pub fn is_idle(&self, knob: f64) -> bool {
        self.wet == 0.0 && (knob - 0.5).abs() < 1e-3
    }

    pub fn process(&mut self, buf: &mut [f32], knob: f64, rate: f64) {
        self.process_q(buf, knob, rate, BUTTERWORTH_Q);
    }

    /// As [`Filter::process`], with the filters' Q (CFX's PARAM: the resonance).
    pub fn process_q(&mut self, buf: &mut [f32], knob: f64, rate: f64, q: f64) {
        if rate != self.rate {
            self.rate = rate;
            self.lp.reset();
            self.hp.reset();
        }
        // Coefficients are updated every 32 frames from a smoothed knob.
        let ease = 1.0 - (-32.0 / (rate * 0.02)).exp();
        let wet_step = 32.0 / (rate as f32 * 0.01);
        for block in buf.chunks_mut(64) {
            self.knob += (knob - self.knob) * ease;
            if (self.knob - knob).abs() < 1e-4 {
                self.knob = knob;
            }
            let (lp, hp) = filter_cutoffs(self.knob);
            let want = if (self.knob - 0.5).abs() < 0.01 { 0.0 } else { 1.0 };
            // Toward `want`, and held there (it used to step off 1 and back every block: a buzz).
            let wet_to = if want > self.wet { (self.wet + wet_step).min(1.0) } else { (self.wet - wet_step).max(want) };
            let (w0, w1) = (self.wet, wet_to);
            self.wet = wet_to;
            if w0 == 0.0 && w1 == 0.0 {
                self.lp.reset();
                self.hp.reset();
                continue;
            }
            self.lp.set(Shape::LowPass, lp.unwrap_or(rate * 0.49), q, rate);
            self.hp.set(Shape::HighPass, hp.unwrap_or(FILTER_MIN_HZ), q, rate);
            let n = (block.len() / 2).max(1) as f32;
            for (i, fr) in block.chunks_exact_mut(2).enumerate() {
                let w = w0 + (w1 - w0) * (i as f32 / n);
                for (ch, x) in fr.iter_mut().enumerate() {
                    let mut y = *x;
                    if lp.is_some() {
                        y = self.lp.tick(ch, y);
                    }
                    if hp.is_some() {
                        y = self.hp.tick(ch, y);
                    }
                    *x += (y - *x) * w;
                }
            }
        }
    }
}

/// Master limiter: instant attack, ~150 ms release, ceiling just under full scale. Keeps a hot
/// mix from hard clipping.
pub struct Limiter {
    gain: f32,
    release: f32,
}

pub const LIMIT_CEILING: f32 = 0.966; // -0.3 dBFS

impl Limiter {
    pub fn new(rate: f64) -> Self {
        Limiter { gain: 1.0, release: 1.0 - (-1.0 / (rate as f32 * 0.15)).exp() }
    }

    pub fn set_rate(&mut self, rate: f64) {
        self.release = 1.0 - (-1.0 / (rate as f32 * 0.15)).exp();
    }

    /// Whether it is reducing gain now.
    pub fn active(&self) -> bool {
        self.gain < 0.999
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        for fr in buf.chunks_exact_mut(2) {
            let peak = fr[0].abs().max(fr[1].abs());
            // Recover towards unity, but never past what keeps this frame under the ceiling.
            self.gain += (1.0 - self.gain) * self.release;
            if peak * self.gain > LIMIT_CEILING {
                self.gain = LIMIT_CEILING / peak;
            }
            fr[0] = (fr[0] * self.gain).clamp(-1.0, 1.0);
            fr[1] = (fr[1] * self.gain).clamp(-1.0, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;

    /// Level (RMS) of a sine at `hz` after `f`, measured after it settles.
    fn gain_at(hz: f64, mut f: impl FnMut(&mut [f32])) -> f32 {
        let n = 48_000;
        let mut buf: Vec<f32> = (0..n).flat_map(|i| {
            let x = (2.0 * PI * hz * i as f64 / RATE).sin() as f32;
            [x, x]
        }).collect();
        for block in buf.chunks_mut(512) {
            f(block);
        }
        let tail = &buf[buf.len() / 2..];
        let rms = (tail.iter().map(|x| x * x).sum::<f32>() / tail.len() as f32).sqrt();
        rms * std::f32::consts::SQRT_2
    }

    #[test]
    fn isolator_flat_at_unity() {
        for hz in [40.0, 246.0, 700.0, 2484.0, 8000.0, 16000.0] {
            let mut eq = Isolator::new(RATE);
            let g = gain_at(hz, |b| eq.process(b, [1.0, 1.0, 1.0]));
            assert!((g - 1.0).abs() < 0.02, "{hz} Hz: {g}");
        }
    }

    #[test]
    fn isolator_kills_bands() {
        let mut eq = Isolator::new(RATE);
        let low = gain_at(50.0, |b| eq.process(b, [0.0, 1.0, 1.0]));
        assert!(low < 0.05, "low kill leaves {low}");
        let mut eq = Isolator::new(RATE);
        let high = gain_at(12_000.0, |b| eq.process(b, [1.0, 1.0, 0.0]));
        assert!(high < 0.05, "high kill leaves {high}");
        let mut eq = Isolator::new(RATE);
        let mid = gain_at(800.0, |b| eq.process(b, [1.0, 0.0, 1.0]));
        assert!(mid < 0.3, "mid kill leaves {mid}");
        // A boost of the low band: +12 dB = ×4 well below the crossover.
        let mut eq = Isolator::new(RATE);
        let boost = gain_at(40.0, |b| eq.process(b, [4.0, 1.0, 1.0]));
        assert!((boost - 4.0).abs() < 0.2, "boost {boost}");
    }

    #[test]
    fn filter_sweeps() {
        assert_eq!(filter_cutoffs(0.5), (None, None));
        let (lp, _) = filter_cutoffs(0.0);
        assert!((lp.unwrap() - FILTER_MIN_HZ).abs() < 1e-6);
        // Low pass half closed passes lows, cuts highs.
        let mut f = Filter::new(RATE);
        let hi = gain_at(10_000.0, |b| f.process(b, 0.2, RATE));
        let mut f = Filter::new(RATE);
        let lo = gain_at(60.0, |b| f.process(b, 0.2, RATE));
        assert!(hi < 0.1 && lo > 0.9, "lp: hi {hi} lo {lo}");
        // High pass: the reverse.
        let mut f = Filter::new(RATE);
        let lo = gain_at(60.0, |b| f.process(b, 0.85, RATE));
        let mut f = Filter::new(RATE);
        let hi = gain_at(10_000.0, |b| f.process(b, 0.85, RATE));
        assert!(lo < 0.1 && hi > 0.9, "hp: lo {lo} hi {hi}");
        // Centre: untouched.
        let mut f = Filter::new(RATE);
        let g = gain_at(1000.0, |b| f.process(b, 0.5, RATE));
        assert!((g - 1.0).abs() < 1e-3);
    }

    #[test]
    fn limiter_holds_ceiling() {
        let mut l = Limiter::new(RATE);
        let mut buf: Vec<f32> = (0..9600).flat_map(|i| {
            let x = (i as f32 * 0.05).sin() * 2.0;
            [x, x]
        }).collect();
        l.process(&mut buf);
        assert!(buf.iter().all(|x| x.abs() <= LIMIT_CEILING + 1e-6));
        assert!(l.active());
    }
}
