//! Research helper: downbeat cues on rekordbox's own grids (steady tempo only). Writes, per
//! track, rekordbox's bar position and our cue scores, for fitting the cue weights.
//!
//! `cargo run --release -p rekordcraft-core --example bench_downbeat -- [tracks] [out file]`
#[path = "common/rb.rs"]
mod rb;
fn main() {
    let all: Vec<_> = rb::matched_grids().into_iter().filter(|(_, _, b)| b.iter().all(|x| x.tempo == b[0].tempo)).collect();
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(150);
    let step = (all.len() as f64 / n as f64).max(1.0);
    let picked: Vec<_> = (0..n.min(all.len())).map(|i| all[(i as f64 * step) as usize].clone()).collect();
    let out = std::sync::Mutex::new(Vec::new());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..10 {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let Some((name, path, beats)) = picked.get(i) else { break };
                let Ok(nov) = rekordcraft_core::beat::novelty_of(path) else { continue };
                let first = f64::from(beats[0].time_ms) / 1000.0;
                let period = 60.0 / (f64::from(beats[0].tempo) / 100.0);
                let sc = rekordcraft_core::beat::downbeat_scores(&nov, first, period, beats.len());
                // Truth: the index (mod 4) of rekordbox's beat 1.
                let truth = beats.iter().position(|b| b.number == 1).unwrap_or(0) % 4;
                out.lock().unwrap().push((name.clone(), truth, sc));
            });
        }
    });
    let v = out.into_inner().unwrap();
    let path = std::env::args().nth(2).unwrap_or("/tmp/db.txt".into());
    let mut f = String::new();
    for (n, t, sc) in &v {
        f += &format!("{t}");
        for s in sc { for x in s { f += &format!(" {x:.5}"); } }
        f += &format!(" #{n}\n");
    }
    std::fs::write(&path, f).unwrap();
    println!("{} tracks written to {path}", v.len());
}
