//! Research helper: Track Analysis Mode Dynamic and Auto against rekordbox's own grids.
//!
//! `cargo run --release -p rekordcraft-core --example bench_dynamic -- [steady tracks]`
//!
//! For every rekordbox grid that changes tempo, and for a spread of steady ones: the share of
//! rekordbox's beats with one of ours within 20 ms (the median offset taken out), of the steady
//! and the dynamic grid, and the gain Auto decides by.

#[path = "common/rb.rs"]
mod rb;

use rekordcraft_core::analysis::Beat;
use rekordcraft_core::beat::{novelty_of, tempo};
use rekordcraft_core::dynamic::{gain, grid_in, Mode};
use std::sync::Mutex;

/// Share of `rb`'s beats with one of `ours` within 20 ms, and the share of its bar starts on
/// one of ours.
fn hits(ours: &[Beat], rb: &[Beat]) -> (f64, f64) {
    let near = |t: f64| {
        let i = ours.partition_point(|b| f64::from(b.time_ms) < t);
        [i.checked_sub(1), Some(i)].into_iter().flatten().filter_map(|j| ours.get(j)).min_by(|a, b| (f64::from(a.time_ms) - t).abs().total_cmp(&(f64::from(b.time_ms) - t).abs()))
    };
    let off = |shift: f64| rb.iter().filter_map(|b| near(f64::from(b.time_ms) + shift).map(|o| (f64::from(o.time_ms) - f64::from(b.time_ms) - shift, o.number == b.number))).collect::<Vec<_>>();
    let mut d: Vec<f64> = off(0.0).iter().map(|x| x.0).collect();
    d.sort_by(f64::total_cmp);
    let mid = d.get(d.len() / 2).copied().unwrap_or(0.0);
    let o = off(if mid.abs() < 40.0 { mid } else { 0.0 });
    let n = o.len().max(1) as f64;
    (o.iter().filter(|x| x.0.abs() <= 20.0).count() as f64 / n, o.iter().filter(|x| x.0.abs() <= 20.0 && x.1).count() as f64 / n)
}

fn main() {
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(120);
    let (varied, steady): (Vec<_>, Vec<_>) = rb::matched_grids().into_iter().partition(|(_, _, b)| b.iter().any(|x| x.tempo.abs_diff(b[0].tempo) > 1));
    let step = (steady.len() as f64 / n.max(1) as f64).max(1.0);
    let mut work: Vec<_> = varied.into_iter().map(|w| (true, w)).collect();
    work.extend((0..n.min(steady.len())).map(|i| (false, steady[(i as f64 * step) as usize].clone())));
    let (next, rows) = (Mutex::new(0usize), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()).min(8) {
            s.spawn(|| loop {
                let i = {
                    let mut g = next.lock().unwrap();
                    *g += 1;
                    *g - 1
                };
                let Some((varied, (_, path, rb))) = work.get(i) else { break };
                let Ok(nov) = novelty_of(path) else { continue };
                let end = nov.time(nov.full.len() as f64);
                let bpm = tempo(&nov).unwrap_or(120.0);
                let a = grid_in(Mode::Normal, &nov, bpm, end);
                let t = std::time::Instant::now();
                let b = grid_in(Mode::Dynamic, &nov, bpm, end);
                rows.lock().unwrap().push((*varied, i, bpm, rb[0].tempo, hits(&a, rb), hits(&b, rb), gain(&nov, &a, &b), t.elapsed().as_millis()));
            });
        }
    });
    let mut rows = rows.into_inner().unwrap();
    rows.sort_by(|a, b| b.0.cmp(&a.0).then(a.6.total_cmp(&b.6)));
    for (varied, i, bpm, rb, a, b, g, ms) in &rows {
        let right = (bpm - f32::from(*rb) / 100.0).abs() < 0.06 && a.0 > 0.9;
        println!(
            "{} {i:>4} ours {bpm:>6.2} rb {:>6.2}  steady {:>3.0}% bars {:>3.0}%  dynamic {:>3.0}% bars {:>3.0}%  gain {g:.3}  {ms} ms{}",
            if *varied { "VARIED" } else { "steady" },
            f32::from(*rb) / 100.0,
            a.0 * 100.0,
            a.1 * 100.0,
            b.0 * 100.0,
            b.1 * 100.0,
            if right { "" } else { "  (steady grid not rekordbox's)" }
        );
    }
}
