//! DJ controller support: rekordcraft runs Mixxx's controller mappings (XML plus JavaScript)
//! on the engine's controls, which carry Mixxx's names.

/// The Mixxx release the bundled mappings come from.
pub const MIXXX_VERSION: &str = include_str!("../../../assets/controllers/MIXXX_VERSION").trim_ascii();

pub mod learn;
pub mod manager;
pub mod mapping;
pub mod rbcsv;
pub mod script;
pub mod session;
pub mod soft;
pub mod surface;

use rekordcraft_engine::control::{Control, Registry};
use std::sync::Arc;

/// The control a controller works in place of `c`, if any: STEM ISO's knobs, and with 8 sampler
/// slots the first eight.
pub(crate) fn instead(reg: &Registry, c: &Control) -> Option<Arc<Control>> {
    stem_iso(reg, c).or_else(|| sampler_slot(reg, c))
}

fn sampler_slot(reg: &Registry, c: &Control) -> Option<Arc<Control>> {
    let n: u8 = c.key.group.strip_prefix("[Sampler")?.strip_suffix(']')?.parse().ok()?;
    if !(9..=16).contains(&n) || reg.value("[Master]", "rekordcraft_sampler_slots") != Some(8.0) {
        return None;
    }
    reg.find(&format!("[Sampler{}]", n - 8), &c.key.item)
}

/// With STEM ISO on, a controller's HIGH, MID and LOW knobs are the volumes of the vocal, the
/// instruments and the drums, as in rekordbox: the control to use in place of `c`, if any.
/// They keep to the knobs on screen, where a STEMS layout may put the instruments on top.
fn stem_iso(reg: &Registry, c: &Control) -> Option<Arc<Control>> {
    let inst_first = || reg.value("[Master]", "rekordcraft_stem_iso_inst_first") == Some(1.0);
    let part = match c.key.item.as_str() {
        "parameter3" if inst_first() => "stem_iso_inst",
        "parameter2" if inst_first() => "stem_iso_vocal",
        "parameter3" => "stem_iso_vocal",
        "parameter2" => "stem_iso_inst",
        "parameter1" => "stem_iso_drums",
        _ => return None,
    };
    let deck = c.key.group.strip_prefix("[EqualizerRack1_")?.strip_suffix("_Effect1]")?;
    reg.find(deck, "stem_iso").filter(|on| on.get_bool())?;
    reg.find(deck, part)
}

#[cfg(test)]
mod learn_tests;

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

    /// Vinyl mode on the DDJ-RB: touching the jog's top scratches, turning it moves the track
    /// by hand, letting go hands the deck back.
    #[test]
    fn ddj_rb_jog_scratches() {
        let dir = bundled();
        let (maps, _) = crate::mapping::scan(&dir, &dir);
        let m = maps.into_iter().find(|m| m.name == "Pioneer DDJ-RB").expect("DDJ-RB mapping");
        let (engine, mut core) = rekordcraft_engine::Engine::offline();
        let reg = engine.controls.clone();
        let surface = crate::surface::Surface::register(&reg);
        let mut s = crate::session::Session::new(m, reg.clone(), Some(surface.clone()), Default::default(), "DDJ-RB", None);
        assert!(s.scripts_running());
        let tone: Vec<f32> = (0..48_000 * 2 * 10).map(|i| ((i / 2) as f32 * 0.05).sin() * 0.5).collect();
        engine.send(rekordcraft_engine::Channel::Deck(1), rekordcraft_engine::deck::DeckCmd::Load { samples: std::sync::Arc::new(tone), rate: 48_000 });
        let mut buf = vec![0.0f32; 512 * 2];
        core.process(&mut buf, 2, 48_000);
        let get = |k: &str| reg.find("[Channel1]", k).expect(k);
        engine.set(&get("play"), 1.0);
        core.process(&mut buf, 2, 48_000);
        // The controller's answer to the start-up state request reports VINYL "on" (note 0x17,
        // 7F) on both decks; it is not a press and must not turn vinyl mode off.
        s.receive(&[0x90, 0x17, 0x7F]);
        s.receive(&[0x91, 0x17, 0x7F]);
        // The tempo fader in the middle, as a controller sends it at start.
        s.receive(&[0xB0, 0x00, 0x40]);
        s.receive(&[0xB0, 0x20, 0x00]);
        s.tick();
        // Touch the top: scratching.
        s.receive(&[0x90, 0x36, 127]);
        s.tick();
        core.process(&mut buf, 2, 48_000);
        assert_eq!(get("scratch2_enable").get(), 1.0, "touching the jog did not start a scratch");
        let pos = get("playposition").get();
        // Turn it backwards: the track goes back.
        for _ in 0..40 {
            s.receive(&[0xB0, 0x22, 0x30]);
            std::thread::sleep(std::time::Duration::from_millis(2));
            s.tick();
            core.process(&mut buf, 2, 48_000);
        }
        assert!(get("scratch2").get() < 0.0, "scratch2 {}", get("scratch2").get());
        assert!(get("playposition").get() < pos, "the track did not go back");
        // Let go: the deck plays on.
        s.receive(&[0x90, 0x36, 0]);
        for _ in 0..400 {
            std::thread::sleep(std::time::Duration::from_millis(2));
            s.tick();
            core.process(&mut buf, 2, 48_000);
            if get("scratch2_enable").get() == 0.0 {
                break;
            }
        }
        assert_eq!(get("scratch2_enable").get(), 0.0, "still scratching after letting go");
        assert_eq!(get("play").get(), 1.0);
        // After start-up a real VINYL press still switches to CDJ mode: touching no longer scratches.
        let t0 = std::time::Instant::now();
        while t0.elapsed() < std::time::Duration::from_millis(1200) {
            std::thread::sleep(std::time::Duration::from_millis(20));
            s.tick();
        }
        s.receive(&[0x90, 0x17, 0x7F]);
        s.receive(&[0x90, 0x17, 0x00]);
        s.receive(&[0x90, 0x36, 127]);
        s.tick();
        core.process(&mut buf, 2, 48_000);
        assert_eq!(get("scratch2_enable").get(), 0.0, "VINYL pressed after start-up did not switch to CDJ mode");
        s.receive(&[0x90, 0x36, 0]);
    }

    /// Vinyl Speed Adjust, JOG Rotation Speed and AUTO BEAT LOOP on the DDJ-RB: a touch slows the
    /// deck down and letting go speeds it up in the set time, a turn at 45 rpm is a shorter one,
    /// and holding LOOP IN takes the set length.
    #[test]
    fn ddj_rb_follows_the_deck_settings() {
        let dir = bundled();
        let (maps, _) = crate::mapping::scan(&dir, &dir);
        let m = maps.into_iter().find(|m| m.name == "Pioneer DDJ-RB").expect("DDJ-RB mapping");
        let (engine, mut core) = rekordcraft_engine::Engine::offline();
        let reg = engine.controls.clone();
        let surface = crate::surface::Surface::register(&reg);
        let mut s = crate::session::Session::new(m, reg.clone(), Some(surface.clone()), Default::default(), "DDJ-RB", None);
        engine.send(rekordcraft_engine::Channel::Deck(1), rekordcraft_engine::deck::DeckCmd::Load { samples: std::sync::Arc::new(vec![0.1; 48_000 * 2 * 60]), rate: 48_000 });
        let get = |k: &str| reg.find("[Channel1]", k).expect(k);
        let mut buf = vec![0.0f32; 96 * 2];
        let mut wait = |s: &mut crate::session::Session, ms: u64, until: &dyn Fn() -> bool| {
            let t = std::time::Instant::now();
            while t.elapsed().as_millis() < u128::from(ms) && !until() {
                std::thread::sleep(std::time::Duration::from_millis(2));
                s.tick();
                core.process(&mut buf, 2, 48_000);
            }
            t.elapsed().as_secs_f64()
        };
        s.receive(&[0xB0, 0x00, 0x40]);
        s.receive(&[0xB0, 0x20, 0x00]);
        engine.set(&get("play"), 1.0);
        wait(&mut s, 20, &|| false);
        let v = get("scratch2");
        engine.set(&get("rekordcraft_vinyl_brake"), 600.0);
        engine.set(&get("rekordcraft_vinyl_start"), 400.0);
        s.receive(&[0x90, 0x36, 127]);
        let down = wait(&mut s, 10, &|| false) + wait(&mut s, 3000, &|| v.get() < 0.5);
        assert!(v.get() < 0.5 && down > 0.25, "half the speed after {down} s, not 0.3");
        wait(&mut s, 3000, &|| v.get() == 0.0);
        s.receive(&[0x90, 0x36, 0]);
        let up = wait(&mut s, 3000, &|| !get("scratch2_enable").get_bool());
        assert!(!get("scratch2_enable").get_bool() && up > 0.35, "back at speed after {up} s, not 0.4");
        // The hand takes over at once.
        s.receive(&[0x90, 0x36, 127]);
        for _ in 0..30 {
            s.receive(&[0xB0, 0x22, 0x30]);
            wait(&mut s, 2, &|| false);
        }
        assert!(v.get() < 0.0, "{}", v.get());
        s.receive(&[0x90, 0x36, 0]);
        wait(&mut s, 3000, &|| !get("scratch2_enable").get_bool());
        // How far one tick of the jog goes; how far a turn does depends on the machine's load.
        let mut tick = |s: &mut crate::session::Session| {
            s.receive(&[0x90, 0x36, 127]);
            let dx = s.scratch_tick_s(1);
            s.receive(&[0x90, 0x36, 0]);
            wait(s, 3000, &|| !get("scratch2_enable").get_bool());
            dx
        };
        let slow = tick(&mut s);
        engine.set(&get("rekordcraft_jog_45"), 1.0);
        let fast = tick(&mut s);
        assert!((slow / fast - 1.35).abs() < 1e-6, "{slow} at 33, {fast} at 45");
        engine.set(&get("file_bpm"), 120.0);
        engine.set(&get("rekordcraft_auto_loop_beats"), 2.0);
        s.receive(&[0x90, 0x45, 127]);
        wait(&mut s, 10, &|| false);
        let len = (get("loop_end_position").get() - get("loop_start_position").get()) / 96_000.0;
        assert!((len - 1.0).abs() < 0.01, "{len}");
    }

    /// The DDJ-RB's sampler pads: slots 1–8 on deck 1, 9–16 on deck 2, and 1–8 on both when the
    /// sampler has eight; its SAMPLER button says so.
    #[test]
    fn ddj_rb_sampler_pads_have_their_half() {
        let dir = bundled();
        let (maps, _) = crate::mapping::scan(&dir, &dir);
        let m = maps.into_iter().find(|m| m.name == "Pioneer DDJ-RB").expect("DDJ-RB mapping");
        let (engine, _core) = rekordcraft_engine::Engine::offline();
        let reg = engine.controls.clone();
        let surface = crate::surface::Surface::register(&reg);
        let mut s = crate::session::Session::new(m, reg.clone(), Some(surface.clone()), Default::default(), "DDJ-RB", None);
        assert!(s.scripts_running());
        std::thread::sleep(std::time::Duration::from_millis(1100));
        s.tick();
        let count = |n: u8| reg.find(&format!("[Sampler{n}]"), "start_play").unwrap().seq();
        let hit = |s: &mut crate::session::Session, status: u8, pad: u8| {
            let was: Vec<_> = (1..=16).map(count).collect();
            s.receive(&[status, 0x30 + pad, 127]);
            s.receive(&[status, 0x30 + pad, 0]);
            (1..=16u8).filter(|n| count(*n) != was[usize::from(*n) - 1]).collect::<Vec<_>>()
        };
        assert_eq!([hit(&mut s, 0x97, 0), hit(&mut s, 0x97, 7), hit(&mut s, 0x98, 0), hit(&mut s, 0x98, 7)], [[1], [8], [9], [16]]);
        s.take_sent();
        // A sample in slot 10 lights deck 2's second pad, with eight slots slot 2 both decks'.
        let lit = |sent: Vec<Vec<u8>>| sent.into_iter().filter(|m| m[1] & 0xF7 == 0x31 && m[2] > 0 && m[0] < 0x99).map(|m| m[0]).collect::<std::collections::BTreeSet<_>>();
        reg.set(&reg.find("[Sampler10]", "duration").unwrap(), 1.0);
        s.tick();
        assert_eq!(lit(s.take_sent()), [0x98].into());
        reg.set(&reg.find("[Sampler2]", "duration").unwrap(), 1.0);
        s.tick();
        assert_eq!(lit(s.take_sent()), [0x97].into());
        reg.set(&engine.master.sampler_slots, 8.0);
        s.tick();
        assert_eq!(lit(s.take_sent()), [0x97, 0x98].into());
        assert_eq!([hit(&mut s, 0x97, 0), hit(&mut s, 0x98, 0)], [[1], [1]]);
        surface.take_app_actions();
        s.receive(&[0x91, 0x22, 127]);
        assert_eq!(surface.take_app_actions(), [crate::surface::AppAction::PadMode { group: "[Channel2]".into(), mode: 15 }]);
    }

    /// STEM ISO: the EQ knobs become the parts' volumes, for the mapping and for scripts, and
    /// the EQ stays where it was.
    #[test]
    fn stem_iso_takes_the_eq_knobs() {
        let dir = bundled();
        let (maps, _) = crate::mapping::scan(&dir, &dir);
        let m = maps.into_iter().find(|m| m.name == "Pioneer DDJ-RB").expect("DDJ-RB mapping");
        let (engine, _core) = rekordcraft_engine::Engine::offline();
        let reg = engine.controls.clone();
        let mut s = crate::session::Session::new(m, reg.clone(), None, Default::default(), "DDJ-RB", None);
        let d = engine.deck(rekordcraft_engine::Channel::Deck(1));
        // HIGH, MID, LOW: coarse, then fine, to a value.
        let turn = |s: &mut crate::session::Session, to: u8| {
            for cc in [0x07, 0x0B, 0x0F] {
                s.receive(&[0xB0, cc, to]);
                s.receive(&[0xB0, cc + 0x20, 0]);
            }
        };
        let eq = || [2, 1, 0].map(|k| d.eq[k].get_param());
        let iso = || [0, 1, 2].map(|k| d.stem_iso[k].get());
        turn(&mut s, 32);
        let low = eq();
        assert!(low.iter().all(|p| (p - 0.25).abs() < 0.01), "{low:?}");
        assert_eq!(iso(), [0.5; 3]);
        engine.set(&d.stem_iso_mode, 1.0);
        turn(&mut s, 96);
        assert!(iso().iter().all(|p| (p - 0.75).abs() < 0.01), "{:?}", iso());
        assert_eq!(eq(), low);
        // A layout with INST on top: HIGH is for it, the first knob turned.
        engine.set(&engine.master.stem_iso_inst_first, 1.0);
        s.receive(&[0xB0, 0x07, 32]);
        s.receive(&[0xB0, 0x27, 0]);
        let now = iso();
        assert!((now[1] - 0.25).abs() < 0.01 && (now[0] - 0.75).abs() < 0.01, "{now:?}");
        engine.set(&engine.master.stem_iso_inst_first, 0.0);
        turn(&mut s, 96);
        engine.set(&d.stem_iso_mode, 0.0);
        turn(&mut s, 64);
        assert!(eq().iter().all(|p| (p - 0.5).abs() < 0.01), "{:?}", eq());
        assert!(iso().iter().all(|p| (p - 0.75).abs() < 0.01), "{:?}", iso());
    }

    /// The DDJ-RB has eight pads a deck (rekordbox's table: HOT CUE 0x00–07, SHIFT +8 deletes;
    /// SAMPLER 0x30–37 plays slots 1–8, on deck 2 slots 9–16, SHIFT +8 stops), not the DDJ-SB2's four: pads 5–8 call
    /// and light hot cues E–H and play sampler slots 5–8 (13–16).
    #[test]
    fn ddj_rb_has_eight_hot_cue_and_sampler_pads() {
        let dir = bundled();
        let (maps, _) = crate::mapping::scan(&dir, &dir);
        let m = maps.into_iter().find(|m| m.name == "Pioneer DDJ-RB").expect("DDJ-RB mapping");
        let (engine, _core) = rekordcraft_engine::Engine::offline();
        let reg = engine.controls.clone();
        let surface = crate::surface::Surface::register(&reg);
        let mut s = crate::session::Session::new(m, reg.clone(), Some(surface.clone()), Default::default(), "DDJ-RB", None);
        assert!(s.scripts_running());
        let press = |s: &mut crate::session::Session, st: u8, no: u8| {
            s.receive(&[st, no, 127]);
            s.tick();
            s.receive(&[st, no, 0]);
            s.tick();
        };
        let seq = |g: &str, k: &str| reg.find(g, k).map(|c| c.seq()).expect(k);
        for (st, deck, first) in [(0x97u8, "[Channel1]", 0), (0x98, "[Channel2]", 8)] {
            for n in 5..=8u8 {
                let before = seq(deck, &format!("hotcue_{n}_activate"));
                press(&mut s, st, n - 1);
                assert_ne!(seq(deck, &format!("hotcue_{n}_activate")), before, "{deck} pad {n} did not call hot cue {n}");
                let before = seq(deck, &format!("hotcue_{n}_clear"));
                press(&mut s, st, n - 1 + 8);
                assert_ne!(seq(deck, &format!("hotcue_{n}_clear")), before, "{deck} SHIFT + pad {n} did not delete hot cue {n}");
                let g = format!("[Sampler{}]", first + n);
                let before = seq(&g, "start_play");
                press(&mut s, st, 0x30 + n - 1);
                assert_ne!(seq(&g, "start_play"), before, "{deck} SAMPLER pad {n} did not play {g}");
                let before = seq(&g, "stop");
                press(&mut s, st, 0x38 + n - 1);
                assert_ne!(seq(&g, "stop"), before, "{deck} SHIFT + SAMPLER pad {n} did not stop {g}");
            }
        }
        // A set hot cue H lights pad 8 of the deck (and its SHIFT note), as pads 1–4 do.
        s.take_sent();
        engine.set(&reg.find("[Channel1]", "hotcue_8_enabled").expect("hotcue_8_enabled"), 1.0);
        s.tick();
        let sent = s.take_sent();
        assert!(sent.contains(&vec![0x97, 0x07, 0x7F]), "pad 8 not lit: {sent:02x?}");
        assert!(sent.contains(&vec![0x97, 0x0F, 0x7F]), "SHIFT pad 8 not lit: {sent:02x?}");
    }

    /// The DDJ-RB mapping does what rekordbox's DDJ-RB table says (docs/re-notes/controller.md).
    #[test]
    fn ddj_rb_follows_rekordbox() {
        use crate::surface::AppAction;
        let dir = bundled();
        let (maps, _) = crate::mapping::scan(&dir, &dir);
        let m = maps.into_iter().find(|m| m.name == "Pioneer DDJ-RB").expect("DDJ-RB mapping");
        let (engine, _core) = rekordcraft_engine::Engine::offline();
        let reg = engine.controls.clone();
        let surface = crate::surface::Surface::register(&reg);
        let mut s = crate::session::Session::new(m, reg.clone(), Some(surface.clone()), Default::default(), "DDJ-RB", None);
        assert!(s.scripts_running());
        let press = |s: &mut crate::session::Session, st: u8, no: u8| {
            s.receive(&[st, no, 127]);
            s.tick();
            s.receive(&[st, no, 0]);
            s.tick();
            surface.process(&reg);
        };
        // The pad mode buttons take the pads on screen along (deck 2: 0x91); SAMPLER (15) is
        // not one of theirs.
        // The controller lights the button and switches its pads only when the press comes back.
        // In the first second it reports its state, which is no press.
        s.take_sent();
        press(&mut s, 0x91, 0x1B);
        assert!(surface.take_app_actions().is_empty());
        assert!(!s.take_sent().contains(&vec![0x91, 0x1B, 0x7F]));
        std::thread::sleep(std::time::Duration::from_millis(1100));
        s.tick();
        for (no, mode) in [(0x1B, 1), (0x1E, 2), (0x20, 3), (0x69, 4), (0x6B, 12), (0x6D, 13), (0x6F, 8)] {
            press(&mut s, 0x91, no);
            assert_eq!(s.take_sent(), [vec![0x91, no, 0x7F]], "{no:02x}");
            assert_eq!(surface.take_app_actions(), [AppAction::PadMode { group: "[Channel2]".into(), mode }], "{no:02x}");
        }
        press(&mut s, 0x91, 0x22);
        assert_eq!(s.take_sent(), [vec![0x91, 0x22, 0x7F]]);
        assert_eq!(surface.take_app_actions(), [AppAction::PadMode { group: "[Channel2]".into(), mode: 15 }]);
        // The pads in the modes that are the app's.
        use crate::surface::PadKind;
        for (no, kind) in [(0x12, PadKind::Fx(1)), (0x5A, PadKind::Fx(2)), (0x22, PadKind::Slicer), (0x62, PadKind::Slicer), (0x72, PadKind::SeqCall), (0x7A, PadKind::SeqStop)] {
            press(&mut s, 0x98, no);
            let pad = |down| AppAction::Pad { group: "[Channel2]".into(), kind, pad: 2, down };
            assert_eq!(surface.take_app_actions(), [pad(true), pad(false)], "{no:02x}");
        }
        // Two LOAD presses: load, then INSTANT DOUBLES from the other deck.
        press(&mut s, 0x96, 0x46);
        press(&mut s, 0x96, 0x46);
        let a = surface.take_app_actions();
        assert!(a.contains(&AppAction::LoadSelected { group: "[Channel1]".into(), play: false }), "{a:?}");
        assert!(a.contains(&AppAction::Clone { group: "[Channel1]".into(), from: 2 }), "{a:?}");
        // SHIFT + left LOAD sorts by BPM.
        press(&mut s, 0x96, 0x58);
        assert_eq!(surface.take_app_actions(), vec![AppAction::SortColumn(15)]);
        // The browse knob: turning moves the cursor, pressing moves it to the playlists and back.
        s.receive(&[0xB6, 0x40, 0x01]);
        s.tick();
        surface.process(&reg);
        assert_eq!(surface.take_app_actions(), vec![AppAction::MoveVertical(1)]);
        press(&mut s, 0x96, 0x41);
        assert_eq!(surface.take_app_actions(), vec![AppAction::MoveFocus(1)]);
        // BEAT JUMP pads and the FX BEAT buttons reach their controls.
        let seq = |g: &str, k: &str| reg.find(g, k).map(|c| c.seq()).expect(k);
        let before = seq("[Channel1]", "beatjump_1_backward");
        press(&mut s, 0x97, 0x40);
        assert_ne!(seq("[Channel1]", "beatjump_1_backward"), before);
        let before = seq("[EffectRack1_EffectUnit1_Effect1]", "beats_up");
        press(&mut s, 0x94, 0x4B);
        assert_ne!(seq("[EffectRack1_EffectUnit1_Effect1]", "beats_up"), before);
        // FX1-1 turns its effect on and off; SHIFT + FX1-1 loads the next effect.
        let fx = |k: &str| reg.find("[EffectRack1_EffectUnit1_Effect1]", k).expect(k);
        let on = fx("enabled").get();
        press(&mut s, 0x94, 0x47);
        assert_ne!(fx("enabled").get(), on, "FX1-1 did not toggle the effect");
        press(&mut s, 0x94, 0x47);
        assert_eq!(fx("enabled").get(), on);
        let before = fx("next_effect").seq();
        press(&mut s, 0x94, 0x63);
        assert_ne!(fx("next_effect").seq(), before, "SHIFT + FX1-1 did not change the effect");
        // LEVEL/DEPTH sets the effect's depth; BEAT ▶ on an effect without a beat (Reverb, the
        // second effect) sets its own setting, not the depth.
        s.receive(&[0xB4, 0x02, 0x20]);
        s.tick();
        assert!((fx("meta").get() - 0.25).abs() < 0.01, "depth {}", fx("meta").get());
        // SHIFT + BEAT ▶ taps the effects' tempo; SHIFT + BEAT ◀ goes back to the deck's.
        let tap = reg.find("[EffectRack1_EffectUnit1]", "rekordcraft_tap_bpm").expect("tap bpm");
        press(&mut s, 0x94, 0x6B);
        std::thread::sleep(std::time::Duration::from_millis(250));
        press(&mut s, 0x94, 0x6B);
        assert!(tap.get() > 100.0 && tap.get() < 300.0, "tap tempo {}", tap.get());
        press(&mut s, 0x94, 0x66);
        assert_eq!(tap.get(), 0.0);
        // The loop buttons, as rekordbox 6 drives this controller.
        let mut core = _core;
        let tone: Vec<f32> = (0..48_000 * 2 * 10).map(|i| ((i / 2) as f32 * 0.05).sin() * 0.5).collect();
        engine.send(rekordcraft_engine::Channel::Deck(1), rekordcraft_engine::deck::DeckCmd::Load { samples: std::sync::Arc::new(tone), rate: 48_000 });
        let mut buf = vec![0.0f32; 512 * 2];
        core.process(&mut buf, 2, 48_000);
        // BEAT ▶ on an effect without a beat (the one SHIFT + FX ON loaded) sets its own
        // setting, not the depth.
        let loaded = reg.find("[EffectRack1_EffectUnit1_Effect1]", "loaded_effect").map(|c| c.get() as usize).unwrap_or(0);
        let m = &rekordcraft_engine::fx::EFFECTS[loaded - 1];
        let k = m.pct_param().expect("an effect without a beat");
        let setting = reg.find("[EffectRack1_EffectUnit1_Effect1]", &format!("parameter{}", k + 1)).expect("parameter");
        let (d0, m0) = (setting.get(), fx("meta").get());
        press(&mut s, 0x94, 0x4B);
        core.process(&mut buf, 2, 48_000);
        assert_ne!(setting.get(), d0, "BEAT ▶ did not set the {}'s {}", m.name, m.params[k].name);
        assert_eq!(fx("meta").get(), m0, "BEAT ▶ moved the depth");
        let get = |k: &str| reg.find("[Channel1]", k).expect(k);
        engine.set(&get("loop_start_position"), 48_000.0 * 2.0 * 2.0);
        engine.set(&get("loop_end_position"), 48_000.0 * 2.0 * 4.0);
        engine.set(&get("reloop_toggle"), 1.0);
        engine.set(&get("reloop_toggle"), 0.0);
        engine.set(&get("play"), 1.0);
        core.process(&mut buf, 2, 48_000);
        assert_eq!(get("loop_enabled").get(), 1.0);
        // LOOP IN during the loop: touching and turning the jog moves the loop's start.
        press(&mut s, 0x90, 0x10);
        core.process(&mut buf, 2, 48_000);
        assert_eq!(get("loop_adjust").get(), 1.0);
        let start = get("loop_start_position").get();
        s.receive(&[0x90, 0x36, 127]);
        for _ in 0..20 {
            s.receive(&[0xB0, 0x22, 0x48]);
            s.tick();
            core.process(&mut buf, 2, 48_000);
        }
        s.receive(&[0x90, 0x36, 0]);
        s.tick();
        assert!(get("loop_start_position").get() > start, "the jog did not move the loop start");
        press(&mut s, 0x90, 0x10);
        core.process(&mut buf, 2, 48_000);
        assert_eq!(get("loop_adjust").get(), 0.0);
        // LOOP OUT again during the loop leaves it, as in rekordbox 6.
        press(&mut s, 0x90, 0x11);
        core.process(&mut buf, 2, 48_000);
        assert_eq!(get("loop_enabled").get(), 0.0, "LOOP OUT did not leave the loop");
        // SHIFT + LOOP OUT (RELOOP) brings it back and leaves it again.
        press(&mut s, 0x90, 0x4D);
        core.process(&mut buf, 2, 48_000);
        assert_eq!(get("loop_enabled").get(), 1.0);
        press(&mut s, 0x90, 0x4D);
        core.process(&mut buf, 2, 48_000);
        assert_eq!(get("loop_enabled").get(), 0.0, "RELOOP/EXIT did not leave the loop");
        // Deck 2's LOOP IN / LOOP OUT (91 10 / 91 11) make a loop on deck 2.
        let tone: Vec<f32> = (0..48_000 * 2 * 10).map(|i| ((i / 2) as f32 * 0.05).sin() * 0.5).collect();
        engine.send(rekordcraft_engine::Channel::Deck(2), rekordcraft_engine::deck::DeckCmd::Load { samples: std::sync::Arc::new(tone), rate: 48_000 });
        core.process(&mut buf, 2, 48_000);
        let get2 = |k: &str| reg.find("[Channel2]", k).expect(k);
        engine.set(&get2("play"), 1.0);
        for _ in 0..20 {
            core.process(&mut buf, 2, 48_000);
        }
        press(&mut s, 0x91, 0x10);
        core.process(&mut buf, 2, 48_000);
        for _ in 0..100 {
            core.process(&mut buf, 2, 48_000);
        }
        press(&mut s, 0x91, 0x11);
        core.process(&mut buf, 2, 48_000);
        assert_eq!(get2("loop_enabled").get(), 1.0, "deck 2's LOOP IN / OUT made no loop");
        s.shutdown();
    }
}
