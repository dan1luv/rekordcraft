//! Research helper: write our 3-band detail waveform of a track to stdout as raw bytes.
use std::io::Write;
fn main() {
    let path = std::env::args().nth(1).expect("path");
    let mut a = rekordcraft_core::analysis::Analysis::default();
    rekordcraft_core::analysis::fill_three_band(std::path::Path::new(&path), &mut a).unwrap();
    std::io::stdout().write_all(&a.three_band).unwrap();
    std::fs::write(std::env::args().nth(2).expect("preview out"), &a.three_band_preview).unwrap();
}
