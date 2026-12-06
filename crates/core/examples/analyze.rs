//! Print the analysis summary of audio files: `cargo run --example analyze -- file...`
fn main() {
    for p in std::env::args().skip(1) {
        match rekordcraft_core::analysis::analyze_file(std::path::Path::new(&p), None) {
            Ok(a) => println!(
                "{p}: {:.2} BPM, first beat {} ms, {} beats, {:.1} s",
                a.bpm,
                a.beats.first().map(|b| b.time_ms).unwrap_or(0),
                a.beats.len(),
                a.duration_s
            ),
            Err(e) => println!("{p}: error {e:#}"),
        }
    }
}
