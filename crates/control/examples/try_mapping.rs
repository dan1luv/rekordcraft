//! Load one bundled mapping and print its log: `cargo run -p rekordcraft-control --example try_mapping -- <name part>`.
fn main() {
    let want = std::env::args().nth(1).unwrap_or_default().to_lowercase();
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/controllers");
    let (maps, _) = rekordcraft_control::mapping::scan(&dir, &dir);
    let (engine, _core) = rekordcraft_engine::Engine::offline();
    let reg = engine.controls.clone();
    let surface = rekordcraft_control::surface::Surface::register(&reg);
    for m in maps.into_iter().filter(|m| m.name.to_lowercase().contains(&want)) {
        println!("== {} ({})", m.name, m.path.display());
        let settings = m.settings.iter().map(|s| (s.variable.clone(), s.default.clone())).collect();
        let name = m.name.clone();
        let mut s = rekordcraft_control::session::Session::new(m, reg.clone(), Some(surface.clone()), settings, &name, None);
        s.tick();
        for l in s.take_log() {
            println!("{:?} {}", l.level, l.text);
        }
        println!("sent {} messages", s.take_sent().len());
    }
}
