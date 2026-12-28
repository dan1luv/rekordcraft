//! GROOVE CIRCUIT: the panel under each deck (measured on rekordbox 7's `GrooveCircuitView`) with
//! its DRUM SWAP slots, DRUM CAPTURE on the enlarged waveforms, drum presets and DRUM RELEASE FX.
//! The loops themselves play in the engine (`rekordcraft_engine::swap`); here a slot's file is
//! read, fitted to the deck's track on a thread and handed over.

use super::{chevron, chevron_down, e, knob, padfx, DECK_BG, RELEASE_BEATS, RELEASE_FX};
use crate::{theme, App};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use rekordcraft_control::surface::Drum;
use rekordcraft_engine::fx::BEATS;
use rekordcraft_engine::stems::{Stems, DRUMS};
use rekordcraft_engine::swap::{self, Loop, MAX_BEATS, SLOTS};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// The panel's height in units of 1/1383 of the window.
pub const HEIGHT: f32 = 52.0;
const GREEN: Color32 = Color32::from_rgb(0x20, 0xc8, 0x40);
/// DRUM CAPTURE's lengths, in beats.
const LENGTHS: [u32; 4] = [4, 8, 16, 32];
/// Columns of a slot's waveform.
const COLS: usize = 160;

/// What is in a slot, kept between runs and in presets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlotFile {
    pub path: PathBuf,
    pub title: String,
    pub bpm: f64,
    /// The first beat, in seconds.
    pub first: f64,
    pub gain: f64,
}

type Slots = [Option<SlotFile>; SLOTS];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeckPrefs {
    pub bank_b: bool,
    pub multi: bool,
    pub gain: f64,
    /// DRUM RELEASE FX: indices of `RELEASE_FX` and `RELEASE_BEATS`.
    pub fx: usize,
    pub beat: usize,
    pub slots: Slots,
}

impl Default for DeckPrefs {
    fn default() -> Self {
        DeckPrefs { bank_b: false, multi: false, gain: 1.0, fx: 0, beat: 3, slots: Default::default() }
    }
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GroovePrefs {
    pub decks: [DeckPrefs; 4],
    pub presets: Vec<(String, Slots)>,
    /// Index of `LENGTHS`.
    pub length: usize,
}

/// A slot's loop as it is in the file.
struct Raw {
    samples: Vec<f32>,
    rate: u32,
    beats: u32,
    /// The waveform: peaks (0..1) and their colours.
    wave: Vec<(f32, Color32)>,
}

/// What a loop was fitted to: the track's samples (by address), tempo and rate.
type Fit = (usize, u64, u32);

#[derive(Default)]
struct Slot {
    /// The file that `raw` and `error` are of (its gain aside).
    of: Option<SlotFile>,
    raw: Option<Arc<Raw>>,
    error: Option<String>,
    reading: Option<Receiver<Result<Raw, String>>>,
    /// Fitted (or being fitted) to this, and handed over once `fitting` is empty.
    fit: Option<Fit>,
    fitting: Option<Receiver<Loop>>,
}

/// An effect for the drums alone, while held.
#[derive(Clone, Copy, PartialEq, Debug)]
enum DrumFx {
    Release,
    /// With an index into `BEATS`.
    Roll(u8),
    Trans(u8),
}

/// DRUM CAPTURE is on: the deck and its range, in seconds.
#[derive(Clone, Copy)]
struct Capture {
    deck: usize,
    from: f64,
    to: f64,
}

#[derive(Default)]
pub struct Groove {
    slots: [[Slot; SLOTS]; 4],
    /// The engine's controls have what the preferences say.
    live: bool,
    capture: Option<Capture>,
    /// The effects held on each deck, the last one pressed is on.
    fx: [Vec<DrumFx>; 4],
    /// What runs of them, and where.
    running: [Option<(DrumFx, padfx::Place)>; 4],
    /// STEM FX as it was before them.
    stem_fx: Option<[f64; 4]>,
    /// The deck whose DRUM RELEASE FX the mouse holds.
    mouse: Option<usize>,
    /// Save as New Preset: the deck and the name.
    naming: Option<(usize, String)>,
    unsaved: bool,
}

impl Groove {
    /// DRUM CAPTURE is on, on some deck.
    pub(super) fn capturing(&self) -> bool {
        self.capture.is_some()
    }
}

/// The loop in a decoded file (stereo): a whole number of beats is a loop as it is; else it runs
/// from the first beat, up to 32 of them.
fn cut(mut samples: Vec<f32>, frames: usize, rate: u32, bpm: f64, first: f64) -> Option<(Vec<f32>, u32)> {
    let beat = 60.0 / bpm * f64::from(rate);
    let whole = frames as f64 / beat;
    let n = whole.round();
    let (from, to, beats) = if n >= 1.0 && n <= f64::from(MAX_BEATS) && (whole - n).abs() < 0.05 {
        (0, frames, n as u32)
    } else {
        let from = (first.max(0.0) * f64::from(rate)).round();
        let beats = (((frames as f64 - from) / beat + 0.01).floor() as i64).clamp(0, i64::from(MAX_BEATS)) as u32;
        (from as usize, (from + f64::from(beats) * beat).round() as usize, beats)
    };
    let to = to.min(samples.len() / 2);
    if beats == 0 || to <= from {
        return None;
    }
    samples.truncate(to * 2);
    samples.drain(..from * 2);
    Some((samples, beats))
}

fn read(f: &SlotFile) -> Result<Raw, String> {
    let (mut out, mut frames, mut rate) = (Vec::new(), 0usize, 44_100);
    let most = f.first.max(0.0) + f64::from(MAX_BEATS + 1) * 60.0 / f.bpm;
    rekordcraft_core::analysis::decode_file(&f.path, |buf, ch, r| {
        rate = r;
        for x in buf.chunks_exact(ch) {
            if (frames as f64) < most * f64::from(r) {
                out.extend([x[0], x[usize::from(ch > 1)]]);
            }
            frames += 1;
        }
    })
    .map_err(|e| format!("{e:#}"))?;
    let (samples, beats) = cut(out, frames, rate, f.bpm, f.first).ok_or("The file is shorter than a beat")?;
    let env = crate::wave::envelope(samples.len() / 2, rate, |i| [samples[i * 2], samples[i * 2 + 1]]);
    let top = env.iter().map(|f| f.peak).fold(1e-4, f32::max);
    let wave = (0..COLS)
        .map(|c| {
            let part = env.get(c * env.len() / COLS..((c + 1) * env.len() / COLS).max(c * env.len() / COLS + 1)).unwrap_or(&[]);
            let v = part.iter().fold([0f32; 4], |a, f| [a[0].max(f.peak), a[1] + f.low, a[2] + f.mid * 1.5, a[3] + f.high * 3.0]);
            let color = if v[1] >= v[2] && v[1] >= v[3] { Color32::from_rgb(0x28, 0x60, 0xf0) } else if v[2] >= v[3] { Color32::from_rgb(0xe0, 0x90, 0x30) } else { Color32::from_gray(0xe0) };
            (v[0] / top, color)
        })
        .collect();
    Ok(Raw { samples, rate, beats, wave })
}

/// The beats a loop of `beats` at `bpm` takes on a track at `track` BPM, half or double when that
/// is nearer.
fn beats_on(beats: u32, bpm: f64, track: f64) -> u32 {
    let r = track / bpm;
    if r > 1.5 {
        beats * 2
    } else if r < 2.0 / 3.0 && beats.is_multiple_of(2) {
        beats / 2
    } else {
        beats
    }
}

/// `beats` beats on from `from` (seconds) on a grid (seconds), or by the tempo past its end.
fn beats_after(grid: &[f64], bpm: f64, from: f64, beats: u32) -> f64 {
    let i = grid.partition_point(|t| *t <= from + 0.002).saturating_sub(1);
    match (grid.get(i), grid.get(i + beats as usize)) {
        (Some(a), Some(b)) => from + b - a,
        _ => from + f64::from(beats) * 60.0 / bpm,
    }
}

/// The frames `from..to` of a track: its drums alone, or all of it without `stems`. None while
/// the parts are not separated there.
fn extract(samples: &[f32], stems: Option<&Stems>, from: usize, to: usize) -> Option<Vec<f32>> {
    if stems.is_some_and(|s| !(from..to).step_by(1_000).chain([to - 1]).all(|f| s.at(f as f64))) {
        return None;
    }
    let only = std::array::from_fn(|k| k == DRUMS);
    Some(
        (from..to)
            .flat_map(|i| {
                let mix = [samples[i * 2], samples[i * 2 + 1]];
                stems.map_or(mix, |s| s.sounding(i, mix, only))
            })
            .collect(),
    )
}

/// Default folder of DRUM CAPTURE's files: Music/rekordcraft/Drum Capture.
pub fn capture_dir() -> PathBuf {
    crate::audio::recordings_dir().with_file_name("Drum Capture")
}

/// A framed button, blue when it is the one in use.
fn framed(ui: &mut egui::Ui, r: Rect, label: &str, lit: bool, size: f32) -> egui::Response {
    let resp = ui.interact(r, ui.scope_id().with(label), Sense::click());
    let p = ui.painter();
    p.rect_filled(r, 2.0, if resp.hovered() { Color32::from_gray(0x28) } else { Color32::BLACK });
    p.rect_stroke(r, 2.0, Stroke::new(1.2, if lit { theme::ACCENT } else { Color32::from_gray(0x70) }), egui::StrokeKind::Inside);
    p.text(r.center(), egui::Align2::CENTER_CENTER, label, theme::bold(size), Color32::WHITE);
    resp
}

/// DRUM CAPTURE's icon: a drum and scissors.
fn capture_icon(p: &egui::Painter, c: Pos2, u: f32, col: Color32) {
    let st = Stroke::new(1.1 * u, col);
    let o = c - Vec2::new(1.5, 1.0) * u;
    p.add(egui::Shape::ellipse_stroke(o - Vec2::new(0.0, 3.0 * u), Vec2::new(4.5, 1.7) * u, st));
    for x in [-4.5, 0.0, 4.5] {
        p.line_segment([o + Vec2::new(x, if x == 0.0 { -1.3 } else { -3.0 }) * u, o + Vec2::new(x, 3.0) * u], st);
    }
    p.line_segment([o + Vec2::new(-4.5, 3.0) * u, o + Vec2::new(1.0, 3.0) * u], st);
    let s = c + Vec2::new(3.8, 3.6) * u;
    p.line_segment([s + Vec2::new(-3.0, -2.6) * u, s + Vec2::new(1.4, 1.4) * u], st);
    p.line_segment([s + Vec2::new(1.4, -2.6) * u, s + Vec2::new(-2.0, 1.4) * u], st);
    for x in [2.2, -2.8] {
        p.circle_stroke(s + Vec2::new(x, 2.4) * u, 1.2 * u, Stroke::new(0.9 * u, col));
    }
}

impl App {
    pub(super) fn groove_on(&self) -> bool {
        let s = &self.prefs.settings.stems;
        s.enabled && s.groove
    }

    /// Every frame of PERFORMANCE: the slots' files, fitted to the decks' tracks, to the engine.
    pub(super) fn groove_tick(&mut self, ctx: &egui::Context) {
        let on = self.groove_on();
        if !ctx.input(|i| i.pointer.primary_down()) {
            if let Some(i) = self.perf.groove.mouse.take() {
                self.drum_fx(i, DrumFx::Release, false);
            }
        }
        if !on {
            self.drum_fx_off();
            if self.perf.groove.live {
                for d in &self.perf.decks {
                    (0..SLOTS).for_each(|k| d.player.set_swap(k, None));
                }
                self.perf.groove = Groove::default();
            }
            return;
        }
        if !self.perf.groove.live {
            self.perf.groove.live = true;
            (0..4).for_each(|i| self.groove_controls(i));
        }
        let down = ctx.input(|i| i.pointer.any_down());
        let mut changed = false;
        for i in 0..4 {
            let d = &self.perf.decks[i];
            let c = d.player.controls();
            let deck = &mut self.prefs.perf_groove.decks[i];
            // The controls lead: a controller may turn them as well.
            let mut follow = |mine: &mut f64, v: f64| {
                changed |= *mine != v;
                *mine = v;
            };
            follow(&mut deck.gain, c.swap_gain.get());
            for (s, c) in deck.slots.iter_mut().zip(&c.swap) {
                if let Some(s) = s {
                    follow(&mut s.gain, c[1].get());
                }
            }
            changed |= deck.multi != c.swap_multi.get_bool();
            deck.multi = c.swap_multi.get_bool();
            let bpm = c.file_bpm.get();
            let track = d.player.wave.as_ref().filter(|_| d.player.is_ready() && bpm > 0.0).map(|w| (Arc::as_ptr(&w.samples) as usize, bpm.to_bits(), w.rate));
            for (k, (s, file)) in self.perf.groove.slots[i].iter_mut().zip(&deck.slots).enumerate() {
                let same = match (&s.of, file) {
                    (Some(a), Some(b)) => (&a.path, a.bpm, a.first) == (&b.path, b.bpm, b.first),
                    (a, b) => a.is_none() && b.is_none(),
                };
                if !same {
                    d.player.set_swap(k, None);
                    *s = Slot { of: file.clone(), ..Slot::default() };
                    if let Some(f) = file.clone() {
                        let (tx, rx) = channel();
                        s.reading = Some(rx);
                        let ctx = ctx.clone();
                        std::thread::spawn(move || {
                            let _ = tx.send(read(&f));
                            ctx.request_repaint();
                        });
                    }
                }
                if let Some(r) = s.reading.as_ref().and_then(|r| r.try_recv().ok()) {
                    s.reading = None;
                    match r {
                        Ok(raw) => s.raw = Some(Arc::new(raw)),
                        Err(e) => s.error = Some(e),
                    }
                }
                let (Some(raw), Some(f)) = (&s.raw, file) else { continue };
                if s.fit != track {
                    // Another track (the engine let go of the loop itself) or another tempo.
                    (s.fit, s.fitting) = (track, None);
                    if let Some((_, _, rate)) = track {
                        let (tx, rx) = channel();
                        s.fitting = Some(rx);
                        let (raw, ctx) = (raw.clone(), ctx.clone());
                        let beats = beats_on(raw.beats, f.bpm, bpm);
                        std::thread::spawn(move || {
                            let frames = (f64::from(beats) * 60.0 / bpm * f64::from(rate)).round() as usize;
                            let _ = tx.send(Loop { samples: Arc::new(swap::fit(&raw.samples, raw.rate, frames, rate)), beats });
                            ctx.request_repaint();
                        });
                    }
                }
                if let Some(l) = s.fitting.as_ref().and_then(|r| r.try_recv().ok()) {
                    s.fitting = None;
                    d.player.set_swap(k, Some(l));
                }
            }
        }
        self.perf.groove.unsaved |= changed;
        if self.perf.groove.unsaved && !down {
            self.perf.groove.unsaved = false;
            self.save_prefs();
        }
        let g = &mut self.perf.groove;
        if g.capture.is_some_and(|c| !self.perf.decks[c.deck].player.is_ready()) {
            g.capture = None;
        }
    }

    /// Deck `i`'s gains and mode, from the preferences to the engine.
    fn groove_controls(&self, i: usize) {
        let (c, p) = (self.perf.decks[i].c(), &self.prefs.perf_groove.decks[i]);
        if c.swap_multi.get_bool() != p.multi {
            e().set(&c.swap_multi, p.multi as u8 as f64);
        }
        e().set(&c.swap_gain, p.gain);
        for (c, s) in c.swap.iter().zip(&p.slots) {
            e().set(&c[1], s.as_ref().map_or(1.0, |s| s.gain));
        }
    }

    fn set_groove_slot(&mut self, i: usize, k: usize, file: Option<SlotFile>) {
        self.prefs.perf_groove.decks[i].slots[k] = file;
        self.groove_controls(i);
        self.save_prefs();
    }

    /// Whether slot `k` of deck `i` may get another loop now (Eject/Load Lock).
    fn swap_free(&self, i: usize, k: usize) -> bool {
        !(self.prefs.settings.stems.swap_lock && self.perf.decks[i].c().swap[k][0].get_bool())
    }

    fn load_groove_track(&mut self, i: usize, k: usize, id: u32) {
        let Some(t) = self.lib.track(id) else { return };
        let (path, title) = (t.path.clone(), t.title.clone());
        match self.analysis_for(id).filter(|a| a.grid_bpm() > 0.0 && !a.beats.is_empty()) {
            Some(a) => {
                let first = f64::from(a.beats[0].time_ms) / 1000.0;
                self.set_groove_slot(i, k, Some(SlotFile { path, title, bpm: a.grid_bpm(), first, gain: 1.0 }));
            }
            None => self.status = "DRUM SWAP: the track has to be analyzed first".into(),
        }
    }

    /// DRUM CAPTURE on deck `i` on or off: from the play position, or the start of its loop.
    fn capture_click(&mut self, i: usize) {
        if self.perf.groove.capture.take().is_some_and(|c| c.deck == i) {
            return;
        }
        let d = &self.perf.decks[i];
        let Some(a) = d.track.filter(|_| d.player.is_ready()).and_then(|id| self.analysis_for(id)).filter(|a| a.grid_bpm() > 0.0) else { return };
        let d = &self.perf.decks[i];
        let mut from = d.player.looping().map_or_else(|| d.player.position_s(), |l| l.0);
        if d.c().quantize.get_bool() {
            from = a.snap_to_beat(from * 1000.0) / 1000.0;
        }
        self.perf.groove.capture = Some(Capture { deck: i, from, to: from });
        self.capture_length();
    }

    /// The range's end, for the length now chosen.
    fn capture_length(&mut self) {
        let Some(c) = self.perf.groove.capture else { return };
        let Some(a) = self.perf.decks[c.deck].track.and_then(|id| self.analysis_for(id)) else { return };
        let grid: Vec<f64> = a.beats.iter().map(|b| f64::from(b.time_ms) / 1000.0).collect();
        let beats = LENGTHS[self.prefs.perf_groove.length % LENGTHS.len()];
        self.perf.groove.capture = Some(Capture { to: beats_after(&grid, a.grid_bpm(), c.from, beats), ..c });
    }

    /// DRUM CAPTURE's range into slot `k` of deck `i`, through a file.
    fn capture_into(&mut self, i: usize, k: usize) {
        let Some(c) = self.perf.groove.capture else { return };
        let s = &self.prefs.settings.stems;
        let beats = LENGTHS[self.prefs.perf_groove.length % LENGTHS.len()];
        let title = self.perf.decks[c.deck].track.and_then(|id| self.lib.track(id)).map(|t| t.title.clone()).unwrap_or_default();
        let d = &self.perf.decks[c.deck];
        let run = || -> Result<SlotFile, String> {
            let w = d.player.wave.as_ref().ok_or("no track")?;
            let at = |t: f64| (t * f64::from(w.rate)).round() as usize;
            let (from, to) = (at(c.from.max(0.0)), at(c.to));
            if to > w.samples.len() / 2 || to <= from {
                return Err("the range goes past the end of the track".into());
            }
            let apart = "the drums are not separated here yet";
            let stems = if s.capture_original { None } else { Some(&*d.stems.as_ref().ok_or(apart)?.stems) };
            let samples = extract(&w.samples, stems, from, to).ok_or(apart)?;
            let bpm = f64::from(beats) * 60.0 * f64::from(w.rate) / (to - from) as f64;
            let clean: String = title.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).take(80).collect();
            let path = crate::audio::write_wav(&s.capture_dir(), &format!("{} {bpm:.0} {beats}beats.wav", clean.trim()), w.rate, &samples)?;
            Ok(SlotFile { path, title: title.clone(), bpm, first: 0.0, gain: 1.0 })
        };
        match run() {
            Ok(f) => {
                self.perf.groove.capture = None;
                self.set_groove_slot(i, k, Some(f));
            }
            Err(e) => self.status = format!("DRUM CAPTURE: {e}"),
        }
    }

    /// DRUM CAPTURE's range on a deck, in seconds.
    pub(super) fn capture_range(&self, i: usize) -> Option<(f64, f64)> {
        self.perf.groove.capture.filter(|c| c.deck == i).map(|c| (c.from, c.to))
    }

    /// DRUM CAPTURE's tools in place of the zoom: a button per deck and the length.
    pub(super) fn capture_tools(&mut self, ui: &mut egui::Ui, decks: &[(u8, Pos2)], length: Pos2, u: f32) {
        for &(n, c) in decks {
            let i = usize::from(n - 1);
            let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(16.0 * u)), ui.scope_id().with(("capture", n)), Sense::click());
            let on = self.capture_range(i).is_some();
            let ready = self.perf.decks[i].player.is_ready();
            ui.painter().rect_filled(resp.rect, 0.0, Color32::BLACK);
            capture_icon(ui.painter(), c, u, if on { theme::ACCENT } else if !ready { Color32::from_gray(0x48) } else if resp.hovered() { Color32::WHITE } else { Color32::from_gray(0xb0) });
            if resp.on_hover_text(format!("DRUM CAPTURE: deck {n}'s drums from here into a DRUM SWAP SLOT")).clicked() {
                self.capture_click(i);
            }
        }
        let b = Rect::from_center_size(length, Vec2::splat(12.0 * u));
        let resp = ui.interact(b, ui.scope_id().with("capture-length"), Sense::click());
        let beats = LENGTHS[self.prefs.perf_groove.length % LENGTHS.len()];
        let p = ui.painter();
        p.rect_filled(b, 1.5 * u, Color32::BLACK);
        p.rect_stroke(b, 1.5 * u, Stroke::new(1.0, Color32::from_gray(if resp.hovered() { 0xff } else { 0xa0 })), egui::StrokeKind::Inside);
        p.text(length, egui::Align2::CENTER_CENTER, beats.to_string(), theme::bold(7.0 * u), Color32::WHITE);
        if resp.on_hover_text("DRUM CAPTURE range, in beats").clicked() {
            self.next_capture_length();
        }
    }

    fn next_capture_length(&mut self) {
        self.prefs.perf_groove.length = (self.prefs.perf_groove.length + 1) % LENGTHS.len();
        self.capture_length();
        self.save_prefs();
    }

    /// An effect on deck `i` pressed or let go: STEM FX is for the drums alone while one is held.
    fn drum_fx(&mut self, i: usize, fx: DrumFx, down: bool) {
        self.perf.groove.fx[i].retain(|f| *f != fx);
        if down {
            let c = self.perf.decks[i].c();
            if !self.groove_on() || !c.track_loaded.get_bool() {
                return;
            }
            if c.stem_count.get() == 0.0 {
                // Without the parts it would take the whole track.
                self.status = "DRUM FX: the drums are not separated yet".into();
                return;
            }
            if fx == DrumFx::Release {
                // It ends the others, which do not come back after it.
                self.perf.groove.fx[i].clear();
                self.padfx_off(i);
            }
            self.perf.groove.fx[i].push(fx);
        }
        self.drum_fx_run(i);
    }

    /// Run the last one held of deck `i`'s effects.
    fn drum_fx_run(&mut self, i: usize) {
        let g = &mut self.perf.groove;
        let (want, was) = (g.fx[i].last().copied(), g.running[i]);
        if want == was.map(|w| w.0) {
            return;
        }
        let c = self.perf.decks[i].c();
        let m = &e().master;
        if want.is_some() && g.stem_fx.is_none() {
            g.stem_fx = Some(std::array::from_fn(|k| m.stem_fx[k].get()));
            for (k, c) in m.stem_fx.iter().enumerate() {
                e().set(c, (k == DRUMS) as u8 as f64);
            }
        }
        let end = |place| padfx::stop(i, c, place);
        let old = was.map(|w| w.1);
        // The new one takes another slot, so that it starts anew.
        g.running[i] = want.map(|fx| {
            let place = match fx {
                DrumFx::Roll(k) => padfx::start_beside(i, c, "ROLL", BEATS[usize::from(k)], old),
                DrumFx::Trans(k) => padfx::start_beside(i, c, "TRANS", BEATS[usize::from(k)], old),
                DrumFx::Release => {
                    if let Some(place) = old {
                        end(place);
                    }
                    let p = &self.prefs.perf_groove.decks[i];
                    padfx::set(i, c, &release_pad(p.fx % RELEASE_FX.len(), RELEASE_BEATS[p.beat % RELEASE_BEATS.len()]), true);
                    padfx::Place::Slot(0)
                }
            };
            (fx, place)
        });
        if let Some(place) = old.filter(|p| want != Some(DrumFx::Release) && g.running[i].is_none_or(|r| r.1 != *p)) {
            end(place);
        }
        e().set(&c.drum_fx, want.is_some() as u8 as f64);
        if g.running.iter().all(|r| r.is_none()) {
            for (c, v) in m.stem_fx.iter().zip(g.stem_fx.take().into_iter().flatten()) {
                e().set(c, v);
            }
        }
    }

    /// Every deck's drum effects off.
    pub(super) fn drum_fx_off(&mut self) {
        self.perf.groove.mouse = None;
        for i in 0..4 {
            self.perf.groove.fx[i].clear();
            self.drum_fx_run(i);
        }
    }

    /// Whether slot `k` of deck `i` has a loop to play.
    fn swap_ready(&self, i: usize, k: usize) -> bool {
        let s = &self.perf.groove.slots[i][k];
        s.raw.is_some() && s.fit.is_some() && s.fitting.is_none()
    }

    /// Slot `j` (0-3) of the bank on screen, as a controller has it.
    fn swap_shown(&self, i: usize, j: u8) -> usize {
        usize::from(self.prefs.perf_groove.decks[i].bank_b) * 4 + usize::from(j)
    }

    /// A function of GROOVE CIRCUIT from a controller or the keyboard.
    pub(crate) fn drum_control(&mut self, n: u8, drum: Drum, down: bool) {
        let i = usize::from(n).wrapping_sub(1);
        if i >= self.perf.decks.len() {
            return;
        }
        let held = match drum {
            Drum::Release => Some(DrumFx::Release),
            Drum::Roll(k) => Some(DrumFx::Roll(k)),
            Drum::Trans(k) => Some(DrumFx::Trans(k)),
            _ => None,
        };
        if let Some(fx) = held {
            return self.drum_fx(i, fx, down);
        }
        if !down || !self.groove_on() {
            return;
        }
        let c = self.perf.decks[i].c();
        match drum {
            Drum::Swap(j) => {
                let k = self.swap_shown(i, j);
                let play = &c.swap[k][0];
                if self.perf.groove.capture.is_some() {
                    if self.swap_free(i, k) {
                        self.capture_into(i, k);
                    }
                } else if play.get_bool() {
                    e().set(play, 0.0);
                } else if self.swap_ready(i, k) {
                    e().set(play, 1.0);
                }
            }
            Drum::Bank(b) => {
                self.prefs.perf_groove.decks[i].bank_b = b;
                self.save_prefs();
            }
            Drum::Multi(m) => {
                if c.swap_multi.get_bool() != m {
                    e().set(&c.swap_multi, m as u8 as f64);
                }
            }
            Drum::Capture => self.capture_click(i),
            Drum::CaptureLength => self.next_capture_length(),
            Drum::ReleaseNext => {
                let p = &mut self.prefs.perf_groove.decks[i];
                p.fx = (p.fx + 1) % RELEASE_FX.len();
                self.save_prefs();
            }
            Drum::Release | Drum::Roll(_) | Drum::Trans(_) => {}
        }
    }

    /// Whether a function's light is on. During DRUM CAPTURE the slots blink; `blink` is the half
    /// of a second they are on.
    pub(super) fn drum_lit(&self, i: usize, drum: Drum, blink: bool) -> bool {
        let g = &self.perf.groove;
        let c = self.perf.decks[i].c();
        let runs = |fx| g.running[i].is_some_and(|r| r.0 == fx);
        self.groove_on() && match drum {
            Drum::Swap(j) => c.swap[self.swap_shown(i, j)][0].get_bool() || (g.capture.is_some() && blink),
            Drum::Bank(b) => self.prefs.perf_groove.decks[i].bank_b == b,
            Drum::Multi(m) => c.swap_multi.get_bool() == m,
            Drum::Capture => g.capture.is_some_and(|c| c.deck == i),
            Drum::Release => runs(DrumFx::Release),
            Drum::Roll(k) => runs(DrumFx::Roll(k)),
            Drum::Trans(k) => runs(DrumFx::Trans(k)),
            Drum::CaptureLength | Drum::ReleaseNext => false,
        }
    }

    /// The panel under deck `i`.
    pub(super) fn groove_panel(&mut self, ui: &mut egui::Ui, r: Rect, i: usize) {
        let u = r.height() / HEIGHT;
        let w = r.width() / u;
        let at = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(r.min + Vec2::new(x, y) * u, Vec2::new(w, h) * u);
        ui.painter().rect_filled(r, 0.0, Color32::BLACK);
        ui.painter().rect_filled(Rect::from_min_max(r.min, r.max - Vec2::new(0.0, 2.0 * u)), 0.0, DECK_BG);
        let c = self.perf.decks[i].c();
        let bank_b = self.prefs.perf_groove.decks[i].bank_b;
        for (b, x, name) in [(false, 10.0, "A"), (true, 30.0, "B")] {
            if framed(ui, at(x, 4.0, 18.0, 18.0), name, bank_b == b, 8.0 * u).clicked() {
                self.prefs.perf_groove.decks[i].bank_b = b;
                self.save_prefs();
            }
        }
        let gap = 8.0;
        let sw = (w - 58.0 - 10.0 - 3.0 * gap) / 4.0;
        for j in 0..4 {
            self.groove_slot(ui, at(58.0 + (sw + gap) * j as f32, 4.0, sw, 18.0), i, usize::from(bank_b) * 4 + j, u);
        }
        let multi = c.swap_multi.get_bool();
        for (m, x, name, tip) in [(false, 10.0, "SINGLE", "A loop plays instead of the track's drums"), (true, 72.0, "MULTI", "Loops play along with the track's drums")] {
            if framed(ui, at(x, 28.0, 60.0, 18.0), name, multi == m, 7.5 * u).on_hover_text(tip).clicked() && multi != m {
                e().set(&c.swap_multi, m as u8 as f64);
            }
        }
        // The middle keeps its place between the two ends.
        let mid = (w * 0.34).max(142.0);
        ui.painter().text(at(mid, 37.0, 0.0, 0.0).min, egui::Align2::LEFT_CENTER, "GAIN", theme::bold(7.5 * u), Color32::WHITE);
        knob(ui, at(mid + 38.0, 37.0, 0.0, 0.0).min, 7.5 * u, &c.swap_gain, "DRUM SWAP GAIN");
        self.preset_buttons(ui, at((w * 0.55).max(mid + 60.0), 28.0, 41.0, 18.0), i, u);
        // DRUM RELEASE FX, from the right.
        let x = w - 156.0;
        let p = &self.prefs.perf_groove.decks[i];
        let (fx, beat) = (p.fx % RELEASE_FX.len(), p.beat % RELEASE_BEATS.len());
        let b = at(x, 28.0, 72.0, 18.0);
        let resp = ui.interact(b, ui.scope_id().with("drum-fx"), Sense::click_and_drag());
        let held = self.perf.groove.running[i].is_some_and(|r| r.0 == DrumFx::Release);
        ui.painter().rect_filled(b, 2.0, if held { theme::ACCENT } else { Color32::from_gray(if resp.hovered() { 0x34 } else { 0x26 }) });
        ui.painter().text(b.center(), egui::Align2::CENTER_CENTER, RELEASE_FX[fx].0, theme::bold(7.5 * u), Color32::WHITE);
        if resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
            self.perf.groove.mouse = Some(i);
            self.drum_fx(i, DrumFx::Release, true);
        }
        resp.on_hover_text("DRUM RELEASE FX: hold it to release the drums");
        let b = at(x + 73.0, 28.0, 15.0, 18.0);
        let resp = ui.interact(b, ui.scope_id().with("drum-fx-menu"), Sense::click());
        ui.painter().rect_filled(b, 2.0, Color32::from_gray(if resp.hovered() { 0x34 } else { 0x26 }));
        chevron_down(ui.painter(), b.center(), 3.0 * u, Color32::WHITE);
        let mut pick = (fx, beat);
        egui::Popup::menu(&resp).show(|ui| {
            theme::rb_menu_style(ui);
            for (k, f) in RELEASE_FX.iter().enumerate() {
                if theme::menu_tick(ui, k == fx, true, f.0) {
                    pick.0 = k;
                    ui.close();
                }
            }
        });
        for (x, right) in [(x + 98.0, false), (x + 138.0, true)] {
            let b = at(x - 6.0, 28.0, 12.0, 18.0);
            let resp = ui.interact(b, ui.scope_id().with(("drum-fx-beat", right)), Sense::click());
            chevron(ui.painter(), b.center(), 3.5 * u, right, if resp.hovered() { Color32::WHITE } else { theme::TEXT });
            if resp.clicked() {
                pick.1 = if right { (beat + 1).min(RELEASE_BEATS.len() - 1) } else { beat.saturating_sub(1) };
            }
        }
        ui.painter().text(at(x + 118.0, 37.0, 0.0, 0.0).min, egui::Align2::CENTER_CENTER, padfx::beat_label(RELEASE_BEATS[beat]), theme::bold(8.0 * u), Color32::WHITE);
        if pick != (fx, beat) {
            let p = &mut self.prefs.perf_groove.decks[i];
            (p.fx, p.beat) = pick;
            self.save_prefs();
        }
    }

    fn groove_slot(&mut self, ui: &mut egui::Ui, b: Rect, i: usize, k: usize, u: f32) {
        let resp = ui.interact(b, ui.scope_id().with(("swap", k)), Sense::click());
        let c = self.perf.decks[i].c();
        let file = self.prefs.perf_groove.decks[i].slots[k].as_ref();
        let s = &self.perf.groove.slots[i][k];
        let playing = c.swap[k][0].get_bool();
        let capturing = self.perf.groove.capture.is_some();
        let over = ui.rect_contains_pointer(b);
        let dragging = crate::dragging_loadable(ui.ctx());
        let tools = over && file.is_some() && !capturing && !dragging;
        let p = ui.painter().with_clip_rect(b);
        p.rect_filled(b, 1.0, Color32::BLACK);
        let (mut play, mut eject) = (false, false);
        if tools {
            let y = b.center().y;
            let usable = self.swap_ready(i, k);
            let pb = Rect::from_center_size(Pos2::new(b.left() + 16.0 * u, y), Vec2::new(24.0, 14.0) * u);
            let eb = Rect::from_center_size(Pos2::new(b.left() + 38.0 * u, y), Vec2::new(16.0, 14.0) * u);
            let pr = ui.interact(pb, ui.scope_id().with(("swap-play", k)), Sense::click());
            let er = ui.interact(eb, ui.scope_id().with(("swap-eject", k)), Sense::click());
            for (r, h) in [(pb, pr.hovered()), (eb, er.hovered())] {
                p.rect_filled(r, 2.0, Color32::from_gray(if h { 0x3a } else { 0x26 }));
            }
            let col = if usable { GREEN } else { Color32::from_gray(0x50) };
            p.rect_stroke(pb, 2.0, Stroke::new(1.2, col), egui::StrokeKind::Inside);
            let o = pb.center();
            let icon = if playing { GREEN } else if usable { Color32::WHITE } else { Color32::from_gray(0x70) };
            p.add(egui::Shape::convex_polygon(vec![o + Vec2::new(-3.0, -3.5) * u, o + Vec2::new(4.0, 0.0) * u, o + Vec2::new(-3.0, 3.5) * u], icon, Stroke::NONE));
            let o = eb.center();
            let white = Color32::from_gray(0xe0);
            p.add(egui::Shape::convex_polygon(vec![o + Vec2::new(-3.5, 1.0) * u, o + Vec2::new(0.0, -3.5) * u, o + Vec2::new(3.5, 1.0) * u], white, Stroke::NONE));
            p.rect_filled(Rect::from_min_max(o + Vec2::new(-3.5, 2.0) * u, o + Vec2::new(3.5, 3.4) * u), 0.0, white);
            knob(ui, Pos2::new(b.left() + 58.0 * u, y), 6.5 * u, &c.swap[k][1], "DRUM SWAP SLOT GAIN");
            let text = match (file, &s.raw) {
                (Some(f), Some(r)) => format!("{:.0} | {}", f.bpm, r.beats),
                _ => String::new(),
            };
            p.text(Pos2::new(b.right() - 4.0 * u, y), egui::Align2::RIGHT_CENTER, text, theme::bold(7.5 * u), Color32::WHITE);
            play = pr.clicked() && usable;
            eject = er.clicked();
        } else if let Some(f) = file {
            if let Some(raw) = &s.raw {
                let base = b.bottom() - 3.0 * u;
                let step = b.width() / COLS as f32;
                for (j, (v, col)) in raw.wave.iter().enumerate() {
                    let x = b.left() + (j as f32 + 0.5) * step;
                    p.line_segment([Pos2::new(x, base), Pos2::new(x, base - v * 12.0 * u)], Stroke::new(step, col.gamma_multiply(0.8)));
                }
                for j in 0..raw.beats {
                    let x = b.left() + (j as f32 + 1.0) * b.width() / raw.beats as f32 - 2.0 * u;
                    p.rect_filled(Rect::from_center_size(Pos2::new(x, b.bottom() - 1.2 * u), Vec2::new(2.0, 1.4) * u), 0.0, Color32::from_gray(0xc0));
                }
            }
            let text = match &s.error {
                Some(_) => "Cannot be read",
                None if self.prefs.settings.stems.swap_titles => f.title.as_str(),
                None => "",
            };
            for (d, col) in [(0.8, Color32::BLACK), (0.0, if s.error.is_some() { Color32::from_gray(0x80) } else { Color32::WHITE })] {
                p.text(Pos2::new(b.left() + (4.0 + d) * u, b.top() + (7.0 + d) * u), egui::Align2::LEFT_CENTER, text, theme::bold(7.0 * u), col);
            }
        }
        if playing {
            let at = c.swap[k][2].get();
            let x = b.left() + b.width() * at.max(0.0) as f32;
            p.line_segment([Pos2::new(x, b.top()), Pos2::new(x, b.bottom())], Stroke::new(2.0, Color32::WHITE));
            p.rect_stroke(b, 1.0, Stroke::new(1.0, GREEN), egui::StrokeKind::Inside);
        }
        if capturing {
            p.rect_stroke(b, 1.0, Stroke::new(1.5, Color32::WHITE), egui::StrokeKind::Inside);
        }
        if play {
            e().set(&c.swap[k][0], !playing as u8 as f64);
        }
        let error = s.error.clone();
        let free = self.swap_free(i, k);
        if over && dragging {
            ui.painter().rect_stroke(b, 1.0, Stroke::new(1.5, if free { theme::ACCENT } else { Color32::from_gray(0x60) }), egui::StrokeKind::Inside);
            if ui.input(|i| i.pointer.any_released()) {
                match self.take_loadable(ui.ctx()) {
                    Some(id) if free => self.load_groove_track(i, k, id),
                    _ => {}
                }
            }
        } else if capturing && resp.clicked() && free {
            self.capture_into(i, k);
        } else if eject && free {
            self.set_groove_slot(i, k, None);
        }
        if let Some(why) = error {
            resp.on_hover_text(why);
        }
    }

    /// The drum presets: load (a folder) and save (a disk).
    fn preset_buttons(&mut self, ui: &mut egui::Ui, r: Rect, i: usize, u: f32) {
        let (mut load, mut delete, mut save) = (None, None, false);
        for (x, open) in [(9.0, true), (32.0, false)] {
            let c = Pos2::new(r.left() + x * u, r.center().y);
            let b = Rect::from_center_size(c, Vec2::splat(18.0 * u));
            let resp = ui.interact(b, ui.scope_id().with(("preset", open)), Sense::click());
            let p = ui.painter();
            p.rect_filled(b, 2.0, Color32::from_gray(if resp.hovered() { 0x34 } else { 0x26 }));
            let st = Stroke::new(1.3 * u, Color32::from_gray(0xe0));
            let line = |pts: &[(f32, f32)], closed: bool| {
                let v = pts.iter().map(|&(x, y)| c + Vec2::new(x, y) * u).collect();
                p.add(if closed { egui::Shape::closed_line(v, st) } else { egui::Shape::line(v, st) });
            };
            if open {
                line(&[(-6.0, 4.5), (-6.0, -4.5), (-2.0, -4.5), (-0.5, -2.8), (4.0, -2.8), (4.0, -0.5)], false);
                line(&[(-6.0, 4.5), (-3.5, -0.5), (6.5, -0.5), (4.0, 4.5)], true);
            } else {
                line(&[(-5.5, -5.0), (5.5, -5.0), (5.5, 5.0), (-3.5, 5.0), (-5.5, 3.0)], true);
                line(&[(-2.5, -5.0), (-2.5, 0.5), (2.5, 0.5), (2.5, -5.0)], false);
            }
            let resp = resp.on_hover_text(if open { "Load a Drum Preset" } else { "Save the slots as a Drum Preset" });
            egui::Popup::menu(&resp).show(|ui| {
                theme::rb_menu_style(ui);
                if !open {
                    save |= ui.button("Save as New Preset").clicked();
                    return;
                }
                let presets = &self.prefs.perf_groove.presets;
                if presets.is_empty() {
                    ui.weak("No User Presets");
                    return;
                }
                for (k, (name, _)) in presets.iter().enumerate() {
                    if ui.button(name).clicked() {
                        load = Some(k);
                    }
                }
                ui.separator();
                ui.menu_button("Delete", |ui| {
                    for (k, (name, _)) in presets.iter().enumerate() {
                        if ui.button(name).clicked() {
                            delete = Some(k);
                        }
                    }
                });
            });
        }
        if let Some(k) = load {
            let slots = self.prefs.perf_groove.presets[k].1.clone();
            for (k, s) in slots.into_iter().enumerate() {
                if self.swap_free(i, k) {
                    self.prefs.perf_groove.decks[i].slots[k] = s;
                }
            }
            self.groove_controls(i);
            self.save_prefs();
        }
        if let Some(k) = delete {
            self.prefs.perf_groove.presets.remove(k);
            self.save_prefs();
        }
        if save {
            self.perf.groove.naming = Some((i, String::new()));
        }
    }

    /// Save as New Preset's window.
    pub(super) fn preset_window(&mut self, ctx: &egui::Context) {
        let Some((i, mut name)) = self.perf.groove.naming.take() else { return };
        let (mut ok, mut cancel) = (false, ctx.input(|i| i.key_pressed(egui::Key::Escape)));
        egui::Window::new("Save as New Preset").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
            let te = ui.add(egui::TextEdit::singleline(&mut name).hint_text("Drum Preset name").desired_width(260.0));
            ok = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if !ok && !cancel {
                te.request_focus();
            }
            ui.horizontal(|ui| {
                ok |= ui.button("OK").clicked();
                cancel |= ui.button("Cancel").clicked();
            });
        });
        if ok && !name.trim().is_empty() {
            let slots = self.prefs.perf_groove.decks[i].slots.clone();
            let presets = &mut self.prefs.perf_groove.presets;
            presets.retain(|p| p.0 != name.trim());
            presets.push((name.trim().to_string(), slots));
            self.save_prefs();
        } else if !cancel {
            self.perf.groove.naming = Some((i, name));
        }
    }
}

fn release_pad(fx: usize, beats: f64) -> padfx::Pad {
    let (name, effect, params) = RELEASE_FX[fx];
    padfx::Pad { name, beat: Some(beats.min(16.0)), release: true, act: padfx::Act::Fx { effect, params } }
}

/// DRUM CAPTURE's range over a waveform: purple in a dashed white frame.
pub(super) fn capture_band(p: &egui::Painter, r: Rect) {
    p.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(0x70, 0x20, 0xe0, 0x70));
    let c = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    p.extend(egui::Shape::dashed_line(&c, Stroke::new(1.0, Color32::WHITE), 3.0, 2.0));
}

#[test]
fn loops_are_cut_to_whole_beats() {
    let rate = 1_000;
    // 120 BPM: 500 frames a beat.
    let file = |frames: usize| -> Vec<f32> { (0..frames).flat_map(|i| [i as f32; 2]).collect() };
    let (s, beats) = cut(file(2_010), 2_010, rate, 120.0, 0.2).unwrap();
    assert_eq!((s.len() / 2, beats, s[0]), (2_010, 4, 0.0));
    // Not a whole number: from the first beat.
    let (s, beats) = cut(file(2_300), 2_300, rate, 120.0, 0.2).unwrap();
    assert_eq!((s.len() / 2, beats, s[0]), (2_000, 4, 200.0));
    // A long track: 32 beats (only its beginning was kept).
    let (s, beats) = cut(file(17_000), 100_123, rate, 120.0, 0.2).unwrap();
    assert_eq!((s.len() / 2, beats), (16_000, 32));
    assert!(cut(file(300), 300, rate, 120.0, 0.0).is_none());
}

#[test]
fn loops_take_the_nearest_tempo() {
    assert_eq!(beats_on(8, 123.0, 128.0), 8);
    assert_eq!(beats_on(4, 87.0, 174.0), 8);
    assert_eq!(beats_on(8, 174.0, 87.0), 4);
    let grid: Vec<f64> = (0..9).map(|i| 0.1 + f64::from(i) * 0.5).collect();
    assert!((beats_after(&grid, 120.0, 0.6, 4) - 2.6).abs() < 1e-9);
    assert!((beats_after(&grid, 120.0, 3.6, 8) - 7.6).abs() < 1e-9);
}

#[test]
fn captured_drums_come_back_from_the_file() {
    use rekordcraft_engine::stems::PIECE;
    let n = PIECE * 2;
    let drum = |i: usize| (i as f32 * 0.9).sin() * 0.25;
    let mix: Vec<f32> = (0..n).flat_map(|i| [(i as f32 * 0.01).sin() * 0.5 + drum(i); 2]).collect();
    let stems = Stems::new(n, false);
    stems.set_scale(1.0 / 32_767.0);
    let inst: Vec<i16> = stems.range(0).flat_map(|i| [((i as f32 * 0.01).sin() * 0.5 * 32_767.0) as i16; 2]).collect();
    assert!(stems.set(0, vec![vec![0; PIECE * 2], inst]));
    assert!(extract(&mix, Some(&stems), 1_000, PIECE + 10).is_none(), "not separated there yet");
    // Two beats at 120 BPM.
    let (from, to) = (1_000, 1_000 + 44_100);
    let drums = extract(&mix, Some(&stems), from, to).unwrap();
    let dir = std::env::temp_dir().join(format!("rekordcraft-capture-{}", std::process::id()));
    let file = |p: &std::path::Path| SlotFile { path: p.into(), title: String::new(), bpm: 120.0, first: 0.0, gain: 1.0 };
    let one = crate::audio::write_wav(&dir, "a.wav", 44_100, &drums).unwrap();
    let two = crate::audio::write_wav(&dir, "a.wav", 44_100, &drums).unwrap();
    assert_ne!(one, two, "an earlier file is kept");
    let raw = read(&file(&one)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!((raw.rate, raw.beats, raw.samples.len()), (44_100, 2, (to - from) * 2));
    assert!((0..to - from).all(|i| (raw.samples[i * 2] - drum(from + i)).abs() < 0.001));
    assert_eq!(extract(&mix, None, from, to).unwrap()[..], mix[from * 2..to * 2]);
}

#[test]
fn a_slot_plays_and_the_release_fx_is_for_the_drums() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    crate::audio::init_offline();
    let mut app = App::test_app();
    let dir = std::env::temp_dir().join(format!("rekordcraft-groove-{}", std::process::id()));
    // Four beats at 120 BPM, on the deck and in the slot.
    let path = crate::audio::write_wav(&dir, "loop.wav", 44_100, &vec![0.1; 88_200 * 2]).unwrap();
    (app.prefs.settings.stems.enabled, app.prefs.settings.stems.groove) = (true, true);
    app.prefs.perf_groove.decks[0].slots[1] = Some(SlotFile { path: path.clone(), title: "Loop".into(), bpm: 120.0, first: 0.0, gain: 0.5 });
    let ctx = egui::Context::default();
    app.perf.decks[0].player.load(1, path, ctx.clone());
    let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(649.0, HEIGHT));
    let frame = |app: &mut App, events: Vec<egui::Event>| {
        let input = egui::RawInput { screen_rect: Some(area), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            app.groove_tick(ui.ctx());
            app.groove_panel(ui, area, 0);
        });
        out.textures_delta.clear();
    };
    let button = |pos: Pos2, pressed: bool| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    let press = |app: &mut App, pos: Pos2| {
        frame(app, vec![egui::Event::PointerMoved(pos)]);
        frame(app, vec![egui::Event::PointerMoved(pos)]);
        frame(app, vec![button(pos, true)]);
    };
    for _ in 0..500 {
        assert_eq!(app.perf.decks[0].player.poll(), None);
        app.perf.decks[0].player.set_grid((5, 1), 120.0, || (0..5).map(|i| (f64::from(i) * 0.5, i == 0)).collect());
        frame(&mut app, vec![]);
        let s = &app.perf.groove.slots[0][1];
        if s.fit.is_some() && s.fitting.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    std::fs::remove_dir_all(&dir).unwrap();
    let c = app.perf.decks[0].c();
    assert_eq!(app.perf.groove.slots[0][1].raw.as_ref().map(|r| r.beats), Some(4));
    assert_eq!(c.swap[1][1].get(), 0.5, "the slot's own gain");
    // Its play button shows under the pointer.
    let slot = 58.0 + (649.0 - 58.0 - 10.0 - 24.0) / 4.0 + 8.0;
    let play = Pos2::new(slot + 16.0, 13.0);
    press(&mut app, play);
    frame(&mut app, vec![button(play, false)]);
    assert!(c.swap[1][0].get_bool());
    // Locked, it cannot be ejected while it plays.
    let eject = Pos2::new(slot + 38.0, 13.0);
    app.prefs.settings.stems.swap_lock = true;
    press(&mut app, eject);
    frame(&mut app, vec![button(eject, false)]);
    assert!(app.prefs.perf_groove.decks[0].slots[1].is_some());
    // DRUM RELEASE FX while it is held: STEM FX is for the drums, then as it was.
    let m = &e().master;
    let was = [1.0, 0.0, 1.0, 0.0];
    m.stem_fx.iter().zip(was).for_each(|(c, v)| e().set(c, v));
    c.stem_count.publish(4.0);
    let fx = Pos2::new(649.0 - 120.0, 37.0);
    press(&mut app, fx);
    let now = || -> Vec<f64> { m.stem_fx.iter().map(|c| c.get()).collect() };
    let unit = &e().fx.units[rekordcraft_engine::fx::UNITS].slots[0];
    assert!(now() == [0.0, 0.0, 0.0, 1.0] && c.drum_fx.get_bool() && unit.enabled.get_bool());
    frame(&mut app, vec![button(fx, false)]);
    frame(&mut app, vec![]);
    assert!(now() == was && !c.drum_fx.get_bool() && !unit.enabled.get_bool());
    // A controller's: ROLL and TRANS on the drums, the last one held.
    let units = &e().fx.units[rekordcraft_engine::fx::UNITS].slots;
    let runs = || -> Vec<&str> { units.iter().filter(|s| s.enabled.get_bool()).map(|s| rekordcraft_engine::fx::EFFECTS[s.loaded_effect.get() as usize - 1].name).collect() };
    let lit = |app: &App, d| app.drum_lit(0, d, false);
    let (roll, short, trans) = (Drum::Roll(3), Drum::Roll(1), Drum::Trans(9));
    app.drum_control(1, roll, true);
    assert!(runs() == ["Roll"] && now() == [0.0, 0.0, 0.0, 1.0] && lit(&app, roll));
    app.drum_control(1, short, true);
    assert!(runs() == ["Roll"] && lit(&app, short) && !lit(&app, roll));
    app.drum_control(1, trans, true);
    assert_eq!(runs(), ["Tremolo"]);
    app.drum_control(1, short, false);
    app.drum_control(1, trans, false);
    assert!(runs() == ["Roll"] && lit(&app, roll), "back to the one still held");
    // PAD FX in the other slots: the drums' effect gives its own place to the next.
    let busy: Vec<_> = units.iter().filter(|s| !s.enabled.get_bool()).collect();
    busy.iter().for_each(|s| e().set(&s.enabled, 1.0));
    app.drum_control(1, trans, true);
    assert_eq!(units.iter().filter(|s| s.enabled.get_bool()).count(), units.len());
    app.drum_control(1, trans, false);
    assert_eq!(units.iter().filter(|s| s.enabled.get_bool()).count(), units.len());
    busy.iter().for_each(|s| e().set(&s.enabled, 0.0));
    assert!(runs() == ["Roll"] && lit(&app, roll));
    // DRUM RELEASE FX ends them for good; the mouse has no part in it.
    app.drum_control(1, Drum::Release, true);
    frame(&mut app, vec![]);
    assert!(runs().len() == 1 && runs() != ["Roll"] && lit(&app, Drum::Release));
    app.drum_control(1, Drum::Release, false);
    assert!(runs().is_empty() && now() == was);
    app.drum_control(1, roll, false);
    assert!(runs().is_empty() && now() == was && !c.drum_fx.get_bool());
    // The slots of the bank on screen, SINGLE / MULTI and the bank.
    c.swap[1][0].publish(0.0);
    let slot2 = Drum::Swap(1);
    app.drum_control(1, slot2, true);
    app.drum_control(1, slot2, false);
    assert!(c.swap[1][0].get_bool() && lit(&app, slot2));
    app.drum_control(1, Drum::Bank(true), true);
    assert!(lit(&app, Drum::Bank(true)) && !lit(&app, Drum::Bank(false)) && !lit(&app, slot2));
    app.drum_control(1, slot2, true);
    assert!(c.swap[1][0].get_bool() && !c.swap[5][0].get_bool(), "bank B has nothing there");
    app.drum_control(1, Drum::Bank(false), true);
    app.drum_control(1, slot2, true);
    assert!(!c.swap[1][0].get_bool());
    app.drum_control(1, Drum::Multi(true), true);
    app.drum_control(1, Drum::Multi(true), true);
    assert!(c.swap_multi.get_bool() && lit(&app, Drum::Multi(true)));
    app.drum_control(1, Drum::Multi(false), true);
    assert!(!c.swap_multi.get_bool());
    app.drum_control(1, Drum::ReleaseNext, true);
    assert_eq!(app.prefs.perf_groove.decks[0].fx, 1);
    let length = app.prefs.perf_groove.length;
    app.drum_control(1, Drum::CaptureLength, true);
    assert_eq!(app.prefs.perf_groove.length, length + 1);
    // While a range is captured every slot blinks.
    app.perf.groove.capture = Some(Capture { deck: 0, from: 0.0, to: 1.0 });
    assert!(app.drum_lit(0, slot2, true) && !app.drum_lit(0, slot2, false) && app.drum_lit(1, slot2, true));
    assert!(lit(&app, Drum::Capture) && !app.drum_lit(1, Drum::Capture, true));
    app.drum_control(1, Drum::Capture, true);
    assert!(app.perf.groove.capture.is_none());
    // The function off: nothing is left in the slots, and a held effect ends.
    app.drum_control(1, roll, true);
    app.prefs.settings.stems.groove = false;
    frame(&mut app, vec![]);
    assert!(app.perf.groove.slots[0][1].raw.is_none());
    assert!(runs().is_empty() && now() == was);
    app.drum_control(1, Drum::Swap(1), true);
    app.drum_control(1, trans, true);
    assert!(runs().is_empty() && !lit(&app, Drum::Bank(false)));
    m.stem_fx.iter().for_each(|c| e().set(c, 1.0));
    c.stem_count.publish(0.0);
    c.swap[1][0].publish(0.0);
    app.perf.decks[0].player.unload();
}
