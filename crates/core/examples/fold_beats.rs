//! Research helper: our onset novelty (kick band, whole spectrum) folded around rekordbox's
//! beats for one track: shows where its beat sits on the attack.
//!
//! `SPAN=260 cargo run --release -p rekordcraft-core --example fold_beats -- <part of a name>`
#[path = "common/rb.rs"]
mod rb;
fn main() {
    let q = std::env::args().nth(1).expect("name").to_lowercase();
    let (name, path, beats) = rb::matched_grids().into_iter().find(|(n, _, _)| n.to_lowercase().contains(&q)).expect("no such track");
    let ms: Vec<f64> = beats.iter().map(|b| f64::from(b.time_ms)).collect();
    let rows = rekordcraft_core::beat::fold_novelty(&path, &ms, std::env::var("SPAN").ok().and_then(|v| v.parse().ok()).unwrap_or(90.0)).unwrap();
    let ml = rows.iter().map(|r| r.1).fold(0.0, f64::max);
    let mf = rows.iter().map(|r| r.2).fold(0.0, f64::max);
    println!("{name}");
    for (d, l, f) in rows {
        println!("{d:>6.1} {:<30} {:<30}", "#".repeat((l / ml * 30.0) as usize), "#".repeat((f / mf * 30.0) as usize));
    }
}
