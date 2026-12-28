use crate::learn::*;
use crate::rbcsv;
use crate::session::Session;
use crate::surface::{AppAction, Drum, PadKind, Surface};
use rekordcraft_engine::control::Registry;
use rekordcraft_engine::Engine;
use std::collections::BTreeSet;
use std::sync::Arc;

struct Rig {
    s: Session,
    reg: Arc<Registry>,
    surface: Arc<Surface>,
    known: BTreeSet<u16>,
    user: MidiSetting,
    _engine: Engine,
}

fn rig(mapping: Option<&str>) -> Rig {
    let (engine, _core) = Engine::offline();
    let reg = engine.controls.clone();
    let surface = Surface::register(&reg);
    let dir = crate::tests::bundled();
    let m = match mapping {
        Some(n) => crate::mapping::scan(&dir, &dir).0.into_iter().find(|m| m.name == n).expect(n),
        None => crate::mapping::Mapping::blank(),
    };
    let known = own(&m).iter().map(|o| o.code).collect();
    let mut s = Session::new(m, reg.clone(), Some(surface.clone()), Default::default(), "DDJ-RB", None);
    s.take_sent();
    Rig { s, reg, surface, known, user: MidiSetting::default(), _engine: engine }
}

impl Rig {
    fn put(&mut self, function: &str, deck: u8, code: u16) {
        self.user.rows.push(Row { function: function.into(), deck, ..Default::default() });
        let i = self.user.rows.len() - 1;
        self.user.assign(i, code);
        self.s.set_user(self.user.clone());
        self.s.tick();
        self.s.take_sent();
    }

    fn send(&mut self, code: u16, v: u8) -> Vec<Vec<u8>> {
        self.s.receive(&[(code >> 8) as u8, code as u8, v]);
        self.s.tick();
        self.s.take_sent()
    }

    fn get(&self, group: &str, item: &str) -> f64 {
        self.reg.find(group, item).unwrap_or_else(|| panic!("{group},{item}")).get()
    }

    fn set(&self, group: &str, item: &str, v: f64) {
        self.reg.set(&self.reg.find(group, item).unwrap(), v);
    }
}

/// Every function names a control that exists, on every deck, and so does its light.
#[test]
fn every_function_has_its_control() {
    let r = rig(None);
    let mut ids = BTreeSet::new();
    for f in FUNCTIONS.iter() {
        assert!(ids.insert(&f.id), "{} twice", f.id);
        for d in 1..=4 {
            let has = |g: &str, i: &str| assert!(r.reg.find(&g.replace('#', &d.to_string()), i).is_some(), "{}: {g},{i}", f.id);
            has(&f.group, &f.item);
            match &f.light {
                Light::On(g, i) | Light::Is(g, i, _) => has(g, i),
                Light::None => {}
            }
        }
    }
}

/// SLICER's button and pads of a DDJ-RB given to STEMS: the press is sent back (the controller
/// waits for it to switch its pads), the pads play the mode on screen and light with it; HOT
/// CUE's stay the mapping's.
#[test]
fn stems_on_the_pads_of_a_ddj_rb() {
    let mut r = rig(Some("Pioneer DDJ-RB"));
    r.put("Stems", 1, 0x9020);
    r.put("PAD1", 1, 0x9720);
    // What comes in the first second is the controller's state, no press.
    assert!(r.send(0x9020, 127).is_empty());
    std::thread::sleep(std::time::Duration::from_millis(1100));
    r.s.tick();
    r.s.take_sent();
    r.surface.take_app_actions();
    // SLICER still has its button: STEMS, added after it, is what shows.
    r.send(0x9020, 127);
    let modes = r.surface.take_app_actions();
    assert!(matches!(modes[..], [AppAction::PadMode { mode: 3, .. }, AppAction::PadMode { mode: 10, .. }]), "{modes:?}");
    r.send(0x9020, 0);
    for c in [0x9020, 0x9720] {
        r.user.moved.insert(c, Moved::default());
    }
    r.s.set_user(r.user.clone());
    r.s.tick();
    r.s.take_sent();
    assert_eq!(r.send(0x9020, 127), [[0x90, 0x20, 0x7F]]);
    assert!(r.send(0x9020, 0).is_empty());
    let g = || "[Channel1]".to_string();
    assert_eq!(r.surface.take_app_actions(), [AppAction::PadMode { group: g(), mode: 10 }]);
    // A press and its release, sent as a note off here.
    r.send(0x9720, 127);
    r.s.receive(&[0x87, 0x20, 64]);
    let pad = |down| AppAction::Pad { group: g(), kind: PadKind::Screen, pad: 0, down };
    assert_eq!(r.surface.take_app_actions(), [pad(true), pad(false)]);
    r.set("[Channel1]", "rekordcraft_pad_1_lit", 1.0);
    r.s.tick();
    assert_eq!(r.s.take_sent(), [[0x97, 0x20, 0x7F]]);
    // Deck 2's SLICER button is as it was.
    r.send(0x9120, 127);
    assert_eq!(r.surface.take_app_actions(), [AppAction::PadMode { group: "[Channel2]".into(), mode: 3 }]);
    let seq = r.reg.find("[Channel1]", "hotcue_1_activate").unwrap().seq();
    r.send(0x9700, 127);
    assert_ne!(r.reg.find("[Channel1]", "hotcue_1_activate").unwrap().seq(), seq);
}

/// A control of the mapping moved to another button works there, its light with it, and its old
/// button does nothing. Taken out, neither does.
#[test]
fn a_mappings_control_moves() {
    let mut r = rig(Some("Pioneer DDJ-RB"));
    r.user.shift(0x900B, 0x9001);
    r.s.set_user(r.user.clone());
    r.send(0x900B, 127);
    assert_eq!(r.get("[Channel1]", "play"), 0.0);
    r.send(0x9001, 127);
    assert_eq!(r.get("[Channel1]", "play"), 1.0);
    r.send(0x9001, 0);
    assert_eq!(r.user.from_mapping(0x900B), Some(0x9001));
    // A fader goes with its fine half.
    r.user.shift(0xB013, 0xB010);
    r.s.set_user(r.user.clone());
    r.send(0xB013, 0);
    r.send(0xB033, 0);
    assert_eq!(r.get("[Channel1]", "volume"), 1.0);
    r.send(0xB010, 0);
    r.send(0xB030, 0);
    assert_eq!(r.get("[Channel1]", "volume"), 0.0);
    // Another function on that button: both work, until the first is taken off it.
    r.put("Slip", 1, 0x9001);
    r.send(0x9001, 127);
    assert_eq!((r.get("[Channel1]", "play"), r.get("[Channel1]", "slip_enabled")), (0.0, 1.0));
    r.send(0x9001, 0);
    r.user.moved.insert(0x900B, Moved::default());
    r.s.set_user(r.user.clone());
    r.send(0x9001, 127);
    assert_eq!((r.get("[Channel1]", "play"), r.get("[Channel1]", "slip_enabled")), (0.0, 0.0));
}

/// A pad given a second function keeps the mapping's one: a press does both, and the light is the
/// added function's.
#[test]
fn a_pad_does_both_of_its_functions() {
    let mut r = rig(Some("Pioneer DDJ-RB"));
    r.put("ActivePartVocal", 1, 0x9700);
    let seq = |r: &Rig| r.reg.find("[Channel1]", "hotcue_1_activate").unwrap().seq();
    let was = seq(&r);
    r.surface.take_app_actions();
    r.send(0x9700, 127);
    assert_ne!(seq(&r), was);
    assert!(matches!(r.surface.take_app_actions()[..], [AppAction::Pad { kind: PadKind::Stem, down: true, .. }]));
    r.send(0x9700, 0);
    assert_eq!(r.user.from_mapping(0x9700), None);
    // Its MIDI IN cleared: the added function alone.
    r.user.moved.insert(0x9700, Moved::default());
    r.s.set_user(r.user.clone());
    let was = seq(&r);
    r.surface.take_app_actions();
    r.send(0x9700, 127);
    assert_eq!((seq(&r), r.surface.take_app_actions().len()), (was, 1));
}

/// Knobs, faders in two halves, encoders and buttons without any mapping.
#[test]
fn a_controller_without_a_mapping() {
    let mut r = rig(None);
    r.put("TempoSlider", 1, 0xB000);
    r.put("ChannelFader", 2, 0xB113);
    r.put("Browse", 0, 0xB640);
    r.put("Quantize", 1, 0x9010);
    // The far end of the tempo slider is the faster one, whichever half comes first.
    r.send(0xB000, 127);
    r.send(0xB020, 127);
    assert!(r.get("[Channel1]", "rate") * r.get("[Channel1]", "rate_dir") > 0.99);
    r.send(0xB020, 0);
    r.send(0xB000, 64);
    assert!(r.get("[Channel1]", "rate").abs() < 0.01);
    r.send(0xB133, 0);
    r.send(0xB113, 0);
    assert_eq!(r.get("[Channel2]", "volume"), 0.0);
    r.surface.take_app_actions();
    r.send(0xB640, 1);
    r.send(0xB640, 126);
    assert_eq!(r.surface.take_app_actions(), [AppAction::MoveVertical(1), AppAction::MoveVertical(-2)]);
    // On from the start: its light too.
    let was = r.get("[Channel1]", "quantize");
    assert_eq!(r.send(0x9010, 127), [[0x90, 0x10, if was == 0.0 { 0x7F } else { 0 }]]);
}

#[test]
fn what_learn_takes() {
    let l = |k, m: [u8; 3]| learned(k, &m);
    assert_eq!(l(Kind::Button, [0x90, 0x0B, 127]), Some(0x900B));
    assert_eq!(l(Kind::Button, [0x90, 0x0B, 0]), None, "the release");
    assert_eq!(l(Kind::KnobFine, [0xB0, 0x33, 5]), Some(0xB013), "the fine half");
    assert_eq!(l(Kind::Knob, [0x90, 0x0B, 127]), None);
    assert_eq!(parse_code("900b"), Some(0x900B));
    assert_eq!([parse_code("90"), parse_code("908B"), parse_code("F000"), parse_code("zz00")], [None; 4]);
}

const FACTORY: &str = "@file,1,DDJ-RB\r\n#name,function,type,input,deck1,deck2,deck3,deck4,output,deck1,deck2,deck3,deck4,option,comment\r\n,,,,,,,,,,,,,,\r\n\
PlayPause,PlayPause,Button,900B,0,1,,,900B,0,1,,,Fast,Play/Pause\r\n\
PAD1_Slicer,PAD1.Slicer,Pad,9020,7,8,,,9020,7,8,,,Fast,SLICER 1\r\n\
Load,Load,Button,,9646,9647,,,,,,,,,Load\r\n\
TapBpm,HeadphoneCue+Shift,Button,9068,0,1,,,9068,0,1,,,,TAP BPM\r\n\
Slip,Slip,Button,904E,0,1,,,904E,0,1,,,,Slip\r\n";

/// rekordbox's file against its factory one: only what differs is taken.
#[test]
fn a_file_from_rekordbox() {
    let known: BTreeSet<u16> = rig(Some("Pioneer DDJ-RB")).known;
    // Exported with nothing changed: the first line alone.
    let none = rbcsv::read("@file,1,DDJ-RB\r\n", Some(FACTORY), &known).unwrap();
    assert!(none.setting.is_empty() && none.unknown.is_empty());
    assert!(rbcsv::read(FACTORY, Some(FACTORY), &known).unwrap().setting.is_empty());
    assert!(rbcsv::read("a,b\n", None, &known).is_err());

    let mine = FACTORY.replace("PAD1_Slicer,", "ActivePartVocal,").replace("TapBpm,", "NoSuchThing,").lines().filter(|l| !l.starts_with("Slip")).collect::<Vec<_>>().join("\r\n");
    let got = rbcsv::read(&mine, Some(FACTORY), &known).unwrap();
    let rows: Vec<_> = got.setting.rows.iter().map(|r| (r.function.as_str(), r.deck, r.input, r.output)).collect();
    assert_eq!(rows, [("ActivePartVocal", 1, Some(0x9720), Some(0x9720)), ("ActivePartVocal", 2, Some(0x9820), Some(0x9820))]);
    assert_eq!(got.unknown, ["NoSuchThing"]);
    assert_eq!(got.setting.to_mapping(0x904E), [0; 0], "Slip was taken off");
    assert_eq!(got.setting.to_mapping(0x900B), [0x900B], "PLAY is as it was");
    assert_eq!(got.setting.to_mapping(0x9720), [0; 0], "the slicer pad has another function");
    // A function added to a button that keeps its own: both, as in rekordbox.
    let both = format!("{FACTORY}Quantize,Quantize,Button,900B,0,1,,,,,,,,,\r\n");
    let got = rbcsv::read(&both, Some(FACTORY), &known).unwrap();
    assert_eq!(got.setting.rows.iter().map(|r| r.input).collect::<Vec<_>>(), [Some(0x900B), Some(0x910B)]);
    assert!(got.setting.moved.is_empty());
    // Without the factory file: every function known, by its own name.
    let all = rbcsv::read(FACTORY, None, &known).unwrap();
    let names: BTreeSet<_> = all.setting.rows.iter().map(|r| r.function.as_str()).collect();
    assert_eq!(names, BTreeSet::from(["PlayPause", "PAD1_Slicer", "Load", "Slip"]));
    assert!(all.setting.rows.iter().any(|r| (r.deck, r.input) == (2, Some(0x9647))));
}

#[test]
fn a_file_of_our_own_comes_back_the_same() {
    let mut r = rig(Some("Pioneer DDJ-RB"));
    r.put("Stems", 1, 0x9020);
    r.put("CrossFader", 0, 0xB61F);
    r.user.rows[0].comment = Some("mine, all mine".into());
    r.user.rows.push(Row { function: "PAD3+Shift".into(), deck: 2, kind: Some(Kind::Button), comment: Some("x".into()), ..Default::default() });
    r.user.rows[1].comment = Some("y".into());
    r.user.shift(0x900B, 0x9001);
    r.user.moved.insert(0x900C, Moved { input: None, deleted: true });
    let text = rbcsv::write("DDJ-RB", &r.user);
    let back = rbcsv::read(&text, Some(FACTORY), &r.known).unwrap().setting;
    // A function without a code has nothing to say on a controller, and is left out.
    r.user.rows.pop();
    assert_eq!(back, r.user);
}

#[test]
fn a_button_loads_the_sequence_to_its_deck() {
    let mut r = rig(Some("Pioneer DDJ-RB"));
    r.put("SequenceLoad", 2, 0x9B33);
    r.send(0x9B33, 127);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    r.s.tick();
    r.surface.take_app_actions();
    r.send(0x9B33, 127);
    r.send(0x9B33, 0);
    assert_eq!(r.surface.take_app_actions(), [AppAction::SequenceLoad { group: "[Channel2]".into() }]);
}

/// GROOVE CIRCUIT's functions as rekordbox's file of a DDJ-GRV6 names them: held ones say when
/// they are let go, and their lights follow.
#[test]
fn groove_circuit_on_the_pads() {
    let mut r = rig(None);
    let rows = [
        ("DrumSwap1", 0x9000, Drum::Swap(0)),
        ("DrumSwapBankB", 0x902D, Drum::Bank(true)),
        ("DrumSwapMulti", 0x902F, Drum::Multi(true)),
        ("DrumSwapCapture", 0x9008, Drum::Capture),
        ("DrumSwapCaptureLength", 0x902B, Drum::CaptureLength),
        ("DrumRoll1_8", 0x9004, Drum::Roll(1)),
        ("DrumRoll3_4", 0x9005, Drum::Roll(4)),
        ("DrumTrans16", 0x9033, Drum::Trans(9)),
        ("DrumReleaseFx", 0x9024, Drum::Release),
        ("DrumReleaseFxSelect", 0x9027, Drum::ReleaseNext),
    ];
    for (id, code, _) in rows {
        r.put(id, 1, code);
    }
    for (id, code, drum) in rows {
        r.surface.take_app_actions();
        r.send(code, 127);
        r.send(code, 0);
        let act = |down| AppAction::Drum { group: "[Channel1]".into(), drum, down };
        assert_eq!(r.surface.take_app_actions(), [act(true), act(false)], "{id}");
    }
    r.s.tick();
    r.s.take_sent();
    r.set("[Channel1]", "rekordcraft_drum_roll_1_8_lit", 1.0);
    r.s.tick();
    assert_eq!(r.s.take_sent(), [[0x90, 0x04, 0x7F]]);
}

#[test]
fn mix_point_link_from_a_controller() {
    let mut r = rig(Some("Pioneer DDJ-RB"));
    let rows = [("MixPointLink", "link", 0x914A), ("MixPointLinkSilent", "silent", 0x9143), ("MixPointSelectNext", "next", 0x915A), ("MixPointSelectPrev", "back", 0x9159), ("MixPointLinkExit", "panel", 0x9149)];
    for (id, _, code) in rows {
        r.put(id, 2, code);
    }
    for (id, what, code) in rows {
        r.surface.take_app_actions();
        r.send(code, 127);
        r.send(code, 0);
        assert_eq!(r.surface.take_app_actions(), [AppAction::Mpl { group: "[Channel2]".into(), what }], "{id}");
    }
    r.s.tick();
    r.s.take_sent();
    r.set("[Channel2]", "rekordcraft_mpl_linked", 1.0);
    r.s.tick();
    assert_eq!(r.s.take_sent(), [[0x91, 0x4A, 0x7F]]);
}

#[test]
fn links_tempo_from_a_controller() {
    let mut r = rig(Some("Pioneer DDJ-RB"));
    for (id, code) in [("AbletonLinkTapBpm", 0x9B40), ("AbletonLinkBpmUp", 0x9B41), ("AbletonLinkBpmDown", 0x9B42), ("AbletonLinkBpmUpDown", 0xBB43)] {
        r.put(id, 0, code);
    }
    r.surface.take_app_actions();
    for code in [0x9B40, 0x9B41, 0x9B42] {
        r.send(code, 127);
        r.send(code, 0);
    }
    r.send(0xBB43, 2);
    r.send(0xBB43, 126);
    assert_eq!(r.surface.take_app_actions(), [AppAction::LinkTap, AppAction::LinkStep(1), AppAction::LinkStep(-1), AppAction::LinkStep(2), AppAction::LinkStep(-2)]);
}
