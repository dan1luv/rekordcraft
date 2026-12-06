//! Research helper: beat-versus-off-beat cues on rekordbox's own grids (steady tempo).
//! Prints, per track, the cues for rekordbox's beat against half a beat later (positive =
//! the cue picks the beat), for fitting their weights.
#[path = "common/rb.rs"]
mod rb;
fn main() {
    let all: Vec<_> = rb::matched_grids().into_iter().filter(|(_, _, b)| b.iter().all(|x| x.tempo == b[0].tempo)).collect();
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(300);
    let frac: f64 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(0.5);
    let step = (all.len() as f64 / n as f64).max(1.0);
    let picked: Vec<_> = (0..n.min(all.len())).map(|i| all[(i as f64 * step) as usize].clone()).collect();
    let out = std::sync::Mutex::new(Vec::new());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let Some((_, path, beats)) = picked.get(i) else { break };
                let Ok(nov) = rekordcraft_core::beat::novelty_of(path) else { continue };
                let c = rekordcraft_core::beat::offbeat_cues_at(&nov, f64::from(beats[0].time_ms) / 1000.0, f64::from(beats[0].tempo) / 100.0, frac);
                out.lock().unwrap().push((c, path.file_name().unwrap().to_string_lossy().to_string()));
            });
        }
    });
    for (c, name) in out.into_inner().unwrap() {
        let v: Vec<String> = c.iter().map(|x| format!("{x:.5}")).collect();
        println!("{} # {name}", v.join(" "));
    }
}
