//! DJ controller support: rekordcraft runs Mixxx's controller mappings (XML plus JavaScript)
//! on the engine's controls, which carry Mixxx's names.

/// The Mixxx release the bundled mappings come from.
pub const MIXXX_VERSION: &str = include_str!("../../../assets/controllers/MIXXX_VERSION").trim_ascii();

pub mod manager;
pub mod mapping;
pub mod script;
pub mod session;
pub mod soft;
pub mod surface;

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    pub fn bundled() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/controllers")
    }

    #[test]
    fn every_bundled_mapping_parses() {
        let dir = bundled();
        let (maps, bad) = crate::mapping::scan(&dir, &dir);
        assert!(bad.is_empty(), "{bad:#?}");
        assert!(maps.len() > 150, "{}", maps.len());
        let missing: Vec<_> = maps.iter().flat_map(|m| m.missing_scripts().into_iter().map(|s| format!("{}: {s}", m.name))).collect();
        assert!(missing.is_empty(), "{missing:#?}");
        let inputs: usize = maps.iter().map(|m| m.inputs.len()).sum();
        let outputs: usize = maps.iter().map(|m| m.outputs.len()).sum();
        let settings: usize = maps.iter().map(|m| m.settings.len()).sum();
        eprintln!("{} mappings, {inputs} inputs, {outputs} outputs, {settings} settings", maps.len());
    }

    /// Load every bundled MIDI mapping on the real engine controls, run `init`, press and
    /// release every mapped input, then `shutdown`. Prints what fails.
    #[test]
    fn every_mapping_runs() {
        use crate::mapping::{Protocol, SettingValue};
        use crate::script::Level;
        let dir = bundled();
        let (maps, _) = crate::mapping::scan(&dir, &dir);

        let mut failed = Vec::new();
        let mut errors = 0;
        let mut unknown = std::collections::BTreeMap::<String, usize>::new();
        for m in maps.into_iter().filter(|m| m.protocol != Protocol::Bulk) {
            // Fresh controls for each mapping: one mapping's presses must not change how the
            // next one starts.
            let (engine, _core) = rekordcraft_engine::Engine::offline();
            let reg = engine.controls.clone();
            let surface = crate::surface::Surface::register(&reg);
            let name = m.name.clone();
            let settings = m.settings.iter().map(|s| (s.variable.clone(), s.default.clone())).collect::<std::collections::HashMap<String, SettingValue>>();
            let inputs: Vec<(u8, u8)> = m.inputs.iter().map(|i| (i.status, i.midino)).collect();
            let hid = m.protocol == Protocol::Hid;
            let reader: Option<crate::script::Reader> = hid.then(|| Box::new(|feature, _| vec![0u8; if feature { 32 } else { 1024 }]) as crate::script::Reader);
            let mut s = crate::session::Session::new(m, reg.clone(), Some(surface.clone()), settings, &name, reader);
            if !s.scripts_running() {
                failed.push(name.clone());
            }
            for (st, no) in inputs {
                s.receive(&[st, no, 127]);
                s.tick();
                s.receive(&[st, no, 0]);
                surface.process(&reg);
            }
            if hid {
                // Reports of zeros and of ones, for report IDs 0 and 1.
                for fill in [0u8, 1, 0] {
                    for id in [0u8, 1] {
                        let mut r = vec![fill; 64];
                        r[0] = id;
                        s.receive_report(&r);
                        s.tick();
                    }
                }
            }
            s.tick();
            s.shutdown();
            let mut seen = std::collections::BTreeSet::new();
            for l in s.take_log() {
                if l.level == Level::Error {
                    errors += 1;
                    let fatal = l.text.starts_with("__") || l.text.contains(".init") || l.text.contains("disabled") || l.text.contains(".js:") && !l.text.contains("prelude");
                    if errors < 40 || fatal {
                        eprintln!("[{name}] {}", l.text.lines().take(3).collect::<Vec<_>>().join(" | "));
                    }
                } else if let Some(k) = l.text.strip_prefix("Unknown control ") {
                    let k = k.split(')').next().unwrap_or(k).to_string() + ")";
                    // Deck and unit numbers folded, counted once per mapping.
                    let k: String = k.chars().map(|c| if c.is_ascii_digit() { 'N' } else { c }).collect();
                    seen.insert(k);
                }
            }
            for k in seen {
                *unknown.entry(k).or_default() += 1;
            }
        }
        eprintln!("scripts failed to start: {failed:?}");
        eprintln!("{errors} script errors; unknown controls: {}", unknown.len());
        for (k, n) in unknown.iter().take(400) {
            eprintln!("  {k} x{n}");
        }
    }
}
