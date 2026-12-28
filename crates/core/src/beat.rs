//! Tempo and beat grid detection.
//!
//! 1. A spectral-flux novelty curve (log-magnitude rises, ~344 frames/s), as a broadband
//!    curve and a kick-band curve (< 150 Hz).
//! 2. Tempo: autocorrelation of the novelty, summed over one, two, four and eight beats so
//!    that only a tempo whose beats, half bars and bars all repeat wins (this rejects the ¾
//!    and ⅔ tempos a single lag allows), searched in the DJ range 88–176 BPM, then refined
//!    to 0.01 BPM by comb-filtering the whole track.
//! 3. Phase: the comb position (in quarter frames) with the most kick-band novelty.
//! 4. Downbeat: arrangement changes (energy of the next bar against the last one) happen on
//!    bar starts; the beat position (of four) where they add up most is beat 1.

use crate::analysis::Beat;
use rustfft::{num_complex::Complex, Fft, FftPlanner};
use std::sync::Arc;

const WIN: usize = 1024;
/// Novelty frames per second (approximately; the hop is a whole number of samples).
const TARGET_FPS: f64 = 344.0;
/// Lowest and highest tempo reported.
const MIN_BPM: f32 = 88.0;
const MAX_BPM: f32 = 176.0;

/// The BPM range a detected tempo is folded into (rekordbox's "BPM range" preference),
/// in hundredths of a BPM.
static RANGE_LO: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(7_000);
static RANGE_HI: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(18_000);

/// Set the range detected tempos are reported in (doubled or halved to fit).
pub fn set_bpm_range(lo: f32, hi: f32) {
    use std::sync::atomic::Ordering::Relaxed;
    RANGE_LO.store((lo * 100.0) as u32, Relaxed);
    RANGE_HI.store((hi * 100.0) as u32, Relaxed);
}

fn fold_into_range(mut bpm: f32) -> f32 {
    use std::sync::atomic::Ordering::Relaxed;
    let lo = RANGE_LO.load(Relaxed) as f32 / 100.0;
    let hi = RANGE_HI.load(Relaxed) as f32 / 100.0;
    while bpm < lo && bpm * 2.0 <= hi {
        bpm *= 2.0;
    }
    while bpm > hi && bpm / 2.0 >= lo {
        bpm /= 2.0;
    }
    bpm
}

/// Streaming spectral-flux novelty.
pub struct Novelty {
    sr: u32,
    hop: usize,
    ring: Vec<f32>,
    pos: usize,
    since: usize,
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    buf: Vec<Complex<f32>>,
    prev: Vec<f32>,
    low_bins: std::ops::Range<usize>,
    top_bin: usize,
    /// Broadband flux per frame.
    pub full: Vec<f32>,
    /// Kick-band flux per frame.
    pub low: Vec<f32>,
    /// Per frame: log energy of the low, mid and high bands (for the downbeat).
    pub bands: Vec<[f32; 3]>,
    /// Per frame: pitch-class energy (80 Hz – 2 kHz), for harmony changes.
    pub chroma: Vec<[f32; 12]>,
    pitch: Vec<Option<usize>>,
}

impl Novelty {
    pub fn new(sr: u32) -> Self {
        let hop = (f64::from(sr) / TARGET_FPS).round().max(1.0) as usize;
        let bin = |hz: f32| (hz * WIN as f32 / sr as f32).round() as usize;
        Novelty {
            sr,
            hop,
            ring: vec![0.0; WIN],
            pos: 0,
            since: 0,
            fft: FftPlanner::new().plan_fft_forward(WIN),
            window: (0..WIN).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WIN as f32).cos()).collect(),
            buf: vec![Complex::default(); WIN],
            prev: vec![0.0; WIN / 2],
            low_bins: bin(30.0).max(1)..bin(150.0) + 1,
            top_bin: bin(12_000.0).min(WIN / 2),
            full: Vec::new(),
            low: Vec::new(),
            bands: Vec::new(),
            chroma: Vec::new(),
            pitch: (0..WIN / 2)
                .map(|k| {
                    let hz = k as f32 * sr as f32 / WIN as f32;
                    (80.0..2000.0).contains(&hz).then(|| ((12.0 * (hz / 440.0).log2()).round() as i32 + 69).rem_euclid(12) as usize)
                })
                .collect(),
        }
    }

    pub fn fps(&self) -> f64 {
        f64::from(self.sr) / self.hop as f64
    }

    /// Time (s) of a novelty frame: the centre of its window.
    pub fn time(&self, frame: f64) -> f64 {
        ((frame + 1.0) * self.hop as f64 - WIN as f64 / 2.0) / f64::from(self.sr)
    }

    /// The novelty frame (rounded) whose window is centred at `t` seconds.
    fn frame(&self, t: f64) -> usize {
        self.frame_at(t).round().max(0.0) as usize
    }

    /// The same, with its fraction (the inverse of [`Self::time`]).
    pub(crate) fn frame_at(&self, t: f64) -> f64 {
        (t * f64::from(self.sr) + WIN as f64 / 2.0) / self.hop as f64 - 1.0
    }

    /// `len` frames of the same curves on another time line: frame `j` is this one's `from(j)`.
    pub(crate) fn warped(&self, len: usize, from: impl Fn(usize) -> f64) -> Novelty {
        let mut n = Novelty::new(self.sr);
        for j in 0..len {
            let f = from(j).clamp(0.0, self.full.len().saturating_sub(1) as f64);
            n.full.push(at(&self.full, f));
            n.low.push(at(&self.low, f));
            n.bands.push(self.bands[f.round() as usize]);
            n.chroma.push(self.chroma[f.round() as usize]);
        }
        n
    }

    pub fn push(&mut self, x: f32) {
        self.ring[self.pos] = x;
        self.pos = (self.pos + 1) % WIN;
        self.since += 1;
        if self.since < self.hop {
            return;
        }
        self.since = 0;
        for i in 0..WIN {
            self.buf[i] = Complex::new(self.ring[(self.pos + i) % WIN] * self.window[i], 0.0);
        }
        self.fft.process(&mut self.buf);
        let (mut full, mut low) = (0.0f32, 0.0f32);
        let mut e = [0.0f32; 3];
        let mut chroma = [0.0f32; 12];
        let (b1, b2) = (self.low_bins.end, (2500.0 * WIN as f32 / self.sr as f32) as usize);
        for k in 1..self.top_bin {
            let m = self.buf[k].norm();
            let l = (1.0 + 1000.0 * m / WIN as f32).ln();
            let d = (l - self.prev[k]).max(0.0);
            self.prev[k] = l;
            full += d;
            if self.low_bins.contains(&k) {
                low += d;
            }
            e[if k < b1 { 0 } else if k < b2 { 1 } else { 2 }] += m * m;
            if let Some(pc) = self.pitch[k] {
                chroma[pc] += m;
            }
        }
        self.full.push(full / self.top_bin as f32);
        self.low.push(low / self.low_bins.len() as f32);
        self.bands.push(e.map(|v| (1e-9 + v).ln()));
        self.chroma.push(chroma);
    }
}

/// `x` minus its moving average over ±`w` frames, half-wave rectified.
pub(crate) fn whiten(x: &[f32], w: usize) -> Vec<f32> {
    let mut prefix = vec![0.0f64; x.len() + 1];
    for (i, v) in x.iter().enumerate() {
        prefix[i + 1] = prefix[i] + f64::from(*v);
    }
    (0..x.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(w), (i + w + 1).min(x.len()));
            (x[i] - ((prefix[b] - prefix[a]) / (b - a) as f64) as f32).max(0.0)
        })
        .collect()
}

pub(crate) fn at(x: &[f32], t: f64) -> f32 {
    let i = t.floor() as usize;
    let f = (t - i as f64) as f32;
    match (x.get(i), x.get(i + 1)) {
        (Some(a), Some(b)) => a + (b - a) * f,
        (Some(a), None) => *a,
        _ => 0.0,
    }
}

/// Autocorrelation of a zero-mean signal at a fractional lag.
fn acf(x: &[f32], lag: f64) -> f64 {
    let n = x.len() as f64 - lag - 1.0;
    if n < 1.0 {
        return 0.0;
    }
    let mut s = 0.0f64;
    for (i, v) in x.iter().take(n as usize).enumerate() {
        s += f64::from(*v) * f64::from(at(x, i as f64 + lag));
    }
    s / n
}

/// Sum of `x` on the comb `phase + k·period`, divided by the number of teeth.
fn comb(x: &[f32], period: f64, phase: f64) -> f64 {
    let (mut s, mut n) = (0.0f64, 0usize);
    let mut t = phase;
    while t < x.len() as f64 - 1.0 {
        s += f64::from(at(x, t));
        n += 1;
        t += period;
    }
    s / n.max(1) as f64
}

/// Best comb phase (frames, in quarter-frame steps) and its score.
fn best_phase(x: &[f32], period: f64) -> (f64, f64) {
    let mut best = (0.0, f64::MIN);
    let mut ph = 0.0;
    while ph < period {
        let s = comb(x, period, ph);
        if s > best.1 {
            best = (ph, s);
        }
        ph += 0.25;
    }
    best
}

#[doc(hidden)]
pub fn tempo(nov: &Novelty) -> Option<f32> {
    let fps = nov.fps();
    if nov.full.len() < (fps * 8.0) as usize {
        return None;
    }
    let w = (fps * 0.1) as usize;
    let sig: Vec<f32> = whiten(&nov.full, w).iter().zip(whiten(&nov.low, w)).map(|(f, l)| f + 0.5 * l).collect();
    let mean = sig.iter().sum::<f32>() / sig.len() as f32;
    let z: Vec<f32> = sig.iter().map(|v| v - mean).collect();
    // Coarse: summed autocorrelation at 1, 2, 4 and 8 beats.
    let lag = |bpm: f32| 60.0 * fps / f64::from(bpm);
    let score = |bpm: f32| [1.0, 2.0, 4.0, 8.0].iter().map(|m| acf(&z, m * lag(bpm))).sum::<f64>();
    let mut best = (MIN_BPM, f64::MIN);
    let mut bpm = MIN_BPM;
    while bpm < MAX_BPM {
        let s = score(bpm);
        if s > best.1 {
            best = (bpm, s);
        }
        bpm += 0.5;
    }
    // Fine: the comb over the whole track at 0.01 BPM.
    let fine = |bpm: f32| best_phase(&sig, lag(bpm)).1;
    let mut top = (best.0, f64::MIN);
    let mut bpm = best.0 - 0.6;
    while bpm <= best.0 + 0.6 {
        let s = fine(bpm);
        if s > top.1 {
            top = (bpm, s);
        }
        bpm += 0.01;
    }
    // A loud cross-rhythm can dominate autocorrelation (quadratic in
    // amplitude). Check competing subdivisions against the whole-track comb
    // before accepting it. Require both repeated accents and a clear gain.
    let primary = top;
    for ratio in [3.0 / 4.0, 4.0 / 3.0, 4.0 / 5.0, 5.0 / 4.0] {
        let candidate = primary.0 * ratio;
        if !(MIN_BPM..MAX_BPM).contains(&candidate) || score(candidate) < 0.6 * best.1 {
            continue;
        }
        let center = (candidate * 100.0).round();
        for step in -2..=2 {
            let alternative = (center + step as f32) / 100.0;
            let strength = fine(alternative);
            if strength > 1.25 * primary.1 && strength > top.1 {
                top = (alternative, strength);
            }
        }
    }
    let mut bpm = (top.0 * 100.0).round() / 100.0;
    // Most dance music is at a whole tempo: take it when it fits about as well.
    let whole = bpm.round();
    if (bpm - whole).abs() < 0.15 && fine(whole) >= 0.985 * top.1 {
        bpm = whole;
    }
    Some(fold_into_range(bpm))
}

/// The beat grid for a tempo: phase from the kick band, bar starts from arrangement changes.
pub(crate) fn grid(nov: &Novelty, bpm: f32, duration_s: f64) -> Vec<Beat> {
    let fps = nov.fps();
    let period = 60.0 * fps / f64::from(bpm);
    let w = (fps * 0.1) as usize;
    let (full, low) = (whiten(&nov.full, w), whiten(&nov.low, w));
    let sig: Vec<f32> = full.iter().zip(&low).map(|(f, l)| f + l).collect();
    let (rough, _) = best_phase(&sig, period);
    // The comb of kick and broadband flux can sit between a click and a late kick: take the
    // sharpest broadband attack near it, or one up to 60 ms away when the kick and broadband
    // flux there are clearly stronger.
    let near = attack_near(&full, period, rough, 0.025 * fps);
    let wide = attack_near(&full, period, rough, 0.06 * fps);
    let sharpness = |p: f64| comb(&sig, period, p.rem_euclid(period));
    let mut phase = if sharpness(wide) > WIDE_ATTACK * sharpness(near) { wide } else { near };
    // The comb can lock onto the off-beat (claps, hats, an off-beat bass).
    let off = attack_near(&full, period, phase + period / 2.0, 0.02 * fps);
    let c = offbeat_cues(nov, &full, &low, phase, off, period);
    if OFFBEAT_WEIGHTS.iter().zip(c).map(|(w, v)| w * v).sum::<f64>() < 0.0 {
        phase = off;
    }
    // It can also lock onto sixteenths (busy hats): try a quarter beat either way, and move
    // only on a clear margin.
    let mut best = (phase, -QUARTER_MARGIN);
    for q in [phase + period / 4.0, phase - period / 4.0] {
        let q = attack_near(&full, period, q, 0.02 * fps);
        let s = OFFBEAT_WEIGHTS.iter().zip(offbeat_cues(nov, &full, &low, phase, q, period)).map(|(w, v)| w * v).sum::<f64>();
        if s < best.1 {
            best = (q, s);
        }
    }
    phase = best.0;
    let period_s = 60.0 / f64::from(bpm);
    let first = (nov.time(phase) + ATTACK_TO_BEAT).rem_euclid(period_s);
    let count = ((duration_s - first) / period_s).ceil().max(0.0) as usize;
    let one = downbeat(nov, first, period_s, count);
    let tempo = (bpm * 100.0).round() as u16;
    (0..count)
        .map(|n| Beat { number: ((n + 4 - one) % 4 + 1) as u16, tempo, time_ms: ((first + n as f64 * period_s) * 1000.0).round() as u32 })
        .collect()
}

/// How much stronger an attack 25–60 ms from the comb's phase must be to be taken.
const WIDE_ATTACK: f64 = 1.2;

/// How much a quarter-beat shift must win by: on rekordbox's grids the true beat loses to a
/// quarter beat away by more than this on 1.5% of tracks.
const QUARTER_MARGIN: f64 = 0.15;

/// Weights of [`offbeat_cues`], in its order: logistic regression on rekordbox's own grids
/// of 1144 tracks. It tells the beat from the off-beat on 90% of tracks it was not fitted on
/// (5-fold cross-validation; 82% with the first three cues before). The mid-band rise (kick
/// click and snare) is the strongest cue; a high-band rise (hats) points to the off-beat.
const OFFBEAT_WEIGHTS: [f64; OFFBEAT_CUES] = [-0.277, 0.486, 0.112, 0.242, 1.0, -0.602, -0.213, 0.115, 0.194, 0.141, -0.023, 0.14];

/// Cues that `phase`, not `off` (half a beat away), is the beat; positive for `phase`.
/// Contrasts (a − b)/(a + b) between the two combs, unless noted:
/// 0 kick-band flux, 1 broadband flux, 2 the track's first attack nearer to `phase` (cosine),
/// 3–5 rise of the low, mid and high band energy, 6 two-beat alternation of the mid-band
/// rise (kick and snare alternate on beats, hats repeat on off-beats), 7–8 kick-band and
/// broadband flux in the loud half of the track only, 9–10 low and high band level in the
/// quarter beat after (difference of log energy), 11 the first kick nearer to `phase`.
pub const OFFBEAT_CUES: usize = 12;

fn offbeat_cues(nov: &Novelty, full: &[f32], low: &[f32], phase: f64, off: f64, period: f64) -> [f64; OFFBEAT_CUES] {
    let fps = nov.fps();
    let reach = 0.02 * fps;
    let contrast = |x: &[f32]| {
        let (a, b) = (peak_near(x, period, phase, reach), peak_near(x, period, off, reach));
        (a - b) / (a + b + 1e-9)
    };
    let total: Vec<f32> = nov.bands.iter().map(|b| b.iter().map(|v| v.exp()).sum::<f32>()).collect();
    let mut sorted = total.clone();
    sorted.sort_by(f32::total_cmp);
    let typical = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
    // The music starts where the energy first comes near its typical level; its first
    // attack is the strongest rise in the beat after that.
    let start = total.iter().position(|v| *v > 0.1 * typical).unwrap_or(0);
    let first_near = |x: &[f32]| {
        let end = (start + period as usize + 1).min(x.len());
        let first = (start..end).max_by(|a, b| x[*a].total_cmp(&x[*b])).unwrap_or(start) as f64;
        let near = |p: f64| (std::f64::consts::TAU * (first - p).rem_euclid(period) / period).cos();
        (near(phase) - near(off)) / 2.0
    };
    let rise = |b: usize| -> Vec<f32> {
        (0..nov.bands.len()).map(|i| if i == 0 { 0.0 } else { (nov.bands[i][b] - nov.bands[i - 1][b]).max(0.0) }).collect()
    };
    let mid = rise(1);
    let alternation = |p: f64| {
        let (a, b) = (peak_near(&mid, 2.0 * period, p, reach), peak_near(&mid, 2.0 * period, p + period, reach));
        (a - b).abs() / (a + b + 1e-9)
    };
    let loud = |x: &[f32]| -> Vec<f32> { x.iter().zip(&total).map(|(v, t)| if *t >= typical { *v } else { 0.0 }).collect() };
    let level = |b: usize, p: f64| {
        let n = (period / 4.0).max(1.0) as usize;
        let (mut s, mut k) = (0.0f64, 0usize);
        let mut t = p.rem_euclid(period);
        while (t as usize) + n < nov.bands.len() {
            s += (0..n).map(|j| f64::from(nov.bands[t as usize + j][b])).sum::<f64>();
            k += n;
            t += period;
        }
        s / k.max(1) as f64
    };
    [
        contrast(low),
        contrast(full),
        first_near(full),
        contrast(&rise(0)),
        contrast(&mid),
        contrast(&rise(2)),
        alternation(phase) - alternation(off),
        contrast(&loud(low)),
        contrast(&loud(full)),
        level(0, phase) - level(0, off),
        level(2, phase) - level(2, off),
        first_near(low),
    ]
}

/// How much the beat at `phase` (frames) is one, not the off-beat half a period later, over the
/// whole curve (positive: it is). The cues about where the track starts are left out: this is
/// for a part of one.
pub(crate) fn beat_margin(nov: &Novelty, period: f64, phase: f64) -> f64 {
    let fps = nov.fps();
    let w = (fps * 0.1) as usize;
    let (full, low) = (whiten(&nov.full, w), whiten(&nov.low, w));
    let near = |p: f64| attack_near(&full, period, p, 0.02 * fps);
    let cues = offbeat_cues(nov, &full, &low, near(phase), near(phase + period / 2.0), period);
    OFFBEAT_WEIGHTS.iter().zip(cues).enumerate().filter(|(i, _)| ![2, 11].contains(i)).map(|(_, (w, v))| w * v).sum()
}

/// Research helper: [`offbeat_cues`] with the beat at `beat_s` (true beat) against `frac` of a beat
/// later.
#[doc(hidden)]
pub fn offbeat_cues_at(nov: &Novelty, beat_s: f64, bpm: f64, frac: f64) -> [f64; OFFBEAT_CUES] {
    let fps = nov.fps();
    let period = 60.0 * fps / bpm;
    let w = (fps * 0.1) as usize;
    let (full, low) = (whiten(&nov.full, w), whiten(&nov.low, w));
    let phase = attack_near(&full, period, nov.frame(beat_s) as f64, 0.02 * fps);
    let off = attack_near(&full, period, phase + frac * period, 0.02 * fps);
    offbeat_cues(nov, &full, &low, phase, off, period)
}

/// The best comb score within ±`reach` frames of `phase`.
fn peak_near(x: &[f32], period: f64, phase: f64, reach: f64) -> f64 {
    let mut best = f64::MIN;
    let mut d = -reach;
    while d <= reach {
        best = best.max(comb(x, period, (phase + d).rem_euclid(period)));
        d += 0.25;
    }
    best
}

/// The comb phase within ±`reach` frames of `phase` with the most broadband rise: the
/// sharpest timing of an attack.
fn attack_near(full: &[f32], period: f64, phase: f64, reach: f64) -> f64 {
    let mut best = (phase, f64::MIN);
    let mut d = -reach;
    while d <= reach {
        let s = comb(full, period, (phase + d).rem_euclid(period));
        if s > best.1 {
            best = (phase + d, s);
        }
        d += 0.25;
    }
    best.0
}

/// From the peak of the broadband rise to where rekordbox puts the beat (s), measured on
/// rekordbox's own grids.
const ATTACK_TO_BEAT: f64 = 0.004;

/// Which of the first four beats starts a bar.
fn downbeat(nov: &Novelty, first: f64, period_s: f64, count: usize) -> usize {
    let s = downbeat_scores(nov, first, period_s, count);
    let mut total = [0.0f64; 4];
    // A pickup can precede the first full bar. Trust the track-start prior
    // less when chord changes over half, one and two bars and the kick rise
    // all have a unique maximum on the same beat away from the start.
    let mut weights = DOWNBEAT_WEIGHTS;
    if (1..4).any(|r| {
        [2, 3, 4, 11].iter().all(|&cue| {
            (0..4).all(|other| other == r || s[cue][r] > s[cue][other])
        })
    }) {
        weights[13] *= 0.5;
    }
    for (f, w) in s.iter().zip(weights) {
        let mean = f.iter().sum::<f64>() / 4.0;
        let sd = (f.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / 4.0).sqrt().max(1e-12);
        for r in 0..4 {
            total[r] += w * (f[r] - mean) / sd;
        }
    }
    (0..4).max_by(|a, b| total[*a].total_cmp(&total[*b])).unwrap_or(0)
}

/// Weights of the cues of [`downbeat_scores`], in its order, fitted on rekordbox's own grids
/// of 1144 tracks: it finds rekordbox's bar on 88% of tracks it was not fitted on (5-fold
/// cross-validation; 74% with the five cues before). The strongest cues: rekordbox counts
/// bars from the track's first beat on 85% of tracks, the kick coming in, and harmony
/// changes. Zero weights are cues that did not help.
const DOWNBEAT_WEIGHTS: [f64; 14] = [1.0, 0.5, 2.75, 0.0, 2.5, 0.0, 0.0, 2.75, -0.25, 3.5, -1.0, 0.75, -0.25, 5.75];

/// Per downbeat cue, a score for each of the four beat positions (beat index mod 4):
/// band-energy change over 1, 2, 4 and 8 bars, harmony (pitch-class) change over ½, 1, 2
/// and 4 bars (arrangements and chords change on bar starts), where the music and the kick
/// start, the rise of the high band, the kick band and the broadband flux on the beat, and
/// the first beat of the track.
#[doc(hidden)]
pub fn downbeat_scores(nov: &Novelty, first: f64, period_s: f64, count: usize) -> Vec<[f64; 4]> {
    let span = |n: usize| (nov.frame(first + n as f64 * period_s), nov.frame(first + (n + 1) as f64 * period_s).min(nov.bands.len()));
    let mean_of = |n: usize, f: &dyn Fn(usize) -> Vec<f32>| -> Vec<f32> {
        let (a, b) = span(n);
        let mut m: Vec<f32> = Vec::new();
        for i in a..b {
            let v = f(i);
            if m.is_empty() {
                m = vec![0.0; v.len()];
            }
            for (x, y) in m.iter_mut().zip(v) {
                *x += y;
            }
        }
        let k = (b.saturating_sub(a)).max(1) as f32;
        m.iter().map(|x| x / k).collect()
    };
    let bands: Vec<Vec<f32>> = (0..count).map(|n| mean_of(n, &|i| nov.bands[i].to_vec())).collect();
    let chroma: Vec<Vec<f32>> = (0..count)
        .map(|n| {
            let c = mean_of(n, &|i| nov.chroma[i].to_vec());
            let norm = c.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
            c.iter().map(|x| x / norm).collect()
        })
        .collect();
    let change = |feat: &[Vec<f32>], beats: usize, i: usize| -> f64 {
        if i < beats || i + beats > count || feat[i].is_empty() {
            return 0.0;
        }
        let dim = feat[i].len();
        (0..dim)
            .map(|k| {
                let after: f32 = (0..beats).map(|j| feat[i + j].get(k).copied().unwrap_or(0.0)).sum();
                let before: f32 = (1..=beats).map(|j| feat[i - j].get(k).copied().unwrap_or(0.0)).sum();
                f64::from((after - before).abs()) / beats as f64
            })
            .sum()
    };
    let mut out = vec![[0.0f64; 4]; 14];
    for i in 0..count {
        let r = i % 4;
        out[0][r] += change(&bands, 4, i);
        out[1][r] += change(&bands, 8, i);
        out[2][r] += change(&chroma, 2, i);
        out[3][r] += change(&chroma, 4, i);
        out[4][r] += change(&chroma, 8, i);
        out[5][r] += change(&bands, 16, i);
        out[6][r] += change(&bands, 32, i);
        out[7][r] += change(&chroma, 16, i);
    }
    // Where the music starts (most tracks start on a bar): the first beat with its typical
    // energy, overall and in the kick band.
    let level = |b: usize| -> Vec<f64> { bands.iter().map(|v| v.get(b).map_or(0.0, |x| f64::from(*x).exp())).collect() };
    let total: Vec<f64> = (0..count).map(|n| (0..3).map(|b| bands[n].get(b).map_or(0.0, |x| f64::from(*x).exp())).sum()).collect();
    for (row, series) in [(8usize, total), (9, level(0))] {
        let mut sorted = series.clone();
        sorted.sort_by(f64::total_cmp);
        let typical = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
        if let Some(i) = series.iter().position(|v| *v > 0.3 * typical) {
            out[row][i % 4] = 1.0;
        }
    }
    // Accents on the beat: how much the high band (crashes), the kick band and the broadband
    // flux rise in the first quarter of the beat against the last quarter of the one before.
    let q = (period_s / 4.0).max(0.01);
    let mean_band = |b: usize, t0: f64, t1: f64| -> f64 {
        let (a, z) = (nov.frame(t0.max(0.0)), nov.frame(t1).min(nov.bands.len()));
        if z <= a {
            return 0.0;
        }
        (a..z).map(|i| f64::from(nov.bands[i][b])).sum::<f64>() / (z - a) as f64
    };
    for i in 1..count {
        let t = first + i as f64 * period_s;
        let r = i % 4;
        out[10][r] += (mean_band(2, t, t + q) - mean_band(2, t - q, t)).max(0.0);
        out[11][r] += (mean_band(0, t, t + q) - mean_band(0, t - q, t)).max(0.0);
        let f = nov.frame(t);
        out[12][r] += (f.saturating_sub(2)..(f + 3).min(nov.full.len())).map(|k| f64::from(nov.full[k])).fold(0.0, f64::max);
    }
    // rekordbox counts bars from the first beat of the track on most tracks.
    out[13][0] = 1.0;
    out
}

/// Research helper: the kick-band and broadband novelty folded around given beat times,
/// as (offset ms, low, full) rows from −`span` to +`span` ms.
#[doc(hidden)]
pub fn fold_novelty(path: &std::path::Path, beats_ms: &[f64], span: f64) -> anyhow::Result<Vec<(f64, f64, f64)>> {
    let mut nov: Option<Novelty> = None;
    crate::analysis::decode_file(path, |buf, ch, sr| {
        let n = nov.get_or_insert_with(|| Novelty::new(sr));
        for f in buf.chunks_exact(ch) {
            n.push(f.iter().sum::<f32>() / ch as f32);
        }
    })?;
    let nov = nov.ok_or_else(|| anyhow::anyhow!("no audio"))?;
    let fps = nov.fps();
    let w = (fps * 0.1) as usize;
    let (low, full) = (whiten(&nov.low, w), whiten(&nov.full, w));
    let steps = (span / 1000.0 * fps) as i64;
    let mut rows = Vec::new();
    for d in -steps..=steps {
        let (mut l, mut f) = (0.0, 0.0);
        for b in beats_ms {
            let fr = nov.frame(b / 1000.0) as f64 + d as f64;
            if fr >= 0.0 {
                l += f64::from(at(&low, fr));
                f += f64::from(at(&full, fr));
            }
        }
        rows.push((d as f64 * 1000.0 / fps, l, f));
    }
    Ok(rows)
}

/// Research helper: decoded novelty for a file.
#[doc(hidden)]
pub fn novelty_of(path: &std::path::Path) -> anyhow::Result<Novelty> {
    let mut nov: Option<Novelty> = None;
    crate::analysis::decode_file(path, |buf, ch, sr| {
        let n = nov.get_or_insert_with(|| Novelty::new(sr));
        for f in buf.chunks_exact(ch) {
            n.push(f.iter().sum::<f32>() / ch as f32);
        }
    })?;
    nov.ok_or_else(|| anyhow::anyhow!("no audio"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_pulse_beats_intermittent_cross_rhythm() {
        let mut nov = Novelty::new(44_100);
        let fps = nov.fps();
        for i in 0..(fps * 60.0) as usize {
            let t = i as f64 / fps;
            let pulse = |period: f64| {
                let d = t - (t / period).round() * period;
                (-0.5 * (d / 0.006).powi(2)).exp() as f32
            };
            let beat = pulse(0.5);
            let accent = if t < 30.0 { pulse(0.625) } else { 0.0 };
            nov.full.push(beat + 1.8 * accent);
            nov.low.push(beat);
        }
        let detected = tempo(&nov).unwrap();
        assert!((detected - 120.0).abs() <= 0.05, "detected {detected}");
    }

    #[test]
    fn pickup_before_aligned_chord_and_kick_accents() {
        // Exactly 344 frames/s, with two pickup beats before a four-chord cycle.
        let mut nov = Novelty::new(44_032);
        let count = 64;
        for i in 0..(nov.fps() * count as f64 * 0.5) as usize {
            let t = i.saturating_sub(nov.frame(0.0)) as f64 / (nov.fps() * 0.5);
            let beat = t.floor() as usize;
            let accent = beat % 4 == 2 && t.fract() < 0.25;
            nov.bands.push([if accent { 2.0 } else { 0.0 }, 0.0, 0.0]);
            let mut chord = [0.0; 12];
            chord[((beat + 2) / 4) % 4] = 1.0;
            nov.chroma.push(chord);
            nov.full.push(0.0);
        }
        assert_eq!(downbeat(&nov, 0.0, 0.5, count), 2);
    }
}
