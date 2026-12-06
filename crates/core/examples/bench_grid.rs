//! Research helper: measure our tempo and beat grid against rekordbox's grids for the same
//! files (rekordbox's own `ANLZ0000.DAT` files, matched to the rekordcraft library by name).
//!
//! `cargo run --release -p rekordcraft-core --example bench_grid -- [tracks] [rekordbox share dir]`
//!
//! For each track: BPM exact (±0.05) / close (±0.5) / octave (×2, ×½, ×1.5, ×⅔) / wrong; on
//! tracks with the right BPM, the median distance of our beats to rekordbox's (ms) and the
//! share of our bar starts that fall on rekordbox's bar starts.

#[path = "common/rb.rs"]
mod rb;

use rb::{ppth_name, rb_beats};
use rekordcraft_core::analysis::{analyze_file, Beat};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug)]
enum Bpm {
    Exact,
    Close,
    Octave,
    Wrong,
}

struct Row {
    name: String,
    rb_bpm: f32,
    our_bpm: f32,
    class: Bpm,
    /// Median distance of our beats to the nearest rekordbox beat (ms), if the tempo is right.
    phase_ms: Option<f64>,
    /// Share of our bar starts on rekordbox bar starts.
    downbeat: Option<f64>,
    /// Median signed offset of our beats from rekordbox's (ms, positive = ours late).
    signed_ms: Option<f64>,
    /// Beats from our first bar start to rekordbox's bar start (0–3).
    bar_shift: Option<i64>,
}

fn classify(ours: f32, rb: f32) -> Bpm {
    let d = (ours - rb).abs();
    if d <= 0.05 {
        Bpm::Exact
    } else if d <= 0.5 {
        Bpm::Close
    } else if [2.0, 0.5, 1.5, 2.0 / 3.0].iter().any(|r| (ours / rb - r).abs() < 0.01) {
        Bpm::Octave
    } else {
        Bpm::Wrong
    }
}

fn compare(name: String, audio: &Path, rb: &[Beat]) -> Option<Row> {
    let a = analyze_file(audio, None).ok()?;
    let rb_bpm = f32::from(rb.first()?.tempo) / 100.0;
    let class = classify(a.bpm, rb_bpm);
    let (mut phase_ms, mut downbeat, mut signed, mut shift) = (None, None, None, None);
    if matches!(class, Bpm::Exact | Bpm::Close) {
        let nearest = |t: u32| {
            let i = rb.partition_point(|b| b.time_ms < t);
            [i.checked_sub(1), Some(i)].into_iter().flatten().filter_map(|j| rb.get(j)).min_by_key(|b| b.time_ms.abs_diff(t))
        };
        let mut d: Vec<f64> = a.beats.iter().filter_map(|b| nearest(b.time_ms).map(|r| f64::from(r.time_ms.abs_diff(b.time_ms)))).collect();
        d.sort_by(f64::total_cmp);
        phase_ms = d.get(d.len() / 2).copied();
        let bars: Vec<&Beat> = a.beats.iter().filter(|b| b.number == 1).collect();
        let on = bars.iter().filter(|b| nearest(b.time_ms).is_some_and(|r| r.number == 1 && r.time_ms.abs_diff(b.time_ms) < 60)).count();
        downbeat = Some(on as f64 / bars.len().max(1) as f64);
        let mut sd: Vec<f64> = a.beats.iter().filter_map(|b| nearest(b.time_ms).map(|r| f64::from(b.time_ms) - f64::from(r.time_ms))).collect();
        sd.sort_by(f64::total_cmp);
        signed = sd.get(sd.len() / 2).copied();
        // Bar shift: in the middle of the track, the rekordbox number at our bar start.
        if let Some(b) = bars.get(bars.len() / 2) {
            shift = nearest(b.time_ms).map(|r| (i64::from(r.number) - 1).rem_euclid(4));
        }
    }
    Some(Row { name, rb_bpm, our_bpm: a.bpm, class, phase_ms, downbeat, signed_ms: signed, bar_shift: shift })
}

fn main() {
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(120);
    let share = std::env::args()
        .nth(2)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("Library/Pioneer/rekordbox/share"));
    let lib = rekordcraft_core::library::Library::open(&rekordcraft_core::library::Library::default_root()).unwrap();
    let mut dats = Vec::new();
    rb::walk(&share, "ANLZ0000.DAT", &mut dats);
    dats.sort();
    // (name, audio path, rekordbox beats) for tracks with a steady rekordbox tempo.
    let mut work: Vec<(String, PathBuf, Vec<Beat>)> = Vec::new();
    let mut variable = 0;
    for d in &dats {
        let Ok(bytes) = std::fs::read(d) else { continue };
        let (Some(name), Some(beats)) = (ppth_name(&bytes), rb_beats(&bytes)) else { continue };
        if beats.len() < 32 {
            continue;
        }
        if beats.iter().any(|b| b.tempo.abs_diff(beats[0].tempo) > 1) {
            variable += 1;
            continue;
        }
        if let Some(t) = lib.tracks.iter().find(|t| t.path.file_name().is_some_and(|f| f.to_string_lossy() == name) && t.path.is_file()) {
            work.push((name, t.path.clone(), beats));
        }
    }
    // An even spread over the collection, the same every run.
    let step = (work.len() as f64 / n as f64).max(1.0);
    let picked: Vec<_> = (0..n.min(work.len())).map(|i| work[(i as f64 * step) as usize].clone()).collect();
    eprintln!("{} rekordbox grids matched ({} with tempo changes skipped); measuring {}", work.len(), variable, picked.len());

    let rows = Mutex::new(Vec::new());
    let next = Mutex::new(0usize);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            s.spawn(|| loop {
                let i = {
                    let mut g = next.lock().unwrap();
                    *g += 1;
                    *g - 1
                };
                let Some((name, path, beats)) = picked.get(i) else { break };
                if let Some(r) = compare(name.clone(), path, beats) {
                    rows.lock().unwrap().push(r);
                }
            });
        }
    });
    let mut rows = rows.into_inner().unwrap();
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    for r in &rows {
        let bad_phase = r.phase_ms.is_some_and(|p| p > 15.0);
        let bad_bar = r.downbeat.is_some_and(|d| d < 0.9);
        if !matches!(r.class, Bpm::Exact) || bad_phase || bad_bar {
            println!(
                "{:<50.50} rb {:>7.2} ours {:>7.2} {:<6} phase {:>6} signed {:>6} bars {:>5} shift {}",
                r.name,
                r.rb_bpm,
                r.our_bpm,
                format!("{:?}", r.class),
                r.phase_ms.map_or("-".into(), |p| format!("{p:.0}ms")),
                r.signed_ms.map_or("-".into(), |p| format!("{p:+.0}")),
                r.downbeat.map_or("-".into(), |d| format!("{:.0}%", d * 100.0)),
                r.bar_shift.map_or("-".into(), |d| d.to_string())
            );
        }
    }
    let count = |f: fn(&Bpm) -> bool| rows.iter().filter(|r| f(&r.class)).count();
    let total = rows.len().max(1) as f64;
    println!("\n{} tracks", rows.len());
    println!(
        "BPM: exact {:.0}%, close {:.0}%, octave {:.0}%, wrong {:.0}%",
        count(|c| matches!(c, Bpm::Exact)) as f64 / total * 100.0,
        count(|c| matches!(c, Bpm::Close)) as f64 / total * 100.0,
        count(|c| matches!(c, Bpm::Octave)) as f64 / total * 100.0,
        count(|c| matches!(c, Bpm::Wrong)) as f64 / total * 100.0
    );
    let mut sg: Vec<f64> = rows.iter().filter_map(|r| r.signed_ms).collect();
    sg.sort_by(f64::total_cmp);
    println!("Signed beat offset: median {:+.0} ms (positive = ours late)", sg.get(sg.len() / 2).copied().unwrap_or(0.0));
    let near: Vec<f64> = sg.iter().copied().filter(|x| x.abs() < 100.0).collect();
    let med = near.get(near.len() / 2).copied().unwrap_or(0.0);
    let q = |p: f64| near.get((near.len() as f64 * p) as usize).copied().unwrap_or(0.0);
    println!(
        "Offsets within 100 ms: {} tracks, quartiles {:+.0} / {:+.0} / {:+.0}; within ±10 ms of the median: {}",
        near.len(),
        q(0.25),
        med,
        q(0.75),
        near.iter().filter(|x| (*x - med).abs() <= 10.0).count()
    );
    let ph: Vec<f64> = rows.iter().filter_map(|r| r.phase_ms).collect();
    let good_phase = ph.iter().filter(|p| **p <= 15.0).count();
    let db: Vec<f64> = rows.iter().filter_map(|r| r.downbeat).collect();
    let good_db = db.iter().filter(|d| **d >= 0.9).count();
    println!(
        "Grid on tracks with the right tempo: beats within 15 ms on {}/{} ({:.0}%), bars right on {}/{} ({:.0}%)",
        good_phase,
        ph.len(),
        good_phase as f64 / ph.len().max(1) as f64 * 100.0,
        good_db,
        db.len(),
        good_db as f64 / db.len().max(1) as f64 * 100.0
    );
}
