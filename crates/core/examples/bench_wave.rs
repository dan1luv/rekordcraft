//! Research helper: dump our waveform columns next to rekordbox's colour waveform (`PWV5`)
//! for the same files, to fit our colours and heights to rekordbox's.
//!
//! `cargo run --release -p rekordcraft-core --example bench_wave -- [tracks] [out dir]`
//!
//! Writes `<i>.ours` (f32 × 5 per column: peak, RMS, low, mid, high), `<i>.oct` (f32 × 10:
//! peak and nine octave bands) and `<i>.pwv5` (rekordbox's
//! big-endian u16 entries) for each track.

#[path = "common/rb.rs"]
mod rb;

use rb::{ppth_name, section};
use std::path::PathBuf;
use std::sync::Mutex;

fn main() {
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(40);
    let out = PathBuf::from(std::env::args().nth(2).expect("out dir"));
    std::fs::create_dir_all(&out).unwrap();
    let share = rb::share_dir();
    let lib = rekordcraft_core::library::Library::open(&rekordcraft_core::library::Library::default_root()).unwrap();
    let mut exts = Vec::new();
    rb::walk(&share, "ANLZ0000.EXT", &mut exts);
    exts.sort();
    let mut work = Vec::new();
    for e in &exts {
        let Ok(bytes) = std::fs::read(e) else { continue };
        let Some(name) = ppth_name(&bytes) else { continue };
        let Some(s) = section(&bytes, b"PWV5") else { continue };
        let hl = u32::from_be_bytes(s[4..8].try_into().unwrap()) as usize;
        if let Some(t) = lib.tracks.iter().find(|t| t.path.file_name().is_some_and(|f| f.to_string_lossy() == name) && t.path.is_file()) {
            work.push((t.path.clone(), s[hl..].to_vec()));
        }
    }
    let step = (work.len() as f64 / n as f64).max(1.0);
    let picked: Vec<_> = (0..n.min(work.len())).map(|i| work[(i as f64 * step) as usize].clone()).collect();
    eprintln!("{} matched; dumping {}", work.len(), picked.len());
    let next = Mutex::new(0usize);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            s.spawn(|| loop {
                let i = {
                    let mut g = next.lock().unwrap();
                    *g += 1;
                    *g - 1
                };
                let Some((path, pwv5)) = picked.get(i) else { break };
                if let (Ok(cols), Ok(oct)) = (rekordcraft_core::analysis::wave_columns(path), rekordcraft_core::analysis::octave_columns(path)) {
                    let bytes: Vec<u8> = cols.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
                    std::fs::write(out.join(format!("{i}.ours")), bytes).unwrap();
                    let bytes: Vec<u8> = oct.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
                    std::fs::write(out.join(format!("{i}.oct")), bytes).unwrap();
                    std::fs::write(out.join(format!("{i}.pwv5")), pwv5).unwrap();
                }
            });
        }
    });
}
