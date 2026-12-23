//! rekordbox's MIDI setting files (`DDJ-RB.midi.csv`, written by EXPORT in its MIDI setting
//! window), read into rekordcraft's setting and written in the same layout.
//!
//! The first line is `@file,1,<device>`; alone it means the factory layout. Then a line per
//! function: `name,function,type,input,deck1..4,output,deck1..4,option,comment`. `input` is a
//! code of four hex digits; a deck's column is the MIDI channel it has there instead, or a
//! whole code. Lines starting with `#` are remarks.

use crate::learn::{self, Kind, Light, MidiSetting, Moved, Row};
use std::collections::{BTreeMap, BTreeSet};

/// rekordcraft's own line: a control of the mapping that is elsewhere now, or nowhere. A remark
/// to rekordbox.
const MOVED: &str = "#rekordcraft-moved";

struct Line {
    name: String,
    kind: String,
    /// (deck, code); deck 0 for a function of none.
    input: Vec<(u8, u16)>,
    output: Vec<(u8, u16)>,
    comment: String,
}

fn codes(base: &str, decks: &[&str]) -> Vec<(u8, u16)> {
    let base = learn::parse_code(base);
    let mut out = Vec::new();
    for (n, d) in decks.iter().enumerate().filter(|(_, d)| !d.is_empty()) {
        let code = match (d.len(), base) {
            (4, _) => learn::parse_code(d),
            (_, Some(b)) => d.parse::<u16>().ok().filter(|c| *c < 16).map(|c| b & 0xF0FF | c << 8),
            _ => None,
        };
        out.extend(code.map(|c| (n as u8 + 1, c)));
    }
    if out.is_empty() {
        out.extend(base.map(|b| (0, b)));
    }
    out
}

fn lines(text: &str) -> Vec<Line> {
    let rows = text.lines().filter(|l| !l.starts_with(['#', '@', ',']) && !l.trim().is_empty());
    rows.filter_map(|l| {
        let c: Vec<&str> = l.splitn(15, ',').map(|s| s.trim().trim_matches('"')).collect();
        (c.len() >= 13).then(|| Line {
            name: c[0].into(),
            kind: c[2].into(),
            input: codes(c[3], &c[4..8]),
            output: codes(c[8], &c[9..13]),
            comment: c.get(14).unwrap_or(&"").to_string(),
        })
    })
    .collect()
}

/// The device a file is for, from its first line.
pub fn device(text: &str) -> Option<&str> {
    let l = text.trim_start_matches('\u{feff}').lines().next()?;
    l.strip_prefix("@file,")?.split(',').nth(1).map(str::trim)
}

/// rekordcraft's function for rekordbox's name, and the deck when the name says it.
fn function(name: &str) -> Option<(String, Option<u8>)> {
    if learn::function(name).is_some() {
        return Some((name.into(), None));
    }
    if let Some(ch) = name.strip_prefix("CFXParameterCH").and_then(|n| n.parse().ok()) {
        return Some(("CFXParameter".into(), Some(ch)));
    }
    let (pad, what) = name.split_once('_')?;
    let (what, shift) = what.strip_suffix("+Shift").map_or((what, false), |w| (w, true));
    let id = match what {
        // The pads under a mode button do what its mode says.
        w if w.starts_with("PadMode") => format!("{pad}{}", if shift { "+Shift" } else { "" }),
        "Sampler" => format!("Sampler{}.{}", pad.strip_prefix("PAD")?, if shift { "Stop" } else { "Start" }),
        "PadFx1" | "PadFx2" | "BeatJump" if shift => format!("{pad}_{what}"),
        _ => return None,
    };
    learn::function(&id).map(|_| (id, None))
}

fn kind(name: &str) -> Option<Kind> {
    Some(match name {
        "Button" => Kind::Button,
        "Pad" => Kind::Pad,
        "KnobSlider" => Kind::Knob,
        "KnobSliderHiRes" => Kind::KnobFine,
        "Rotary" => Kind::Rotary,
        _ => return None,
    })
}

#[derive(Debug, Default)]
pub struct Imported {
    pub setting: MidiSetting,
    /// Functions the file has on the controller that rekordcraft does not have.
    pub unknown: Vec<String>,
}

/// Read a file. `factory` is rekordbox's own file for the device, if there is one: what is the
/// same in both stays with the controller's mapping. `known` are the codes of that mapping.
pub fn read(text: &str, factory: Option<&str>, known: &BTreeSet<u16>) -> Result<Imported, String> {
    let text = text.trim_start_matches('\u{feff}');
    if device(text).is_none() {
        return Err("This is not a MIDI setting file".into());
    }
    let mut out = Imported::default();
    let by_code = |ls: &[Line]| -> BTreeMap<u16, String> { ls.iter().flat_map(|l| l.input.iter().map(|(_, c)| (*c, l.name.clone()))).collect() };
    let table = lines(text);
    let was = factory.map(|f| by_code(&lines(f))).unwrap_or_default();
    let now = by_code(&table);
    for l in &table {
        for &(deck, code) in &l.input {
            if was.get(&code) == Some(&l.name) {
                continue;
            }
            let Some((id, d)) = function(&l.name) else {
                // Without rekordbox's own file there is no telling whether it was changed: the
                // mapping keeps it.
                if factory.is_some() && !l.name.is_empty() {
                    if !out.unknown.contains(&l.name) {
                        out.unknown.push(l.name.clone());
                    }
                    if known.contains(&code) {
                        out.setting.moved.insert(code, Moved::default());
                    }
                }
                continue;
            };
            let f = learn::function(&id).expect("found above");
            let deck = if f.deck { d.unwrap_or(deck).max(1) } else { 0 };
            let kind = kind(&l.kind).filter(|k| *k != f.kind && k.pressed() == f.kind.pressed());
            out.setting.rows.push(Row { function: id, deck, input: None, output: None, kind, comment: Some(l.comment.clone()).filter(|c| !c.is_empty()) });
            let i = out.setting.rows.len() - 1;
            out.setting.assign(i, code, known);
            if let Some((_, o)) = l.output.iter().find(|o| o.0 == deck).or(l.output.first()) {
                if f.light != Light::None {
                    out.setting.rows[i].output = Some(*o);
                }
            }
        }
    }
    // Taken off the controller: only when the file is a whole table, not a few lines.
    let gone: Vec<u16> = was.keys().copied().filter(|c| !now.contains_key(c)).collect();
    if gone.len() * 2 < was.len() {
        for c in gone.into_iter().filter(|c| known.contains(c)) {
            out.setting.moved.entry(c).or_default();
        }
    }
    for l in text.lines().filter_map(|l| l.strip_prefix(MOVED)) {
        let c: Vec<&str> = l.split(',').collect();
        if let Some(from) = c.get(1).and_then(|s| learn::parse_code(s)) {
            let input = c.get(2).and_then(|s| learn::parse_code(s));
            out.setting.moved.insert(from, Moved { input, deleted: c.get(3).is_some_and(|s| s.trim() == "deleted") });
        }
    }
    Ok(out)
}

/// The setting as a file of the same layout, with the functions the user put on the controller.
pub fn write(device: &str, s: &MidiSetting) -> String {
    let mut out = format!("@file,1,{device}\r\n#name,function,type,input,deck1,deck2,deck3,deck4,output,deck1,deck2,deck3,deck4,option,comment\r\n");
    let hex = |c: Option<u16>| c.map(|c| format!("{c:04X}")).unwrap_or_default();
    for r in &s.rows {
        let Some(f) = learn::function(&r.function) else { continue };
        let kind = match r.kind.unwrap_or(f.kind) {
            Kind::Button => "Button",
            Kind::Pad => "Pad",
            Kind::Knob => "KnobSlider",
            Kind::KnobFine => "KnobSliderHiRes",
            Kind::Rotary => "Rotary",
        };
        let columns = |code: Option<u16>| -> String {
            let deck = |n: u8| if r.deck == n { hex(code) } else { String::new() };
            format!("{},{},{},{},{}", if r.deck == 0 { hex(code) } else { String::new() }, deck(1), deck(2), deck(3), deck(4))
        };
        let comment = r.comment.as_ref().unwrap_or(&f.comment).replace(['\r', '\n'], " ");
        out += &format!("{},,{kind},{},{},,{comment}\r\n", f.id, columns(r.input), columns(r.output));
    }
    for (from, m) in &s.moved {
        out += &format!("{MOVED},{from:04X},{},{}\r\n", hex(m.input), if m.deleted { "deleted" } else { "" });
    }
    out
}
