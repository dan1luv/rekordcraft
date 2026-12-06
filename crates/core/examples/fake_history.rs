//! Test helper: write a history playlist into a device's export.pdb, as a player would.
use rekordcraft_core::export::{build_database, DeviceHistory, DeviceManifest};
fn main() {
    let root = std::path::PathBuf::from(std::env::args().nth(1).expect("device root"));
    let mut m = DeviceManifest::load(&root);
    m.history = vec![DeviceHistory { name: "HISTORY 001".into(), tracks: m.tracks.iter().map(|t| t.device_path.clone()).collect() }];
    let db = build_database(&m, "2026-12-03");
    std::fs::write(root.join("PIONEER/rekordbox/export.pdb"), db.to_bytes()).unwrap();
    println!("history rows: {:?}", rekordcraft_core::pdb::read_history(&db.to_bytes()));
}
