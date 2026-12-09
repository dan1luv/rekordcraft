//! Performance mode: two or four decks with a mixer between them, all drawn from the audio
//! engine's controls (Mixxx's names), so the screen, the keyboard and a DJ controller work the
//! same deck. Hot cues and the cue point a deck sets go back to the library.
//!
//! Export mode keeps its own players: switching modes unloads the other mode's decks and
//! loads this mode's tracks again.

use crate::audio::{self, CueChange, Player};
use crate::waveform::{self, DetailInput};
use crate::{theme, App};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use rekordcraft_core::anlz::Cue;
use rekordcraft_engine::control::{Behavior, ButtonMode, Control};
use rekordcraft_engine::deck::{DeckControls, BEAT_SIZES};
use std::sync::Arc;

/// rekordbox's mode switch.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, serde::Serialize, serde::Deserialize)]
pub enum Mode {
    #[default]
    Export,
    Performance,
}

/// Hot cues the library keeps (rekordbox's A–P); higher ones live in the engine only.
const LIBRARY_HOT_CUES: u8 = 16;
/// Pads shown per deck.
const PADS: usize = 8;

/// Colours measured on rekordbox's Performance screen.
const DECK_BG: Color32 = Color32::from_rgb(0x23, 0x23, 0x23);
const SIDE_BG: Color32 = Color32::from_rgb(0x16, 0x16, 0x16);
const PAD_BG: Color32 = Color32::from_rgb(0x14, 0x14, 0x14);
const BTN: Color32 = Color32::from_rgb(0x2e, 0x2e, 0x2e);
const BTN_HOVER: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3a);
const ARTIST: Color32 = Color32::from_rgb(0x8c, 0x8c, 0x8c);
const DIM_TEXT: Color32 = Color32::from_rgb(0x9a, 0x9a, 0x9a);
const CUE_ON: Color32 = Color32::from_rgb(0xe8, 0xa6, 0x32);
const CUE_DIM: Color32 = Color32::from_rgb(0x6e, 0x55, 0x2a);
const PLAY_DIM: Color32 = Color32::from_rgb(0x2f, 0x6a, 0x32);
const RANGE: Color32 = Color32::from_rgb(0x4c, 0xc0, 0x5a);
const LOOP: Color32 = Color32::from_rgb(0xf0, 0x8c, 0x1e);
const RED: Color32 = Color32::from_rgb(0xe0, 0x30, 0x30);

pub struct PerfDeck {
    pub player: Player,
    /// The track of this deck, loaded again when Performance mode is entered.
    pub track: Option<u32>,
    /// The cue point (seconds), as the library and the engine know it.
    cue_point: f64,
    /// Seconds visible in the enlarged waveform.
    visible_s: f32,
    /// Scrubbing the enlarged waveform; holds whether it was playing.
    scrub: Option<bool>,
    played_s: f64,
    recorded: bool,
    /// Pads show hot cues 1–8 or 9–16.
    bank: u8,
    pad_mode: PadMode,
    /// KEY SYNC: the key follows the tempo leader's (or the other playing deck's).
    key_sync: bool,
    /// The loop block in manual mode (IN, OUT, RELOOP) rather than auto beat loops.
    manual_loop: bool,
}

impl PerfDeck {
    fn new(n: u8) -> Self {
        PerfDeck { player: Player::deck(n), track: None, cue_point: 0.0, visible_s: 8.0, scrub: None, played_s: 0.0, recorded: false, bank: 0, pad_mode: PadMode::HotCue, key_sync: false, manual_loop: false }
    }

    fn c(&self) -> &'static DeckControls {
        self.player.controls()
    }
}

/// One key of the keyboard mapping.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyBind {
    pub key: egui::Key,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub group: String,
    pub item: String,
}

pub struct Perf {
    pub decks: Vec<PerfDeck>,
    /// The deck a double-click in the browser loads into (1–4).
    pub focus: u8,
    pub keys: Vec<KeyBind>,
    /// Keys held down, with what they hold, to let go when the key comes up.
    held: Vec<(egui::Key, Arc<Control>)>,
    pub recorder: Option<audio::Recorder>,
}

/// The built-in keyboard mapping (see the file's header).
const DEFAULT_KEYS: &str = include_str!("../../../assets/keyboard.cfg");

impl Default for Perf {
    fn default() -> Self {
        let user = rekordcraft_core::library::Library::default_root().join("keyboard.cfg");
        let text = std::fs::read_to_string(user).unwrap_or_else(|_| DEFAULT_KEYS.to_string());
        Perf { decks: (1..=4).map(PerfDeck::new).collect(), focus: 1, keys: parse_keys(&text), held: Vec::new(), recorder: None }
    }
}

/// Parse a keyboard mapping in Mixxx's `.kbd.cfg` format.
pub fn parse_keys(text: &str) -> Vec<KeyBind> {
    let mut group = String::new();
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("//") || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            group = line.to_string();
            continue;
        }
        let mut parts = line.split_whitespace();
        let (Some(item), Some(spec)) = (parts.next(), parts.next()) else { continue };
        if let Some(b) = parse_combo(spec) {
            out.push(KeyBind { group: group.clone(), item: item.to_string(), ..b });
        }
    }
    out
}

/// `Shift+d`, `Ctrl+Shift+O`, `F1`, `Shift+!` (a US keyboard's Shift+1).
fn parse_combo(spec: &str) -> Option<KeyBind> {
    let (mods, name) = match spec.rfind('+') {
        // "+" alone, or a combo ending in "++".
        Some(i) if i + 1 == spec.len() => (&spec[..spec.len().saturating_sub(2)], "+"),
        Some(i) => (&spec[..i], &spec[i + 1..]),
        None => ("", spec),
    };
    let mut b = KeyBind { key: egui::Key::A, shift: false, ctrl: false, alt: false, group: String::new(), item: String::new() };
    for m in mods.split('+').filter(|m| !m.is_empty()) {
        match m.to_ascii_lowercase().as_str() {
            "shift" => b.shift = true,
            "ctrl" | "meta" | "cmd" => b.ctrl = true,
            "alt" => b.alt = true,
            _ => return None,
        }
    }
    use egui::Key as K;
    let mut chars = name.chars();
    let key = match (chars.next(), chars.next()) {
        (Some(c), None) => {
            // Symbols typed with Shift on a US keyboard are their unshifted key with Shift.
            const SHIFTED: &[(char, K)] = &[
                ('!', K::Num1), ('@', K::Num2), ('#', K::Num3), ('$', K::Num4), ('%', K::Num5), ('^', K::Num6), ('&', K::Num7),
                ('*', K::Num8), ('(', K::Num9), (')', K::Num0), ('_', K::Minus), ('+', K::Equals), (':', K::Semicolon),
                ('"', K::Quote), ('<', K::Comma), ('>', K::Period), ('?', K::Slash), ('~', K::Backtick), ('{', K::OpenBracket),
                ('}', K::CloseBracket), ('|', K::Backslash),
            ];
            const PLAIN: &[(char, K)] = &[
                (';', K::Semicolon), (',', K::Comma), ('.', K::Period), ('/', K::Slash), ('`', K::Backtick), ('-', K::Minus),
                ('=', K::Equals), ('[', K::OpenBracket), (']', K::CloseBracket), ('\'', K::Quote), ('\\', K::Backslash),
            ];
            if let Some((_, k)) = SHIFTED.iter().find(|(s, _)| *s == c) {
                b.shift = true;
                *k
            } else if let Some((_, k)) = PLAIN.iter().find(|(s, _)| *s == c) {
                *k
            } else if c.is_ascii_alphanumeric() {
                K::from_name(&c.to_ascii_uppercase().to_string())?
            } else {
                return None;
            }
        }
        _ => match name.to_ascii_lowercase().as_str() {
            "left" => K::ArrowLeft,
            "right" => K::ArrowRight,
            "up" => K::ArrowUp,
            "down" => K::ArrowDown,
            "return" | "enter" => K::Enter,
            "esc" | "escape" => K::Escape,
            "pgup" | "pageup" => K::PageUp,
            "pgdown" | "pagedown" => K::PageDown,
            _ => K::from_name(name)?,
        },
    };
    b.key = key;
    Some(b)
}

fn e() -> &'static rekordcraft_engine::Engine {
    audio::engine()
}

/// A press (`down`) or release on a control, as a key or a held pad gives it.
fn press(c: &Control, down: bool) {
    match c.behavior {
        Behavior::Button { mode: ButtonMode::Toggle, states } => {
            if down {
                e().set(c, f64::from((c.get().round() as u8 + 1) % states.max(2)));
            }
        }
        Behavior::Button { mode: ButtonMode::Trigger, .. } => {
            if down {
                e().set(c, 1.0);
            }
        }
        Behavior::Button { .. } => e().set(c, down as u8 as f64),
        _ => {
            if down {
                e().set(c, 1.0);
            }
        }
    }
}

/// Mixxx's knob actions by name: `crossfader_up`, `volume_down_small`, `rate_set_default`…
/// A control and what to do to it.
type PotAction = (Arc<Control>, Box<dyn Fn(&Control)>);

fn pot_action(group: &str, item: &str) -> Option<PotAction> {
    const SUFFIXES: &[(&str, f64)] = &[("_up_small", 0.01), ("_down_small", -0.01), ("_up", 0.1), ("_down", -0.1)];
    for (s, step) in SUFFIXES {
        if let Some(base) = item.strip_suffix(s) {
            let c = e().controls.find(group, base)?;
            let step = *step;
            return Some((c, Box::new(move |c: &Control| e().controls.set_param(c, (c.get_param() + step).clamp(0.0, 1.0)))));
        }
    }
    for (s, v) in [("_set_default", f64::NAN), ("_set_zero", 0.0), ("_set_one", 1.0), ("_set_minus_one", -1.0)] {
        if let Some(base) = item.strip_suffix(s) {
            let c = e().controls.find(group, base)?;
            return Some((c, Box::new(move |c: &Control| if v.is_nan() { e().controls.reset(c) } else { e().set(c, v) })));
        }
    }
    if let Some(base) = item.strip_suffix("_toggle") {
        let c = e().controls.find(group, base)?;
        return Some((c, Box::new(|c: &Control| e().set(c, if c.get() != 0.0 { 0.0 } else { 1.0 }))));
    }
    None
}

/// Deck number of `[ChannelN]`.
fn channel_no(group: &str) -> Option<u8> {
    group.strip_prefix("[Channel")?.strip_suffix(']')?.parse().ok().filter(|n| (1..=4).contains(n))
}

impl App {
    pub fn performance(&self) -> bool {
        self.prefs.mode == Mode::Performance
    }

    pub fn perf_four(&self) -> bool {
        self.prefs.perf_four
    }

    /// Switch between Export and Performance: the leaving mode's decks stop and unload, the
    /// entering mode's tracks load again.
    pub fn set_mode(&mut self, m: Mode) {
        if m == self.prefs.mode {
            return;
        }
        self.prefs.mode = m;
        self.save_prefs();
        match m {
            Mode::Performance => {
                self.player.unload();
                self.other_player.unload();
                for i in 0..4 {
                    if let Some(id) = self.perf.decks[i].track {
                        self.perf_load(i as u8 + 1, id);
                    }
                }
            }
            Mode::Export => {
                for d in &mut self.perf.decks {
                    d.player.unload();
                }
                // Back to Export's own mixer settings.
                for n in 1..=4u8 {
                    let c = e().deck(rekordcraft_engine::Channel::Deck(n));
                    for k in c.eq.iter().chain([&c.filter, &c.pregain, &c.volume]) {
                        e().controls.reset(k);
                    }
                    e().set(&c.pfl, 0.0);
                    e().set(&c.keylock, 0.0);
                    e().set(&c.p.sync_enabled, 0.0);
                    e().set(&c.p.slip_enabled, 0.0);
                    e().controls.reset(&c.rate);
                }
                for n in [1u8, 2] {
                    self.with_deck(n, |s| {
                        if let Some(id) = s.deck.track_id {
                            s.load_into_deck(id);
                        }
                    });
                }
            }
        }
    }

    /// Load a track into Performance deck `n` (1–4).
    pub fn perf_load(&mut self, n: u8, id: u32) {
        let Some(t) = self.lib.track(id) else { return };
        let path = t.path.clone();
        let first_memory = t.cues.iter().filter(|c| c.hot_cue == 0).map(|c| c.time_ms).min();
        let analyzed = t.analyzed;
        let i = usize::from(n.clamp(1, 4) - 1);
        let ctx = self.ctx.clone();
        let a = self.analysis_for(id);
        let d = &mut self.perf.decks[i];
        // Loading over a playing deck is refused, as on a CDJ.
        if d.player.is_playing() {
            self.status = format!("Deck {n} is playing");
            return;
        }
        d.player.load(id, path.clone(), ctx);
        d.track = Some(id);
        d.scrub = None;
        d.played_s = 0.0;
        d.recorded = false;
        d.cue_point = match (first_memory, a.as_ref().and_then(|a| a.beats.first())) {
            (Some(ms), _) => f64::from(ms) / 1000.0,
            (None, Some(b)) => f64::from(b.time_ms) / 1000.0,
            _ => 0.0,
        };
        if a.is_none() && !analyzed {
            self.analyze(vec![id]);
        } else if a.as_ref().is_some_and(|a| a.three_band.is_empty() || a.wave < rekordcraft_core::analysis::WAVE) {
            self.jobs.three_band(id, path);
        }
    }

    /// Track ids on the Performance decks (kept in the waveform cache).
    pub fn perf_tracks(&self) -> Vec<u32> {
        self.perf.decks.iter().filter_map(|d| d.track).collect()
    }

    /// Per frame, for each deck: finished loads, the grid and cues to the engine, cue
    /// changes back to the library, play history.
    fn perf_tick(&mut self, ui: &egui::Ui) {
        let dt = f64::from(ui.input(|i| i.stable_dt).min(0.1));
        for i in 0..4 {
            if let Some(err) = self.perf.decks[i].player.poll() {
                self.status = format!("Could not play track: {err}");
            }
            let Some(id) = self.perf.decks[i].track else { continue };
            let a = self.analysis_for(id);
            let d = &mut self.perf.decks[i];
            if let Some(a) = a.as_ref().filter(|_| d.player.is_ready()) {
                let sig = (a.beats.len(), a.beats.iter().map(|b| u64::from(b.time_ms) * 8 + u64::from(b.number)).sum());
                d.player.set_grid(sig, || a.beats.iter().map(|b| (f64::from(b.time_ms) / 1000.0, b.number == 1)).collect());
            }
            // What the engine changed: into the library.
            let mut changed = false;
            while let Some(ch) = self.perf.decks[i].player.take_cue_change() {
                match ch {
                    CueChange::HotCue { n, at } if n <= u32::from(LIBRARY_HOT_CUES) => {
                        if let Some(t) = self.lib.track_mut(id) {
                            t.cues.retain(|c| c.hot_cue != n);
                            if let Some((a, b)) = at {
                                let mut c = Cue::point(n, (a * 1000.0).round() as u32);
                                c.loop_end_ms = b.map(|b| (b * 1000.0).round() as u32);
                                t.cues.push(c);
                                t.cues.sort_by_key(|c| (c.hot_cue == 0, c.hot_cue, c.time_ms));
                            }
                            changed = true;
                        }
                    }
                    CueChange::HotCue { .. } => {}
                    CueChange::CuePoint(t) => self.perf.decks[i].cue_point = t,
                }
            }
            if changed {
                self.save();
            }
            let cues: Vec<(u32, f64, Option<f64>)> = self
                .lib
                .track(id)
                .map(|t| t.cues.iter().filter(|c| c.hot_cue > 0).map(|c| (c.hot_cue, f64::from(c.time_ms) / 1000.0, c.loop_end_ms.map(|e| f64::from(e) / 1000.0))).collect())
                .unwrap_or_default();
            let d = &mut self.perf.decks[i];
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for (n, a, b) in &cues {
                (n, a.to_bits(), b.map(f64::to_bits)).hash(&mut h);
            }
            d.cue_point.to_bits().hash(&mut h);
            let cue_point = d.cue_point;
            d.player.set_cues(h.finish(), cue_point, || cues);
            // History: played for a while.
            if d.player.is_playing() {
                d.played_s += dt;
                if !d.recorded && d.played_s >= crate::deck::HISTORY_AFTER_S {
                    d.recorded = true;
                    self.lib.record_play(id);
                    self.played.insert(id);
                    self.save();
                }
            }
        }
        // A controller (or key) asking to record.
        let rec = e().controls.find("[Recording]", "toggle_recording");
        if let Some(c) = rec.filter(|c| c.get() != 0.0) {
            c.publish(0.0);
            self.toggle_recording();
        }
        if let Some(s) = e().controls.find("[Recording]", "status") {
            s.publish(if self.perf.recorder.is_some() { 2.0 } else { 0.0 });
        }
    }

    pub fn toggle_recording(&mut self) {
        match self.perf.recorder.take() {
            Some(r) => match r.stop() {
                Ok(p) => self.status = format!("Recorded {}", p.display()),
                Err(err) => self.status = format!("Recording failed: {err}"),
            },
            None => match audio::Recorder::start() {
                Ok(r) => {
                    self.status = format!("Recording to {}", r.path.display());
                    self.perf.recorder = Some(r);
                }
                Err(err) => self.status = format!("Could not record: {err}"),
            },
        }
    }

    /// The selected track in the browser, if any.
    pub(crate) fn selected_track(&self) -> Option<u32> {
        self.anchor.filter(|a| self.selection.contains(a)).or_else(|| self.selection.iter().next().copied())
    }

    /// Performance mode's keys (see `assets/keyboard.cfg`). Returns whether a key was used.
    pub fn perf_keys(&mut self, key: egui::Key, m: egui::Modifiers, pressed: bool, repeat: bool) -> bool {
        if !pressed {
            let mut used = false;
            self.perf.held.retain(|(k, c)| {
                if *k == key {
                    press(c, false);
                    used = true;
                    false
                } else {
                    true
                }
            });
            return used;
        }
        let Some(b) = self.perf.keys.iter().find(|b| b.key == key && b.shift == m.shift && b.ctrl == m.command && b.alt == m.alt).cloned() else {
            return false;
        };
        if repeat {
            return true;
        }
        match (b.item.as_str(), channel_no(&b.group), b.group.as_str()) {
            ("LoadSelectedTrack" | "LoadSelectedTrackAndPlay", Some(n), _) => {
                if let Some(id) = self.selected_track() {
                    self.perf_load(n, id);
                }
            }
            ("LoadSelectedTrack" | "LoadSelectedTrackAndPlay", None, "[PreviewDeck1]") => {
                if let Some(id) = self.selected_track() {
                    self.preview_track(id, None);
                }
            }
            ("toggle_recording", _, "[Recording]") => self.toggle_recording(),
            (item, _, group) => {
                if let Some(c) = e().controls.find(group, item) {
                    press(&c, true);
                    self.perf.held.push((key, c));
                } else if let Some((c, f)) = pot_action(group, item) {
                    f(&c);
                }
            }
        }
        true
    }

    /// The Performance panel, laid out as rekordbox's 2Deck / 4Deck Horizontal: the CFX row,
    /// the enlarged waveforms, decks either side of the mixer and the headphones / crossfader /
    /// master row. Sizes were measured on rekordbox's screen and scale with the window width.
    pub fn perf_panel(&mut self, ui: &mut egui::Ui) {
        self.perf_tick(ui);
        self.key_sync();
        let four = self.perf_four();
        let order: &[u8] = if four { &[1, 2, 3, 4] } else { &[1, 2] };
        let w = ui.available_width();
        let u = w / 1383.0;
        let fx_h = 40.0 * u;
        let cfx_h = 18.0 * u;
        let wave_h = if four { 106.0 } else { 110.0 } * u;
        let bottom_h = 30.0 * u;
        let mixer_w = if four { 141.0 } else { 85.0 } * u;
        let deck_w = (w - mixer_w) / 2.0;
        let deck_h = if four { deck_w * 297.0 / 1258.0 } else { deck_w * 383.0 / 1430.0 };
        let rows = if four { 2.0 } else { 1.0 };
        let total = fx_h + cfx_h + wave_h + deck_h * rows + bottom_h;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, total), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, Color32::BLACK);

        let fx = Rect::from_min_size(rect.min, Vec2::new(w, fx_h));
        ui.push_id("perf-fx", |ui| fx_rows(ui, fx, u));
        let cfx = Rect::from_min_size(Pos2::new(rect.left(), fx.bottom()), Vec2::new(w, cfx_h));
        ui.push_id("perf-cfx", |ui| cfx_bar(ui, cfx, u, four));

        // Enlarged waveforms, one lane per deck, with the zoom tools on the left.
        let waves = Rect::from_min_size(Pos2::new(rect.left(), cfx.bottom()), Vec2::new(w, wave_h));
        let tools = Rect::from_min_size(waves.min, Vec2::new(24.0 * u, wave_h));
        self.wave_tools(ui, tools, u);
        let lane_h = wave_h / order.len() as f32;
        for (k, n) in order.iter().enumerate() {
            let r = Rect::from_min_max(Pos2::new(tools.right(), waves.top() + lane_h * k as f32), Pos2::new(waves.right(), waves.top() + lane_h * (k + 1) as f32 - 1.0));
            ui.push_id(("perf-wave", *n), |ui| self.perf_wave(ui, r, *n));
        }

        // Decks and the mixer: 1 | mixer | 2, with 3 under 1 and 4 under 2.
        let top = waves.bottom();
        let mixer = Rect::from_min_size(Pos2::new(rect.left() + deck_w, top), Vec2::new(mixer_w, deck_h * rows));
        for &n in order {
            let x = if n % 2 == 1 { rect.left() } else { mixer.right() };
            let y = top + if n >= 3 { deck_h } else { 0.0 };
            let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(deck_w, deck_h));
            ui.push_id(("perf-deck", n), |ui| self.perf_deck(ui, r, n));
        }
        ui.push_id("perf-mixer", |ui| perf_mixer(ui, mixer, four));
        let bottom = Rect::from_min_max(Pos2::new(rect.left(), mixer.bottom()), rect.max);
        ui.push_id("perf-bottom", |ui| self.bottom_bar(ui, bottom, mixer, u));
        for d in &self.perf.decks {
            if d.player.is_playing() || d.player.is_loading() {
                ui.ctx().request_repaint();
                break;
            }
        }
    }

    /// The Performance panel's height for a window width (rekordbox's window is 1383 units wide
    /// in these measurements).
    pub fn perf_height(&self, w: f32) -> f32 {
        let four = self.perf_four();
        let u = w / 1383.0;
        let mixer_w = if four { 141.0 } else { 85.0 } * u;
        let deck_w = (w - mixer_w) / 2.0;
        let deck_h = if four { deck_w * 297.0 / 1258.0 * 2.0 } else { deck_w * 383.0 / 1430.0 };
        40.0 * u + 18.0 * u + if four { 106.0 } else { 110.0 } * u + deck_h + 30.0 * u
    }

    /// Zoom in, reset and zoom out for all enlarged waveforms.
    fn wave_tools(&mut self, ui: &mut egui::Ui, r: Rect, u: f32) {
        let p = ui.painter();
        p.rect_filled(r, 0.0, Color32::BLACK);
        let cx = r.center().x;
        let items: [(f32, &str, f32); 3] = [(30.0, "+", 0.5), (52.0, "RST", 0.0), (75.0, "-", 2.0)];
        for (y, label, factor) in items {
            let c = Pos2::new(cx, r.top() + y * u);
            let hit = Rect::from_center_size(c, Vec2::splat(18.0 * u));
            let resp = ui.interact(hit, ui.scope_id().with(("zoom", label)), Sense::click());
            let col = if resp.hovered() { Color32::WHITE } else { DIM_TEXT };
            if label == "RST" {
                ui.painter().text(c, egui::Align2::CENTER_CENTER, label, theme::bold(6.5 * u), col);
            } else {
                // A magnifier with + or −.
                let p = ui.painter();
                let rr = 5.0 * u;
                p.circle_stroke(c, rr, Stroke::new(1.2, col));
                p.line_segment([c + Vec2::splat(rr * 0.7), c + Vec2::splat(rr * 1.5)], Stroke::new(1.5, col));
                p.line_segment([c - Vec2::new(rr * 0.5, 0.0), c + Vec2::new(rr * 0.5, 0.0)], Stroke::new(1.2, col));
                if label == "+" {
                    p.line_segment([c - Vec2::new(0.0, rr * 0.5), c + Vec2::new(0.0, rr * 0.5)], Stroke::new(1.2, col));
                }
            }
            if resp.clicked() {
                for d in &mut self.perf.decks {
                    d.visible_s = if factor == 0.0 { 8.0 } else { (d.visible_s * factor).clamp(1.0, 64.0) };
                }
            }
        }
    }

    fn perf_wave(&mut self, ui: &mut egui::Ui, area: Rect, n: u8) {
        let i = usize::from(n - 1);
        let id = self.perf.decks[i].track;
        let a = id.and_then(|id| self.analysis_for(id));
        let cues = id.and_then(|id| self.lib.track(id)).map(|t| t.cues.clone()).unwrap_or_default();
        let color = self.prefs.wave_color();
        let count = self.prefs.beat_count;
        let d = &mut self.perf.decks[i];
        let pos = d.player.scrub_target().unwrap_or_else(|| d.player.position_s());
        let looping = d.player.looping();
        let cue_point = id.map(|_| d.cue_point);
        let wave = d.player.wave.clone().filter(|_| d.player.track_id == id);
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(area));
        let input = waveform::detail(
            &mut c,
            area.size(),
            a.as_deref(),
            pos,
            d.visible_s,
            &cues,
            cue_point,
            looping,
            color,
            &waveform::GridView { editing: false, marker: None, area: None, count, phrases: false },
            wave.as_deref(),
        );
        let dur = d.player.duration_s();
        match input {
            DetailInput::ScrubStart if d.player.is_ready() => {
                d.scrub = Some(d.player.is_playing());
                d.player.begin_scrub();
            }
            DetailInput::ScrubBy(dt) if d.scrub.is_some() => {
                let from = d.player.scrub_target().unwrap_or(pos);
                d.player.scrub_to((from + dt).clamp(0.0, dur));
            }
            DetailInput::ScrubEnd => {
                if let Some(was) = d.scrub.take() {
                    d.player.end_scrub(was);
                }
            }
            DetailInput::Zoom(f) => {
                let v = (d.visible_s * f).clamp(1.0, 64.0);
                // Zoom all decks together, so their beats line up on screen.
                for d in &mut self.perf.decks {
                    d.visible_s = v;
                }
            }
            _ => {}
        }
    }

    /// One deck, as rekordbox draws it: the header (artwork, title, artist, BPM, key, times,
    /// KEY SYNC, BEAT SYNC, MASTER), the overview, then pads, the loop block, CUE and PLAY, the
    /// jog and SLIP / Q / MT. The right-hand decks have the pads and loop block on the outside.
    fn perf_deck(&mut self, ui: &mut egui::Ui, r: Rect, n: u8) {
        let i = usize::from(n - 1);
        let four = self.perf_four();
        let right = n.is_multiple_of(2);
        let focus = self.perf.focus == n;
        let id = self.perf.decks[i].track;
        let track = id.and_then(|id| self.lib.track(id)).cloned();
        let a = id.and_then(|id| self.analysis_for(id));
        let color = self.prefs.wave_color();
        let art = track.as_ref().and_then(|t| self.artwork_texture(ui.ctx(), t.id));
        let shift = self.perf.decks[i].c().p.pitch_adjust.get().round() as i32;
        let key = track.as_ref().map(|t| self.shifted_key(&t.key, shift)).unwrap_or_default();
        let d = &self.perf.decks[i];
        let c = d.c();
        let loaded = d.player.is_ready();
        let pos = d.player.scrub_target().unwrap_or_else(|| d.player.position_s());
        let dur = d.player.duration_s();

        // Unit grids: x in 1430 units across the deck; the header, overview and the lower part
        // have their own heights (rekordbox's 4Deck layout is flatter).
        let (head_u, ov_u, low_u) = if four { (65.0, 50.0, 182.0) } else { (90.0, 73.0, 220.0) };
        let sum = head_u + ov_u + low_u;
        let sx = r.width() / 1430.0;
        let hy = r.height() * head_u / sum;
        let oy = r.height() * ov_u / sum;
        let ly = r.height() * low_u / sum;
        let head = Grid { o: r.min, sx, sy: hy / 90.0 };
        let ov = Rect::from_min_size(Pos2::new(r.left() + 4.0 * sx, r.top() + hy), Vec2::new(r.width() - 8.0 * sx, oy - 2.0 * sx));
        let low = Grid { o: Pos2::new(r.left(), r.top() + hy + oy), sx, sy: ly / 220.0 };
        let hs = head.s();
        let ls = low.s();
        {
            let p = ui.painter();
            p.rect_filled(r, 0.0, DECK_BG);
            p.rect_filled(Rect::from_min_max(Pos2::new(r.left(), ov.top()), Pos2::new(r.right(), ov.bottom())), 0.0, Color32::BLACK);
            // A thin black frame between decks and the mixer.
            p.rect_stroke(r, 0.0, Stroke::new(2.0 * sx.max(0.5), Color32::BLACK), egui::StrokeKind::Inside);
        }
        // Clicking anywhere on the deck makes it the one to load into.
        if ui.interact(r, ui.scope_id().with("bg"), Sense::click()).clicked() {
            self.perf.focus = n;
        }
        // Tracks dropped on the deck load into it (after drawing).
        let mut dropped = None;
        if egui::DragAndDrop::has_payload_of_type::<crate::DragTracks>(ui.ctx()) && ui.input(|i| i.pointer.hover_pos().is_some_and(|p| r.contains(p))) {
            ui.painter().rect_stroke(r.shrink(1.0), 0.0, Stroke::new(2.0, theme::ACCENT), egui::StrokeKind::Inside);
            if ui.input(|i| i.pointer.any_released()) {
                if let Some(id) = egui::DragAndDrop::take_payload::<crate::DragTracks>(ui.ctx()).and_then(|p| p.0.first().copied()) {
                    self.perf.focus = n;
                    dropped = Some(id);
                }
            }
        }

        // ---- header
        {
            let p = ui.painter();
            p.text(head.p(14.0, 8.0), egui::Align2::LEFT_TOP, n.to_string(), theme::bold(20.0 * hs), if focus { theme::ACCENT } else { Color32::WHITE });
            let art_r = head.r(42.0, 14.0, 100.0, 72.0);
            match &art {
                Some(tex) => {
                    p.image(tex.id(), art_r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                }
                None => {
                    p.rect_filled(art_r, 0.0, Color32::from_gray(0x2a));
                    p.circle_stroke(art_r.center(), art_r.width() * 0.36, Stroke::new(art_r.width() * 0.1, Color32::from_gray(0x1c)));
                    p.circle_filled(art_r.center(), art_r.width() * 0.07, Color32::from_gray(0x1c));
                }
            }
            let tx = 112.0;
            let title_clip = head.r(tx, 0.0, 1010.0, 50.0);
            let tp = p.with_clip_rect(title_clip);
            match &track {
                Some(t) => {
                    tp.text(head.p(tx, 16.0), egui::Align2::LEFT_TOP, t.display_title(), theme::bold(27.0 * hs), Color32::WHITE);
                    let line = 66.0;
                    p.with_clip_rect(head.r(tx, 50.0, 310.0, 90.0)).text(head.p(tx, line), egui::Align2::LEFT_CENTER, &t.artist, egui::FontId::proportional(19.0 * hs), ARTIST);
                    let bpm = c.bpm.get();
                    let bpm_text = if loaded && bpm > 0.0 { format!("{bpm:.2}") } else { format!("{:.2}", t.bpm) };
                    let b = p.text(head.p(318.0, line), egui::Align2::LEFT_CENTER, bpm_text, egui::FontId::proportional(19.0 * hs), Color32::WHITE);
                    p.text(Pos2::new(b.right() + 8.0 * hs, b.center().y), egui::Align2::LEFT_CENTER, &key, egui::FontId::proportional(19.0 * hs), Color32::WHITE);
                }
                None => {
                    let text = if d.player.is_loading() { "Loading…" } else { "Not Loaded." };
                    tp.text(head.p(tx, 18.0), egui::Align2::LEFT_TOP, text, theme::bold(27.0 * hs), Color32::from_gray(0x44));
                }
            }
            // Remaining and elapsed time, tenths shown.
            let left = (dur - pos).max(0.0);
            let warn = loaded && left < 30.0 && dur > 0.0;
            let dim = Color32::from_gray(if loaded { 0x80 } else { 0x44 });
            let main = if !loaded { dim } else if warn { RED } else { Color32::WHITE };
            p.text(head.p(1020.0, 62.0), egui::Align2::RIGHT_CENTER, format!("-{}", clock_t(left)), egui::FontId::proportional(24.0 * hs), main);
            p.text(head.p(1030.0, 62.0), egui::Align2::LEFT_CENTER, clock_t(pos), egui::FontId::proportional(24.0 * hs), dim);
        }
        // KEY SYNC and the key shift under it.
        let key_on = self.perf.decks[i].key_sync;
        if flat(ui, head.r(1158.0, 21.0, 1276.0, 43.0), ui.scope_id().with("keysync"), &["KEY SYNC"], key_on, Look::Fill, 14.0 * hs).clicked() {
            self.perf.decks[i].key_sync = !key_on;
            if key_on {
                e().set(&c.p.pitch_adjust, 0.0);
            }
        }
        {
            let y = 67.0;
            let col = if loaded { Color32::WHITE } else { Color32::from_gray(0x55) };
            for (x, step) in [(1168.0, -1.0), (1268.0, 1.0)] {
                let hit = head.r(x - 12.0, y - 11.0, x + 12.0, y + 11.0);
                let resp = ui.interact(hit, ui.scope_id().with(("keyshift", x as i32)), Sense::click());
                chevron(ui.painter(), hit.center(), 5.0 * hs, step > 0.0, if resp.hovered() { theme::ACCENT } else { col });
                if resp.clicked() {
                    self.perf.decks[i].key_sync = false;
                    e().set(&c.p.pitch_adjust, (c.p.pitch_adjust.get() + step).clamp(-12.0, 12.0));
                }
            }
            if loaded {
                let p = ui.painter();
                p.text(head.p(1205.0, y), egui::Align2::CENTER_CENTER, &key, theme::bold(17.0 * hs), Color32::WHITE);
                p.text(head.p(1243.0, y), egui::Align2::CENTER_CENTER, if shift == 0 { "±0".to_string() } else { format!("{shift:+}") }, theme::bold(17.0 * hs), Color32::WHITE);
            }
        }
        if flat(ui, head.r(1300.0, 14.0, 1374.0, 53.0), ui.scope_id().with("beatsync"), &["BEAT", "SYNC"], c.p.sync_enabled.get_bool(), Look::Fill, 14.0 * hs).clicked() {
            press(&c.p.sync_enabled, true);
        }
        let leader = c.p.sync_mode.get() >= 2.0;
        if flat(ui, head.r(1300.0, 58.0, 1418.0, 80.0), ui.scope_id().with("master"), &["MASTER"], leader, Look::Outline(CUE_ON), 14.0 * hs).clicked() {
            e().set(&c.p.sync_leader, if leader { 0.0 } else { 1.0 });
        }

        // ---- overview
        {
            let d = &self.perf.decks[i];
            let cues = track.as_ref().map(|t| t.cues.clone()).unwrap_or_default();
            let looping = d.player.looping();
            let wave = d.player.wave.clone().filter(|_| d.player.track_id == id);
            let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(ov));
            if let Some(t) = waveform::overview(&mut cu, ov.size(), a.as_deref(), pos, &cues, looping, color, wave.as_deref()) {
                // Seeking a playing deck by hand is a jump, as on a CDJ's touch strip.
                d.player.seek(t);
            }
        }

        // ---- lower part. Positions for the left-hand decks; right-hand decks mirror the pads,
        // the loop block and the side column.
        let mx = |x0: f32, x1: f32| if right { (1430.0 - x1, 1430.0 - x0) } else { (x0, x1) };
        // Side column: the pads view icon, then the tempo slider.
        {
            let (x0, x1) = if right { (1384.0, 1430.0) } else { (0.0, 46.0) };
            let side = low.r(x0, 0.0, x1, 220.0);
            let p = ui.painter();
            p.rect_filled(side, 0.0, SIDE_BG);
            p.rect_filled(low.r(x0, 0.0, x1, 70.0), 0.0, Color32::from_gray(0x1e));
            let ic = low.p((x0 + x1) / 2.0, 35.0);
            let s = 4.5 * ls;
            for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                p.rect_filled(Rect::from_center_size(ic + Vec2::new(dx, dy) * s * 0.65, Vec2::splat(s)), 1.0, Color32::WHITE);
            }
            // Tempo slider (CDJ style: up is slower); double-click resets.
            let sl = low.r(x0 + 12.0, 84.0, x1 - 12.0, 212.0);
            vfader(ui, sl, &c.rate, false, true);
        }
        // Pads.
        let (pads_x0, pads_x1) = if right { (506.0, 1366.0) } else { (64.0, 925.0) };
        let mode = self.perf.decks[i].pad_mode;
        let bank = usize::from(self.perf.decks[i].bank);
        let shift_key = ui.input(|i| i.modifiers.shift);
        let col_w = (pads_x1 - pads_x0 - 4.0) / 2.0;
        for k in 0..PADS {
            let (col, row) = ((k / 4) as f32, (k % 4) as f32);
            let x0 = pads_x0 + col * (col_w + 4.0);
            let y0 = 20.0 + row * 35.0;
            let b = low.r(x0, y0, x0 + col_w, y0 + 30.0);
            let pid = ui.scope_id().with(("pad", k));
            let resp = ui.interact(b, pid, Sense::click_and_drag());
            let (label, lit, fill) = match mode {
                PadMode::HotCue => {
                    let h = &c.p.hotcues[bank * PADS + k];
                    let num = (bank * PADS + k + 1) as u32;
                    if (resp.clicked() && shift_key) || resp.secondary_clicked() {
                        press(&h.clear, true);
                        press(&h.clear, false);
                    } else if !shift_key {
                        held(ui, &resp, pid, &h.activate);
                    }
                    let set = h.enabled.get() > 0.0;
                    let col = if h.kind.get() == 4.0 { LOOP } else { waveform::hot_cue_color(num) };
                    let letter = (b'A' + (bank * PADS + k) as u8) as char;
                    (letter.to_string(), set, col.gamma_multiply(if h.enabled.get() >= 2.0 { 1.0 } else { 0.8 }))
                }
                PadMode::BeatLoop => {
                    let size = PAD_LOOPS[k];
                    let lc = BEAT_SIZES.iter().position(|s| (*s - size).abs() < 1e-9).map(|j| &c.beatloops[j]);
                    let lit = lc.is_some_and(|a| a[2].get_bool());
                    if let Some(a) = lc {
                        held(ui, &resp, pid, &a[0]);
                    }
                    (beats_label(size), lit, LOOP)
                }
                PadMode::BeatJump => {
                    let size = PAD_JUMPS[k % 4];
                    let fwd = k >= 4;
                    if let Some(a) = BEAT_SIZES.iter().position(|s| (*s - size).abs() < 1e-9).map(|j| &c.beatloops[j]) {
                        held(ui, &resp, pid, &a[if fwd { 3 } else { 4 }]);
                    }
                    let label = if fwd { format!("+{}", beats_label(size)) } else { format!("-{}", beats_label(size)) };
                    (label, resp.is_pointer_button_down_on(), theme::ACCENT)
                }
                PadMode::KeyShift => {
                    let semis = if k < 4 { k as f64 + 1.0 } else { -(k as f64 - 3.0) };
                    let lit = (c.p.pitch_adjust.get() - semis).abs() < 1e-6;
                    if resp.clicked() {
                        self.perf.decks[i].key_sync = false;
                        e().set(&c.p.pitch_adjust, if lit { 0.0 } else { semis });
                    }
                    (format!("{semis:+}"), lit, theme::ACCENT)
                }
            };
            let p = ui.painter();
            let hover = resp.hovered() && !lit;
            p.rect_filled(b, 1.5, if lit { fill } else if hover { Color32::from_gray(0x1e) } else { PAD_BG });
            let text_col = if lit { Color32::BLACK } else { Color32::from_gray(0x5a) };
            p.text(Pos2::new(b.left() + 9.0 * ls, b.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(17.0 * ls), text_col);
        }
        // The page bar under the pads: hot cues A–H or I–P.
        {
            let bar = low.r(pads_x0, 158.0, pads_x1, 162.0);
            let p = ui.painter();
            p.rect_filled(bar, 0.0, Color32::from_gray(0x30));
            if mode == PadMode::HotCue {
                let half = bar.width() / 2.0;
                let thumb = Rect::from_min_size(Pos2::new(bar.left() + half * bank as f32, bar.top()), Vec2::new(half, bar.height()));
                p.rect_filled(thumb, 0.0, Color32::from_gray(0x70));
                let hit = bar.expand2(Vec2::new(0.0, 4.0 * ls));
                if ui.interact(hit, ui.scope_id().with("bank"), Sense::click()).on_hover_text("Hot cues A–H / I–P").clicked() {
                    self.perf.decks[i].bank ^= 1;
                }
            }
        }
        // Pad mode.
        {
            let (x0, x1) = if right { (pads_x1 - 116.0, pads_x1) } else { (pads_x0, pads_x0 + 116.0) };
            let dd = low.r(x0, 172.0, x1, 204.0);
            let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(dd));
            let mut job = egui::text::LayoutJob::default();
            job.append(mode.label(), 0.0, egui::TextFormat { font_id: theme::bold(14.0 * ls), color: Color32::WHITE, ..Default::default() });
            job.append("⌄", 10.0 * ls, egui::TextFormat { font_id: egui::FontId::proportional(16.0 * ls), color: Color32::WHITE, ..Default::default() });
            let btn = egui::Button::new(job).fill(BTN).corner_radius(2.0).min_size(dd.size());
            let mut pick = None;
            egui::containers::menu::MenuButton::from_button(btn).ui(&mut cu, |ui| {
                ui.set_min_width(130.0);
                theme::rb_menu_style(ui);
                for m in PadMode::ALL {
                    if theme::menu_tick(ui, m == mode, true, m.label()) {
                        pick = Some(m);
                        ui.close();
                    }
                }
            });
            if let Some(m) = pick {
                self.perf.decks[i].pad_mode = m;
            }
        }
        // Loop block: size (click: loop that many beats), halve / double, AUTO / MANUAL.
        {
            let (lx0, lx1) = mx(944.0, 1059.0);
            let manual = self.perf.decks[i].manual_loop;
            let looping = c.loop_enabled.get_bool();
            let size = c.beatloop_size.get();
            let box_r = low.r(lx0, 20.0, lx1, 72.0);
            let label = if manual { if looping { "EXIT".to_string() } else { "RELOOP".to_string() } } else { beats_label(size) };
            let resp = flat(ui, box_r, ui.scope_id().with("loopsize"), &[&label], looping, Look::Box(LOOP), if manual { 13.0 * ls } else { 19.0 * ls });
            if resp.clicked() {
                let ctrl = if manual { &c.reloop_toggle } else { &c.beatloop_toggle };
                press(ctrl, true);
                press(ctrl, false);
            }
            let half = (lx1 - lx0 - 5.0) / 2.0;
            let a = low.r(lx0, 77.0, lx0 + half, 129.0);
            let b = low.r(lx1 - half, 77.0, lx1, 129.0);
            if manual {
                hold(ui, a, &c.loop_in, "IN", false, LOOP, 13.0 * ls);
                hold(ui, b, &c.loop_out, "OUT", false, LOOP, 13.0 * ls);
            } else {
                for (rr, ctrl, fwd) in [(a, &c.loop_halve, false), (b, &c.loop_double, true)] {
                    let id = ui.scope_id().with(("hold", ctrl.id));
                    let resp = flat(ui, rr, id, &[""], false, Look::Fill, 1.0);
                    held(ui, &resp, id, ctrl);
                    chevron(ui.painter(), rr.center(), 6.0 * ls, fwd, Color32::WHITE);
                }
            }
            let au = low.r(lx0, 137.0, lx0 + half, 165.0);
            let ma = low.r(lx1 - half, 137.0, lx1, 165.0);
            if flat(ui, au, ui.scope_id().with("au"), &["AU"], !manual, Look::Outline(theme::ACCENT), 13.0 * ls).on_hover_text("Auto beat loop").clicked() {
                self.perf.decks[i].manual_loop = false;
            }
            if flat(ui, ma, ui.scope_id().with("ma"), &["MA"], manual, Look::Outline(theme::ACCENT), 13.0 * ls).on_hover_text("Manual loop: in, out, reloop").clicked() {
                self.perf.decks[i].manual_loop = true;
            }
        }
        // CUE and PLAY.
        let (cue_x, jog_x, slip_x) = if right { (50.0, 194.0, (305.0, 355.0)) } else { (1110.0, 1255.0, (1366.0, 1415.0)) };
        let playing = c.play.get_bool();
        let cue_lit = loaded && !playing && (c.cue_point.get() / 2.0 - pos * c.track_samplerate.get().max(1.0)).abs() < 64.0;
        {
            let rr = 30.0 * ls;
            let cue_c = low.p(cue_x, 96.0);
            let resp = ui.interact(Rect::from_center_size(cue_c, Vec2::splat(rr * 2.0)), ui.scope_id().with("cue"), Sense::click_and_drag());
            held(ui, &resp, ui.scope_id().with("cue"), &c.cue_default);
            let p = ui.painter();
            let ring = if !loaded { CUE_DIM } else { CUE_ON };
            if cue_lit || resp.is_pointer_button_down_on() {
                p.circle_filled(cue_c, rr, CUE_ON);
            } else {
                p.circle_filled(cue_c, rr, Color32::from_gray(0x1c));
            }
            p.circle_stroke(cue_c, rr - 1.0 * ls, Stroke::new(2.5 * ls, ring));
            let tc = if cue_lit { Color32::BLACK } else if loaded { Color32::WHITE } else { CUE_DIM };
            p.text(cue_c, egui::Align2::CENTER_CENTER, "CUE", theme::bold(13.0 * ls), tc);

            let play_c = low.p(cue_x, 175.0);
            let resp = ui.interact(Rect::from_center_size(play_c, Vec2::splat(rr * 2.0)), ui.scope_id().with("play"), Sense::click());
            if resp.clicked() {
                e().set(&c.play, if playing { 0.0 } else { 1.0 });
            }
            let p = ui.painter();
            p.circle_filled(play_c, rr, Color32::from_gray(0x1c));
            let ring = if playing { theme::PLAY } else if loaded { PLAY_DIM.gamma_multiply(1.4) } else { PLAY_DIM };
            p.circle_stroke(play_c, rr - 1.0 * ls, Stroke::new(2.5 * ls, ring));
            let tri = if playing { theme::PLAY } else { Color32::from_gray(if loaded { 0x90 } else { 0x55 }) };
            let h = 7.0 * ls;
            p.add(egui::Shape::convex_polygon(vec![play_c + Vec2::new(-h * 0.6, -h), play_c + Vec2::new(h, 0.0), play_c + Vec2::new(-h * 0.6, h)], tri, Stroke::NONE));
        }
        // Jog: platter ring with the rotation marker, BPM, tempo and range in the centre.
        self.jog(ui, low.p(jog_x, 112.0), 92.0 * ls, i, loaded, pos, dur, ls);
        // SLIP, Q and MT.
        {
            let (x0, x1) = slip_x;
            for (y0, y1, label, ctrl) in [(20.0, 47.0, "SLIP", &c.p.slip_enabled), (66.0, 96.0, "Q", &c.quantize), (175.0, 205.0, "MT", &c.keylock)] {
                let tip = match label {
                    "SLIP" => "Slip: the track runs on underneath loops, scratches and hot cues",
                    "Q" => "Quantize: cues, loops and jumps snap to the beat",
                    _ => "Master tempo: keep the key when the tempo changes",
                };
                if flat(ui, low.r(x0, y0, x1, y1), ui.scope_id().with(label), &[label], ctrl.get_bool(), Look::Fill, 13.0 * ls).on_hover_text(tip).clicked() {
                    press(ctrl, true);
                }
            }
        }
        if let Some(id) = dropped {
            self.perf_load(n, id);
        }
    }

    /// The jog: drag it to scratch; the ring turns with the track (33⅓ rpm). The centre shows
    /// the BPM, the tempo change and the tempo range (click the range for the next one).
    #[allow(clippy::too_many_arguments)]
    fn jog(&mut self, ui: &mut egui::Ui, c0: Pos2, r: f32, i: usize, loaded: bool, pos: f64, dur: f64, s: f32) {
        let d = &mut self.perf.decks[i];
        let c = d.c();
        let id = ui.scope_id().with("jog");
        let resp = ui.interact(Rect::from_center_size(c0, Vec2::splat(r * 2.0)), id, Sense::click_and_drag());
        if loaded {
            if resp.drag_started() {
                d.scrub = Some(d.player.is_playing());
                d.player.begin_scrub();
            }
            if resp.dragged() && d.scrub.is_some() {
                // Around the platter: the tangential part of the drag, one turn = 1.8 s.
                let v = resp.drag_delta();
                let at = resp.interact_pointer_pos().unwrap_or(c0) - c0;
                let tangential = if at.length() > 1.0 { (at.x * v.y - at.y * v.x) / at.length() } else { v.x };
                let turn = std::f32::consts::TAU * r * 0.8;
                let dt = f64::from(tangential / turn) * 1.8;
                let from = d.player.scrub_target().unwrap_or(pos);
                d.player.scrub_to((from + dt).clamp(0.0, dur));
            }
            if resp.drag_stopped() {
                if let Some(was) = d.scrub.take() {
                    d.player.end_scrub(was);
                }
            }
        }
        let p = ui.painter();
        p.circle_filled(c0, r, Color32::from_gray(0x16));
        p.circle_stroke(c0, r - 3.5 * s, Stroke::new(7.0 * s, if loaded { Color32::WHITE } else { Color32::from_gray(0x33) }));
        p.circle_filled(c0, r * 0.78, Color32::from_gray(0x0c));
        p.circle_stroke(c0, r * 0.78, Stroke::new(3.0 * s, Color32::from_rgb(0x1f, 0x5f, 0xd0).gamma_multiply(if loaded { 1.0 } else { 0.6 })));
        if loaded {
            let turns = pos * 100.0 / 3.0 / 60.0;
            let a = (turns.fract() as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let m = c0 + Vec2::new(a.cos(), a.sin()) * (r - 3.5 * s);
            p.rect_filled(Rect::from_center_size(m, Vec2::splat(9.0 * s)), 1.0, RED);
        }
        let bpm = c.bpm.get();
        let dim = Color32::from_gray(0x55);
        let (whole, frac) = if loaded && bpm > 0.0 {
            let b = (bpm * 100.0).round() / 100.0;
            (format!("{}", b.trunc() as i64), format!(".{:02}", ((b.fract()) * 100.0).round() as i64))
        } else {
            ("00".into(), ".00".into())
        };
        let col = if loaded { Color32::WHITE } else { dim };
        let big = theme::bold(30.0 * s);
        let small = theme::bold(19.0 * s);
        let wg = ui.fonts_mut(|f| f.layout_no_wrap(whole.clone(), big.clone(), col).size().x);
        let fg = ui.fonts_mut(|f| f.layout_no_wrap(frac.clone(), small.clone(), col).size().x);
        let x = c0.x - (wg + fg) / 2.0;
        let y = c0.y - 4.0 * s;
        let p = ui.painter();
        p.text(Pos2::new(x, y), egui::Align2::LEFT_BOTTOM, whole, big, col);
        p.text(Pos2::new(x + wg, y - 2.0 * s), egui::Align2::LEFT_BOTTOM, frac, small, col);
        let pct = (c.rate_ratio.get() - 1.0) * 100.0;
        let range = c.rate_range.get();
        let range_t = if range >= 0.99 { "WIDE".to_string() } else { format!("±{:.0}", range * 100.0) };
        let pct_t = format!("{pct:.1}% ");
        let f = egui::FontId::proportional(13.0 * s);
        let pw = ui.fonts_mut(|fo| fo.layout_no_wrap(pct_t.clone(), f.clone(), col).size().x);
        let rw = ui.fonts_mut(|fo| fo.layout_no_wrap(range_t.clone(), f.clone(), col).size().x);
        let ty = c0.y + 14.0 * s;
        let x = c0.x - (pw + rw) / 2.0;
        p.text(Pos2::new(x, ty), egui::Align2::LEFT_CENTER, pct_t, f.clone(), col);
        let rr = p.text(Pos2::new(x + pw, ty), egui::Align2::LEFT_CENTER, range_t, f, if loaded { RANGE } else { dim });
        let hit = rr.expand(4.0 * s);
        if ui.interact(hit, ui.scope_id().with("range"), Sense::click()).on_hover_text("Tempo range").clicked() {
            const RANGES: [f64; 4] = [0.06, 0.10, 0.16, 1.0];
            let k = RANGES.iter().position(|x| (x - range).abs() < 1e-3).map(|k| (k + 1) % RANGES.len()).unwrap_or(0);
            e().set(&c.rate_range, RANGES[k]);
        }
    }

    /// Under the decks: headphones mix and level left of the mixer, the crossfader under it,
    /// the master level, meters and recording on the right.
    fn bottom_bar(&mut self, ui: &mut egui::Ui, r: Rect, mixer: Rect, u: f32) {
        let m = &e().master;
        ui.painter().rect_filled(r, 0.0, DECK_BG);
        let cy = r.center().y;
        let kr = 7.5 * u;
        let lab = egui::FontId::proportional(8.5 * u);
        let x = mixer.left();
        let dim = Color32::from_gray(0x80);
        headphones(ui.painter(), Pos2::new(x - 194.0 * u, cy), 6.5 * u, dim);
        ui.painter().text(Pos2::new(x - 180.0 * u, cy), egui::Align2::CENTER_CENTER, "—", lab.clone(), dim);
        knob(ui, Pos2::new(x - 162.0 * u, cy), kr, &m.head_mix, "Headphones: cue / master mix");
        ui.painter().text(Pos2::new(x - 150.0 * u, cy), egui::Align2::LEFT_CENTER, "MIX", lab.clone(), dim);
        ui.painter().text(Pos2::new(x - 126.0 * u, cy), egui::Align2::CENTER_CENTER, "—", lab.clone(), dim);
        knob(ui, Pos2::new(x - 108.0 * u, cy), kr, &m.head_gain, "Headphones level");
        ui.painter().text(Pos2::new(x - 96.0 * u, cy), egui::Align2::LEFT_CENTER, "LEVEL", lab.clone(), dim);
        // Crossfader under the mixer.
        let xf = Rect::from_center_size(Pos2::new(mixer.center().x, cy), Vec2::new(mixer.width().min(160.0 * u) - 8.0 * u, 20.0 * u));
        hfader(ui, xf, &m.crossfader);
        // Master: level knob, L/R meters, record button and time.
        let rx = r.right();
        knob(ui, Pos2::new(rx - 188.0 * u, cy), kr, &m.gain, "Master level");
        let mw = 74.0 * u;
        let m0 = Rect::from_min_size(Pos2::new(rx - 175.0 * u, cy - 4.0 * u), Vec2::new(mw, 2.5 * u));
        hmeter(ui.painter(), m0, m.vu_meter_left.get() as f32);
        hmeter(ui.painter(), m0.translate(Vec2::new(0.0, 5.0 * u)), m.vu_meter_right.get() as f32);
        let rec_c = Pos2::new(rx - 90.0 * u, cy);
        let recording = self.perf.recorder.is_some();
        let hit = Rect::from_center_size(rec_c, Vec2::splat(16.0 * u));
        let resp = ui.interact(hit, ui.scope_id().with("rec"), Sense::click());
        let p = ui.painter();
        p.rect_filled(hit, 2.0, if resp.hovered() { Color32::from_gray(0x3a) } else { Color32::from_gray(0x2a) });
        p.circle_filled(rec_c, 4.0 * u, if recording { RED } else { Color32::from_gray(0xb0) });
        let t = match &self.perf.recorder {
            Some(r) => clock_hms(r.started.elapsed().as_secs_f64()),
            None => "00:00:00".into(),
        };
        p.text(Pos2::new(rx - 10.0 * u, cy), egui::Align2::RIGHT_CENTER, t, egui::FontId::proportional(9.5 * u), if recording { Color32::WHITE } else { Color32::from_gray(0x90) });
        if resp.on_hover_text("Record the mix to a WAV file in Music/rekordcraft/Recordings").clicked() {
            self.toggle_recording();
        }
        if recording {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    /// The deck's key after a key shift, in the library's notation.
    fn shifted_key(&self, key: &str, shift: i32) -> String {
        match rekordcraft_core::key::parse_key(key) {
            Some((pc, minor)) => {
                let pc = (pc as i32 + shift).rem_euclid(12) as usize;
                let major_pc = if minor { (pc + 3) % 12 } else { pc };
                let n = (7 * major_pc + 7) % 12 + 1;
                self.key_display(&format!("{n}{}", if minor { 'A' } else { 'B' }))
            }
            None => self.key_display(key),
        }
    }

    /// KEY SYNC: shift a deck's key (at most a tritone) to the key of the tempo leader, or of
    /// the other playing deck; minor and major keys meet at their relative key.
    fn key_sync(&mut self) {
        let key_of = |app: &App, k: usize| -> Option<(usize, bool)> {
            let d = &app.perf.decks[k];
            let t = d.track.and_then(|id| app.lib.track(id))?;
            let (pc, minor) = rekordcraft_core::key::parse_key(&t.key)?;
            let shift = d.c().p.pitch_adjust.get().round() as i32;
            Some(((pc as i32 + shift).rem_euclid(12) as usize, minor))
        };
        for k in 0..self.perf.decks.len() {
            if !self.perf.decks[k].key_sync || !self.perf.decks[k].player.is_ready() {
                continue;
            }
            let others = (0..self.perf.decks.len()).filter(|&j| j != k && self.perf.decks[j].player.is_ready());
            let target = others
                .map(|j| (self.perf.decks[j].c().p.sync_mode.get() >= 2.0, self.perf.decks[j].player.is_playing(), j))
                .filter(|x| x.0 || x.1)
                .max()
                .map(|x| x.2);
            let (Some(j), Some(own)) = (target, self.perf.decks[k].track.and_then(|id| self.lib.track(id)).and_then(|t| rekordcraft_core::key::parse_key(&t.key))) else {
                continue;
            };
            let Some((tpc, tminor)) = key_of(self, j) else { continue };
            let want = match (own.1, tminor) {
                (a, b) if a == b => tpc,
                (true, false) => (tpc + 9) % 12,
                _ => (tpc + 3) % 12,
            };
            let mut shift = (want as i32 - own.0 as i32).rem_euclid(12);
            if shift > 6 {
                shift -= 12;
            }
            let c = self.perf.decks[k].c();
            if (c.p.pitch_adjust.get() - f64::from(shift)).abs() > 1e-6 {
                e().set(&c.p.pitch_adjust, f64::from(shift));
            }
        }
    }

    /// The top bar's mode switch.
    pub fn mode_menu(&mut self, ui: &mut egui::Ui) {
        let label = if self.performance() { "PERFORMANCE" } else { "EXPORT" };
        let mut job = egui::text::LayoutJob::default();
        job.append(label, 0.0, egui::TextFormat { font_id: theme::bold(10.5), color: theme::TEXT, ..Default::default() });
        job.append("▾", 28.0, egui::TextFormat { font_id: egui::FontId::proportional(13.0), color: theme::TEXT, ..Default::default() });
        let mode = egui::Button::new(job).frame(false);
        let mut pick = None;
        egui::containers::menu::MenuButton::from_button(mode).ui(ui, |ui| {
            ui.set_min_width(140.0);
            theme::rb_menu_style(ui);
            for (m, label, on) in [(Some(Mode::Export), "EXPORT", true), (Some(Mode::Performance), "PERFORMANCE", true), (None, "LIGHTING", false), (None, "EDIT", false)] {
                if theme::menu_tick(ui, m == Some(self.prefs.mode), on, label) {
                    pick = m;
                    ui.close();
                }
            }
        });
        if let Some(m) = pick {
            self.set_mode(m);
        }
    }

    /// The top bar's layout switch in Performance mode, as rekordbox's: 2 or 4 decks.
    pub fn perf_layout_menu(&mut self, ui: &mut egui::Ui) {
        let four = self.perf_four();
        let (resp, painter) = ui.allocate_painter(Vec2::new(34.0, 18.0), Sense::hover());
        let r = resp.rect;
        // Lines for decks, then a chevron.
        let lines = if four { 4 } else { 2 };
        let icon = Rect::from_min_size(r.min + Vec2::new(0.0, 4.0), Vec2::new(16.0, 10.0));
        for k in 0..lines {
            let y = icon.top() + icon.height() * (k as f32 + 0.5) / lines as f32;
            painter.line_segment([Pos2::new(icon.left(), y), Pos2::new(icon.right(), y)], Stroke::new(1.5, theme::TEXT));
        }
        chevron_down(&painter, Pos2::new(r.right() - 8.0, r.center().y), 3.5, theme::TEXT);
        let mut pick = None;
        let b = egui::Button::new("").frame(false).min_size(r.size());
        let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(r));
        egui::containers::menu::MenuButton::from_button(b).ui(&mut cu, |ui| {
            ui.set_min_width(150.0);
            theme::rb_menu_style(ui);
            for (f, label) in [(false, "2Deck Horizontal"), (true, "4Deck Horizontal")] {
                if theme::menu_tick(ui, f == four, true, label) {
                    pick = Some(f);
                    ui.close();
                }
            }
        });
        if let Some(four) = pick {
            if !four {
                // Decks 3 and 4 leave the screen: they stop.
                for d in &self.perf.decks[2..] {
                    d.player.set_playing(false);
                }
                self.perf.focus = self.perf.focus.min(2);
            }
            self.prefs.perf_four = four;
            self.save_prefs();
        }
    }
}

impl App {
    /// rekordbox's panel icons after the layout menu: FX, sequencer, sampler, mixer and
    /// recording. Recording works; the others wait for their stages.
    pub fn perf_panel_icons(&mut self, ui: &mut egui::Ui) {
        let recording = self.perf.recorder.is_some();
        for (k, tip, on) in [
            (0, "Hiding the effects is not ready yet", true),
            (1, "The sequencer is not ready yet", false),
            (2, "The sampler is not ready yet", false),
            (3, "Hiding the mixer is not ready yet", true),
            (4, "Record the mix to a WAV file in Music/rekordcraft/Recordings", true),
        ] {
            let (resp, p) = ui.allocate_painter(Vec2::new(15.0, 15.0), Sense::click());
            let r = resp.rect;
            let fill = if k == 4 && recording { RED } else if on { theme::ACCENT } else { Color32::TRANSPARENT };
            p.rect_filled(r, 2.0, fill);
            let w = Color32::WHITE;
            let c = r.center();
            match k {
                0 => {
                    p.text(c, egui::Align2::CENTER_CENTER, "FX", theme::bold(7.5), w);
                }
                1 => {
                    for (j, h) in [5.0, 9.0, 7.0, 11.0].iter().enumerate() {
                        let x = r.left() + 3.0 + j as f32 * 3.0;
                        p.line_segment([Pos2::new(x, r.bottom() - 2.0), Pos2::new(x, r.bottom() - 2.0 - h)], Stroke::new(1.5, w));
                    }
                }
                2 => {
                    for j in 0..3 {
                        for i in 0..3 {
                            p.rect_filled(Rect::from_min_size(r.min + Vec2::new(2.5 + i as f32 * 3.6, 2.5 + j as f32 * 3.6), Vec2::splat(2.6)), 0.3, w);
                        }
                    }
                }
                3 => {
                    for (j, y) in [5.0, 9.0, 6.5].iter().enumerate() {
                        let x = r.left() + 4.0 + j as f32 * 3.5;
                        p.line_segment([Pos2::new(x, r.top() + 2.5), Pos2::new(x, r.bottom() - 2.5)], Stroke::new(1.0, w));
                        p.rect_filled(Rect::from_center_size(Pos2::new(x, r.top() + y), Vec2::new(3.0, 1.8)), 0.3, w);
                    }
                }
                _ => {
                    p.circle_stroke(c, 5.0, Stroke::new(1.2, w));
                    p.circle_filled(c, 2.8, w);
                }
            }
            let resp = resp.on_hover_text(tip);
            if k == 4 && resp.clicked() {
                self.toggle_recording();
            }
            ui.add_space(9.0);
        }
    }
}

/// Maps positions measured in fixed units on rekordbox's screen onto a rect.
#[derive(Clone, Copy)]
struct Grid {
    o: Pos2,
    sx: f32,
    sy: f32,
}

impl Grid {
    fn p(&self, x: f32, y: f32) -> Pos2 {
        Pos2::new(self.o.x + x * self.sx, self.o.y + y * self.sy)
    }

    fn r(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(self.p(x0, y0), self.p(x1, y1))
    }

    /// Scale for sizes that must stay round (text, circles).
    fn s(&self) -> f32 {
        self.sx.min(self.sy)
    }
}

/// What the eight pads do, as rekordbox's pad modes.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum PadMode {
    #[default]
    HotCue,
    BeatLoop,
    BeatJump,
    KeyShift,
}

impl PadMode {
    const ALL: [PadMode; 4] = [PadMode::HotCue, PadMode::BeatLoop, PadMode::BeatJump, PadMode::KeyShift];

    fn label(self) -> &'static str {
        match self {
            PadMode::HotCue => "HOT CUE",
            PadMode::BeatLoop => "BEAT LOOP",
            PadMode::BeatJump => "BEAT JUMP",
            PadMode::KeyShift => "KEY SHIFT",
        }
    }
}

/// Loop sizes (beats) of pads A–H in BEAT LOOP mode.
const PAD_LOOPS: [f64; 8] = [0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0];
/// Jump sizes of each pad row in BEAT JUMP mode: the left pads jump back, the right forward.
const PAD_JUMPS: [f64; 4] = [1.0, 4.0, 16.0, 32.0];

/// An FX unit as drawn: x offset, name, assigned channel, three effects with their beat value.
/// rekordbox's FX1 and FX2 units, on the engine's effect units 1 and 2: channel assign, three
/// effects each with its level knob (the slot's meta) and beat value, then the release FX and
/// AUTO / TAP. A click on an effect's name turns it on; its arrow picks the effect.
fn fx_rows(ui: &mut egui::Ui, r: Rect, u: f32) {
    let p = ui.painter().clone();
    p.rect_filled(r, 0.0, DECK_BG);
    p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
    let g = Grid { o: r.min, sx: u, sy: u };
    let y1 = 10.0;
    let y2 = 29.0;
    let small = theme::bold(7.0 * u);
    let fx = &e().fx;
    for (n, ox, name) in [(0usize, 0.0, "FX1"), (1, 692.0, "FX2")] {
        let unit = &fx.units[n];
        if ox > 0.0 {
            p.line_segment([g.p(ox - 2.0, 0.0), g.p(ox - 2.0, 40.0)], Stroke::new(1.0, Color32::BLACK));
        }
        p.text(g.p(ox + 8.0, y1), egui::Align2::LEFT_CENTER, name, theme::bold(8.5 * u), Color32::from_gray(0x80));
        // Channel assign: 1 2 S over 3 4 M, one at a time as on rekordbox.
        for (k, (label, route)) in [("1", Some(0)), ("2", Some(1)), ("S", None), ("3", Some(2)), ("4", Some(3)), ("M", Some(4))].into_iter().enumerate() {
            let x = ox + 72.0 + 14.0 * (k % 3) as f32;
            let y = if k < 3 { y1 } else { y2 };
            let b = g.r(x, y - 6.5, x + 12.0, y + 6.5);
            let resp = ui.interact(b, ui.scope_id().with(("fx-assign", n, k)), Sense::click());
            let lit = route.is_some_and(|i: usize| unit.routes[i].get_bool());
            match route {
                None => {
                    resp.on_hover_text("The sampler is not ready yet");
                }
                Some(i) => {
                    if resp.clicked() {
                        for (j, c) in unit.routes.iter().enumerate().take(5) {
                            e().set(c, (j == i && !lit) as u8 as f64);
                        }
                    }
                    let tip = if i == 4 { "The master output".to_string() } else { format!("Deck {}", i + 1) };
                    resp.on_hover_text(tip);
                }
            }
            let fill = if lit { theme::ACCENT } else { DECK_BG };
            p.rect_filled(b, 1.0, fill);
            let col = if route.is_none() { Color32::from_gray(0x60) } else { Color32::WHITE };
            p.text(b.center(), egui::Align2::CENTER_CENTER, label, small.clone(), col);
        }
        // Multi / single FX mode.
        let m = g.r(ox + 144.0, y1 - 7.0, ox + 166.0, y1 + 7.0);
        p.rect_filled(m, 2.0, theme::ACCENT);
        p.text(m.center(), egui::Align2::CENTER_CENTER, "•••", small.clone(), Color32::WHITE);
        ui.interact(m, ui.scope_id().with(("fx-multi", n)), Sense::hover()).on_hover_text("Multi mode: three effects");
        let one = g.r(ox + 144.0, y2 - 7.0, ox + 166.0, y2 + 7.0);
        p.rect_stroke(one, 2.0, Stroke::new(1.0, Color32::from_gray(0x8c)), egui::StrokeKind::Inside);
        p.text(one.center(), egui::Align2::CENTER_CENTER, "•", small.clone(), Color32::WHITE);
        ui.interact(one, ui.scope_id().with(("fx-single", n)), Sense::hover()).on_hover_text("Single mode is not ready yet");
        // Three effects: name (on / off) with its menu; level knob, ‹ beat ›.
        for (k, sc) in unit.slots.iter().enumerate() {
            let x = ox + 176.0 + 103.0 * k as f32;
            let loaded = rekordcraft_engine::fx::effect(sc.loaded_effect.get());
            let on = sc.enabled.get_bool();
            let name_r = g.r(x, y1 - 7.0, x + 92.0, y1 + 7.0);
            let toggle_r = Rect::from_min_max(name_r.min, Pos2::new(name_r.right() - 14.0 * u, name_r.bottom()));
            let resp = ui.interact(toggle_r, ui.scope_id().with(("fx-on", n, k)), Sense::click());
            if resp.clicked() && loaded.is_some() {
                e().set(&sc.enabled, (!on) as u8 as f64);
            }
            let fill = if on && loaded.is_some() { theme::ACCENT } else if resp.hovered() { BTN_HOVER } else { BTN };
            p.rect_filled(name_r, 1.5, fill);
            let label = loaded.map(|m| m.name.to_uppercase()).unwrap_or_else(|| "—".into());
            p.text(name_r.center() - Vec2::new(6.0 * u, 0.0), egui::Align2::CENTER_CENTER, label, small.clone(), Color32::WHITE);
            if let Some(m) = loaded {
                resp.on_hover_text(m.description);
            }
            // The effect menu, on the arrow.
            let arrow_r = Rect::from_min_max(Pos2::new(toggle_r.right(), name_r.top()), name_r.max);
            let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(arrow_r));
            let btn = egui::Button::new("").fill(Color32::TRANSPARENT).stroke(Stroke::NONE).min_size(arrow_r.size());
            let mut pick = None;
            egui::containers::menu::MenuButton::from_button(btn).ui(&mut cu, |ui| {
                ui.set_min_width(170.0);
                theme::rb_menu_style(ui);
                if theme::menu_tick(ui, loaded.is_none(), true, "None") {
                    pick = Some(0);
                    ui.close();
                }
                for (i, m) in rekordcraft_engine::fx::EFFECTS.iter().enumerate() {
                    if theme::menu_tick(ui, loaded.is_some_and(|l| l.id == m.id), true, m.name) {
                        pick = Some(i + 1);
                        ui.close();
                    }
                }
            });
            if let Some(i) = pick {
                fx.load(&e().controls, n, k, i);
            }
            chevron_down(&p, Pos2::new(name_r.right() - 7.0 * u, name_r.center().y), 2.5 * u, Color32::WHITE);
            ui.push_id(("fx-knob", n, k), |ui| knob(ui, g.p(x + 10.0, y2), 5.0 * u, &sc.meta, "LEVEL/DEPTH"));
            // The beat value, for effects that keep time.
            let beat = loaded.and_then(|m| m.beat_param());
            let steps = rekordcraft_engine::fx::BEATS.len();
            let idx = beat.map(|b| (sc.params[b].get() * (steps - 1) as f64).round().clamp(0.0, (steps - 1) as f64) as usize);
            let col = if beat.is_some() { Color32::WHITE } else { Color32::from_gray(0x60) };
            for (dx, right, by) in [(34.0, false, -1i64), (82.0, true, 1)] {
                let c = g.p(x + dx, y2);
                let ar = Rect::from_center_size(c, Vec2::splat(12.0 * u));
                let resp = ui.interact(ar, ui.scope_id().with(("fx-beat", n, k, right)), Sense::click());
                if let (true, Some(b), Some(i)) = (resp.clicked(), beat, idx) {
                    let to = (i as i64 + by).clamp(0, steps as i64 - 1) as f64;
                    e().set(&sc.params[b], to / (steps - 1) as f64);
                }
                chevron(&p, c, 3.0 * u, right, if resp.hovered() && beat.is_some() { theme::ACCENT } else { col });
            }
            let text = idx.map(|i| rekordcraft_engine::fx::BEAT_LABELS[i]).unwrap_or("-");
            p.text(g.p(x + 61.0, y2), egui::Align2::CENTER_CENTER, text, small.clone(), col);
        }
        // Release FX, AUTO and TAP.
        let bx = ox + 492.0;
        let bfx = g.r(bx, y1 - 7.0, bx + 76.0, y1 + 7.0);
        p.rect_stroke(bfx, 1.5, Stroke::new(1.0, Color32::from_gray(0x8c)), egui::StrokeKind::Inside);
        p.text(bfx.center(), egui::Align2::CENTER_CENTER, "VINYL BRAKE", small.clone(), Color32::WHITE);
        chevron_down(&p, Pos2::new(bfx.right() + 8.0 * u, bfx.center().y), 2.5 * u, Color32::WHITE);
        chevron(&p, g.p(bx + 14.0, y2), 3.0 * u, false, Color32::WHITE);
        p.text(g.p(bx + 38.0, y2), egui::Align2::CENTER_CENTER, "3/4", small.clone(), Color32::WHITE);
        chevron(&p, g.p(bx + 62.0, y2), 3.0 * u, true, Color32::WHITE);
        ui.interact(g.r(bx, y1 - 7.0, bx + 90.0, y2 + 7.0), ui.scope_id().with(("fx-release", n)), Sense::hover())
            .on_hover_text("Release FX are not ready yet");
        let auto = g.r(ox + 588.0, y1 - 7.0, ox + 685.0, y1 + 7.0);
        p.rect_filled(auto, 1.5, theme::ACCENT);
        p.text(auto.center(), egui::Align2::CENTER_CENTER, "AUTO", small.clone(), Color32::WHITE);
        ui.interact(auto, ui.scope_id().with(("fx-auto", n)), Sense::hover()).on_hover_text("Beat values follow the tempo of the assigned deck");
        let tap = g.r(ox + 588.0, y2 - 7.0, ox + 685.0, y2 + 7.0);
        p.rect_stroke(tap, 1.5, Stroke::new(1.0, Color32::from_gray(0x8c)), egui::StrokeKind::Inside);
        p.text(tap.center(), egui::Align2::CENTER_CENTER, "TAP", small.clone(), Color32::WHITE);
        ui.interact(tap, ui.scope_id().with(("fx-tap", n)), Sense::hover()).on_hover_text("Tap tempo is not ready yet");
    }
}

/// The CFX row: the filter, and one filter knob per channel in the mixer's order.
fn cfx_bar(ui: &mut egui::Ui, r: Rect, u: f32, four: bool) {
    let p = ui.painter();
    p.rect_filled(r, 0.0, DECK_BG);
    p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
    let cy = r.center().y;
    p.text(Pos2::new(r.left() + 8.0 * u, cy), egui::Align2::LEFT_CENTER, "CFX", theme::bold(8.5 * u), Color32::from_gray(0x80));
    let decks: &[u8] = if four { &[3, 1, 2, 4] } else { &[1, 2] };
    // The filter on or off for every channel at once.
    let on = decks.iter().all(|&n| e().deck(rekordcraft_engine::Channel::Deck(n)).filter_enabled.get_bool());
    let b = Rect::from_min_max(Pos2::new(r.left() + 60.0 * u, r.top() + 3.0 * u), Pos2::new(r.left() + 122.0 * u, r.bottom() - 3.0 * u));
    if flat(ui, b, ui.scope_id().with("filter"), &["FILTER"], on, Look::Outline(theme::ACCENT), 7.0 * u).on_hover_text("Filter on the channels").clicked() {
        for &n in decks {
            e().set(&e().deck(rekordcraft_engine::Channel::Deck(n)).filter_enabled, if on { 0.0 } else { 1.0 });
        }
    }
    // rekordbox's positions for channels 3, 1, 2, 4.
    for &n in decks {
        let x = r.left() + [0.0, 765.0, 851.0, 678.0, 938.0][usize::from(n)] * u;
        let c = e().deck(rekordcraft_engine::Channel::Deck(n));
        ui.painter().text(Pos2::new(x, cy), egui::Align2::RIGHT_CENTER, n.to_string(), theme::bold(8.0 * u), Color32::WHITE);
        knob(ui, Pos2::new(x + 14.0 * u, cy), 5.5 * u, &c.filter, "Filter (left: low pass, right: high pass)");
    }
}

/// The mixer: per channel TRIM, HIGH, MID, LOW, headphone cue, level meter and fader, in the
/// order of a four-channel mixer (3 1 2 4).
fn perf_mixer(ui: &mut egui::Ui, r: Rect, four: bool) {
    ui.painter().rect_filled(r, 0.0, DECK_BG);
    ui.painter().rect_stroke(r, 0.0, Stroke::new(2.0, Color32::BLACK), egui::StrokeKind::Inside);
    let strips: &[u8] = if four { &[3, 1, 2, 4] } else { &[1, 2] };
    // Unit grids measured on rekordbox: 180 × 383 for two channels, 280 × 594 for four.
    let (uw, uh) = if four { (280.0, 594.0) } else { (180.0, 383.0) };
    let g = Grid { o: r.min, sx: r.width() / uw, sy: r.height() / uh };
    let s = g.s();
    let pitch = uw / strips.len() as f32;
    let (knobs, cue_y, fader) = if four {
        ([60.0, 120.0, 177.0, 235.0], 296.0, (335.0, 575.0))
    } else {
        ([22.0, 76.0, 132.0, 186.0], 240.0, (272.0, 372.0))
    };
    let label_dy = if four { 21.0 } else { 30.0 };
    for (k, &n) in strips.iter().enumerate() {
        let c = e().deck(rekordcraft_engine::Channel::Deck(n));
        let cx = pitch * (k as f32 + 0.5);
        if four {
            ui.painter().text(g.p(cx, 20.0), egui::Align2::CENTER_CENTER, n.to_string(), theme::bold(13.0 * s), Color32::WHITE);
        }
        let controls: [(&Arc<Control>, &str); 4] = [(&c.pregain, "TRIM"), (&c.eq[2], "HIGH"), (&c.eq[1], "MID"), (&c.eq[0], "LOW")];
        for (j, (ctrl, label)) in controls.iter().enumerate() {
            let kc = g.p(cx, knobs[j]);
            knob(ui, kc, 11.0 * s, ctrl, label);
            let col = if j == 0 { Color32::WHITE } else { Color32::from_gray(0x80) };
            ui.painter().text(g.p(cx, knobs[j] + label_dy), egui::Align2::CENTER_CENTER, *label, theme::bold(10.5 * s), col);
        }
        // Level meter along the channel's inner edge.
        let mxp = if four { cx - 28.0 } else if k == 0 { cx + 27.0 } else { cx - 27.0 };
        let vu = g.r(mxp - 1.5, knobs[0] - 9.0, mxp + 1.5, knobs[3] + label_dy + 7.0);
        meter(ui.painter(), vu, c.vu_meter.get() as f32);
        // Headphone cue.
        let cue = Rect::from_center_size(g.p(cx, cue_y), Vec2::new(34.0 * s, 22.0 * s));
        let on = c.pfl.get_bool();
        let resp = flat(ui, cue, ui.scope_id().with(("pfl", n)), &[""], on, Look::Fill, 1.0);
        headphones(ui.painter(), cue.center(), 6.5 * s, if on { Color32::WHITE } else { Color32::from_gray(0xa0) });
        if resp.on_hover_text("Headphone cue").clicked() {
            press(&c.pfl, true);
        }
        vfader(ui, g.r(cx - 16.0, fader.0, cx + 16.0, fader.1), &c.volume, true, false);
    }
}

/// Seconds as mm:ss.t, as rekordbox shows deck times.
fn clock_t(s: f64) -> String {
    let t = (s.max(0.0) * 10.0).floor() as u64;
    format!("{:02}:{:02}.{}", t / 600, (t / 10) % 60, t % 10)
}

/// Seconds as hh:mm:ss.
fn clock_hms(s: f64) -> String {
    let s = s.max(0.0) as u64;
    format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

/// 0.25 → "1/4", 4 → "4".
fn beats_label(b: f64) -> String {
    if b >= 1.0 {
        format!("{}", b.round() as i64)
    } else {
        format!("1/{}", (1.0 / b).round() as i64)
    }
}

/// How a flat button looks when lit.
#[derive(Clone, Copy, PartialEq)]
enum Look {
    /// Grey; blue when lit (SYNC, Q, SLIP).
    Fill,
    /// Outlined; filled with the colour when lit (MASTER, AU/MA, FILTER).
    Outline(Color32),
    /// A dark box whose text takes the colour when lit (the loop size).
    Box(Color32),
}

/// A flat button with one or more centred lines of bold text.
fn flat(ui: &mut egui::Ui, r: Rect, id: egui::Id, lines: &[&str], lit: bool, look: Look, size: f32) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let down = resp.is_pointer_button_down_on();
    let hover = resp.hovered();
    let p = ui.painter();
    let (fill, stroke, text) = match look {
        Look::Fill if lit => (theme::ACCENT, None, Color32::WHITE),
        Look::Fill => (if down { Color32::from_gray(0x48) } else if hover { BTN_HOVER } else { BTN }, None, Color32::WHITE),
        Look::Outline(c) if lit => (c, None, if c == CUE_ON { Color32::BLACK } else { Color32::WHITE }),
        Look::Outline(_) => (if hover { BTN_HOVER } else { DECK_BG }, Some(Color32::from_gray(0x8c)), Color32::WHITE),
        Look::Box(c) => (if hover { BTN_HOVER } else { BTN }, None, if lit { c } else { Color32::WHITE }),
    };
    p.rect_filled(r, 2.0, fill);
    if let Some(s) = stroke {
        p.rect_stroke(r.shrink(0.5), 2.0, Stroke::new(1.0, s), egui::StrokeKind::Inside);
    }
    let font = theme::bold(size);
    let gap = size * 1.05;
    let top = r.center().y - gap * (lines.len() as f32 - 1.0) / 2.0;
    for (k, line) in lines.iter().enumerate() {
        p.text(Pos2::new(r.center().x, top + gap * k as f32), egui::Align2::CENTER_CENTER, *line, font.clone(), text);
    }
    resp
}

/// Press and release a control with the pointer (cue, hot cue, loop in…).
fn held(ui: &egui::Ui, resp: &egui::Response, id: egui::Id, c: &Control) {
    let down = resp.is_pointer_button_down_on();
    let was = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    if down != was {
        ui.data_mut(|d| d.insert_temp(id, down));
        press(c, down);
    }
}

fn hold(ui: &mut egui::Ui, r: Rect, c: &Control, label: &str, lit: bool, color: Color32, size: f32) {
    let id = ui.scope_id().with(("hold", c.id));
    let resp = flat(ui, r, id, &[label], lit, Look::Box(color), size);
    held(ui, &resp, id, c);
}

/// ‹ or ›.
fn chevron(p: &egui::Painter, c: Pos2, h: f32, right: bool, col: Color32) {
    let d = if right { 1.0 } else { -1.0 };
    p.add(egui::Shape::line(vec![c + Vec2::new(-d * h * 0.5, -h), c + Vec2::new(d * h * 0.5, 0.0), c + Vec2::new(-d * h * 0.5, h)], Stroke::new(1.6, col)));
}

fn chevron_down(p: &egui::Painter, c: Pos2, h: f32, col: Color32) {
    p.add(egui::Shape::line(vec![c + Vec2::new(-h, -h * 0.5), c + Vec2::new(0.0, h * 0.5), c + Vec2::new(h, -h * 0.5)], Stroke::new(1.4, col)));
}

/// A pair of headphones.
fn headphones(p: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let n = 16;
    let pts: Vec<Pos2> = (0..=n)
        .map(|k| {
            let a = std::f32::consts::PI * (1.0 + k as f32 / n as f32);
            c + Vec2::new(a.cos() * r, a.sin() * r + r * 0.25)
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(1.4, col)));
    for dx in [-r, r * 0.62] {
        p.rect_filled(Rect::from_min_size(c + Vec2::new(dx, r * 0.15), Vec2::new(r * 0.38, r * 0.8)), 1.0, col);
    }
}

/// A knob on a control's 0..1 parameter, drawn as rekordbox's: a thin ring with a white
/// pointer. Drag up or down (Shift: finer), scroll; double-click resets.
fn knob(ui: &mut egui::Ui, center: Pos2, r: f32, c: &Control, tip: &str) {
    let rect = Rect::from_center_size(center, Vec2::splat(r * 2.0 + 4.0));
    let resp = ui.interact(rect, ui.scope_id().with(("knob", c.id)), Sense::click_and_drag());
    let mut p = c.get_param();
    let fine = ui.input(|i| i.modifiers.shift);
    if resp.dragged() {
        p -= f64::from(resp.drag_delta().y) / if fine { 800.0 } else { 160.0 };
    }
    if resp.hovered() {
        p += f64::from(ui.input(|i| i.smooth_scroll_delta.y)) / 600.0;
    }
    if resp.double_clicked() {
        e().controls.reset(c);
        p = c.get_param();
    }
    let p = p.clamp(0.0, 1.0);
    if (p - c.get_param()).abs() > 1e-9 {
        e().controls.set_param(c, p);
    }
    let painter = ui.painter();
    let changed = (c.get() - c.default).abs() > 1e-6;
    let ring = Color32::from_gray(if resp.hovered() { 0x5a } else { 0x40 });
    painter.circle_filled(center, r, Color32::from_gray(0x1a));
    painter.circle_stroke(center, r - 1.0, Stroke::new((r * 0.16).max(1.2), ring));
    // Pointer: from 7 o'clock (0) round to 5 o'clock (1).
    let a = std::f32::consts::PI * (0.75 + 1.5 * p as f32);
    let dir = Vec2::new(a.cos(), a.sin());
    let col = if changed || tip == "TRIM" { Color32::WHITE } else { Color32::from_gray(0x6a) };
    painter.line_segment([center + dir * (r * 0.35), center + dir * (r - 1.0)], Stroke::new((r * 0.2).max(1.4), col));
    if resp.hovered() || resp.dragged() {
        resp.on_hover_text(format!("{tip}: {:.2}", c.get()));
    }
}

/// A vertical fader: up raises the parameter unless `up_raises` is false (the tempo slider, up
/// is slower). `center_mark` draws the zero line.
fn vfader(ui: &mut egui::Ui, r: Rect, c: &Control, up_raises: bool, center_mark: bool) {
    let resp = ui.interact(r, ui.scope_id().with(("vfader", c.id)), Sense::click_and_drag());
    let cap_h = (r.width() * 0.32).clamp(5.0, 10.0);
    let span = (r.height() - cap_h).max(1.0);
    let mut p = c.get_param();
    let sign = if up_raises { -1.0 } else { 1.0 };
    let fine = ui.input(|i| i.modifiers.shift);
    if resp.dragged() {
        p += sign * f64::from(resp.drag_delta().y) / f64::from(span) * if fine { 0.2 } else { 1.0 };
    }
    if resp.hovered() {
        p -= sign * f64::from(ui.input(|i| i.smooth_scroll_delta.y)) / 1200.0;
    }
    if resp.double_clicked() {
        e().controls.reset(c);
        p = c.get_param();
    }
    let p = p.clamp(0.0, 1.0);
    if (p - c.get_param()).abs() > 1e-9 {
        e().controls.set_param(c, p);
    }
    let painter = ui.painter();
    let x = r.center().x;
    let top = r.top() + cap_h / 2.0;
    let line = Color32::from_gray(0x5a);
    painter.line_segment([Pos2::new(x, top), Pos2::new(x, top + span)], Stroke::new(2.0, Color32::from_gray(0x3c)));
    let tick = r.width() * 0.5;
    for y in [top, top + span] {
        painter.line_segment([Pos2::new(x - tick, y), Pos2::new(x + tick, y)], Stroke::new(1.0, line));
    }
    if center_mark || up_raises {
        let y = top + span / 2.0;
        painter.line_segment([Pos2::new(x - tick, y), Pos2::new(x + tick, y)], Stroke::new(1.0, line));
    }
    let frac = if up_raises { 1.0 - p as f32 } else { p as f32 };
    let y = top + span * frac;
    let cap = Rect::from_center_size(Pos2::new(x, y), Vec2::new(r.width() * 1.1, 3.0));
    painter.rect_filled(cap, 0.5, Color32::from_gray(if resp.dragged() { 0xff } else if resp.hovered() { 0xe0 } else { 0xc8 }));
}

/// A horizontal fader (the crossfader): left to right.
fn hfader(ui: &mut egui::Ui, r: Rect, c: &Control) {
    let resp = ui.interact(r, ui.scope_id().with(("hfader", c.id)), Sense::click_and_drag());
    let cap_w = (r.height() * 0.45).clamp(5.0, 10.0);
    let span = (r.width() - cap_w).max(1.0);
    let mut p = c.get_param();
    if resp.dragged() {
        p += f64::from(resp.drag_delta().x) / f64::from(span);
    }
    if resp.double_clicked() {
        e().controls.reset(c);
        p = c.get_param();
    }
    let p = p.clamp(0.0, 1.0);
    if (p - c.get_param()).abs() > 1e-9 {
        e().controls.set_param(c, p);
    }
    let painter = ui.painter();
    let y = r.center().y;
    let left = r.left() + cap_w / 2.0;
    let line = Color32::from_gray(0x5a);
    painter.line_segment([Pos2::new(left, y), Pos2::new(left + span, y)], Stroke::new(2.0, Color32::from_gray(0x3c)));
    for x in [left, left + span / 2.0, left + span] {
        painter.line_segment([Pos2::new(x, r.top()), Pos2::new(x, r.bottom())], Stroke::new(1.0, line));
    }
    let x = left + span * p as f32;
    let cap = Rect::from_center_size(Pos2::new(x, y), Vec2::new(3.0, r.height() * 1.1));
    painter.rect_filled(cap, 0.5, Color32::from_gray(if resp.dragged() { 0xff } else if resp.hovered() { 0xe0 } else { 0xc8 }));
}

/// A level meter, bottom up: green, then orange, red at the top.
fn meter(p: &egui::Painter, r: Rect, v: f32) {
    p.rect_filled(r, 0.0, Color32::from_gray(0x10));
    let n = 20;
    let seg = r.height() / n as f32;
    let lit = (v.clamp(0.0, 1.0) * n as f32).round() as usize;
    for k in 0..lit {
        let y = r.bottom() - seg * (k + 1) as f32;
        p.rect_filled(Rect::from_min_size(Pos2::new(r.left(), y + 0.5), Vec2::new(r.width(), (seg - 1.0).max(0.5))), 0.0, meter_color(k, n));
    }
}

/// A horizontal level meter, left to right.
fn hmeter(p: &egui::Painter, r: Rect, v: f32) {
    p.rect_filled(r, 0.0, Color32::from_gray(0x3a));
    let n = 24;
    let seg = r.width() / n as f32;
    let lit = (v.clamp(0.0, 1.0) * n as f32).round() as usize;
    for k in 0..lit {
        let x = r.left() + seg * k as f32;
        p.rect_filled(Rect::from_min_size(Pos2::new(x, r.top()), Vec2::new((seg - 0.5).max(0.5), r.height())), 0.0, meter_color(k, n));
    }
}

fn meter_color(k: usize, n: usize) -> Color32 {
    if k >= n - 2 {
        RED
    } else if k >= n - 5 {
        LOOP
    } else {
        theme::PLAY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixxx_keyboard_mapping_parses() {
        let keys = parse_keys(DEFAULT_KEYS);
        let find = |g: &str, i: &str| keys.iter().find(|b| b.group == g && b.item == i).cloned();
        let play = find("[Channel1]", "play").unwrap();
        assert_eq!((play.key, play.shift), (egui::Key::D, false));
        let cue2 = find("[Channel2]", "cue_default").unwrap();
        assert_eq!(cue2.key, egui::Key::Semicolon);
        // Shift+! is Shift and the 1 key.
        let tap = find("[Channel1]", "bpm_tap").unwrap();
        assert_eq!((tap.key, tap.shift), (egui::Key::Num1, true));
        let clear = find("[Channel2]", "hotcue_2_clear").unwrap();
        assert_eq!((clear.key, clear.shift), (egui::Key::Comma, true));
        let load = find("[Channel1]", "LoadSelectedTrack").unwrap();
        assert_eq!((load.key, load.shift), (egui::Key::ArrowLeft, true));
        let rec = find("[Recording]", "toggle_recording").unwrap();
        assert!(rec.ctrl);
        assert!(find("[Master]", "crossfader_up").is_some());
        // No key does two things.
        for (i, a) in keys.iter().enumerate() {
            for b in &keys[i + 1..] {
                assert!(!(a.key == b.key && a.shift == b.shift && a.ctrl == b.ctrl && a.alt == b.alt), "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn every_mapped_control_exists() {
        // Each mapped control is one the engine has (or a knob action on one), or one the
        // app handles itself.
        let (engine, _core) = rekordcraft_engine::Engine::offline();
        let app = ["LoadSelectedTrack", "LoadSelectedTrackAndPlay", "toggle_recording", "bpm_tap", "loop_in_goto", "loop_out_goto"];
        for b in parse_keys(DEFAULT_KEYS) {
            if app.contains(&b.item.as_str()) {
                continue;
            }
            let base = ["_up_small", "_down_small", "_up", "_down"].iter().find_map(|s| b.item.strip_suffix(s)).unwrap_or(&b.item);
            let known = engine.controls.find(&b.group, &b.item).is_some() || engine.controls.find(&b.group, base).is_some();
            assert!(known, "{} {}", b.group, b.item);
        }
    }
}
