//! PAD FX1 / PAD FX2, as rekordbox's: sixteen pads per bank, each an effect that is on while the
//! pad is held. The pads are rekordbox's defaults (`PadFxSettings.xml`, `PADFXINFO_500`: effect
//! type, beat, level, colour, hold type); the effects run on the deck's own PAD FX unit in the
//! engine (`fx::PAD_UNITS`), so FX1 and FX2 stay as they are.
//!
//! Release FX (the pads marked R) end the sound: V.BRAKE and BACKSPIN slow it to a stop, ECHO
//! fades the deck out over a beat and lets the echo ring on. The sound comes back when the pad
//! is let go.

use super::e;
use rekordcraft_engine::deck::{DeckControls, BEAT_SIZES};
use rekordcraft_engine::fx;
use eframe::egui::Color32;

/// What a pad does.
#[derive(Clone, Copy)]
pub enum Act {
    /// An effect of the engine with its parameters, by name, from 0 to 1.
    Fx { effect: &'static str, params: &'static [(&'static str, f64)] },
    /// The deck's loop roll of the pad's beat (SLIP LOOP), backwards for REV ROLL.
    Roll { reverse: bool },
    /// The deck plays backwards with slip on (Mixxx's censor, `reverseroll`).
    Reverse,
}

#[derive(Clone, Copy)]
pub struct Pad {
    pub name: &'static str,
    /// The number on the right: a beat (as 1/16 … 16) or a level.
    pub beat: Option<f64>,
    pub value: Option<u32>,
    pub release: bool,
    pub color: Color32,
    pub act: Act,
}

// rekordbox's pad colours (`colorTableIndex`), as drawn.
const CYAN: Color32 = Color32::from_rgb(0x52, 0xd2, 0xf0); // 9
const TEAL: Color32 = Color32::from_rgb(0x38, 0x9e, 0x90); // 14
const BLUE: Color32 = Color32::from_rgb(0x3b, 0x55, 0xe6); // 1
const SKY: Color32 = Color32::from_rgb(0x5a, 0xa8, 0xf0); // 5
const GREEN: Color32 = Color32::from_rgb(0x5c, 0xd0, 0x48); // 22
const PURPLE: Color32 = Color32::from_rgb(0xa4, 0x3c, 0xe2); // 56

const fn fx(name: &'static str, beat: Option<f64>, value: Option<u32>, color: Color32, effect: &'static str, params: &'static [(&'static str, f64)]) -> Pad {
    Pad { name, beat, value, release: false, color, act: Act::Fx { effect, params } }
}

const fn release(name: &'static str, beat: f64, effect: &'static str, params: &'static [(&'static str, f64)]) -> Pad {
    Pad { name, beat: Some(beat), value: None, release: true, color: BLUE, act: Act::Fx { effect, params } }
}

const fn roll(name: &'static str, beat: f64, color: Color32, reverse: bool) -> Pad {
    Pad { name, beat: Some(beat), value: None, release: false, color, act: Act::Roll { reverse } }
}

// The engine's nearest effect stands in where rekordcraft has no exact one: FILTER LFO is the
// phaser, SWEEP the filter, SPACE the reverb, MT DELAY and DUB ECHO the echo, BACKSPIN the brake.
const ECHO: &[(&str, f64)] = &[("Feedback", 0.5), ("Send", 0.3)];
const PAD_FX1: [Pad; 16] = [
    fx("ROLL", Some(0.5), None, CYAN, "Roll", &[("Mix", 1.0)]),
    fx("SWEEP", None, Some(80), TEAL, "Filter", &[("Low Pass", 1.0), ("Resonance", 0.6), ("High Pass", 0.4)]),
    fx("FLANGER", Some(16.0), None, TEAL, "Flanger", &[("Depth", 0.7), ("Manual", 0.5), ("Regeneration", 0.5), ("Mix", 0.7)]),
    release("V.BRAKE", 0.75, "Vinyl Brake", &[("Mix", 1.0)]),
    fx("ECHO", Some(0.25), None, SKY, "Echo", ECHO),
    fx("ECHO", Some(0.5), None, SKY, "Echo", ECHO),
    fx("REVERB", None, Some(50), GREEN, "Reverb", &[("Decay", 0.5), ("Damping", 0.5), ("Send", 0.3)]),
    release("ECHO", 0.5, "Echo", &[("Feedback", 0.6), ("Send", 1.0)]),
    fx("TRANS", Some(0.5), None, CYAN, "Tremolo", &[("Depth", 0.5), ("Shape", 0.0)]),
    fx("CRUSH", None, Some(40), PURPLE, "Bitcrusher", &[("Bit Depth", 0.4), ("Downsampling", 0.3)]),
    fx("FILTER LFO", Some(4.0), None, TEAL, "Phaser", &[("Range", 0.8), ("Feedback", 0.6), ("Stages", 0.4), ("Stereo", 0.0), ("Mix", 1.0)]),
    release("BACKSPIN", 4.0, "Vinyl Brake", &[("Mix", 1.0)]),
    fx("MT DELAY", Some(0.125), None, SKY, "Echo", &[("Feedback", 0.4), ("Ping Pong", 0.5), ("Send", 0.3)]),
    fx("DUB ECHO", None, Some(30), SKY, "Echo", &[("Feedback", 0.8), ("Send", 0.3)]),
    fx("SPACE", None, Some(30), GREEN, "Reverb", &[("Decay", 0.9), ("Damping", 0.3), ("Send", 0.3)]),
    release("ECHO", 1.0, "Echo", &[("Feedback", 0.6), ("Send", 1.0)]),
];
const TRANS: &[(&str, f64)] = &[("Depth", 0.5), ("Shape", 0.0)];
const MT: &[(&str, f64)] = &[("Feedback", 0.4), ("Ping Pong", 0.5), ("Send", 0.5)];
const PAD_FX2: [Pad; 16] = [
    roll("SLIP LOOP", 1.0 / 16.0, CYAN, false),
    roll("SLIP LOOP", 1.0 / 8.0, CYAN, false),
    roll("SLIP LOOP", 0.25, CYAN, false),
    roll("SLIP LOOP", 0.5, CYAN, false),
    roll("REV ROLL", 1.0 / 16.0, CYAN, true),
    roll("REV ROLL", 1.0 / 8.0, CYAN, true),
    roll("REV ROLL", 0.25, CYAN, true),
    roll("REV ROLL", 0.5, CYAN, true),
    fx("TRANS", Some(1.0 / 16.0), None, CYAN, "Tremolo", TRANS),
    fx("TRANS", Some(1.0 / 8.0), None, CYAN, "Tremolo", TRANS),
    fx("TRANS", Some(0.25), None, CYAN, "Tremolo", TRANS),
    fx("TRANS", Some(0.5), None, CYAN, "Tremolo", TRANS),
    fx("MT DELAY", Some(1.0 / 16.0), None, SKY, "Echo", MT),
    fx("MT DELAY", Some(1.0 / 8.0), None, SKY, "Echo", MT),
    fx("MT DELAY", Some(0.25), None, SKY, "Echo", MT),
    fx("MT DELAY", Some(0.5), None, SKY, "Echo", MT),
];

/// ACTIVE CENSOR's effects, its left column.
pub const CENSOR: [Pad; 4] = [
    Pad { name: "REV ROLL", beat: None, value: None, release: false, color: CYAN, act: Act::Reverse },
    fx("TRANS", Some(0.25), None, CYAN, "Tremolo", &[("Depth", 1.0), ("Shape", 0.0)]),
    fx("ECHO", None, None, SKY, "Echo", &[("Feedback", 0.6), ("Send", 1.0)]),
    release("V.BRAKE", 0.75, "Vinyl Brake", &[("Mix", 1.0)]),
];

/// Bank 1 or 2's pad `k`.
pub fn pad(bank: u8, k: usize) -> &'static Pad {
    if bank == 2 { &PAD_FX2[k] } else { &PAD_FX1[k] }
}

/// The number on a pad's right, as rekordbox writes it: 1/16 … 3/4, whole beats without "/1".
pub fn value_label(p: &Pad) -> String {
    match (p.beat, p.value) {
        (Some(b), _) => beat_label(b),
        (None, Some(v)) => v.to_string(),
        (None, None) => String::new(),
    }
}

/// A beat as rekordbox writes it: 1/16 … 1/2, 3/4, then whole beats.
pub fn beat_label(b: f64) -> String {
    if b >= 1.0 {
        format!("{}", b as u32)
    } else if (b - 0.75).abs() < 1e-9 {
        "3/4".to_string()
    } else {
        format!("1/{}", (1.0 / b).round() as u32)
    }
}

/// Turn pad `p` on (held) or off on deck `i` (0-based).
pub fn set(i: usize, c: &DeckControls, p: &Pad, on: bool) {
    match p.act {
        Act::Reverse => super::press(&c.p.reverseroll, on),
        Act::Roll { reverse } => {
            let beat = p.beat.unwrap_or(0.5);
            if let Some(j) = BEAT_SIZES.iter().position(|s| (*s - beat).abs() < 1e-9) {
                super::press(&c.p.rolls[j], on);
            }
            if reverse {
                e().set(&c.reverse, on as u8 as f64);
            }
        }
        Act::Fx { effect, params } => {
            let unit = &e().fx.units[fx::UNITS + i];
            let slot = &unit.slots[0];
            if !on {
                e().set(&slot.enabled, 0.0);
                e().set(&unit.release, 0.0);
                return;
            }
            let Some(n) = fx::EFFECTS.iter().position(|m| m.name == effect) else { return };
            let m = &fx::EFFECTS[n];
            // Every parameter at its default, then the pad's own; the beat on the effect's
            // beat parameter.
            for (k, pm) in m.params.iter().enumerate() {
                let v = params.iter().find(|(name, _)| *name == pm.name).map_or(pm.default, |(_, v)| *v);
                e().set(&slot.params[k], v);
            }
            if let (Some(b), Some(k)) = (p.beat, m.beat_param()) {
                let idx = fx::BEATS.iter().position(|x| (*x - b).abs() < 1e-9).unwrap_or(3);
                e().set(&slot.params[k], idx as f64 / (fx::BEATS.len() - 1) as f64);
            }
            for b in &slot.buttons {
                e().set(b, 0.0);
            }
            e().set(&unit.release, (p.release && effect == "Echo") as u8 as f64);
            e().set(&slot.loaded_effect, (n + 1) as f64);
            e().set(&slot.enabled, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn beats_are_written_as_rekordbox_writes_them() {
        let got: Vec<String> = [1.0 / 16.0, 0.5, 0.75, 1.0, 32.0].map(super::beat_label).into();
        assert_eq!(got, ["1/16", "1/2", "3/4", "1", "32"]);
    }
}
