//! Beat grids that follow a changing tempo (rekordbox's Track Analysis Mode Dynamic and Auto).
//!
//! 1. The tempo over time: autocorrelation of the novelty curve in windows of 12 s, summed over
//!    one, two and four beats, and the smoothest strong path through them (Viterbi), within half
//!    an octave of the whole track's tempo.
//! 2. The beats: the chain of novelty peaks spaced by that tempo (dynamic programming, after
//!    Ellis), then a smooth curve through them, so that one late hit does not bend the grid.
//! 3. Time is stretched along that curve until the tempo is steady, and the grid of
//!    [`crate::beat`] finds the beat, the off-beat and the bar there.
//! 4. Each bar gets one tempo, as in rekordbox's own dynamic grids.
//!
//! Auto keeps the steady grid unless the dynamic one is clearly nearer to the attacks.

use crate::analysis::Beat;
use crate::beat::{at, grid, whiten, Novelty};
use rustfft::{num_complex::Complex, FftPlanner};
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

/// Preferences › Analysis › Track Analysis Mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Mode {
    /// One tempo for the whole track.
    #[default]
    Normal,
    /// The tempo follows the track.
    Dynamic,
    /// Dynamic only where the tempo changes.
    Auto,
}

static MODE: AtomicU8 = AtomicU8::new(0);

pub fn set_mode(mode: Mode) {
    MODE.store(mode as u8, Relaxed);
}

fn mode() -> Mode {
    [Mode::Normal, Mode::Dynamic, Mode::Auto][usize::from(MODE.load(Relaxed)).min(2)]
}

/// The grid in the chosen mode, from the track's tempo.
pub(crate) fn grid_as_set(nov: &Novelty, bpm: f32, duration_s: f64) -> Vec<Beat> {
    grid_in(mode(), nov, bpm, duration_s)
}

/// The grid in the given mode.
#[doc(hidden)]
pub fn grid_in(mode: Mode, nov: &Novelty, bpm: f32, duration_s: f64) -> Vec<Beat> {
    let steady = grid(nov, bpm, duration_s);
    if mode == Mode::Normal {
        return steady;
    }
    let Some(moving) = dynamic_grid(nov, bpm, duration_s) else { return steady };
    if mode == Mode::Auto && gain(nov, &steady, &moving) < AUTO_GAIN {
        return steady;
    }
    moving
}

/// How much nearer to the attacks the dynamic grid must be for Auto to take it.
/// Of 383 tracks whose steady grid is rekordbox's, two reach it; so do the three of its dynamic
/// grids that leave a steady one by more than a few milliseconds (`bench_dynamic -- 450`).
const AUTO_GAIN: f64 = 1.4;

/// The novelty on the beats of `moving` against that on the beats of `steady`.
#[doc(hidden)]
pub fn gain(nov: &Novelty, steady: &[Beat], moving: &[Beat]) -> f64 {
    let sig = signal(nov);
    let on = |beats: &[Beat]| {
        // Any phase: one grid may be on the off-beat of the other, where the hits are louder.
        let reach = beats.first().map_or(0, |b| (3000.0 / f64::from(b.tempo.max(1)) * nov.fps()) as i32);
        let frames: Vec<f64> = beats.iter().map(|b| nov.frame_at(f64::from(b.time_ms) / 1000.0)).collect();
        (-reach..=reach).map(|d| frames.iter().map(|f| f64::from(at(&sig, (f + f64::from(d)).max(0.0)))).sum::<f64>() / frames.len().max(1) as f64).fold(0.0, f64::max)
    };
    on(moving) / on(steady).max(1e-9)
}

/// Onsets of the whole spectrum and, less, the kick band, over their surroundings, a little
/// blurred. (With as much of the kick band the chain leaves the beat more often.)
fn signal(nov: &Novelty) -> Vec<f32> {
    let w = (nov.fps() * 0.1) as usize;
    let x: Vec<f32> = whiten(&nov.full, w).iter().zip(whiten(&nov.low, w)).map(|(f, l)| 2.0 * f + l).collect();
    let at = |i: i64| if i < 0 { 0.0 } else { x.get(i as usize).copied().unwrap_or(0.0) };
    const BLUR: [f32; 3] = [0.38, 0.24, 0.07];
    (0..x.len() as i64).map(|i| at(i) * BLUR[0] + (1..3).map(|d| (at(i - d) + at(i + d)) * BLUR[d as usize]).sum::<f32>()).collect()
}

const WINDOW_S: f64 = 12.0;
const HOP_S: f64 = 2.0;
/// Tempo steps per octave.
const STEPS: f64 = 240.0;
/// What a change by one step from a window to the next costs, in standard deviations of the
/// window's scores.
const STEP_COST: f64 = 0.7;
/// What the whole track's tempo is ahead by in every window, in the same unit.
const STEADY_LEAD: f64 = 2.0;

/// The beat period (frames) in the middle of each window, [`HOP_S`] apart from the start.
fn periods(nov: &Novelty, sig: &[f32], bpm: f32) -> Vec<f64> {
    let fps = nov.fps();
    let (win, hop) = ((WINDOW_S * fps) as usize, HOP_S * fps);
    let states = STEPS as usize + 1;
    let period = |s: f64| 60.0 * fps / f64::from(bpm) * 2f64.powf(0.5 - s / STEPS);
    let size = (2 * win).next_power_of_two();
    let mut planner = FftPlanner::<f32>::new();
    let (fwd, inv) = (planner.plan_fft_forward(size), planner.plan_fft_inverse(size));
    let windows = (sig.len() as f64 / hop).ceil().max(1.0) as usize;
    let mut scores: Vec<Vec<f64>> = Vec::with_capacity(windows);
    for k in 0..windows {
        let start = k as f64 * hop - win as f64 / 2.0;
        let mut buf: Vec<Complex<f32>> = (0..size)
            .map(|i| {
                let j = start as i64 + i as i64;
                Complex::new(if i < win && j >= 0 { sig.get(j as usize).copied().unwrap_or(0.0) } else { 0.0 }, 0.0)
            })
            .collect();
        let mean = buf[..win].iter().map(|c| c.re).sum::<f32>() / win as f32;
        for (i, c) in buf[..win].iter_mut().enumerate() {
            c.re = (c.re - mean) * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / win as f32).cos());
        }
        fwd.process(&mut buf);
        for c in &mut buf {
            *c = Complex::new(c.norm_sqr(), 0.0);
        }
        inv.process(&mut buf);
        let ac: Vec<f32> = buf[..win].iter().map(|c| c.re).collect();
        // Longer lags overlap less.
        let lag = |l: f64| f64::from(at(&ac, l)) / (1.0 - l / win as f64).max(0.2);
        let mut s: Vec<f64> = (0..states).map(|i| [1.0, 2.0, 4.0].iter().map(|m| lag(m * period(i as f64))).sum()).collect();
        let mean = s.iter().sum::<f64>() / states as f64;
        let sd = (s.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / states as f64).sqrt();
        for v in &mut s {
            *v = if sd > 1e-9 { (*v - mean) / sd } else { 0.0 };
        }
        scores.push(s);
    }
    for s in &mut scores {
        s[states / 2] += STEADY_LEAD;
    }
    // The best path: strong in each window, small steps between them.
    let mut total = scores[0].clone();
    let mut back: Vec<Vec<usize>> = Vec::new();
    for s in &scores[1..] {
        let mut from: Vec<usize> = (0..states).collect();
        let mut best = total.clone();
        for i in 1..states {
            if best[i - 1] - STEP_COST > best[i] {
                (best[i], from[i]) = (best[i - 1] - STEP_COST, from[i - 1]);
            }
        }
        for i in (0..states - 1).rev() {
            if best[i + 1] - STEP_COST > best[i] {
                (best[i], from[i]) = (best[i + 1] - STEP_COST, from[i + 1]);
            }
        }
        total = best.iter().zip(s).map(|(a, b)| a + b).collect();
        back.push(from);
    }
    let mut i = (0..states).max_by(|a, b| total[*a].total_cmp(&total[*b])).unwrap_or(0);
    let mut path = vec![i];
    for from in back.iter().rev() {
        i = from[i];
        path.push(i);
    }
    path.reverse();
    path.into_iter().map(|i| period(i as f64)).collect()
}

/// How strictly the beats keep to the local tempo.
const TIGHTNESS: f64 = 15_000.0;

/// The chain of beats (frames) through the novelty's peaks at the local periods.
fn chain(sig: &[f32], fps: f64, periods: &[f64]) -> Vec<f64> {
    let rms = (sig.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / sig.len().max(1) as f64).sqrt().max(1e-9);
    let period = |i: usize| {
        let k = i as f64 / (HOP_S * fps);
        let (a, b) = (periods[(k as usize).min(periods.len() - 1)], periods[(k as usize + 1).min(periods.len() - 1)]);
        a + (b - a) * k.fract()
    };
    let n = sig.len();
    let mut score = vec![0.0f64; n];
    let mut prev = vec![usize::MAX; n];
    for i in 0..n {
        let p = period(i);
        let mut best = (0.0, usize::MAX);
        for d in (p * 0.85) as usize..=(p * 1.15).ceil() as usize {
            let Some(j) = i.checked_sub(d).filter(|_| d > 0) else { break };
            let s = score[j] - TIGHTNESS * (d as f64 / p).ln().powi(2);
            if best.1 == usize::MAX || s > best.0 {
                best = (s, j);
            }
        }
        prev[i] = best.1;
        score[i] = f64::from(sig[i]) / rms + best.0;
    }
    let last = period(n.saturating_sub(1)) as usize;
    let Some(mut i) = (n.saturating_sub(last.max(1))..n).max_by(|a, b| score[*a].total_cmp(&score[*b])) else { return Vec::new() };
    let mut out = Vec::new();
    while i != usize::MAX {
        out.push(i as f64);
        i = prev[i];
    }
    out.reverse();
    out
}

/// How stiff the curve through the beats is: higher follows slower.
const STIFFNESS: f64 = 60.0;

/// A smooth curve through the beats: the least squares of the distance to each (by its weight)
/// and of the change of the spacing. Beats far off the curve then count less.
fn smooth(beats: &[f64], weights: &[f64], fps: f64) -> Vec<f64> {
    let mut w = weights.to_vec();
    let mut x = beats.to_vec();
    for _ in 0..4 {
        x = whittaker(beats, &w, STIFFNESS);
        for ((w, w0), (b, x)) in w.iter_mut().zip(weights).zip(beats.iter().zip(&x)) {
            *w = w0 / (1.0 + ((b - x) / (0.012 * fps)).powi(2));
        }
    }
    x
}

/// Minimises Σ w (x − y)² + λ Σ (second difference of x)²: a system of five diagonals.
fn whittaker(y: &[f64], w: &[f64], lambda: f64) -> Vec<f64> {
    let n = y.len();
    if n < 4 {
        return y.to_vec();
    }
    // Diagonal and the two above it; LDLᵀ in place.
    let (mut d, mut e, mut f) = (w.to_vec(), vec![0.0; n], vec![0.0; n]);
    for i in 0..n - 2 {
        for (k, c) in [(0, 1.0), (1, 4.0), (2, 1.0)] {
            d[i + k] += lambda * c;
        }
        e[i] -= 2.0 * lambda;
        e[i + 1] -= 2.0 * lambda;
        f[i] += lambda;
    }
    let mut z: Vec<f64> = y.iter().zip(w).map(|(y, w)| y * w).collect();
    for i in 0..n {
        d[i] = d[i].max(1e-9);
        let (l1, l2) = (e[i] / d[i], f[i] / d[i]);
        if i + 1 < n {
            d[i + 1] -= l1 * e[i];
            e[i + 1] -= l1 * f[i];
            z[i + 1] -= l1 * z[i];
        }
        if i + 2 < n {
            d[i + 2] -= l2 * f[i];
            z[i + 2] -= l2 * z[i];
        }
        (e[i], f[i]) = (l1, l2);
    }
    for i in 0..n {
        z[i] /= d[i];
    }
    for i in (0..n).rev() {
        if i + 1 < n {
            z[i] -= e[i] * z[i + 1];
        }
        if i + 2 < n {
            z[i] -= f[i] * z[i + 2];
        }
    }
    z
}

/// Beats in the parts [`on_the_beat`] looks at, and the step between them.
const PART: usize = 32;
const PART_STEP: usize = 8;
/// How far (beats) the chain must leave its course over most of a part to have slid.
const SLIP: f64 = 0.12;
/// What changing places costs, in the units of [`crate::beat::beat_margin`].
const SWAP_COST: f64 = 3.0;

/// After a jump of the tempo the chain can go on on the off-beat. Finds where the beat and the
/// off-beat change places and moves the beats after it by half a period.
fn on_the_beat(nov: &Novelty, mut curve: Vec<f64>, period: f64) -> Vec<f64> {
    if curve.len() < 2 * PART {
        return curve;
    }
    let steady: Vec<f64> = (0..curve.len()).map(|i| i as f64 * period).collect();
    let margins: Vec<f64> = (0..=curve.len() - PART)
        .step_by(PART_STEP)
        .map(|k| crate::beat::beat_margin(&nov.warped((PART as f64 * period) as usize, |j| along(&steady, &curve, (k as f64 - 0.25) * period + j as f64)), period, 0.25 * period))
        .collect();
    // Only where the chain slid: elsewhere it stays on what it was on.
    let costs: Vec<f64> = (0..margins.len())
        .map(|k| {
            let i = (k * PART_STEP + PART / 2 - PART_STEP / 2).clamp(PART / 2, curve.len() - PART / 2);
            let (a, b) = (i - PART / 4, (i + 3 * PART / 4).min(curve.len() - 1));
            let from = a.saturating_sub(PART);
            let slope = if a > from { (curve[a] - curve[from]) / (a - from) as f64 } else { period };
            let slip = (curve[b] - curve[a] - slope * (b - a) as f64).abs() / period;
            if slip > SLIP { SWAP_COST } else { f64::INFINITY }
        })
        .collect();
    // Two states, on the beat and off it, and the best path through the parts.
    let mut total = [0.0f64; 2];
    let mut back = Vec::with_capacity(margins.len());
    for (m, cost) in margins.iter().zip(&costs) {
        let from = [0usize, 1].map(|s| if total[1 - s] - *cost > total[s] { 1 - s } else { s });
        total = [0usize, 1].map(|s| total[from[s]] - if from[s] == s { 0.0 } else { *cost } + if s == 0 { *m } else { -m });
        back.push(from);
    }
    let mut s = usize::from(total[1] > total[0]);
    let mut states = vec![s; margins.len()];
    for k in (0..margins.len()).rev() {
        states[k] = s;
        s = back[k][s];
    }
    let old = curve.clone();
    for (i, x) in curve.iter_mut().enumerate() {
        // The part whose middle this beat is nearest to.
        let part = (i.saturating_sub(PART / 2 - PART_STEP / 2) / PART_STEP).min(states.len() - 1);
        if states[part] != states[0] {
            *x = along(&steady, &old, (i as f64 + 0.5) * period);
        }
    }
    curve
}

/// `ys` at `x` on the line through (`xs`, `ys`), carried on past its ends.
fn along(xs: &[f64], ys: &[f64], x: f64) -> f64 {
    let k = xs.partition_point(|v| *v <= x).clamp(1, xs.len() - 1);
    ys[k - 1] + (ys[k] - ys[k - 1]) * (x - xs[k - 1]) / (xs[k] - xs[k - 1])
}

fn dynamic_grid(nov: &Novelty, bpm: f32, duration_s: f64) -> Option<Vec<Beat>> {
    let fps = nov.fps();
    let sig = signal(nov);
    if sig.len() < (WINDOW_S * fps) as usize {
        return None;
    }
    let beats = chain(&sig, fps, &periods(nov, &sig, bpm));
    if beats.len() < 16 {
        return None;
    }
    let peak = beats.iter().map(|b| f64::from(sig[*b as usize])).fold(1e-9, f64::max);
    let weights: Vec<f64> = beats.iter().map(|b| (f64::from(sig[*b as usize]) / peak).sqrt().max(0.02)).collect();
    let curve = on_the_beat(nov, smooth(&beats, &weights, fps), 60.0 * fps / f64::from(bpm));
    if curve.windows(2).any(|w| w[1] - w[0] < 1.0) {
        return None;
    }
    // Stretch time so that the beats are one steady period apart.
    let period = 60.0 * fps / f64::from(bpm);
    let steady: Vec<f64> = (0..curve.len()).map(|i| i as f64 * period).collect();
    let start = along(&curve, &steady, 0.0);
    let steady: Vec<f64> = steady.iter().map(|s| s - start).collect();
    let warped = nov.warped(along(&curve, &steady, nov.full.len() as f64).max(0.0) as usize, |j| along(&steady, &curve, j as f64));
    let end = warped.time(along(&curve, &steady, nov.frame_at(duration_s)));
    let mut out: Vec<(u16, f64)> = grid(&warped, bpm, end)
        .iter()
        .map(|b| (b.number, nov.time(along(&steady, &curve, warped.frame_at(f64::from(b.time_ms) / 1000.0)))))
        .filter(|(_, t)| (0.0..duration_s).contains(t))
        .collect();
    out.dedup_by(|b, a| b.1 <= a.1);
    // One tempo a bar.
    let mut beats: Vec<Beat> = Vec::with_capacity(out.len());
    let mut i = 0;
    while i < out.len() {
        let next = (i + 1..out.len()).find(|k| out[*k].0 == 1);
        // The beats after the last bar line go on at its tempo.
        let (a, b) = match next {
            Some(k) => (i, k),
            None if out.len() - i > 1 => (i, out.len() - 1),
            None => (i.saturating_sub(1), i),
        };
        let spacing = if b > a { (out[b].1 - out[a].1) / (b - a) as f64 } else { 60.0 / f64::from(bpm) };
        let end = next.unwrap_or(out.len());
        for (k, (number, _)) in out[i..end].iter().enumerate() {
            beats.push(Beat { number: *number, tempo: (6000.0 / spacing).round() as u16, time_ms: ((out[i].1 + k as f64 * spacing) * 1000.0).round() as u32 });
        }
        i = end;
    }
    Some(beats)
}

/// The tempo to show for a grid: the middle one.
pub(crate) fn typical_bpm(beats: &[Beat]) -> Option<f32> {
    let mut t: Vec<u16> = beats.iter().map(|b| b.tempo).collect();
    t.sort_unstable();
    t.get(t.len() / 2).map(|t| f32::from(*t) / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A click on each of `beats` (s), the kick band louder on every fourth.
    fn clicks(beats: &[f64], length: f64) -> Novelty {
        let mut nov = Novelty::new(44_100);
        let n = nov.frame_at(length) as usize;
        for i in 0..n {
            let t = nov.time(i as f64);
            let k = beats.partition_point(|b| *b < t);
            let pulse = [k.checked_sub(1), Some(k)].into_iter().flatten().filter_map(|k| beats.get(k)).map(|b| (-0.5 * ((t - b) / 0.004).powi(2)).exp() as f32).fold(0.0, f32::max);
            nov.full.push(pulse);
            nov.low.push(pulse);
            nov.bands.push([pulse; 3]);
            nov.chroma.push([1.0; 12]);
        }
        nov
    }

    /// Beats at the tempo `bpm(t)`.
    fn beats_at(bpm: impl Fn(f64) -> f64, length: f64) -> Vec<f64> {
        let mut out = vec![0.3];
        while out[out.len() - 1] < length {
            let t = out[out.len() - 1];
            out.push(t + 60.0 / bpm(t));
        }
        out
    }

    /// The largest distance (ms) from a true beat to the grid's nearest, ends left out.
    fn worst(grid: &[Beat], beats: &[f64]) -> f64 {
        beats[4..beats.len() - 6].iter().map(|b| grid.iter().map(|g| (f64::from(g.time_ms) - b * 1000.0).abs()).fold(f64::MAX, f64::min)).fold(0.0, f64::max)
    }

    #[test]
    fn the_grid_follows_a_drifting_tempo() {
        let beats = beats_at(|t| 120.0 + 3.0 * (t / 20.0).sin(), 180.0);
        let nov = clicks(&beats, 180.0);
        assert!(worst(&grid_in(Mode::Normal, &nov, 120.0, 180.0), &beats) > 100.0);
        for mode in [Mode::Dynamic, Mode::Auto] {
            let g = grid_in(mode, &nov, 120.0, 180.0);
            assert!(worst(&g, &beats) < 15.0, "{mode:?}: {}", worst(&g, &beats));
            // One tempo a bar, counted through.
            assert!(g.windows(2).all(|w| w[1].number == w[0].number % 4 + 1 && w[1].time_ms > w[0].time_ms));
            assert!(g.windows(2).all(|w| w[1].number == 1 || w[1].tempo == w[0].tempo));
            let bpm = typical_bpm(&g).unwrap();
            assert!((117.0..=123.0).contains(&bpm), "{bpm}");
        }
    }

    #[test]
    fn the_grid_follows_a_jump_of_the_tempo() {
        let beats = beats_at(|t| if t < 90.0 { 128.0 } else { 124.0 }, 180.0);
        let g = grid_in(Mode::Auto, &clicks(&beats, 180.0), 128.0, 180.0);
        let far = |from: f64, to: f64| worst(&g, &beats.iter().copied().filter(|b| (from..to).contains(b)).collect::<Vec<_>>());
        assert!(far(0.0, 80.0) < 15.0 && far(100.0, 180.0) < 15.0, "{} {}", far(0.0, 80.0), far(100.0, 180.0));
    }

    #[test]
    fn auto_keeps_a_steady_grid() {
        let beats = beats_at(|_| 126.0, 120.0);
        let nov = clicks(&beats, 120.0);
        assert_eq!(grid_in(Mode::Auto, &nov, 126.0, 120.0), grid_in(Mode::Normal, &nov, 126.0, 120.0));
        assert!(worst(&grid_in(Mode::Dynamic, &nov, 126.0, 120.0), &beats) < 15.0);
    }

    #[test]
    fn silence_and_short_files_keep_the_steady_grid() {
        for length in [0.0, 5.0, 60.0] {
            let nov = clicks(&[], length);
            assert_eq!(grid_in(Mode::Auto, &nov, 120.0, length), grid_in(Mode::Normal, &nov, 120.0, length));
            grid_in(Mode::Dynamic, &nov, 120.0, length);
        }
    }
}
