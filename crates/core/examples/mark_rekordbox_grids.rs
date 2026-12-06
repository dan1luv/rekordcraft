//! One-off: mark tracks whose stored grid is rekordbox's (imported before rekordcraft recorded
//! that), so that re-analysis keeps it. A grid counts as rekordbox's when its tempo and beat
//! times match rekordbox's own `PQTZ` for the same file. Run with rekordcraft closed.
#[path = "common/rb.rs"]
mod rb;
use rekordcraft_core::library::Library;
fn main() {
    let root = Library::default_root();
    let mut lib = Library::open(&root).unwrap();
    let grids = rb::matched_grids();
    let mut marked = 0;
    for (_, path, rbb) in &grids {
        let Some(id) = lib.tracks.iter().find(|t| &t.path == path).map(|t| t.id) else { continue };
        let Some(a) = Library::load_analysis_at(&root, id) else { continue };
        let same = a.beats.len() > 8
            && a.beats.first().map(|b| b.tempo) == rbb.first().map(|b| b.tempo)
            && rbb.iter().take(64).all(|r| a.beats.iter().any(|b| b.time_ms.abs_diff(r.time_ms) <= 2));
        if same {
            let t = lib.track_mut(id).unwrap();
            if !t.rekordbox_grid {
                t.rekordbox_grid = true;
                marked += 1;
            }
        }
    }
    lib.save().unwrap();
    println!("{} rekordbox grids found for library tracks; {marked} newly marked", grids.len());
}
