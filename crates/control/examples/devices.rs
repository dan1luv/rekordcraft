//! Controllers plugged in now, and the mapping each would get.
fn main() {
    let (engine, _core) = rekordcraft_engine::Engine::offline();
    let dir = std::env::temp_dir().join("rekordcraft-no-user-mappings");
    let mut c = rekordcraft_control::manager::Controllers::start(engine.controls.clone(), &dir);
    while !c.scanned() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let devices = c.devices();
    if devices.is_empty() {
        println!("no MIDI ports or known HID devices");
    }
    for d in devices {
        let m = c.suggest(&d).map(|i| c.mappings[i].name.clone()).unwrap_or_else(|| "(no mapping)".into());
        println!("{:?} {} [{}] -> {m}", d.kind, d.name, d.key);
    }
}
