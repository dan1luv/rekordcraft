//! Mixer DSP: biquads, the 3-band EQ and the isolator in its place, the one-knob filter and the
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

/// Crossover points of the isolator, as rekordbox's.
pub const EQ_LOW_HZ: f64 = 284.0;
pub const EQ_HIGH_HZ: f64 = 4649.0;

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

/// What HIGH, MID and LOW do, as rekordbox's EQ/ISOLATOR and EQ Type.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EqMode {
    /// Splits the sound in three: a knob down kills its band.
    Isolator,
    /// The EQ of the DJM-900NXS: three wide bells, down to -26 dB.
    Nxs,
    /// The EQ of the DJM-900NXS2: shelves for HIGH and LOW, a bell for MID.
    Nxs2,
}

impl EqMode {
    pub fn of(v: f64) -> Self {
        if v >= 2.0 {
            EqMode::Nxs2
        } else if v >= 1.0 {
            EqMode::Nxs
        } else {
            EqMode::Isolator
        }
    }
}

/// The bells' gain in dB at every 16th of a knob's 256 places.
const BELL_DB: [f64; 17] = [-26.4, -17.1, -11.1, -6.9, -4.3, -2.7, -1.6, -0.65, 0.0, 0.64, 1.38, 2.06, 2.72, 3.5, 4.28, 5.24, 6.05];

/// A knob's (0..1) gain in dB; around the middle it is 0.
pub fn eq_db(mode: EqMode, band: usize, knob: f64) -> f64 {
    let k = knob.clamp(0.0, 1.0) * 255.0;
    if (126.0..=129.0).contains(&k) {
        0.0
    } else if mode == EqMode::Nxs2 && band != 1 {
        if k < 126.0 {
            0.45 - 20.0 * (1.15 - k / 126.0).powi(2)
        } else {
            6.0 * (k - 129.0) / 126.0
        }
    } else {
        let (i, part) = ((k / 16.0) as usize, (k / 16.0).fract());
        BELL_DB[i] + (BELL_DB[i + 1] - BELL_DB[i]) * part
    }
}

/// A knob's (0..1) gain as the isolator's: 0 at the left end, 1 around the middle, +6 dB at the
/// right one.
pub fn iso_knob_gain(knob: f64) -> f32 {
    let k = knob.clamp(0.0, 1.0) * 255.0;
    let g = if k < 11.2 {
        0.0006 * k * k
    } else if k < 131.0 {
        (0.0082 * k - 0.0164).min(1.0)
    } else {
        1.0 + (k - 131.0) * 0.00803
    };
    g as f32
}

impl Biquad {
    /// From an analog filter `(n[0] s² + n[1] s + n[2]) / (d[0] s² + d[1] s + d[2])` whose
    /// frequencies are in units of `freq`; the state is kept.
    fn set_analog(&mut self, freq: f64, rate: f64, n: [f64; 3], d: [f64; 3]) {
        let w = (PI * (freq / rate).clamp(1e-5, 0.49)).tan();
        let z = |c: [f64; 3]| [c[0] + c[1] * w + c[2] * w * w, 2.0 * (c[2] * w * w - c[0]), c[0] - c[1] * w + c[2] * w * w];
        let (n, d) = (z(n), z(d));
        (self.b0, self.b1, self.b2) = (n[0] / d[0], n[1] / d[0], n[2] / d[0]);
        (self.a1, self.a2) = (d[1] / d[0], d[2] / d[0]);
    }

    /// A bell of `g` at `freq` whose width narrows with the gain; `q` is its Q close to flat.
    pub(crate) fn set_bell(&mut self, freq: f64, rate: f64, q: f64, g: f64) {
        let (n, d) = if g >= 1.0 { (1.0 / q, 1.0 / (q * g)) } else { (g / q, 1.0 / q) };
        self.set_analog(freq, rate, [1.0, n, 1.0], [1.0, d, 1.0]);
    }

    /// Shelves of `g` above or below `freq`; `damp` is their damping.
    pub(crate) fn set_high_shelf(&mut self, freq: f64, rate: f64, damp: f64, g: f64) {
        let r = g.sqrt();
        let (n, d) = if g >= 1.0 { ([g, g * damp, g], [1.0, damp * r, g]) } else { ([g, damp * r, 1.0], [1.0, damp, 1.0]) };
        self.set_analog(freq, rate, n, d);
    }

    pub(crate) fn set_low_shelf(&mut self, freq: f64, rate: f64, damp: f64, g: f64) {
        let r = g.sqrt();
        let (n, d) = if g >= 1.0 { ([1.0, damp, 1.0], [1.0, damp / r, 1.0 / g]) } else { ([1.0, damp * r, g], [1.0, damp, 1.0]) };
        self.set_analog(freq, rate, n, d);
    }
}

/// The three-band EQ of a DJM: a filter per band, one after the other.
struct Bands {
    f: [Biquad; 3],
    /// The gains (dB) of the filters now, eased towards the knobs'.
    now: [f64; 3],
    /// What they were made for.
    made: Option<(EqMode, f64)>,
}

/// Frames between two steps of the gains.
const EQ_STEP: usize = 32;

impl Bands {
    fn process(&mut self, buf: &mut [f32], mode: EqMode, rate: f64, target: [f64; 3]) {
        if self.made != Some((mode, rate)) {
            self.f.iter_mut().for_each(Biquad::reset);
        }
        let all = self.made != Some((mode, rate));
        self.made = Some((mode, rate));
        let ease = 1.0 - (-(EQ_STEP as f64) / (rate * 0.005)).exp();
        for (n, part) in buf.chunks_mut(EQ_STEP * 2).enumerate() {
            for band in 0..3 {
                let (now, to) = (self.now[band], target[band]);
                if now == to && !(all && n == 0) {
                    continue;
                }
                let next = now + (to - now) * ease;
                self.now[band] = if (next - to).abs() < 0.005 { to } else { next };
                let g = 10f64.powf(self.now[band] / 20.0);
                let f = &mut self.f[band];
                match (mode, band) {
                    (EqMode::Nxs2, 0) => f.set_low_shelf(250.0, rate, 1.5, g),
                    (EqMode::Nxs2, 2) => f.set_high_shelf(2200.0, rate, 2.0, g),
                    (_, 0) => f.set_bell(70.0, rate, 0.08, g),
                    (_, 1) => f.set_bell(1000.0, rate, 0.11, g),
                    _ => f.set_bell(13_000.0, rate, 0.08, g),
                }
            }
            for fr in part.chunks_exact_mut(2) {
                for (ch, x) in fr.iter_mut().enumerate() {
                    *x = self.f.iter_mut().fold(*x, |x, f| f.tick(ch, x));
                }
            }
        }
    }
}

/// A channel's HIGH, MID and LOW, in the mode in use.
pub struct ChannelEq {
    iso: Isolator,
    bands: Bands,
    mode: EqMode,
}

impl ChannelEq {
    pub fn new(rate: f64) -> Self {
        ChannelEq { iso: Isolator::new(rate), bands: Bands { f: [Biquad::default(); 3], now: [0.0; 3], made: None }, mode: EqMode::Isolator }
    }

    /// The same settings with nothing played through yet.
    pub fn silent(&self) -> Self {
        let mut s = ChannelEq::new(self.iso.rate);
        s.iso.now = self.iso.now;
        s.bands.now = self.bands.now;
        s.mode = self.mode;
        s
    }

    /// `knobs`: LOW, MID and HIGH, 0..1 with the middle flat; None for a killed band, which is a
    /// knob at its left end.
    pub fn process(&mut self, buf: &mut [f32], mode: EqMode, rate: f64, knobs: [Option<f64>; 3]) {
        if mode != self.mode {
            // From flat: the other mode's filters have not heard the sound so far.
            let fresh = ChannelEq::new(rate);
            (self.iso, self.bands, self.mode) = (fresh.iso, fresh.bands, mode);
        }
        if mode == EqMode::Isolator {
            let gains = knobs.map(|k| iso_knob_gain(k.unwrap_or(0.0)));
            self.iso.configure(rate, EQ_LOW_HZ, EQ_HIGH_HZ);
            if !self.iso.is_flat(gains) {
                self.iso.process(buf, gains);
            }
            return;
        }
        let target = std::array::from_fn(|b| eq_db(mode, b, knobs[b].unwrap_or(0.0)));
        if target == [0.0; 3] && self.bands.now == [0.0; 3] {
            // Flat filters change nothing: they start clean when a knob is turned.
            self.bands.made = None;
        } else {
            self.bands.process(buf, mode, rate, target);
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
        for hz in [40.0, 284.0, 700.0, 4649.0, 8000.0, 16000.0] {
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
        // A boost of the low band: +6 dB = ×2 well below the crossover.
        let mut eq = Isolator::new(RATE);
        let boost = gain_at(40.0, |b| eq.process(b, [2.0, 1.0, 1.0]));
        assert!((boost - 2.0).abs() < 0.1, "boost {boost}");
    }

    #[test]
    fn eq_knobs_are_flat_in_the_middle_and_lead_to_their_ends() {
        for mode in [EqMode::Nxs, EqMode::Nxs2] {
            for band in 0..3 {
                assert_eq!(eq_db(mode, band, 0.5), 0.0);
                assert!((-26.5..-25.5).contains(&eq_db(mode, band, 0.0)) && (eq_db(mode, band, 1.0) - 6.0).abs() < 0.1);
                assert!((0..100).all(|k| eq_db(mode, band, f64::from(k) / 100.0) <= eq_db(mode, band, f64::from(k + 1) / 100.0)));
            }
        }
        assert_eq!((iso_knob_gain(0.0), iso_knob_gain(0.5)), (0.0, 1.0));
        assert!((iso_knob_gain(1.0) - 1.995).abs() < 0.01);
        assert!((0..100).all(|k| iso_knob_gain(f64::from(k) / 100.0) <= iso_knob_gain(f64::from(k + 1) / 100.0)));
    }

    #[test]
    fn the_eqs_turn_their_bands_down_but_not_off() {
        let db = |mode, hz, knobs: [Option<f64>; 3]| {
            let mut eq = ChannelEq::new(RATE);
            20.0 * f64::from(gain_at(hz, |b| eq.process(b, mode, RATE, knobs))).log10()
        };
        let mid = Some(0.5);
        for mode in [EqMode::Nxs, EqMode::Nxs2] {
            for (band, hz) in [(0, 70.0), (1, 1000.0), (2, 13_000.0)] {
                let with = |k| std::array::from_fn(|b| if b == band { k } else { mid });
                assert!(db(mode, hz, with(mid)).abs() < 0.01);
                // A shelf reaches its depth further away from its corner.
                let low = db(mode, hz, with(Some(0.0)));
                assert!((-27.0..-18.0).contains(&low), "{mode:?} {hz} Hz down: {low}");
                assert_eq!(low, db(mode, hz, with(None)), "killed: the knob's left end");
                let high = db(mode, hz, with(Some(1.0)));
                assert!((5.0..6.2).contains(&high), "{mode:?} {hz} Hz up: {high}");
            }
        }
        let kill = db(EqMode::Isolator, 70.0, [None, mid, mid]);
        assert!(kill < -45.0, "the isolator kills it: {kill}");
        // NXS2's LOW leaves the highs alone, NXS's wide bell still touches the middle.
        assert!(db(EqMode::Nxs2, 8000.0, [None, mid, mid]).abs() < 0.1);
        assert!(db(EqMode::Nxs, 1000.0, [Some(0.25), mid, mid]) < -0.2);
    }

    #[test]
    fn a_turned_knob_and_another_mode_do_not_click() {
        let mut eq = ChannelEq::new(RATE);
        let mut last = 0.0f32;
        let mut worst = 0.0f32;
        for n in 0..400 {
            let mut b: Vec<f32> = (0..64).flat_map(|i| [(2.0 * PI * 60.0 * f64::from(n * 64 + i) / RATE).sin() as f32 * 0.5; 2]).collect();
            let mode = if n < 300 { EqMode::Nxs2 } else { EqMode::Nxs };
            eq.process(&mut b, mode, RATE, [Some(if (100..200).contains(&n) { 0.0 } else { 0.5 }), Some(0.5), Some(0.5)]);
            for f in b.chunks_exact(2) {
                worst = worst.max((f[0] - last).abs());
                last = f[0];
            }
        }
        // 60 Hz at half scale moves 0.004 a frame at most.
        assert!(worst < 0.01, "a jump of {worst}");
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
