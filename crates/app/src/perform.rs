//! Performance mode: two or four decks with a mixer between them, all drawn from the audio
//! engine's controls (Mixxx's names), so the screen, the keyboard and a DJ controller work the
//! same deck. Hot cues and the cue point a deck sets go back to the library.
//!
//! Export mode keeps its own players: switching modes unloads the other mode's decks and
//! loads this mode's tracks again.

mod automix;
mod capture;
pub mod censor;
mod ctl_pads;
mod groove;
mod keyfns;
pub mod keymap;
mod link;
mod mergefx;
pub(crate) mod linein;
pub(crate) mod mic;
#[cfg(test)]
mod external_tests;
mod mpl;
pub mod padfx;
mod sampler;
mod scratch;
mod seqload;
mod singlefx;
mod stems;

pub use automix::AutomixPrefs;
pub use mergefx::MergePrefs;
pub use singlefx::SinglePrefs;
pub(crate) use automix::rings;
pub use capture::SamplerSettings;
pub use mpl::MplSettings;
pub(crate) use ctl_pads::SAMPLER_MODE;
pub use groove::{capture_dir, GroovePrefs};

use rekordcraft_control::surface::PadKind;
use rekordcraft_engine::fx::SAMPLER_ROUTE;
use crate::audio::{self, CueChange, Player};
use crate::waveform::{self, DetailInput};
use crate::cue_menu::CueEdit;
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
pub(crate) const LOOP: Color32 = Color32::from_rgb(0xf0, 0x8c, 0x1e);
pub(crate) const RED: Color32 = Color32::from_rgb(0xe0, 0x30, 0x30);

/// The tempo range's colour under the BPM, as rekordbox's: ±6 green, ±10 and WIDE red, ±16 grey.
fn range_color(range: f64) -> Color32 {
    if range < 0.09 {
        // ±6 (a deck starts with it, as in rekordbox), and ±8 from a controller mapping.
        RANGE
    } else if (range - 0.16).abs() < 1e-3 {
        Color32::from_gray(0xc8)
    } else {
        RED
    }
}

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
    /// The jog's speed while held (track seconds per second), smoothed.
    jog_vel: f64,
    /// Instant double: the deck (index) whose position and play state this one takes once
    /// its copy of the track is loaded.
    pub clone_from: Option<usize>,
    /// The jog let go while turning: it spins on at this speed and the motor brings it back
    /// to the track's speed (a backspin), as a turntable.
    coast: Option<f64>,
    played_s: f64,
    recorded: bool,
    /// Play the track once it is loaded and on its cue point.
    pub(crate) autoplay: bool,
    /// Continuous Playing: whether the deck played at the last frame, and the list its track
    /// was loaded from.
    pub(crate) was_playing: bool,
    pub(crate) list: Vec<u32>,
    /// The Auto Gain set for the track, the track whose level is being measured, and a gain
    /// turned by hand that is not saved yet.
    pub(crate) gain_set: Option<(u32, f32)>,
    pub(crate) gain_asked: Option<u32>,
    pub(crate) gain_unsaved: bool,
    /// The pads' sideways scroll, in columns of four (0 shows A–H, 2 shows I–P).
    pad_scroll: f32,
    /// PAD FX: bank 1 or 2.
    padfx_bank: u8,
    padfx: padfx::PadFx,
    slicer: Slicer,
    censor: censor::Censor,
    pub(crate) scratch: scratch::Scratch,
    pad_mode: PadMode,
    /// The SLICER pads a controller holds, a bit each.
    ctl_slices: u8,
    /// The pads a controller holds in the mode on screen.
    ctl_held: [Option<ctl_pads::Release>; 8],
    /// KEYBOARD: the hot cue (0–15) the pads play at their keys.
    key_cue: Option<usize>,
    /// KEYBOARD: the first key column shown (of `KEY_COLS`), and the Edit button's state
    /// (the pads pick or set the hot cue).
    key_scroll: f32,
    key_edit: bool,
    /// With a controller, the pages of BEAT JUMP (its first size, of `PAD_JUMPS`), KEY SHIFT
    /// and KEYBOARD (of `KEY_SHIFT_CTL` / `KEYBOARD_CTL`).
    pad_page: [usize; 3],
    /// MEMORY CUE: the first memory cue shown.
    mem_top: usize,
    /// The BPM typed after a double-click on the header's BPM.
    bpm_edit: Option<String>,
    /// A refused BPM: the message, shown over the jog until the time given.
    bpm_notice: Option<(String, f64)>,
    /// KEY SYNC: the key follows the tempo leader's (or the other playing deck's).
    key_sync: bool,
    /// The loop block in manual mode (IN, OUT, RELOOP) rather than auto beat loops.
    manual_loop: bool,
    /// The side tab: pads, or GRID EDIT / PHRASE EDIT.
    grid_tab: bool,
    /// GRID EDIT's state, as Export mode's deck keeps it.
    grid: GridState,
    /// STEMS: the loaded track's parts, as far as they are separated.
    stems: Option<Arc<crate::stems::Track>>,
    /// STEM Waveform Display: the waveform of the parts that sound, while some are muted.
    sounding: Option<stems::Sounding>,
}

/// What GRID EDIT keeps per deck: "grid from here", TAP times, undo / redo and the metronome.
#[derive(Default)]
pub(crate) struct GridState {
    marker: Option<f64>,
    taps: Vec<f64>,
    undo: Vec<Vec<rekordcraft_core::analysis::Beat>>,
    redo: Vec<Vec<rekordcraft_core::analysis::Beat>>,
    metronome: bool,
    metro_sig: Option<(u32, usize, u64)>,
}

impl PerfDeck {
    /// Counts the seconds the track plays. True once, when it has played `after` seconds; a pause
    /// starts the count again, as rekordbox's.
    fn count_play(&mut self, playing: bool, dt: f64, after: u8) -> bool {
        self.played_s = if playing { self.played_s + dt } else { 0.0 };
        let now = !self.recorded && self.played_s >= f64::from(after.clamp(1, 60));
        self.recorded |= now;
        now
    }

    fn new(n: u8) -> Self {
        PerfDeck { player: Player::deck(n), track: None, cue_point: 0.0, visible_s: 8.0, scrub: None, jog_vel: 0.0, coast: None, clone_from: None, played_s: 0.0, recorded: false, autoplay: false, was_playing: false, list: Vec::new(), gain_set: None, gain_asked: None, gain_unsaved: false, pad_scroll: 0.0, pad_mode: PadMode::HotCue, ctl_slices: 0, ctl_held: Default::default(), padfx_bank: 1, padfx: Default::default(), slicer: Slicer::default(), censor: Default::default(), scratch: Default::default(), key_cue: None, key_scroll: 0.0, key_edit: false, pad_page: [4, 1, 1], mem_top: 0, bpm_edit: None, bpm_notice: None, key_sync: false, manual_loop: false, grid_tab: false, grid: GridState::default(), stems: None, sounding: None }
    }

    /// The range Slicer Loop keeps the deck in, to the engine when it changes.
    fn keep_in_slicer(&mut self, range: Option<(f64, f64)>) {
        if self.slicer.sent != range {
            self.slicer.sent = range;
            self.player.set_range(range);
        }
    }

    #[cfg(test)]
    pub fn show_memory_cues(&mut self) {
        self.pad_mode = PadMode::MemoryCue;
    }

    fn reset_for_track(&mut self, id: u32) {
        if self.track != Some(id) {
            self.grid = GridState { metronome: self.grid.metronome, ..Default::default() };
        }
        self.track = Some(id);
        self.key_cue = None;
        self.key_edit = false;
        self.mem_top = 0;
        self.scrub = None;
        self.played_s = 0.0;
        self.recorded = false;
        self.autoplay = false;
        self.was_playing = false;
        self.scratch = Default::default();
    }

    pub(crate) fn c(&self) -> &'static DeckControls {
        self.player.controls()
    }
}

pub struct Perf {
    pub decks: Vec<PerfDeck>,
    /// The deck a double-click in the browser loads into (1–4).
    pub focus: u8,
    /// STEMS › Layout, as it is now.
    pub(crate) stem_order: crate::stems::layout::StemOrder,
    pub(crate) keys: keymap::Keys,
    /// The track loaded last, and the deck and track it replaced (Undo Track Load).
    last_loaded: Option<u32>,
    replaced: Option<(u8, u32)>,
    pub recorder: Option<audio::Recorder>,
    /// MIX POINT LINK's points and state.
    pub mpl: mpl::Mpl,
    pub sampler: sampler::Sampler,
    groove: groove::Groove,
    capture: capture::Capture,
    sequences: seqload::SeqLoads,
    automix: automix::Automix,
    link: link::LinkUi,
    mic: mic::MicUi,
    line: linein::LineUi,
    /// The outputs and the booth level the engine has.
    pub(crate) external_pairs: rekordcraft_engine::external::Pairs,
    pub(crate) booth_level: Option<f32>,
    merge: mergefx::MergeFx,
    single: singlefx::SingleFx,
    /// What the waveforms' tool column shows: 0 the zoom, 1 Matching and CAPTURE, 2 DRUM CAPTURE.
    wave_page: u8,
    /// The CROSSFADER Curve the engine was last given.
    pub(crate) crossfader_curve: u8,
    /// The decks' Q and the sampler's as last seen, while one is for all.
    pub(crate) quantize_was: Option<[bool; 5]>,
    /// The decks whose controller pads are at SAMPLER, one bit each.
    sampler_decks: u8,
    /// When the decks were last looked after with the window hidden.
    pub(crate) hidden_tick: Option<std::time::Instant>,
    /// A controller has been connected since rekordcraft started: PAD Mode's Auto then shows
    /// the PAD Display, and keeps it when the controller goes, as rekordbox does.
    pub ctl_seen: bool,
}

impl Default for Perf {
    fn default() -> Self {
        Perf { decks: (1..=4).map(PerfDeck::new).collect(), focus: 1, stem_order: Default::default(), keys: Default::default(), last_loaded: None, replaced: None, recorder: None, mpl: mpl::Mpl::default(), sampler: sampler::Sampler::default(), groove: groove::Groove::default(), capture: Default::default(), sequences: Default::default(), automix: Default::default(), link: Default::default(), mic: Default::default(), line: Default::default(), external_pairs: Default::default(), booth_level: None, merge: Default::default(), single: Default::default(), wave_page: 0, crossfader_curve: 0, quantize_was: None, sampler_decks: 0, hidden_tick: None, ctl_seen: false }
    }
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

/// TEMPO RANGE: ±6 → ±10 → ±16 → WIDE.
fn next_range(c: &DeckControls) {
    const RANGES: [f64; 4] = [0.06, 0.10, 0.16, 1.0];
    let k = RANGES.iter().position(|x| (x - c.rate_range.get()).abs() < 1e-3).map_or(0, |k| (k + 1) % RANGES.len());
    e().set(&c.rate_range, RANGES[k]);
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

    /// rekordbox's 2Deck / 4Deck Vertical layouts.
    pub fn perf_vertical(&self) -> bool {
        self.prefs.perf_vertical && !self.prefs.perf_browse
    }

    /// rekordbox's Browse layout: the decks' headers and overviews only.
    pub fn perf_browse(&self) -> bool {
        self.prefs.perf_browse
    }

    /// Whether View › Show / Hide Pad and Platter applies: the Horizontal layouts only.
    pub(crate) fn pads_can_hide(&self) -> bool {
        self.performance() && !self.prefs.perf_vertical && !self.prefs.perf_browse
    }

    /// The decks without pads and platters: the header and the overview are left, and the
    /// mixer, STEMS' buttons, GROOVE CIRCUIT and MIX POINT LINK go too.
    fn perf_slim(&self) -> bool {
        self.prefs.perf_hide_pads && !self.prefs.perf_vertical && !self.prefs.perf_browse
    }

    pub(crate) fn toggle_pads(&mut self) {
        if self.pads_can_hide() {
            self.prefs.perf_hide_pads ^= true;
            self.save_prefs();
        }
    }

    /// Switch between Export and Performance: the leaving mode's decks stop and unload, the
    /// entering mode's tracks load again.
    pub fn set_mode(&mut self, m: Mode) {
        if m == self.prefs.mode {
            return;
        }
        self.dual_neutral();
        self.close_split();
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
                self.automix_stop();
                self.link_off();
                release_fx_tick(&self.ctx, true);
                self.drum_fx_off();
                self.perf.sampler.stop_all();
                self.perf.sequences.clear();
                for i in 0..self.perf.decks.len() {
                    self.padfx_off(i);
                }
                for d in &mut self.perf.decks {
                    d.player.unload();
                    d.keep_in_slicer(None);
                    d.gain_set = None;
                }
                // Back to Export's own mixer settings.
                for n in 1..=4u8 {
                    let c = e().deck(rekordcraft_engine::Channel::Deck(n));
                    for k in c.eq.iter().chain(&c.eq_kill).chain(&c.stem_iso).chain([&c.stem_iso_mode, &c.filter, &c.pregain, &c.auto_gain, &c.volume, &c.p.pitch_adjust]) {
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

    /// KEYBOARD's keys, +12 … −12 in columns of four, two columns wide and scrolled smoothly
    /// sideways (the wheel or a swipe over them). A key sets the deck's key and starts the
    /// track from the chosen hot cue; it plays on when let go, as in rekordbox.
    /// With a controller (`g4`, the place of each of the eight pads) a page of eight keys.
    fn keyboard_keys(&mut self, ui: &mut egui::Ui, low: &Grid, i: usize, (x0, x1): (f32, f32), g4: Option<&dyn Fn(usize, f32) -> Rect>) {
        let ls = low.s();
        let c = self.perf.decks[i].c();
        let col_w = (x1 - x0 - 4.0) / 2.0;
        let step = col_w + 4.0;
        let area = if g4.is_some() { low.r(x0, 18.0, x1, 163.0) } else { low.r(x0, 20.0, x1, 150.0) };
        let max = (KEY_COLS - 2) as f32;
        // The wheel or a swipe, in pixels, moves the columns by as much.
        if g4.is_none() && ui.rect_contains_pointer(area) {
            let d = ui.input(|inp| inp.smooth_scroll_delta);
            let px = -(d.x + d.y);
            if px != 0.0 {
                let step_px = low.r(0.0, 0.0, step, 1.0).width();
                let s = &mut self.perf.decks[i].key_scroll;
                *s = (*s + px / step_px).clamp(0.0, max);
            }
        }
        let scroll = self.perf.decks[i].key_scroll;
        let cue = keyboard_cue(self.perf.decks[i].key_cue, c);
        let track = self.perf.decks[i].track.and_then(|id| self.lib.track(id));
        let own = |n: u32| track.and_then(|t| t.cues.iter().find(|c| c.hot_cue == n)).and_then(waveform::own_color);
        let fill = cue.map_or(theme::ACCENT, |h| own(h as u32 + 1).unwrap_or(waveform::hot_cue_color(h as u32 + 1)));
        let p = ui.painter().with_clip_rect(area);
        let first = scroll.floor() as usize;
        // The keys shown: an id, the key, its place.
        let shown: Vec<(usize, f64, Rect)> = match g4 {
            Some(g4) => {
                let page = KEYBOARD_CTL[self.perf.decks[i].pad_page[2].min(KEYBOARD_CTL.len() - 1)];
                (0..8)
                    .filter_map(|s| {
                        p.rect_filled(g4(s, 0.0), 1.5, PAD_BG);
                        page[s].map(|v| (s, v, g4(s, 0.0)))
                    })
                    .collect()
            }
            None => (first..(first + 3).min(KEY_COLS))
                .flat_map(|col| (0..4).map(move |row| (col, row)))
                .filter_map(|(col, row)| {
                    let semis = *KEY_VALUES.get(col * 4 + row)?;
                    let cx = x0 + (col as f32 - scroll) * step;
                    let y0 = 20.0 + row as f32 * 35.0;
                    Some((col * 4 + row, semis, low.r(cx, y0, cx + col_w, y0 + 30.0)))
                })
                .collect(),
        };
        {
            for (kid, semis, b) in shown {
                let hit = b.intersect(area);
                if hit.width() < 1.0 {
                    continue;
                }
                let tip = match semis {
                    0.0 => "Set the key to the original key",
                    s if s > 0.0 => "Raise the key in a unit of semitone",
                    _ => "Lower the key in a unit of semitone",
                };
                let resp = ui.interact(hit, ui.scope_id().with(("key", kid)), Sense::click()).on_hover_text(tip);
                let down = resp.is_pointer_button_down_on();
                if let Some(h) = cue {
                    if resp.hovered() && ui.input(|inp| inp.pointer.primary_pressed()) {
                        self.perf.decks[i].key_sync = false;
                        e().set(&c.p.pitch_adjust, semis);
                        press(&c.p.hotcues[h].gotoandplay, true);
                        press(&c.p.hotcues[h].gotoandplay, false);
                    }
                }
                let lit = cue.is_some() && down;
                p.rect_filled(b, 1.5, if lit { fill } else if resp.hovered() { Color32::from_gray(0x1e) } else { PAD_BG });
                let label = if semis == 0.0 { "0".to_string() } else { format!("{semis:+}") };
                p.text(b.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(15.0 * ls), if lit { Color32::BLACK } else if cue.is_none() { Color32::from_gray(0x5a) } else { Color32::WHITE });
            }
        }
    }

    /// The memory cues (and memory loops) of deck `i`'s track, by time.
    fn memory_cues(&self, i: usize) -> Vec<Cue> {
        let mut v: Vec<Cue> = self.perf.decks[i].track.and_then(|id| self.lib.track(id)).map(|t| t.cues.iter().filter(|c| c.hot_cue == 0).cloned().collect()).unwrap_or_default();
        v.sort_by_key(|c| c.time_ms);
        v
    }

    /// MEMORY: a memory cue at the position (snapped with quantize), or a memory loop of
    /// the loop that plays.
    fn set_memory_cue(&mut self, i: usize) {
        let d = &self.perf.decks[i];
        let (Some(id), true) = (d.track, d.player.is_ready()) else { return };
        let c = d.c();
        let mut at = d.player.position_s();
        let snap = e().master.quantize.snap.get();
        if c.quantize.get_bool() && snap > 0.0 {
            if let Some(a) = self.analysis_for(id) {
                at = a.snap_to_part(at * 1000.0, snap).max(0.0) / 1000.0;
            }
        }
        let mut cue = Cue::point(0, (at * 1000.0).round() as u32);
        if let Some((a, b, true)) = self.perf.decks[i].player.loop_marks() {
            cue.time_ms = (a * 1000.0).round() as u32;
            cue.loop_end_ms = Some((b * 1000.0).round() as u32);
        }
        if let Some(t) = self.lib.track_mut(id) {
            if t.cues.iter().any(|x| x.hot_cue == 0 && x.time_ms == cue.time_ms) {
                return;
            }
            t.cues.push(cue);
            t.cues.sort_by_key(|c| (c.hot_cue == 0, c.hot_cue, c.time_ms));
        }
        self.save();
    }

    /// CALL: the memory cue becomes the cue point and the deck goes there; a memory loop is
    /// set and plays.
    pub(crate) fn call_memory_cue(&mut self, i: usize, cue: &Cue) {
        if self.prefs.settings.controller.memory_lock && self.perf.decks[i].player.is_playing() {
            self.status = "Memory Cue Call Lock is on (Preferences › Controller › Deck).".into();
            return;
        }
        let d = &mut self.perf.decks[i];
        let t = f64::from(cue.time_ms) / 1000.0;
        d.cue_point = t;
        d.player.seek(t);
        if let Some(e) = cue.loop_end_ms {
            d.player.set_loop(Some((t, f64::from(e) / 1000.0)));
        }
    }

    fn edit_memory_cue(&mut self, i: usize, f: impl FnOnce(&mut Vec<Cue>)) {
        let Some(id) = self.perf.decks[i].track else { return };
        if let Some(t) = self.lib.track_mut(id) {
            f(&mut t.cues);
        }
        self.save();
    }

    /// rekordbox's MEMORY CUE panel in place of the pads: ten cells, five rows in two
    /// columns (down the left, then the right), each the time of a memory cue or loop; a click
    /// calls it, a right or double click writes its comment, the ball sets its colour, ✕ on
    /// hover deletes it. MEMORY sits at the
    /// far end from the pad mode. The wheel scrolls by a column when there are more.
    fn memory_panel(&mut self, ui: &mut egui::Ui, low: &Grid, i: usize, (x0, x1): (f32, f32), right: bool) {
        let ls = low.s();
        let cues = self.memory_cues(i);
        let id = self.perf.decks[i].track;
        let place = egui::Id::unique(("deck-cues", i));
        let n = cues.len();
        // The first cell shown; it moves by a whole column.
        let last_top = n.saturating_sub(MEM_CELLS).div_ceil(MEM_PER_COL) * MEM_PER_COL;
        let top = self.perf.decks[i].mem_top.min(last_top) / MEM_PER_COL * MEM_PER_COL;
        self.perf.decks[i].mem_top = top;
        let list = low.r(x0, 20.0, x1, 150.0);
        if ui.rect_contains_pointer(list) {
            let dy: f32 = ui.input(|inp| inp.raw.events.iter().map(|e| if let egui::Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 }).sum());
            if dy != 0.0 {
                let d = &mut self.perf.decks[i];
                d.mem_top = if dy < 0.0 { (d.mem_top + MEM_PER_COL).min(last_top) } else { d.mem_top.saturating_sub(MEM_PER_COL) };
            }
        }
        let col_w = (x1 - x0 - 4.0) / 2.0;
        let mut call = None;
        let mut delete = None;
        let mut active = None;
        let mut edit = None;
        for k in 0..MEM_CELLS {
            let (cx, cy) = (x0 + (k / MEM_PER_COL) as f32 * (col_w + 4.0), 20.0 + (k % MEM_PER_COL) as f32 * 28.0);
            let b = low.r(cx, cy, cx + col_w, cy + 25.4);
            ui.painter().rect_filled(b, 1.5, PAD_BG);
            let Some(cue) = cues.get(top + k) else { continue };
            let resp = ui.interact(b, ui.scope_id().with(("mem-cell", cue.time_ms)), Sense::click());
            // The start time in white; a loop adds rekordbox's loop icon after it, orange, red
            // when it is the active loop, and a click on it sets (or clears) that.
            let time = format!("{:02}:{:02}:{:03}", cue.time_ms / 60_000, cue.time_ms / 1000 % 60, cue.time_ms % 1000);
            let font = egui::FontId::proportional(15.0 * ls);
            let mut tr = ui.painter().text(Pos2::new(b.left() + 30.0 * ls, b.center().y), egui::Align2::LEFT_CENTER, time, font.clone(), Color32::WHITE);
            if cue.loop_end_ms.is_some() {
                let ir = Rect::from_center_size(Pos2::new(tr.right() + 21.0 * ls, b.center().y), Vec2::new(22.0 * ls, 20.0 * ls));
                let iresp = ui.interact(ir, ui.scope_id().with(("mem-active", cue.time_ms)), Sense::click()).on_hover_text("Set Active Loop");
                loop_icon(ui.painter(), ir.center(), 7.0 * ls, if cue.active_loop { RED } else { LOOP });
                if iresp.clicked() {
                    active = Some(cue.time_ms);
                    continue;
                }
                tr = tr.union(ir);
            }
            let del = Rect::from_center_size(Pos2::new(b.right() - 14.0 * ls, b.center().y), Vec2::splat(16.0 * ls));
            let cr = Rect::from_min_max(Pos2::new(tr.right() + 14.0 * ls, b.top()), Pos2::new(del.left() - 4.0, b.bottom()));
            let editing = self.writing_cue(place, id, cue);
            if editing {
                self.cue_comment(ui, cr.shrink2(Vec2::new(0.0, 2.0)));
            } else if !cue.comment.is_empty() {
                ui.painter().with_clip_rect(cr).text(Pos2::new(cr.left(), cr.center().y), egui::Align2::LEFT_CENTER, &cue.comment, font, Color32::from_gray(0xa0));
            }
            if ui.rect_contains_pointer(b) && !editing {
                let dresp = ui.interact(del, ui.scope_id().with(("mem-del", cue.time_ms)), Sense::click()).on_hover_text("Delete Memory Cue(Loop)");
                let (o, r) = (del.center(), 4.0 * ls);
                let st = Stroke::new(1.5, if dresp.hovered() { Color32::WHITE } else { Color32::from_gray(0x90) });
                ui.painter().line_segment([o + Vec2::new(-r, -r), o + Vec2::new(r, r)], st);
                ui.painter().line_segment([o + Vec2::new(-r, r), o + Vec2::new(r, -r)], st);
                if dresp.clicked() {
                    delete = Some(cue.time_ms);
                    continue;
                }
            }
            if let Some(e) = crate::cue_menu::memory_ball(ui, Pos2::new(b.left() + 14.0 * ls, b.center().y), 5.0 * ls, ("mem-ball", cue.time_ms), cue.color) {
                edit = Some((cue.clone(), e));
            }
            if resp.double_clicked() || resp.secondary_clicked() {
                edit = Some((cue.clone(), CueEdit::Comment));
            } else if resp.clicked() {
                call = Some(cue.clone());
            }
            resp.on_hover_text(if cue.loop_end_ms.is_some() { "Call Memory Cue(Loop) — right-click to add comments" } else { "Call Memory Cue — right-click to add comments" });
        }
        // MEMORY, at the far end from the pad mode.
        let (bx0, bx1) = if right { (x0, x0 + 120.0) } else { (x1 - 120.0, x1) };
        if flat(ui, low.r(bx0, 174.0, bx1, 203.0), ui.scope_id().with("mem-set"), &["MEMORY"], false, Look::Fill, 13.0 * ls).on_hover_text("Set Memory Cue(Loop)").clicked() {
            self.set_memory_cue(i);
        }
        if let Some(c) = call {
            self.call_memory_cue(i, &c);
        }
        if let Some(t) = delete {
            self.edit_memory_cue(i, |cues| cues.retain(|c| !(c.hot_cue == 0 && c.time_ms == t)));
        }
        if let Some(t) = active {
            self.edit_memory_cue(i, |cues| rekordcraft_core::anlz::toggle_active_loop(cues, 0, t));
        }
        if let Some((cue, e)) = edit {
            self.edit_cue(place, id, &cue, e);
        }
    }

    /// Load a track into Performance deck `n` (1–4).
    /// Load a track into deck `n`; false when it cannot be: not in the library, or the deck
    /// plays and Eject/Load Lock is on.
    pub fn perf_load(&mut self, n: u8, id: u32) -> bool {
        self.list_focus = false;
        let Some(t) = self.lib.track(id) else { return false };
        let path = t.path.clone();
        let analyzed = t.analyzed;
        let i = usize::from(n.clamp(1, 4) - 1);
        if self.load_locked(i as u8 + 1) {
            return false;
        }
        let list = if self.prefs.settings.controller.continuous { self.visible_tracks() } else { Vec::new() };
        let ctx = self.ctx.clone();
        let a = self.analysis_for(id);
        let cue = self.auto_cue_point(n, id, a.as_deref());
        let d = &mut self.perf.decks[i];
        // Loading over a playing deck replaces its track, as in rekordbox.
        d.coast = None;
        d.player.load(id, path.clone(), ctx);
        if d.track != Some(id) {
            self.perf.last_loaded = Some(id);
            self.perf.replaced = d.track.map(|t| (i as u8 + 1, t));
        }
        d.reset_for_track(id);
        d.cue_point = cue;
        d.list = list;
        if self.prefs.settings.stems.reset {
            for m in &d.c().stem_mute {
                e().set(m, 0.0);
            }
        }
        if a.is_none() && !analyzed {
            self.analyze(vec![id]);
        } else if a.as_ref().is_some_and(|a| a.three_band.is_empty() || a.wave < rekordcraft_core::analysis::WAVE) {
            self.jobs.three_band(id, path);
        }
        true
    }

    /// Whether deck `n` (from 1) keeps its track: Eject/Load Lock, while it plays.
    fn load_locked(&mut self, n: u8) -> bool {
        let p = &self.perf.decks[usize::from(n) - 1].player;
        let locked = self.prefs.settings.controller.load_lock && p.is_ready() && p.is_playing();
        if locked {
            self.status = format!("Deck {n} is playing and Eject/Load Lock is on (Preferences › Controller › Deck).");
        }
        locked
    }

    /// A track dropped on deck `n`'s enlarged waveform lane loads into that deck.
    fn perf_lane_drop(&mut self, ui: &mut egui::Ui, lane: Rect, n: u8) {
        self.sequence_drop(ui, lane, n);
        let over = ui.input(|i| i.pointer.hover_pos().is_some_and(|p| lane.contains(p)));
        if !over || !crate::dragging_loadable(ui.ctx()) {
            return;
        }
        ui.painter().rect_stroke(lane.shrink(1.0), 0.0, Stroke::new(2.0, theme::ACCENT), egui::StrokeKind::Inside);
        if ui.input(|i| i.pointer.any_released()) {
            if let Some(id) = self.take_loadable(ui.ctx()) {
                self.perf.focus = n;
                self.perf_load(n, id);
            }
        }
    }

    /// Track ids on the Performance decks (kept in the waveform cache).
    pub fn perf_tracks(&self) -> Vec<u32> {
        self.perf.decks.iter().filter_map(|d| d.track).collect()
    }

    /// Preferences › Advanced › Other › HOT CUE on the decks' hot cues in the engine, which
    /// controllers use in both modes. Every frame, whatever the mode.
    pub(crate) fn sync_hot_cue_prefs(&self) {
        // Not running yet: nothing to set, and the engine is not started for it.
        if !crate::audio::engine_running() {
            return;
        }
        let (gate, smart) = (self.prefs.settings.gate_cue as u8 as f64, self.prefs.settings.smart_cue as u8 as f64);
        for i in 0..4 {
            let c = e().deck(rekordcraft_engine::Channel::Deck(i as u8 + 1));
            if c.p.gate_cue.get() != gate {
                e().set(&c.p.gate_cue, gate);
            }
            if c.p.smart_cue.get() != smart {
                e().set(&c.p.smart_cue, smart);
            }
        }
    }

    /// Per frame: the sampler, MIX POINT LINK, the decks, instant doubles.
    pub(crate) fn perf_tick(&mut self, ui: &egui::Ui) {
        self.sampler_tick(ui.ctx());
        self.mpl_tick(ui.ctx());
        self.link_tick(ui.ctx());
        release_fx_tick(ui.ctx(), false);
        self.perf_decks_tick(f64::from(ui.input(|i| i.stable_dt).min(0.1)));
        self.groove_tick(ui.ctx());
        self.merge_tick(ui.ctx());
        self.single_tick(ui.ctx());
        // Instant doubles that are loaded take their source's place, now, so they play in step.
        for i in 0..4 {
            let Some(src) = self.perf.decks[i].clone_from else { continue };
            if !self.perf.decks[i].player.is_ready() {
                continue;
            }
            self.perf.decks[i].clone_from = None;
            if self.perf.decks[src].track != self.perf.decks[i].track {
                continue;
            }
            self.copy_deck_state(src, i);
        }
        self.update_recording_status();
    }

    /// For each deck: finished loads, the grid and cues to the engine, cue changes back to the
    /// library, play history (`dt`: seconds since the last time).
    pub(crate) fn perf_decks_tick(&mut self, dt: f64) {
        self.stem_order_tick();
        for i in 0..4 {
            if let Some(err) = self.perf.decks[i].player.poll() {
                self.status = format!("Could not play track: {err}");
                // Continuous Playing goes past a file that does not open.
                if std::mem::take(&mut self.perf.decks[i].autoplay) && self.prefs.settings.controller.continuous {
                    self.play_next(i);
                }
            }
            self.continuous_tick(i);
            self.auto_gain_tick(i);
            self.stems_tick(i);
            self.slicer_tick(i);
            let Some(id) = self.perf.decks[i].track else { continue };
            let a = self.analysis_for(id);
            let d = &mut self.perf.decks[i];
            if let Some(a) = a.as_ref().filter(|_| d.player.is_ready()) {
                let sig = (a.beats.len(), a.beats.iter().map(|b| u64::from(b.time_ms) * 8 + u64::from(b.number)).sum());
                d.player.set_grid(sig, a.grid_bpm(), || a.beats.iter().map(|b| (f64::from(b.time_ms) / 1000.0, b.number == 1)).collect());
            }
            // GRID EDIT's metronome clicks on this deck's beats.
            let msig = match (d.grid.metronome && d.player.is_ready(), a.as_ref()) {
                (true, Some(a)) => Some((id, a.beats.len(), a.beats.iter().map(|b| u64::from(b.time_ms) * u64::from(b.number)).sum())),
                _ => None,
            };
            if msig != d.grid.metro_sig {
                let beats: Vec<(f64, bool)> = match (msig, a.as_ref()) {
                    (Some(_), Some(a)) => a.beats.iter().map(|b| (f64::from(b.time_ms) / 1000.0, b.number == 1)).collect(),
                    _ => Vec::new(),
                };
                d.player.set_metronome(&beats);
                d.grid.metro_sig = msig;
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
            if d.autoplay && d.player.is_ready() {
                d.autoplay = false;
                d.player.set_playing(true);
            }
            self.scratch_tick(i);
            let d = &mut self.perf.decks[i];
            if d.count_play(d.player.is_playing(), dt, self.prefs.settings.played_time) {
                self.played.insert(id);
                self.lib.record_play(id);
                self.save();
            }
        }
        self.automix_tick();
    }

    /// INSTANT DOUBLES: deck `to` takes deck `from`'s playback and settings (rekordbox:
    /// position, loop, tempo, key shift, slip, quantize, pad mode; playing if it plays).
    pub(crate) fn copy_deck_state(&mut self, from: usize, to: usize) {
        let (a, b) = (self.perf.decks[from].c(), self.perf.decks[to].c());
        for (x, y) in [(&a.rate, &b.rate), (&a.keylock, &b.keylock), (&a.p.pitch_adjust, &b.p.pitch_adjust), (&a.quantize, &b.quantize), (&a.p.slip_enabled, &b.p.slip_enabled)] {
            e().set(y, x.get());
        }
        let at = self.perf.decks[from].player.position_s();
        self.perf.decks[to].player.seek(at);
        e().set(&b.loop_start, a.loop_start.get());
        e().set(&b.loop_end, a.loop_end.get());
        e().set(&b.loop_enabled, a.loop_enabled.get());
        self.perf.decks[to].player.set_playing(self.perf.decks[from].player.is_playing());
        let (mode, page, slicer) = (self.perf.decks[from].pad_mode, self.perf.decks[from].pad_page, self.perf.decks[from].slicer);
        let d = &mut self.perf.decks[to];
        d.pad_mode = mode;
        d.pad_page = page;
        d.slicer = Slicer { from: None, start: None, sent: d.slicer.sent, held: false, ..slicer };
    }

    fn update_recording_status(&mut self) {
        // ToggleRecording is already handled by controller_action.
        if let Some(s) = e().controls.find("[Recording]", "status") {
            // Mixxx's values: 1 waits for the first sound.
            s.publish(self.perf.recorder.as_ref().map_or(if self.perf.line.starting() { 1.0 } else { 0.0 }, |r| if r.is_waiting() { 1.0 } else { 2.0 }));
        }
    }

    /// What can be recorded: the mix, a channel, and pairs of the chosen input from
    /// [`linein::FIRST`] on.
    pub(crate) fn record_sources(&self) -> Vec<(u8, String)> {
        let decks = if self.perf_four() && self.performance() { 4 } else { 2 };
        std::iter::once((0, "Master Out".to_string()))
            .chain((1..=decks).map(|n| (n, format!("Deck {n}"))))
            .chain(std::iter::once((5, "Sampler".to_string())).filter(|_| self.performance()))
            .chain(self.line_sources())
            .collect()
    }

    /// What a recording takes now: the chosen source, or the master when this mode lacks it.
    fn record_source(&self) -> (u8, String) {
        let selected = self.prefs.settings.record_source;
        let mut sources = self.record_sources();
        let k = sources.iter().position(|(n, _)| *n == selected).unwrap_or(0);
        sources.swap_remove(k)
    }

    /// The Rec panel names its source with a controller connected, as rekordbox, and whenever
    /// it is not the master: a recording of one deck must not pass for one of the mix.
    pub(crate) fn shows_record_source(&self) -> bool {
        self.ctl.manager.as_ref().is_some_and(|m| m.any_open()) || self.record_source().0 != 0
    }

    pub fn toggle_recording(&mut self) {
        let (source, source_name) = self.record_source();
        let mut from = audio::Tap::Engine;
        if self.perf.recorder.is_none() {
            if source >= linein::FIRST {
                // Pressed again while the input opens: never mind.
                let Some(line) = self.line_for_recording() else { return };
                from = audio::Tap::Line(line);
            } else {
                e().set_record_source(source);
            }
        }
        match self.perf.recorder.take() {
            Some(r) => match r.stop() {
                Ok(Some(take)) => self.recording_ended(take),
                Ok(None) => self.status = "Nothing recorded: no sound was detected".into(),
                Err(err) => self.status = format!("Recording issue: {err}"),
            },
            None => match audio::Recorder::start(&self.prefs.settings.recordings_dir(), &self.prefs.settings.recording, from) {
                Ok(r) => {
                    self.status = if r.is_waiting() {
                        format!("Recording of {source_name} starts with the first sound")
                    } else {
                        format!("Recording {source_name} to {}", r.path.display())
                    };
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

    /// Zoom all enlarged waveforms: the seconds shown times `factor`; 0 resets them.
    fn zoom_waves(&mut self, factor: f32) {
        for d in &mut self.perf.decks {
            d.visible_s = if factor == 0.0 { 8.0 } else { (d.visible_s * factor).clamp(1.0, 64.0) };
        }
    }

    /// The Performance panel, laid out as rekordbox's 2Deck / 4Deck Horizontal: the CFX row,
    /// the enlarged waveforms, decks either side of the mixer and the headphones / crossfader /
    /// master row. Sizes were measured on rekordbox's screen and scale with the window width.
    pub fn perf_panel(&mut self, ui: &mut egui::Ui) {
        let external = self.external_mixer();
        self.perf_tick(ui);
        self.key_sync();
        self.stem_fx_force();
        let stem_on = self.prefs.settings.stems.shown();
        let four = self.perf_four();
        let st = &self.prefs.settings;
        let four_order = wave_order(self.perf_vertical(), st.wave_order_custom, st.wave_order_h, st.wave_order_v);
        let order: &[u8] = if four { &four_order } else { &[1, 2] };
        let w = ui.available_width();
        let u = w / 1383.0;
        let sz = self.perf_sizes(w);
        let (fx_h, cfx_h, wave_h, bottom_h, mixer_w, deck_w, deck_h) = (sz.fx_h, sz.cfx_h, sz.wave_h, sz.bottom_h, sz.mixer_w, sz.deck_w, sz.deck_h);
        let rows = if four { 2.0 } else { 1.0 };
        let sampler_h = sz.sampler_h;
        let total = fx_h + cfx_h + sz.mfx_h + wave_h + deck_h * rows + bottom_h + sampler_h;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, total), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, Color32::BLACK);

        let fx = Rect::from_min_size(rect.min, Vec2::new(w, fx_h));
        if fx_h > 0.0 {
            let opts = self.release_opts();
            ui.push_id("perf-fx", |ui| fx_rows(ui, fx, u, stem_on, opts, external));
        }
        let cfx = Rect::from_min_size(Pos2::new(rect.left(), fx.bottom()), Vec2::new(w, cfx_h));
        if cfx_h > 0.0 {
            let ctl_locked = !self.ctl.manager.as_ref().is_some_and(|m| m.any_open());
            let cfx_prefs = &mut self.prefs.perf_cfx;
            ui.push_id("perf-cfx", |ui| cfx_bar(ui, cfx, u, cfx_prefs, ctl_locked, stem_on));
            if external {
                self.outside(ui, cfx, "cfx", "Invalid operation. CFX panel cannot be used in External Mixer mode.");
            }
        }

        if stem_on && fx_h + cfx_h > 0.0 {
            // STEM FX, over the right end of both rows.
            let r = Rect::from_min_max(rect.min, Pos2::new(rect.right(), cfx.bottom()));
            ui.push_id("perf-stem-fx", |ui| self.stem_fx_panel(ui, r, u, fx_h > 0.0));
        }

        let mfx = Rect::from_min_size(Pos2::new(rect.left(), cfx.bottom()), Vec2::new(w, sz.mfx_h));
        if sz.mfx_h > 0.0 {
            ui.push_id("perf-mfx", |ui| self.merge_panel(ui, mfx, u));
            if external {
                self.outside(ui, mfx, "mfx", "MERGE FX cannot be used in External Mixer mode.");
            }
        }

        // Enlarged waveforms, one lane per deck, with the zoom tools on the left.
        let waves = Rect::from_min_size(Pos2::new(rect.left(), mfx.bottom()), Vec2::new(w, wave_h));
        if self.mpl_shown() && wave_h > 0.0 {
            ui.push_id("perf-mpl", |ui| self.mpl_panel(ui, waves, u, order));
        } else if wave_h > 0.0 {
            // As rekordbox's, the lanes take the whole width (the playhead in the middle of the
            // window) and the tools sit over their left end.
            let tools = Rect::from_min_size(waves.min, Vec2::new(24.0 * u, wave_h));
            let lane_h = wave_h / order.len() as f32;
            for (k, n) in order.iter().enumerate() {
                let r = Rect::from_min_max(Pos2::new(waves.left(), waves.top() + lane_h * k as f32), Pos2::new(waves.right(), waves.top() + lane_h * (k + 1) as f32 - 1.0));
                ui.push_id(("perf-wave", *n), |ui| self.perf_wave(ui, r, *n));
                self.perf_lane_drop(ui, r, *n);
            }
            self.wave_tools(ui, tools, u, order);
        }

        // Decks and the mixer: 1 | mixer | 2, with 3 under 1 and 4 under 2.
        let top = waves.bottom();
        let mut mixer = Rect::from_min_size(Pos2::new(rect.left() + deck_w, top), Vec2::new(mixer_w, deck_h * rows));
        if self.perf_vertical() {
            // The column between the decks: the waveforms run down its top (all of it with the
            // mixer hidden), the mixer under them.
            let vh = if self.prefs.perf_hide_mixer { mixer.height() } else { sz.vwave_h };
            let vw = Rect::from_min_size(mixer.min, Vec2::new(mixer_w, vh));
            ui.push_id("perf-vwaves", |ui| self.perf_vwaves(ui, vw, u, order));
            mixer.min.y += vh;
        }
        for &n in order {
            let x = if n % 2 == 1 { rect.left() } else { mixer.right() };
            let y = top + if n >= 3 { deck_h } else { 0.0 };
            let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(deck_w, deck_h));
            let (r, groove) = r.split_top_bottom_at_y(r.bottom() - sz.groove_h);
            ui.push_id(("perf-deck", n), |ui| self.perf_deck(ui, r, n, sz.stem_h));
            self.sequence_drop(ui, r, n);
            if sz.groove_h > 0.0 {
                ui.push_id(("perf-groove", n), |ui| self.groove_panel(ui, groove, usize::from(n - 1)));
            }
        }
        let show_mixer = mixer_w > 0.0 && !(self.perf_vertical() && self.prefs.perf_hide_mixer) && !self.perf_browse();
        if show_mixer {
            let locked = external || !self.ctl.manager.as_ref().is_some_and(|m| m.any_open());
            let vertical = self.perf_vertical();
            let rows = if four { 2.0 } else { 1.0 };
            let stem = self.prefs.settings.stems.enabled.then_some(StemStrip { four: self.prefs.settings.stems.four, inst_first: self.perf.stem_order.iso_inst_first, shown: stem_on, extra: (sz.stem_h + sz.groove_h) * rows });
            ui.push_id("perf-mixer", |ui| if vertical { perf_vmixer(ui, mixer, four, locked, stem) } else { perf_mixer(ui, mixer, four, locked, stem) });
            if external {
                self.outside(ui, mixer, "mixer", USE_MIXER);
            }
        }
        let bottom = Rect::from_min_size(Pos2::new(rect.left(), mixer.bottom()), Vec2::new(w, bottom_h));
        if sampler_h > 0.0 {
            let sr = Rect::from_min_max(Pos2::new(rect.left(), bottom.bottom()), rect.max);
            ui.push_id("perf-sampler", |ui| self.sampler_panel(ui, sr, u));
        }
        let rec = !self.prefs.perf_hide_rec;
        if bottom_h > 0.0 {
            ui.push_id("perf-bottom", |ui| self.bottom_bar(ui, bottom, show_mixer.then_some(mixer), rec, u));
        }
        self.preset_window(ui.ctx());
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
        let s = self.perf_sizes(w);
        let rows = if self.perf_four() { 2.0 } else { 1.0 };
        s.fx_h + s.cfx_h + s.mfx_h + s.wave_h + s.deck_h * rows + s.bottom_h + s.sampler_h
    }

    /// The Performance panel's parts for a window width; hidden panels take no room, and the
    /// decks widen into the mixer's place.
    fn perf_sizes(&self, w: f32) -> PerfSizes {
        let four = self.perf_four();
        let u = w / 1383.0;
        if self.perf_browse() {
            // rekordbox 7's Browse, measured: decks two across with a 4-unit gap, each only its
            // header (41 units) and overview; no FX, mixer, bottom bar or waveforms.
            return PerfSizes {
                fx_h: 0.0,
                cfx_h: 0.0,
                mfx_h: 0.0,
                wave_h: 0.0,
                bottom_h: 0.0,
                sampler_h: 0.0,
                mixer_w: 4.0 * u,
                deck_w: (w - 4.0 * u) / 2.0,
                deck_h: if four { 74.0 } else { 71.5 } * u,
                vwave_h: 0.0,
                stem_h: 0.0,
                groove_h: 0.0,
            };
        }
        let slim = self.perf_slim();
        let stem_h = if self.prefs.settings.stems.shown() && !slim { stems::ROW * u } else { 0.0 };
        let groove_h = if self.groove_on() && !slim && !self.prefs.perf_hide_groove { groove::HEIGHT * u } else { 0.0 };
        let mfx_h = if self.prefs.settings.controller.merge_fx && !self.prefs.perf_hide_fx { mergefx::HEIGHT * u } else { 0.0 };
        if self.perf_vertical() {
            // rekordbox 7's Vertical layouts, measured at 1383 units across: no waveform band;
            // between the decks a column 193.5 units wide, the waveforms at its top and the
            // mixer under them.
            let col_w = 193.5 * u;
            return PerfSizes {
                fx_h: if self.prefs.perf_hide_fx { 0.0 } else { 40.0 * u },
                cfx_h: 18.0 * u,
                mfx_h,
                wave_h: if self.mpl_shown() { 188.0 * u } else { 0.0 },
                bottom_h: 30.0 * u,
                sampler_h: if self.prefs.perf_show_sampler { sampler::HEIGHT * u } else { 0.0 },
                mixer_w: col_w,
                deck_w: (w - col_w) / 2.0,
                deck_h: if four { 160.0 } else { 231.0 } * u + stem_h + groove_h,
                vwave_h: if four { 140.0 } else { 116.0 } * u,
                stem_h,
                groove_h,
            };
        }
        // Four decks: measured on rekordbox 7 in 4Deck Horizontal (its mixer 148 units across).
        let mixer_w = if self.prefs.perf_hide_mixer || slim { 0.0 } else if four { 148.0 * u } else { 85.0 * u };
        let deck_w = (w - mixer_w) / 2.0;
        // The deck keeps the height it has beside the mixer.
        let full_w = (w - if four { 148.0 } else { 85.0 } * u) / 2.0;
        // Without pads two and four decks are equally tall, as in 4Deck Vertical above its pads
        // (rekordbox 7: 91 units of the header and overview in both).
        let deck_h = if slim { 72.6 * u } else if four { full_w * 297.0 / 1258.0 } else { full_w * 383.0 / 1430.0 };
        PerfSizes {
            fx_h: if self.prefs.perf_hide_fx { 0.0 } else { 40.0 * u },
            cfx_h: 18.0 * u,
            mfx_h,
            // The MIX POINT LINK panel takes the waveforms' place and is taller.
            // rekordbox's lanes: 55 units each for two decks, 38 for four.
            wave_h: if self.mpl_shown() { 188.0 } else if four { 152.0 } else { 110.0 } * u,
            bottom_h: 30.0 * u,
            sampler_h: if self.prefs.perf_show_sampler { sampler::HEIGHT * u } else { 0.0 },
            mixer_w,
            deck_w,
            deck_h: deck_h + stem_h + groove_h,
            vwave_h: 0.0,
            stem_h,
            groove_h,
        }
    }

    /// What the waveforms' tool column shows (`Perf::wave_page`), and how many pages it has.
    fn wave_page(&self) -> (u8, u8) {
        let pages = if self.groove_on() { 3 } else { 2 };
        (self.perf.wave_page % pages, pages)
    }

    /// Zoom in, reset and zoom out for all enlarged waveforms; the arrows lead to CAPTURE and
    /// DRUM CAPTURE.
    fn wave_tools(&mut self, ui: &mut egui::Ui, r: Rect, u: f32, order: &[u8]) {
        let (page, pages) = self.wave_page();
        let cx = r.center().x;
        // rekordbox's ^ and v at the ends and < by RST.
        for (y, up) in [(8.0, true), (r.height() / u - 8.0, false)] {
            let c = Pos2::new(cx, r.top() + y * u);
            let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(14.0 * u)), ui.scope_id().with(("wave-arrow", up)), Sense::click());
            let col = if resp.hovered() { Color32::WHITE } else { DIM_TEXT };
            let h = 3.0 * u;
            let d = if up { -1.0 } else { 1.0 };
            ui.painter().line_segment([c + Vec2::new(-h, -d * h * 0.5), c + Vec2::new(0.0, d * h * 0.5)], Stroke::new(1.2, col));
            ui.painter().line_segment([c + Vec2::new(0.0, d * h * 0.5), c + Vec2::new(h, -d * h * 0.5)], Stroke::new(1.2, col));
            if resp.on_hover_text(if pages == 3 { "Zoom / Matching, CAPTURE / DRUM CAPTURE" } else { "Zoom / Matching, CAPTURE" }).clicked() {
                self.perf.wave_page = (page + if up { pages - 1 } else { 1 }) % pages;
            }
        }
        {
            let c = Pos2::new(r.right() - 3.0 * u, r.top() + 52.0 * u);
            let b = Rect::from_center_size(c, Vec2::new(5.5 * u, 12.0 * u));
            let resp = ui.interact(b, ui.scope_id().with("wave-side"), Sense::click());
            ui.painter().rect_filled(b, 1.0, Color32::from_gray(0x2a));
            chevron(ui.painter(), c, 2.5 * u, page == 1, if resp.hovered() { Color32::WHITE } else { DIM_TEXT });
            if resp.on_hover_text(if page == 1 { "Zoom" } else { "Matching, CAPTURE" }).clicked() {
                self.perf.wave_page = u8::from(page != 1);
            }
        }
        if page == 1 {
            // Matching is for two decks only.
            let d = if self.perf_four() { 0.0 } else { 11.0 * u };
            if d > 0.0 {
                self.matching_button(ui, Pos2::new(cx - 2.0 * u, r.center().y - d), u);
            }
            self.capture_button(ui, Pos2::new(cx - 2.0 * u, r.center().y + d), u);
            return;
        }
        if page == 2 {
            let lane = r.height() / order.len() as f32;
            let decks: Vec<_> = order.iter().enumerate().map(|(k, n)| (*n, Pos2::new(cx, r.top() + lane * (k as f32 + 0.5)))).collect();
            self.capture_tools(ui, &decks, Pos2::new(cx - 2.0 * u, r.center().y), u);
            return;
        }
        let items: [(f32, &str, f32); 3] = [(30.0, "+", 0.5), (52.0, "RST", 0.0), (75.0, "-", 2.0)];
        for (y, label, factor) in items {
            let c = Pos2::new(cx, r.top() + y * u);
            let hit = Rect::from_center_size(c, Vec2::splat(18.0 * u));
            let resp = ui.interact(hit, ui.scope_id().with(("zoom", label)), Sense::click());
            let col = if resp.hovered() { Color32::WHITE } else { DIM_TEXT };
            if label == "RST" {
                ui.painter().text(c - Vec2::new(4.0 * u, 0.0), egui::Align2::CENTER_CENTER, label, theme::bold(6.5 * u), col);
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
                self.zoom_waves(factor);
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
        let clicks = self.prefs.click_wave_cue;
        let capture = self.capture_range(i);
        let cut = self.cut_on(i);
        let fade = self.automix_range(i);
        let d = &mut self.perf.decks[i];
        let pos = d.player.scrub_target().unwrap_or_else(|| d.player.position_s());
        let looping = d.player.loop_marks();
        let cue_point = id.map(|_| d.cue_point);
        let wave = d.player.wave.clone().filter(|_| d.player.track_id == id);
        // STEMS: the parts that sound.
        let (drawn, wave) = match d.sounding.as_mut().filter(|_| wave.is_some()) {
            Some(s) => (a.as_ref().map(|a| s.over(a)), Some(s.wave.clone())),
            None => (a.clone(), wave),
        };
        // The zoom is in real time, as rekordbox's: faster, more of the track fits and the
        // beats come closer.
        let speed = d.c().rate_ratio.get();
        let speed = if speed.is_finite() && speed > 0.0 { speed as f32 } else { 1.0 };
        // The vocals, over the waveform (Preferences › View › Layout › Vocal).
        let area = match a.as_deref().filter(|a| self.prefs.settings.vocal_enlarged && waveform::has_vocal(Some(a))) {
            Some(a) => {
                let (strip, rest) = area.split_top_bottom_at_y(area.top() + waveform::VOCAL_H);
                let half = f64::from(d.visible_s * speed) / 2.0;
                waveform::vocal_strip(ui.painter(), strip, a, pos - half, pos + half);
                rest
            }
            None => area,
        };
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(area));
        let input = waveform::detail(
            &mut c,
            area.size(),
            drawn.as_deref(),
            pos,
            d.visible_s * speed,
            &cues,
            cue_point,
            looping,
            color,
            &waveform::GridView { editing: false, marker: None, area: None, count, phrases: false, perf: true, at: 0.5, still: None, no_beats: false, clicks },
            wave.as_deref(),
        );
        // On top: ACTIVE CENSOR's sections, and SLICER's range as a cyan band of
        // eight numbered slices (the one playing brighter), as rekordbox's.
        if d.player.is_ready() {
            let px_per_s = area.width() / (d.visible_s * speed);
            let x_of = |t: f64| area.left() + area.width() * 0.5 + ((t - pos) as f32) * px_per_s;
            let p = ui.painter().with_clip_rect(area);
            if let Some((t0, t1)) = fade {
                automix::band(&p, Rect::from_min_max(Pos2::new(x_of(t0), area.top()), Pos2::new(x_of(t1), area.bottom())));
            }
            if let Some((t0, t1)) = capture {
                groove::capture_band(&p, Rect::from_min_max(Pos2::new(x_of(t0), area.top() + 2.0), Pos2::new(x_of(t1), area.bottom() - 2.0)));
            }
            d.censor.marks(id.and_then(|t| self.prefs.perf_censor.get(&t)).map_or(&[], |c| &c.sections), &p, area, &x_of);
            if let Some(cut) = &cut {
                capture::layer(ui, n, area, cut, false, |t0, t1| Rect::from_min_max(Pos2::new(x_of(t0), area.top()), Pos2::new(x_of(t1), area.bottom())));
            } else if d.pad_mode == PadMode::Slicer {
                if let (Some(st), Some(an)) = (d.slicer.start, a.as_deref()) {
                    let per = (d.slicer.beats / 8).max(1);
                    let t = |k: usize| an.beats.get(k).map(|b| f64::from(b.time_ms) / 1000.0);
                    let band_h = 14.0f32.min(area.height() * 0.15);
                    for k in 0..8 {
                        let (Some(t0), Some(t1)) = (t(st + k * per), t(st + (k + 1) * per)) else { break };
                        let (x0, x1) = (x_of(t0), x_of(t1));
                        let now = pos >= t0 && pos < t1;
                        let cyan = Color32::from_rgb(0x30, 0xc8, 0xe8);
                        p.rect_filled(Rect::from_min_max(Pos2::new(x0, area.top()), Pos2::new(x1, area.bottom())), 0.0, cyan.gamma_multiply(if now { 0.22 } else { 0.08 }));
                        let band = Rect::from_min_max(Pos2::new(x0 + 0.5, area.bottom() - band_h), Pos2::new(x1 - 0.5, area.bottom()));
                        p.rect_filled(band, 0.0, if now { cyan } else { cyan.gamma_multiply(0.55) });
                        p.text(band.center(), egui::Align2::CENTER_CENTER, (k + 1).to_string(), egui::FontId::proportional(band_h * 0.8), Color32::BLACK);
                    }
                }
            }
        }
        let dur = d.player.duration_s();
        wave_cue(ui, n, &d.c().cue_default, matches!(input, DetailInput::RightPressed | DetailInput::RightHeld));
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
            DetailInput::Click if d.player.is_ready() => play_pause(&d.c().play),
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

    /// The Vertical layouts' waveforms: a lane per deck running top to bottom (2 decks: the
    /// column's halves; 4: lanes 3 1 2 4 over the mixer's strips), a bar counter under each,
    /// and rekordbox's < zoom RST zoom > and ^ along the top. Measured on rekordbox 7 in a
    /// column 192 points across.
    fn perf_vwaves(&mut self, ui: &mut egui::Ui, r: Rect, u: f32, order: &[u8]) {
        let four = self.perf_four();
        let s = r.width() / 192.0;
        let at = |x: f32, y: f32| Pos2::new(r.left() + x * s, r.top() + y * s);
        ui.painter().rect_filled(r, 0.0, Color32::BLACK);
        // Lane top, bottom and the counter's line; the playhead is the lanes' middle.
        let (y0, y1, count_y) = if four { (13.0, 126.0, 131.0) } else { (0.0, 101.0, 107.0) };
        // Seconds on screen per second of the horizontal close-up's zoom (rekordbox shows
        // 2 s down a two-deck lane, 4.1 s down a four-deck one, at its default zoom).
        let k = if four { 0.516 } else { 0.25 };
        let lanes: Vec<(u8, f32, f32)> = if four {
            order.iter().enumerate().map(|(j, n)| (*n, 26.5 + 47.2 * j as f32 - 21.0, 26.5 + 47.2 * j as f32 + 21.0)).collect()
        } else {
            vec![(1, 2.5, 95.5), (2, 97.5, 189.5)]
        };
        let color = self.prefs.wave_color();
        let count = self.prefs.beat_count;
        let clicks = self.prefs.click_wave_cue;
        if four {
            // The lane numbers, dim, under the tools (rekordbox's).
            for (n, x0, x1) in &lanes {
                ui.painter().text(at((x0 + x1) / 2.0, 7.6), egui::Align2::CENTER_CENTER, n.to_string(), theme::bold(11.0 * s), Color32::from_gray(0x1c));
            }
        }
        for &(n, x0, x1) in &lanes {
            if !order.contains(&n) {
                continue;
            }
            self.perf_lane_drop(ui, Rect::from_min_max(at(x0, y0), at(x1, y1)), n);
            let i = usize::from(n - 1);
            let id = self.perf.decks[i].track;
            let a = id.and_then(|id| self.analysis_for(id));
            let cues = id.and_then(|id| self.lib.track(id)).map(|t| t.cues.clone()).unwrap_or_default();
            let fade = self.automix_range(i);
            let capture = self.capture_range(i);
            let cut = self.cut_on(i);
            let d = &mut self.perf.decks[i];
            let pos = d.player.scrub_target().unwrap_or_else(|| d.player.position_s());
            let speed = d.c().rate_ratio.get();
            let speed = if speed.is_finite() && speed > 0.0 { speed as f32 } else { 1.0 };
            let lane = Rect::from_min_max(at(x0, y0), at(x1, y1));
            let looping = d.player.loop_marks();
            let cue_point = id.map(|_| d.cue_point);
            let drawn = match d.sounding.as_mut() {
                Some(s) => a.as_ref().map(|a| s.over(a)),
                None => a.clone(),
            };
            let input = waveform::vertical(ui, lane, ui.scope_id().with(("vlane", n)), drawn.as_deref(), pos, d.visible_s * k * speed, &cues, cue_point, looping, color, clicks);
            if let Some((t0, t1)) = fade.filter(|_| d.player.is_ready()) {
                let y_of = |t: f64| lane.center().y + (t - pos) as f32 * lane.height() / (d.visible_s * k * speed);
                automix::band(&ui.painter().with_clip_rect(lane), Rect::from_min_max(Pos2::new(lane.left(), y_of(t0)), Pos2::new(lane.right(), y_of(t1))));
            }
            if let Some((t0, t1)) = capture {
                let y_of = |t: f64| lane.center().y + (t - pos) as f32 * lane.height() / (d.visible_s * k * speed);
                groove::capture_band(&ui.painter().with_clip_rect(lane), Rect::from_min_max(Pos2::new(lane.left() + 1.0, y_of(t0)), Pos2::new(lane.right() - 1.0, y_of(t1))));
            }
            if let Some(cut) = &cut {
                let y_of = |t: f64| lane.center().y + (t - pos) as f32 * lane.height() / (d.visible_s * k * speed);
                capture::layer(ui, n, lane, cut, true, |t0, t1| Rect::from_min_max(Pos2::new(lane.left(), y_of(t0)), Pos2::new(lane.right(), y_of(t1))));
            }
            if let Some(text) = a.as_deref().filter(|_| d.player.is_ready()).and_then(|a| waveform::count_text(count, a, &cues, pos)) {
                ui.painter().text(at((x0 + x1) / 2.0, count_y), egui::Align2::CENTER_CENTER, text, theme::bold(7.0 * s), Color32::from_rgb(0x2a, 0x7d, 0xff));
            }
            let dur = d.player.duration_s();
            wave_cue(ui, n, &d.c().cue_default, matches!(input, DetailInput::RightPressed | DetailInput::RightHeld));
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
                DetailInput::Click if d.player.is_ready() => play_pause(&d.c().play),
                DetailInput::Zoom(f) => {
                    let v = (d.visible_s * f).clamp(1.0, 64.0);
                    for d in &mut self.perf.decks {
                        d.visible_s = v;
                    }
                }
                _ => {}
            }
        }
        // The playhead, across the whole column.
        let py = r.top() + (y0 + y1) / 2.0 * s;
        ui.painter().line_segment([Pos2::new(r.left(), py), Pos2::new(r.right(), py)], Stroke::new(1.0, Color32::from_gray(0x9a)));
        // The tools.
        let (page, pages) = self.wave_page();
        if page == 1 {
            let d = if four { 0.0 } else { 12.0 };
            if !four {
                self.matching_button(ui, at(97.6 - d, 7.0), 0.8 * s);
            }
            self.capture_button(ui, at(97.6 + d, 7.0), 0.8 * s);
        } else if page == 2 {
            let decks: Vec<_> = lanes.iter().map(|(n, x0, x1)| (*n, at(if four { (x0 + x1) / 2.0 } else if *n == 1 { 70.0 } else { 125.0 }, 7.0))).collect();
            self.capture_tools(ui, &decks, at(97.6, 7.0), s);
        }
        for (x, label, factor) in [(72.5, "+", 0.5f32), (97.6, "RST", 0.0), (122.8, "-", 2.0)] {
            if page != 0 {
                break;
            }
            let c = at(x, 7.0);
            let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(14.0 * s)), ui.scope_id().with(("vzoom", label)), Sense::click());
            let col = if resp.hovered() { Color32::WHITE } else { theme::TEXT };
            let p = ui.painter();
            if label == "RST" {
                p.text(c, egui::Align2::CENTER_CENTER, label, theme::bold(6.0 * s), col);
            } else {
                let rr = 4.6 * s;
                p.circle_stroke(c, rr, Stroke::new(1.2, col));
                p.line_segment([c + Vec2::splat(rr * 0.7), c + Vec2::splat(rr * 1.4)], Stroke::new(1.5, col));
                p.line_segment([c - Vec2::new(rr * 0.5, 0.0), c + Vec2::new(rr * 0.5, 0.0)], Stroke::new(1.2, col));
                if label == "+" {
                    p.line_segment([c - Vec2::new(0.0, rr * 0.5), c + Vec2::new(0.0, rr * 0.5)], Stroke::new(1.2, col));
                }
            }
            if resp.clicked() {
                self.zoom_waves(factor);
            }
        }
        for (x, right) in [(8.5, false), (187.0, true)] {
            let c = at(x, 7.0);
            let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(12.0 * s)), ui.scope_id().with(("vside", right)), Sense::hover());
            chevron(ui.painter(), c, 3.2 * s, right, if resp.hovered() { Color32::WHITE } else { theme::TEXT });
            resp.on_hover_text("Not ready yet");
        }
        {
            let b = Rect::from_center_size(at(97.6, 18.0), Vec2::new(14.0 * s, 7.0 * s));
            let resp = ui.interact(b, ui.scope_id().with("vup"), Sense::click());
            ui.painter().rect_filled(b, 1.0, Color32::from_gray(0x33));
            let c = b.center();
            let h = 2.2 * s;
            let col = if resp.hovered() { Color32::WHITE } else { theme::TEXT };
            ui.painter().line_segment([c + Vec2::new(-h, h * 0.5), c + Vec2::new(0.0, -h * 0.5)], Stroke::new(1.2, col));
            ui.painter().line_segment([c + Vec2::new(0.0, -h * 0.5), c + Vec2::new(h, h * 0.5)], Stroke::new(1.2, col));
            if resp.on_hover_text(if pages == 3 { "Zoom / Matching, CAPTURE / DRUM CAPTURE" } else { "Zoom / Matching, CAPTURE" }).clicked() {
                self.perf.wave_page = (page + 1) % pages;
            }
        }
        let _ = u;
    }

    /// One deck, as rekordbox draws it: the header (artwork, title, artist, BPM, key, times,
    /// KEY SYNC, BEAT SYNC, MASTER), the overview, then pads, the loop block, CUE and PLAY, the
    /// jog and SLIP / Q / MT. The right-hand decks have the pads and loop block on the outside.
    fn perf_deck(&mut self, ui: &mut egui::Ui, r: Rect, n: u8, stem_h: f32) {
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
        // Vertical layouts (rekordbox 7, measured): the header 39 points and the overview 33
        // in both, the lower part 158 for two decks and 87 for four.
        let browse = self.perf_browse();
        let slim = self.perf_slim();
        let (head_u, ov_u, low_u) = if browse { (41.0, 30.5, 0.0) } else if slim { (39.3, 33.3, 0.0) } else { match (self.perf_vertical(), four) {
            (true, true) => (39.3, 33.3, 87.0),
            (true, false) => (39.3, 33.3, 158.0),
            (false, true) => (65.0, 50.0, 182.0),
            (false, false) => (90.0, 73.0, 220.0),
        } };
        let sum = head_u + ov_u + low_u;
        let sx = r.width() / 1430.0;
        let h = r.height() - stem_h;
        let hy = h * head_u / sum;
        let oy = h * ov_u / sum;
        let ly = h * low_u / sum;
        // 4Deck Vertical: the header is as tall as two decks' but its contents are smaller (82 %,
        // centred), as rekordbox's.
        let head = if self.perf_vertical() && four {
            Grid { o: r.min + Vec2::new(0.0, hy * 0.09), sx, sy: hy * 0.82 / 90.0, warp: None }
        } else {
            Grid { o: r.min, sx, sy: hy / 90.0, warp: None }
        };
        let ov = Rect::from_min_size(Pos2::new(r.left() + 4.0 * sx, r.top() + hy), Vec2::new(r.width() - 8.0 * sx, oy - 2.0 * sx));
        // The vocals over the overview (Preferences › View › Layout › Vocal).
        let (vocal_r, ov) = if self.prefs.settings.vocal_overview && loaded && waveform::has_vocal(a.as_deref()) {
            let (strip, rest) = ov.split_top_bottom_at_y(ov.top() + waveform::VOCAL_H.min(ov.height() * 0.2));
            (Some(strip), rest)
        } else {
            (None, ov)
        };
        // The phrases under the overview, as rekordbox's (when the track has them).
        let phrases = a.as_ref().is_some_and(|a| a.phrases.is_some()) && loaded;
        let (ov, phrase_r) = if phrases {
            let h = (14.0 * sx).min(ov.height() * 0.25);
            (Rect::from_min_max(ov.min, Pos2::new(ov.right(), ov.bottom() - h - 1.0)), Some(Rect::from_min_max(Pos2::new(ov.left(), ov.bottom() - h), ov.max)))
        } else {
            (ov, None)
        };
        // 2Deck Vertical: one column of pads, the rest moved left.
        let one_col = self.perf_vertical() && !four;
        let low = Grid { o: Pos2::new(r.left(), r.top() + hy + oy + stem_h), sx, sy: (ly / 220.0).max(1e-3), warp: one_col.then_some(right) };
        // The row under the pads (the pad mode and its buttons): lower in 2Deck Vertical.
        let (dy0, dy1) = if one_col { (187.0, 205.0) } else { (172.0, 204.0) };
        let row_y = |y: f32| if one_col { 187.0 + (y - 172.0) * 18.0 / 32.0 } else { y };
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
        // INSTANT DOUBLES: another deck's title dropped here (rekordbox).
        let mut doubled = None;
        if egui::DragAndDrop::payload::<DragDeck>(ui.ctx()).is_some_and(|p| p.0 != n) && ui.input(|i| i.pointer.hover_pos().is_some_and(|p| r.contains(p))) {
            ui.painter().rect_stroke(r.shrink(1.0), 0.0, Stroke::new(2.0, theme::ACCENT), egui::StrokeKind::Inside);
            if ui.input(|i| i.pointer.any_released()) {
                if let Some(from) = egui::DragAndDrop::take_payload::<DragDeck>(ui.ctx()) {
                    doubled = Some(from.0);
                }
            }
        }
        if crate::dragging_loadable(ui.ctx()) && ui.input(|i| i.pointer.hover_pos().is_some_and(|p| r.contains(p))) {
            ui.painter().rect_stroke(r.shrink(1.0), 0.0, Stroke::new(2.0, theme::ACCENT), egui::StrokeKind::Inside);
            if ui.input(|i| i.pointer.any_released()) {
                if let Some(x) = crate::take_drop(ui.ctx()) {
                    self.perf.focus = n;
                    dropped = Some(x);
                }
            }
        }

        // ---- header
        {
            let p = ui.painter().clone();
            p.text(head.p(14.0, 8.0), egui::Align2::LEFT_TOP, n.to_string(), theme::bold(13.0 * hs), if focus { theme::ACCENT } else { Color32::WHITE });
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
            if track.is_some() && loaded {
                // Dragging the title onto another deck doubles this one there.
                let resp = ui.interact(title_clip, ui.scope_id().with("title-drag"), Sense::drag());
                resp.dnd_set_drag_payload(DragDeck(n));
                if resp.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                }
            }
            let tp = p.with_clip_rect(title_clip);
            match &track {
                Some(t) => {
                    tp.text(head.p(tx, 16.0), egui::Align2::LEFT_TOP, t.display_title(), theme::bold(27.0 * hs), Color32::WHITE);
                    let line = 66.0;
                    // Cut with "…" before the BPM, as rekordbox does.
                    let mut job = egui::text::LayoutJob::simple_singleline(t.artist.clone(), egui::FontId::proportional(19.0 * hs), ARTIST);
                    job.wrap = egui::text::TextWrapping { max_width: head.p(290.0, 0.0).x - head.p(tx, 0.0).x, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
                    let g = p.layout_job(job);
                    p.galley(Pos2::new(head.p(tx, 0.0).x, head.p(0.0, line).y - g.size().y / 2.0), g, ARTIST);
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
            if (browse || slim) && loaded {
                // No jog here: the BPM and the tempo stand over the times, grey (rekordbox).
                let bpm = c.bpm.get();
                let file = c.file_bpm.get();
                let pct = if file > 0.0 { (bpm / file - 1.0) * 100.0 } else { 0.0 };
                let grey = Color32::from_gray(0x80);
                p.text(head.p(1031.0, 31.0), egui::Align2::RIGHT_CENTER, format!("{bpm:.2}"), egui::FontId::proportional(19.0 * hs), grey);
                p.text(head.p(1125.0, 31.0), egui::Align2::RIGHT_CENTER, format!("{pct:.1}%"), egui::FontId::proportional(19.0 * hs), grey);
            }
            p.text(head.p(1030.0, 62.0), egui::Align2::LEFT_CENTER, clock_t(pos), egui::FontId::proportional(24.0 * hs), dim);
        }
        if stem_h > 0.0 {
            let row = Rect::from_min_size(Pos2::new(r.left(), r.top() + hy + oy), Vec2::new(r.width(), stem_h));
            ui.push_id("stems", |ui| self.stem_buttons(ui, row, i));
        }
        // KEY SYNC and the key shift under it.
        let key_on = self.perf.decks[i].key_sync;
        if flat(ui, head.r(1158.0, 21.0, 1276.0, 43.0), ui.scope_id().with("keysync"), &["KEY SYNC"], key_on, Look::Fill, 14.0 * hs).clicked() {
            self.set_key_sync(!key_on);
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
                // A double-click on the key resets the key shift, as rekordbox's.
                let kr = head.r(1182.0, y - 11.0, 1254.0, y + 11.0);
                if ui.interact(kr, ui.scope_id().with("key-reset"), Sense::click()).double_clicked() {
                    self.perf.decks[i].key_sync = false;
                    e().set(&c.p.pitch_adjust, 0.0);
                }
                let key_col = if self.key_matches(i) { theme::ACCENT } else { Color32::WHITE };
                let p = ui.painter();
                p.text(head.p(1205.0, y), egui::Align2::CENTER_CENTER, &key, theme::bold(17.0 * hs), key_col);
                p.text(head.p(1243.0, y), egui::Align2::CENTER_CENTER, if shift == 0 { "±0".to_string() } else { format!("{shift:+}") }, theme::bold(17.0 * hs), Color32::WHITE);
            }
        }
        let link = self.link_on();
        let mut sync = flat(ui, head.r(1300.0, 14.0, 1374.0, 53.0), ui.scope_id().with("beatsync"), if link { &["LINK"] } else if self.prefs.settings.controller.bpm_sync { &["BPM", "SYNC"] } else { &["BEAT", "SYNC"] }, c.p.sync_enabled.get_bool(), Look::Fill, 14.0 * hs);
        if link {
            sync = sync.on_hover_text("Link: the BPM and beat position of the track on the deck are automatically synchronised with those of Ableton Link.");
        }
        if sync.clicked() {
            press(&c.p.sync_enabled, true);
        }
        let leader = c.p.sync_mode.get() >= 2.0 && !link;
        // SYNC RATE, right of BEAT SYNC while it is on, not on the sync master: ×1 → ×2 → ×½;
        // ×2 is skipped when it would take the tempo past +100 %.
        if c.p.sync_enabled.get_bool() && !leader && !self.prefs.perf_hide_sync_rate {
            let rate = c.p.sync_rate.get();
            let label = if rate == 2.0 { "× 2" } else if rate == 0.5 { "× 1/2" } else { "× 1" };
            let r = head.r(1380.0, 14.0, 1418.0, 53.0);
            if flat(ui, r, ui.scope_id().with("syncrate"), &[label], false, Look::Outline(Color32::from_gray(0x80)), 13.0 * hs).on_hover_text("SYNC RATE: equal, double or half of the sync master's BPM").clicked() {
                let file = c.file_bpm.get();
                let base = if rate > 0.0 { c.bpm.get() / rate } else { c.bpm.get() };
                let next = match rate {
                    r if r == 1.0 && file > 0.0 && base * 2.0 / file > 2.0 => 0.5,
                    1.0 => 2.0,
                    2.0 => 0.5,
                    _ => 1.0,
                };
                e().set(&c.p.sync_rate, next);
            }
        }
        // Link is the sync master while it is on.
        if !link && flat(ui, head.r(1300.0, 58.0, 1418.0, 80.0), ui.scope_id().with("master"), &["MASTER"], leader, Look::Ring(theme::ACCENT), 14.0 * hs).clicked() {
            e().set(&c.p.sync_leader, if leader { 0.0 } else { 1.0 });
        }

        // ---- overview
        if let (Some(strip), Some(an)) = (vocal_r, a.as_deref()) {
            waveform::vocal_strip(ui.painter(), strip, an, 0.0, an.duration_s);
        }
        if let (Some(strip), Some(an)) = (phrase_r, a.as_deref()) {
            waveform::phrase_strip(&ui.painter().with_clip_rect(strip), strip, an);
        }
        {
            let d = &self.perf.decks[i];
            let cues = track.as_ref().map(|t| t.cues.clone()).unwrap_or_default();
            let looping = d.player.loop_marks();
            let wave = d.player.wave.clone().filter(|_| d.player.track_id == id);
            let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(ov));
            let locked = self.prefs.settings.controller.needle_lock && d.player.is_playing();
            if let Some(t) = waveform::overview(&mut cu, ov.size(), a.as_deref(), pos, &cues, looping, color, wave.as_deref()).filter(|_| !locked) {
                // Seeking a playing deck by hand is a jump, as on a CDJ's touch strip.
                d.player.seek(t);
            }
        }

        // Browse, or the pads hidden: the header and the overview are all.
        if browse || slim {
            if let Some(id) = dropped.and_then(|x| self.resolve_drop(x)) {
                self.perf_load(n, id);
            }
            if let Some(from) = doubled {
                self.instant_double(n, from);
            }
            return;
        }
        // ---- lower part. Positions for the left-hand decks; right-hand decks mirror the pads,
        // the loop block and the side column.
        let mx = |x0: f32, x1: f32| if right { (1430.0 - x1, 1430.0 - x0) } else { (x0, x1) };
        // Side column, as rekordbox's: two tabs, the pads (and the deck's controls) and GRID
        // EDIT / PHRASE EDIT. The tempo is changed with − / + on the jog.
        {
            let (x0, x1) = if right { (1384.0, 1430.0) } else { (0.0, 46.0) };
            let side = low.r(x0, 0.0, x1, 220.0);
            ui.painter().rect_filled(side, 0.0, SIDE_BG);
            let grid_tab = self.perf.decks[i].grid_tab;
            for (k, tip) in [(0, "Pads"), (1, "Grid edit / phrase edit")] {
                let t = low.r(x0, 70.0 * k as f32, x1, 70.0 * (k + 1) as f32);
                let on = grid_tab == (k == 1);
                let resp = ui.interact(t, ui.scope_id().with(("side-tab", k)), Sense::click()).on_hover_text(tip);
                if resp.clicked() {
                    self.perf.decks[i].grid_tab = k == 1;
                }
                let p = ui.painter();
                p.rect_filled(t, 0.0, if on { Color32::from_gray(0x1e) } else { SIDE_BG });
                let col = if on || resp.hovered() { Color32::WHITE } else { Color32::from_gray(0x80) };
                let ic = t.center();
                if k == 0 {
                    let s = 8.0 * ls;
                    for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                        p.rect_filled(Rect::from_center_size(ic + Vec2::new(dx, dy) * s * 0.6, Vec2::splat(s)), 0.5, col);
                    }
                } else {
                    // Beat lines, the second one thicker, as rekordbox's icon.
                    for (dx, w) in [(-6.0, 1.2), (-2.5, 2.6), (1.5, 1.2), (4.5, 1.2), (7.5, 2.6)] {
                        p.line_segment([ic + Vec2::new(dx * ls, -8.0 * ls), ic + Vec2::new(dx * ls, 8.0 * ls)], Stroke::new(w * ls, col));
                    }
                }
            }
        }
        if self.perf.decks[i].grid_tab {
            self.perf_grid(ui, &low, right, i, pos, dur, loaded, track.as_ref(), a.clone());
            if let Some(id) = dropped.and_then(|x| self.resolve_drop(x)) {
                self.perf_load(n, id);
            }
            if let Some(from) = doubled {
                self.instant_double(n, from);
            }
            return;
        }
        // ACTIVE CENSOR runs whatever the pads show.
        self.censor_tick(i, ui.input(|inp| inp.time));
        if self.perf.decks[i].censor.on && self.perf.decks[i].player.is_playing() {
            ui.ctx().request_repaint();
        }
        // Pads.
        let (pads_x0, pads_x1) = if right { (506.0, 1366.0) } else { (64.0, 925.0) };
        let track_id = self.perf.decks[i].track;
        let place = egui::Id::unique(("deck-cues", i));
        let mode = self.perf.decks[i].pad_mode;
        let shift_key = ui.input(|i| i.modifiers.shift);
        let col_w = (pads_x1 - pads_x0 - 4.0) / 2.0;
        if mode == PadMode::MemoryCue {
            self.memory_panel(ui, &low, i, (pads_x0, pads_x1), right);
        }
        // MEMORY CUE has its list in place of the pads.
        let keys = mode == PadMode::Keyboard && !self.perf.decks[i].key_edit;
        // rekordbox's PAD Display (a DJ controller's pads on screen): four across and two down,
        // in the pad tables' order (Resources/pad/*.pad.csv). HOT CUE, BEAT LOOP and PAD FX
        // scroll down a row at a time (a bar on the right); BEAT JUMP, KEY SHIFT and KEYBOARD
        // page with < > under them. The LIST Display: two columns of four scroll sideways.
        // Both read off the live app (rekordbox 7.2).
        if self.ctl.manager.as_ref().is_some_and(|m| m.any_open()) {
            self.perf.ctl_seen = true;
        }
        // Preferences › View › Layout › PAD Mode: Auto (the PAD Display once a controller is
        // connected), or LIST / PAD Display.
        let grid4 = self.prefs.perf_pad_display.unwrap_or(self.perf.ctl_seen);
        let g4_x1 = pads_x1 - 11.0;
        let g4_w = (g4_x1 - pads_x0 - 12.0) / 4.0;
        let g4 = |slot: usize, row_off: f32| {
            let (col, row) = ((slot % 4) as f32, (slot / 4) as f32 - row_off);
            let x0 = pads_x0 + col * (g4_w + 4.0);
            let y0 = 18.0 + row * 75.0;
            low.r(x0, y0, x0 + g4_w, y0 + 70.0)
        };
        if keys {
            self.keyboard_keys(ui, &low, i, (pads_x0, pads_x1), grid4.then_some(&g4 as &dyn Fn(usize, f32) -> Rect));
        }
        // The 16 pads, A–P in four columns, two shown; they scroll sideways smoothly (the wheel,
        // a swipe or the bar under them), as rekordbox's.
        // 2Deck Vertical's LIST Display: one column of eight rows (A–H, then I–P) that scrolls
        // down, rows 22.4 units apart from 9.8 (rekordbox 7, measured).
        let one_list = one_col && !grid4;
        let (row0, row_dy, row_h) = (9.8f32, 22.4f32, 20.0f32);
        let area = if grid4 {
            low.r(pads_x0, 18.0, g4_x1, 163.0)
        } else if one_list {
            low.r(pads_x0, row0, pads_x1, row0 + 8.0 * row_dy - (row_dy - row_h))
        } else {
            // STEMS pads are framed: the last row's frame shows whole.
            low.r(pads_x0, 20.0, pads_x1, if mode == PadMode::Stems { 155.0 } else { 150.0 })
        };
        let pad_mode = mode != PadMode::MemoryCue && !keys;
        // The modes that page rather than scroll with a controller.
        let paged = grid4 && matches!(mode, PadMode::BeatJump | PadMode::KeyShift);
        if pad_mode && !paged && ui.rect_contains_pointer(area) {
            let d = ui.input(|inp| inp.smooth_scroll_delta);
            let px = -(d.x + d.y);
            if px != 0.0 {
                let step_px = if grid4 {
                    low.r(0.0, 0.0, 1.0, 75.0).height()
                } else if one_list {
                    low.r(0.0, 0.0, 1.0, 4.0 * row_dy).height()
                } else {
                    low.r(0.0, 0.0, col_w + 4.0, 1.0).width()
                };
                let sc = &mut self.perf.decks[i].pad_scroll;
                *sc = (*sc + px / step_px).clamp(0.0, pad_cols(mode) as f32 - 2.0);
            }
        }
        let cols = pad_cols(mode);
        let scroll = if matches!(mode, PadMode::Slicer | PadMode::SeqCall | PadMode::Censor | PadMode::Stems | PadMode::Scratch) { 0.0 } else { self.perf.decks[i].pad_scroll.min(cols as f32 - 2.0) };
        let first = scroll.floor() as usize;
        // SLICER: the beats in seconds, the range's first beat and the slice playing now.
        let beat_s: Vec<f64> = if mode == PadMode::Slicer { a.as_ref().map(|a| a.beats.iter().map(|b| f64::from(b.time_ms) / 1000.0).collect()).unwrap_or_default() } else { Vec::new() };
        let slicer_now = if mode == PadMode::Slicer && loaded && beat_s.len() > 8 {
            let sl = &self.perf.decks[i].slicer;
            let at = beat_s.partition_point(|b| *b <= pos).saturating_sub(1);
            let st = sl.start.unwrap_or(0);
            let per = sl.beats / 8;
            Some((st, per, (at >= st).then(|| (at - st) / per).filter(|k| *k < 8)))
        } else {
            None
        };
        // Hot cue names (their comments), for HOT CUE's pads.
        let names: Vec<String> = (1..=16u32).map(|n| track.as_ref().and_then(|t| t.cues.iter().find(|c| c.hot_cue == n)).map(|c| c.comment.clone()).unwrap_or_default()).collect();
        let hot_cues: Vec<Cue> = track.as_ref().map(|t| t.cues.iter().filter(|c| c.hot_cue > 0).cloned().collect()).unwrap_or_default();
        let slot_cue = |k: usize| hot_cues.iter().find(|c| c.hot_cue == k as u32 + 1);
        let mut cue_edit: Option<(Cue, CueEdit)> = None;
        let mut comment_at = None;
        let fixed8 = matches!(mode, PadMode::Slicer | PadMode::SeqCall | PadMode::Censor | PadMode::Stems | PadMode::Scratch);
        let pages = self.perf.decks[i].pad_page;
        // The pads shown, each with its index in the mode's table and its place.
        let visible: Vec<(usize, Rect)> = if !pad_mode {
            Vec::new()
        } else if grid4 {
            // The empty places first: a page may not fill all eight.
            if fixed8 || paged {
                let p = ui.painter();
                for slot in 0..8 {
                    p.rect_filled(g4(slot, 0.0), 1.5, PAD_BG);
                }
            }
            match mode {
                _ if fixed8 => (0..8).map(|k| (k, g4(k, 0.0))).collect(),
                // BEAT JUMP: a size is two pads, ◀ and ▶; four sizes from the page's first.
                PadMode::BeatJump => (0..4).filter(|j| pages[0] + j < PAD_JUMPS.len()).map(|j| (pages[0] + j, g4(2 * j, 0.0).union(g4(2 * j + 1, 0.0)))).collect(),
                PadMode::KeyShift => (0..8).filter(|s| KEY_SHIFT_CTL[pages[1]][*s].is_some()).map(|s| (s, g4(s, 0.0))).collect(),
                _ => (first..(first + 3).min(cols)).flat_map(|row| (0..4).map(move |col| row * 4 + col)).map(|k| (k, g4(k, scroll))).collect(),
            }
        } else if one_list {
            let ks: Vec<usize> = if fixed8 { (0..8).collect() } else { (first * 4..((first + 3).min(cols)) * 4).collect() };
            let off = if fixed8 { 0.0 } else { scroll * 4.0 };
            ks.into_iter()
                .map(|k| {
                    let y0 = row0 + (k as f32 - off) * row_dy;
                    (k, low.r(pads_x0, y0, pads_x1, y0 + row_h))
                })
                .collect()
        } else if fixed8 {
            (0..8).map(|k| (k, low.r(pads_x0 + (k / 4) as f32 * (col_w + 4.0), 20.0 + (k % 4) as f32 * 35.0, pads_x0 + (k / 4) as f32 * (col_w + 4.0) + col_w, 50.0 + (k % 4) as f32 * 35.0))).collect()
        } else {
            (first..(first + 3).min(cols))
                .flat_map(|col| (0..4).map(move |row| col * 4 + row))
                .map(|k| {
                    let (col, row) = ((k / 4) as f32, (k % 4) as f32);
                    let x0 = pads_x0 + (col - scroll) * (col_w + 4.0);
                    let y0 = 20.0 + row * 35.0;
                    (k, low.r(x0, y0, x0 + col_w, y0 + 30.0))
                })
                .collect()
        };
        'pads: for (k, b) in visible {
            let hit = b.intersect(area);
            if hit.width() < 1.0 {
                continue;
            }
            let pid = ui.scope_id().with(("pad", k));
            let resp = ui.interact(hit, pid, Sense::click_and_drag());
            let (label, lit, fill) = 'pad: {
                match mode {
                PadMode::MemoryCue => break 'pad (String::new(), false, PAD_BG),
                PadMode::HotCue => {
                    let h = &c.p.hotcues[k];
                    let num = (k + 1) as u32;
                    let set = h.enabled.get() > 0.0;
                    // A click on the screen pad plays from the hot cue and goes on playing, as
                    // rekordbox's (a controller's pad keeps the CDJ's play-while-held); an
                    // empty pad sets it. The ✕ shown on a set pad under the pointer clears it.
                    let over_x = set && resp.hover_pos().is_some_and(|pt| pad_clear_rect(b, ls).contains(pt));
                    let down = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());
                    let was = ui.data(|d| d.get_temp::<bool>(pid)).unwrap_or(false);
                    // The right button opens the set cue's menu: its comment and colour.
                    if let Some(cue) = slot_cue(k) {
                        resp.context_menu(|ui| {
                            if let Some(e) = crate::cue_menu::hot_menu(ui, cue) {
                                cue_edit = Some((cue.clone(), e));
                            }
                        });
                    }
                    if resp.clicked() && shift_key {
                        press(&h.clear, true);
                        press(&h.clear, false);
                    } else if !shift_key && down != was {
                        ui.data_mut(|d| d.insert_temp(pid, down));
                        // As rekordbox: a set pad on a stopped deck plays on, or with Gate Cue
                        // only while held (the engine's `activate` held down, let go on release);
                        // an empty pad sets the cue.
                        if down && over_x {
                            press(&h.clear, true);
                            press(&h.clear, false);
                        } else {
                            press(&h.activate, down);
                        }
                    }
                    if over_x {
                        resp.clone().on_hover_text(format!("Delete Hot Cue {}", (b'A' + k as u8) as char));
                    }
                    let own = slot_cue(k).and_then(waveform::own_color);
                    let col = own.unwrap_or(if h.kind.get() == 4.0 { LOOP } else { waveform::hot_cue_color(num) });
                    let letter = (b'A' + (k) as u8) as char;
                    (letter.to_string(), set, col)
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
                    // A pad is a pair: ◀ jumps back, ▶ forward, by the pad's size; FINE is 5 ms.
                    let size = PAD_JUMPS[k];
                    let side = |x: f32| x > b.center().x;
                    let sid = pid.with("side");
                    if resp.hovered() && loaded && ui.input(|inp| inp.pointer.primary_pressed()) {
                        if let Some(fwd) = resp.hover_pos().map(|pt| side(pt.x)) {
                            ui.data_mut(|d| d.insert_temp(sid, fwd));
                            if size == 0.0 {
                                let d = &mut self.perf.decks[i];
                                let to = (d.player.position_s() + if fwd { 0.005 } else { -0.005 }).max(0.0);
                                d.player.seek(to);
                            } else if let Some(a) = BEAT_SIZES.iter().position(|s| (*s - size).abs() < 1e-9).map(|j| &c.beatloops[j]) {
                                press(&a[if fwd { 3 } else { 4 }], true);
                                press(&a[if fwd { 3 } else { 4 }], false);
                            }
                        }
                    }
                    let held_side = resp.is_pointer_button_down_on().then(|| ui.data(|d| d.get_temp::<bool>(sid))).flatten();
                    let label = if size == 0.0 { "FINE".to_string() } else { beats_label(size) };
                    // lit: a side is held; fill carries which (white: forward).
                    (label, held_side.is_some(), if held_side == Some(true) { Color32::WHITE } else { Color32::BLACK })
                }
                PadMode::Keyboard if self.perf.decks[i].key_edit => {
                    // KEYBOARD Edit: the pads are hot cues; a set one is picked, an empty one
                    // is set here and picked.
                    let h = k;
                    let hc = &c.p.hotcues[h];
                    let set = hc.enabled.get() > 0.0;
                    // On the press, and the press is marked held so the key pad that takes this
                    // place does not play it.
                    let pressed = resp.hovered() && ui.input(|inp| inp.pointer.primary_pressed());
                    resp.clone().on_hover_text("Set or select a Hot Cue to use in a KEYBOARD function");
                    if pressed && loaded {
                        ui.data_mut(|d| d.insert_temp(pid, true));
                        if !set {
                            press(&hc.set, true);
                            press(&hc.set, false);
                        }
                        let d = &mut self.perf.decks[i];
                        d.key_cue = Some(h);
                        d.key_edit = false;
                    }
                    let letter = (b'A' + h as u8) as char;
                    (letter.to_string(), set, slot_cue(h).and_then(waveform::own_color).unwrap_or(waveform::hot_cue_color(h as u32 + 1)))
                }
                PadMode::Keyboard => break 'pad (String::new(), false, PAD_BG),
                PadMode::PadFx => {
                    // On while held, as rekordbox's.
                    let bank = self.perf.decks[i].padfx_bank;
                    if self.padfx_editing(i) {
                        self.padfx_edit(ui, i, bank, k, b, ls);
                        continue 'pads;
                    }
                    let down = resp.is_pointer_button_down_on();
                    let was = ui.data(|d| d.get_temp::<bool>(pid)).unwrap_or(false);
                    if down != was {
                        ui.data_mut(|d| d.insert_temp(pid, down));
                        self.padfx_pad(i, bank, k, down);
                    }
                    (String::new(), self.perf.decks[i].padfx.lit(bank, k), self.padfx_color(self.pad_set(i, bank, k).info()))
                }
                PadMode::Censor => {
                    if resp.clicked() && loaded {
                        self.censor_pad(i, k);
                    }
                    let cs = self.perf.decks[i].censor;
                    match k {
                        0..4 => (padfx::CENSOR[k].name.to_string(), cs.fx == k, theme::ACCENT),
                        4 | 5 => {
                            // Inside a section they move its ends.
                            let lit = if k == 4 { cs.pending.is_some() || cs.adjusting_in() } else { cs.adjusting_out() };
                            let adj = cs.adjusting_in() || cs.adjusting_out() || self.censor_section(i).is_some();
                            (format!("{}{}", ["IN", "OUT"][k - 4], if adj { " ADJ" } else { "" }), lit, theme::ACCENT)
                        }
                        6 => ("CLEAR".to_string(), false, theme::ACCENT),
                        _ => ("ON/OFF".to_string(), cs.on, theme::ACCENT),
                    }
                }
                PadMode::SeqCall => {
                    // The sampler's saved sequences: a pad loads its one and plays it; the one
                    // playing stops.
                    let saved = self.prefs.perf_sampler_seqs.get(k).is_some_and(|s| !s.hits.is_empty());
                    let q = &e().seq;
                    let playing = q.play.get_bool() && usize::from(self.prefs.perf_sampler_pattern) == k;
                    if saved {
                        resp.clone().on_hover_text("Call this sequence and play it");
                    }
                    if resp.clicked() {
                        self.seq_call(k as u8);
                    }
                    let label = if saved { format!("SEQUENCE {}", k + 1) } else { String::new() };
                    (label, playing, theme::ACCENT)
                }
                PadMode::Scratch => {
                    // The slots' samples: a press puts one on the deck, with SHIFT takes it off.
                    let down = resp.is_pointer_button_down_on();
                    let was = ui.data(|d| d.get_temp::<bool>(pid)).unwrap_or(false);
                    if down != was {
                        ui.data_mut(|d| d.insert_temp(pid, down));
                        if down {
                            self.scratch_pad(i, k, shift_key);
                        } else {
                            self.scratch_release(i, k);
                        }
                    }
                    let slot = App::scratch_slot(i, k);
                    let title = self.slot_track(slot).and_then(|id| self.lib.track(id)).map(|t| t.title.clone()).unwrap_or_default();
                    if !title.is_empty() {
                        resp.clone().on_hover_text(&title);
                    }
                    break 'pad (title, self.scratch_lit(i, k), self.slot_color(slot));
                }
                PadMode::Stems => {
                    // The parts on their pads; the second four choose the parts for the effects.
                    let at = self.stem_at(k);
                    let (part, name, color) = stems::PARTS[at % 4];
                    let s = &self.prefs.settings.stems;
                    let on = s.enabled && (s.four || part != rekordcraft_engine::stems::BASS);
                    let lit = on && if k < 4 { !c.stem_mute[part].get_bool() } else { stems::fx_on(part) };
                    // On the press, as rekordbox's.
                    if on && resp.hovered() && ui.input(|inp| inp.pointer.primary_pressed()) {
                        self.stem_part(i, at);
                    }
                    if !s.enabled {
                        resp.clone().on_hover_text("Turn on Preferences > Extensions > STEMS > Enable the STEMS Function");
                    }
                    let name = if k < 4 { name.to_string() } else { format!("FX {name}") };
                    break 'pad (name, lit, if on { color } else { color.gamma_multiply(0.5) });
                }
                PadMode::Slicer => {
                    let Some((st, per, now)) = slicer_now else { break 'pad ((k + 1).to_string(), false, PAD_BG) };
                    let held = self.perf.decks[i].ctl_slices;
                    let down = resp.is_pointer_button_down_on() || held & (1 << k) != 0;
                    let was = ui.data(|d| d.get_temp::<bool>(pid)).unwrap_or(false);
                    if down != was {
                        ui.data_mut(|d| d.insert_temp(pid, down));
                        self.perf.decks[i].slicer.held = down || held != 0;
                        if down {
                            let t = beat_s.get(st + k * per).copied().unwrap_or(0.0);
                            let size = per as f64 * self.perf.decks[i].slicer.roll;
                            e().set(&c.p.slice_size, size);
                            e().set(&c.p.slice, t * c.track_samplerate.get());
                        } else if held == 0 {
                            e().set(&c.p.slice, -1.0);
                        }
                    }
                    // The slice playing is lit only while the deck plays, as rekordbox's.
                    ((k + 1).to_string(), down || (c.play.get_bool() && now == Some(k)), theme::ACCENT)
                }
                PadMode::KeyShift => {
                    let pad = if grid4 { KEY_SHIFT_CTL[pages[1]][k].unwrap_or(KeyPad::Semis(0.0)) } else { KEY_SHIFT_PADS[k] };
                    let now = c.p.pitch_adjust.get();
                    let key_on = self.perf.decks[i].key_sync;
                    let lit = match pad {
                        KeyPad::Semis(v) => (now - v).abs() < 1e-6,
                        KeyPad::Sync => key_on,
                        _ => resp.is_pointer_button_down_on(),
                    };
                    if resp.clicked() && loaded {
                        self.key_pad(i, pad);
                    }
                    let label = match pad {
                        KeyPad::Semis(0.0) => "0".to_string(),
                        KeyPad::Semis(v) => format!("{v:+}"),
                        KeyPad::Up => "SEMITONE UP".to_string(),
                        KeyPad::Down => "SEMITONE DOWN".to_string(),
                        KeyPad::Sync => "KEY SYNC".to_string(),
                        KeyPad::Reset => "KEY RESET".to_string(),
                    };
                    (label, lit, theme::ACCENT)
                }
            }
            };
            let p = ui.painter().with_clip_rect(area);
            if mode == PadMode::HotCue || (mode == PadMode::Keyboard && self.perf.decks[i].key_edit) {
                // A hot cue pad as rekordbox's: dark, with the cue's colour chip and letter, then
                // its name; brighter while it plays from it. An empty one shows a grey letter.
                let held_on = c.p.hotcues[k].enabled.get() >= 2.0;
                p.rect_filled(b, 1.5, if held_on { Color32::from_gray(0x34) } else if resp.hovered() { Color32::from_gray(0x1e) } else { PAD_BG });
                // With a controller the pads are tall: the letter sits at the top left.
                let ty = if grid4 { b.top() + 14.0 * ls } else { b.center().y };
                if lit {
                    let chip = Rect::from_center_size(Pos2::new(b.left() + 17.0 * ls, ty), Vec2::splat(19.0 * ls));
                    p.rect_filled(chip, 1.0, fill);
                    p.text(chip.center(), egui::Align2::CENTER_CENTER, &label, egui::FontId::proportional(16.0 * ls), Color32::BLACK);
                    let name = &names[k];
                    let hovered = resp.hovered() && mode == PadMode::HotCue;
                    let x = pad_clear_rect(b, ls);
                    let text_end = if hovered { x.left() } else { b.right() - 2.0 };
                    let p2 = p.with_clip_rect(Rect::from_min_max(b.min, Pos2::new(text_end, b.bottom())).intersect(area));
                    p2.text(Pos2::new(chip.right() + 8.0 * ls, ty), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(16.0 * ls), Color32::WHITE);
                    if slot_cue(k).is_some_and(|c| mode == PadMode::HotCue && self.writing_cue(place, track_id, c)) {
                        let field = Rect::from_min_max(Pos2::new(chip.right() + 4.0 * ls, ty - 12.0 * ls), Pos2::new(x.left(), ty + 12.0 * ls));
                        comment_at = Some(field);
                    }
                    if hovered {
                        // The ✕ that clears it (drawn: the font has no such glyph).
                        let (cx, h) = (x.center(), 6.0 * ls);
                        let st = Stroke::new(1.6 * ls, Color32::WHITE);
                        p.line_segment([cx - Vec2::splat(h), cx + Vec2::splat(h)], st);
                        p.line_segment([cx + Vec2::new(-h, h), cx + Vec2::new(h, -h)], st);
                    }
                } else {
                    p.text(Pos2::new(b.left() + 12.0 * ls, ty), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(16.0 * ls), Color32::from_gray(0x5a));
                }
            } else if mode == PadMode::Censor {
                // Left: the effects, the chosen one framed in blue, with its beat on the right.
                // Right: IN, OUT, CLEAR, ON/OFF in the middle, lit when on.
                p.rect_filled(b, 1.5, if resp.hovered() && loaded { Color32::from_gray(0x1e) } else { PAD_BG });
                let font = egui::FontId::proportional(16.0 * ls);
                if k < 4 {
                    let pf = &padfx::CENSOR[k];
                    // As rekordbox's: the name a little above the middle, the beat a little
                    // below it at the right, in the same size.
                    // With a controller: the name at the top left, the beat at the bottom right.
                    let font = egui::FontId::proportional(15.0 * ls);
                    let (ny, vy) = if grid4 { (b.top() + 16.0 * ls, b.bottom() - 12.0 * ls) } else { (b.center().y - 3.0 * ls, b.center().y + 4.0 * ls) };
                    p.text(Pos2::new(b.left() + 6.0 * ls, ny), egui::Align2::LEFT_CENTER, pf.name, font.clone(), Color32::WHITE);
                    p.text(Pos2::new(b.right() - 8.0 * ls, vy), egui::Align2::RIGHT_CENTER, self.censor_beat(i, k).map_or(String::new(), padfx::beat_label), font, Color32::WHITE);
                    if lit {
                        p.rect_stroke(b, 1.5, Stroke::new(1.5, fill), egui::StrokeKind::Inside);
                    }
                } else {
                    // CLEAR is grey while the deck is in no section.
                    let none = k == 6 && self.censor_section(i).is_none();
                    let col = if !loaded || none { Color32::from_gray(0x5a) } else if lit { fill } else { Color32::WHITE };
                    p.text(b.center(), egui::Align2::CENTER_CENTER, &label, font, col);
                }
            } else if mode == PadMode::BeatJump {
                // rekordbox's BEAT JUMP pad: the size in the middle, ◀ and ▶ either side, red on
                // the outer rows and orange on the inner ones; the half held is brighter.
                p.rect_filled(b, 1.5, if resp.hovered() { Color32::from_gray(0x1e) } else { PAD_BG });
                let half = |fwd: bool| if fwd { Rect::from_min_max(Pos2::new(b.center().x, b.top()), b.max) } else { Rect::from_min_max(b.min, Pos2::new(b.center().x, b.bottom())) };
                if lit {
                    p.rect_filled(half(fill == Color32::WHITE), 1.5, Color32::from_gray(0x34));
                }
                if grid4 {
                    // Two pads with a size between them: the line where they meet.
                    p.line_segment([Pos2::new(b.center().x, b.top()), Pos2::new(b.center().x, b.bottom())], Stroke::new(1.0, DECK_BG));
                }
                let arrow = if k % 4 == 0 || k % 4 == 3 { RED } else { LOOP };
                let arrow = if loaded { arrow } else { Color32::from_gray(0x44) };
                // The PAD Display's pads are larger, and so are its arrows.
                let (cy, h) = (b.center().y, if grid4 { 8.0 } else { 6.0 } * ls);
                for (x, fwd) in [(b.left() + b.width() * 0.25, false), (b.left() + b.width() * 0.75, true)] {
                    let d = if fwd { 1.0 } else { -1.0 };
                    let tip = Pos2::new(x + d * h, cy);
                    p.add(egui::Shape::convex_polygon(vec![tip, Pos2::new(x - d * h * 0.6, cy - h), Pos2::new(x - d * h * 0.6, cy + h)], arrow, Stroke::NONE));
                }
                p.text(b.center(), egui::Align2::CENTER_CENTER, &label, egui::FontId::proportional(16.0 * ls), if loaded { Color32::WHITE } else { Color32::from_gray(0x5a) });
            } else if mode == PadMode::KeyShift {
                // A KEY SHIFT pad: white label in the middle; the deck's key (and KEY SYNC when
                // on) is grey with a blue frame, as rekordbox's.
                p.rect_filled(b, 1.5, if lit { Color32::from_gray(0x4a) } else if resp.hovered() { Color32::from_gray(0x1e) } else { PAD_BG });
                if lit {
                    p.rect_stroke(b, 1.5, Stroke::new(1.5, fill), egui::StrokeKind::Inside);
                }
                let col = if loaded { Color32::WHITE } else { Color32::from_gray(0x5a) };
                let font = egui::FontId::proportional(16.0 * ls);
                match label.split_once(' ').filter(|_| grid4) {
                    // On the tall pads a two-word name takes two lines (KEY / SYNC).
                    Some((a, z)) => {
                        p.text(b.center() - Vec2::new(0.0, 9.0 * ls), egui::Align2::CENTER_CENTER, a, font.clone(), col);
                        p.text(b.center() + Vec2::new(0.0, 9.0 * ls), egui::Align2::CENTER_CENTER, z, font, col);
                    }
                    None => {
                        p.text(b.center(), egui::Align2::CENTER_CENTER, &label, font, col);
                    }
                }
            } else if mode == PadMode::SeqCall {
                // A sequence pad: its name, and its length on the right; lit while it plays.
                p.rect_filled(b, 1.5, if lit { Color32::from_gray(0x34) } else if resp.hovered() && !label.is_empty() { Color32::from_gray(0x1e) } else { PAD_BG });
                if let Some(sq) = self.prefs.perf_sampler_seqs.get(k).filter(|_| !label.is_empty()) {
                    let font = egui::FontId::proportional(16.0 * ls);
                    p.text(Pos2::new(b.left() + 12.0 * ls, b.center().y), egui::Align2::LEFT_CENTER, &label, font.clone(), if lit { fill } else { Color32::WHITE });
                    let bars = if sq.bars <= 1 { "1Bar".to_string() } else { format!("{}Bars", sq.bars) };
                    p.text(Pos2::new(b.right() - 10.0 * ls, b.center().y), egui::Align2::RIGHT_CENTER, bars, font, Color32::from_gray(0xa0));
                }
            } else if mode == PadMode::Scratch {
                // The slot's colour and number, and its sample's title; framed while on the deck.
                p.rect_filled(b, 1.5, if resp.hovered() && !label.is_empty() { Color32::from_gray(0x1e) } else { PAD_BG });
                if lit {
                    p.rect_stroke(b, 1.5, Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Inside);
                }
                let on = !label.is_empty();
                let chip = Rect::from_center_size(Pos2::new(b.left() + 16.0 * ls, b.center().y), Vec2::splat(20.0 * ls));
                p.rect_filled(chip, 2.0, if on { fill } else { Color32::from_gray(0x2a) });
                p.text(chip.center(), egui::Align2::CENTER_CENTER, (App::scratch_slot(i, k) + 1).to_string(), theme::bold(12.0 * ls), if on { Color32::BLACK } else { Color32::from_gray(0x5a) });
                let clip = Rect::from_min_max(Pos2::new(chip.right() + 6.0 * ls, b.top()), b.right_bottom() - Vec2::new(4.0 * ls, 0.0)).intersect(p.clip_rect());
                p.with_clip_rect(clip).text(Pos2::new(chip.right() + 6.0 * ls, b.center().y), egui::Align2::LEFT_CENTER, &label, egui::FontId::proportional(16.0 * ls), if lit { theme::ACCENT } else { Color32::WHITE });
            } else if mode == PadMode::Stems {
                // A STEMS pad: the part's colour chip and its name at the left; blue and framed
                // while the part sounds.
                p.rect_filled(b, 1.5, if resp.hovered() { Color32::from_gray(0x1e) } else { PAD_BG });
                let off = fill != stems::PARTS[self.stem_at(k) % 4].2;
                let col = if off { Color32::from_gray(0x5a) } else if lit { theme::ACCENT } else { Color32::WHITE };
                if lit {
                    p.rect_stroke(b, 1.5, Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Inside);
                }
                p.rect_filled(Rect::from_center_size(Pos2::new(b.left() + 12.0 * ls, b.center().y), Vec2::splat(11.0 * ls)), 0.0, fill);
                let at = Pos2::new(b.left() + 25.0 * ls, b.center().y);
                let font = egui::FontId::proportional(16.0 * ls);
                match label.split_once(' ').filter(|_| grid4) {
                    // Two lines on the tall pads.
                    Some((a, z)) => {
                        p.text(at - Vec2::new(0.0, 9.0 * ls), egui::Align2::LEFT_CENTER, a, font.clone(), col);
                        p.text(at + Vec2::new(0.0, 9.0 * ls), egui::Align2::LEFT_CENTER, z, font, col);
                    }
                    None => {
                        p.text(at, egui::Align2::LEFT_CENTER, &label, font, col);
                    }
                }
            } else if mode == PadMode::Slicer {
                // A slice pad: its number in the middle; the slice playing is lit.
                p.rect_filled(b, 1.5, if lit { fill } else if resp.hovered() { Color32::from_gray(0x1e) } else { PAD_BG });
                let col = if lit { Color32::WHITE } else if slicer_now.is_some() { Color32::from_gray(0xc8) } else { Color32::from_gray(0x5a) };
                p.text(b.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(16.0 * ls), col);
            } else if mode == PadMode::PadFx {
                // rekordbox's PAD FX pad: the colour chip, a white R box for release FX, the
                // name, and its beat or level on the right; brighter while held.
                let set = self.pad_set(i, self.perf.decks[i].padfx_bank, k);
                let (name, release, value) = (set.info().name, set.info().group == padfx::Group::Release, padfx::set_label(&set));
                p.rect_filled(b, 1.5, if lit { Color32::from_gray(0x34) } else if resp.hovered() { Color32::from_gray(0x1e) } else { PAD_BG });
                let font = egui::FontId::proportional(16.0 * ls);
                if grid4 {
                    // With a controller: the R box and the name at the top, the colour chip
                    // and the beat or level under them.
                    let (ny, vy) = (b.top() + 17.0 * ls, b.top() + 49.0 * ls);
                    let mut x = b.left() + 7.0 * ls;
                    if release {
                        let rb = Rect::from_min_size(Pos2::new(x, ny - 8.0 * ls), Vec2::splat(16.0 * ls));
                        p.rect_filled(rb, 1.0, Color32::WHITE);
                        p.text(rb.center(), egui::Align2::CENTER_CENTER, "R", theme::bold(13.0 * ls), Color32::BLACK);
                        x = rb.right() + 4.0 * ls;
                    }
                    p.text(Pos2::new(x, ny), egui::Align2::LEFT_CENTER, name, font.clone(), Color32::WHITE);
                    let chip = Rect::from_center_size(Pos2::new(b.left() + 12.0 * ls, vy), Vec2::splat(11.0 * ls));
                    p.rect_filled(chip, 0.0, fill);
                    p.text(Pos2::new(chip.right() + 8.0 * ls, vy), egui::Align2::LEFT_CENTER, value, font, Color32::WHITE);
                    continue;
                }
                let chip = Rect::from_center_size(Pos2::new(b.left() + 12.0 * ls, b.center().y), Vec2::splat(11.0 * ls));
                p.rect_filled(chip, 0.0, fill);
                let mut x = chip.right() + 8.0 * ls;
                if release {
                    let rb = Rect::from_min_size(Pos2::new(x, b.center().y - 8.0 * ls), Vec2::splat(16.0 * ls));
                    p.rect_filled(rb, 1.0, Color32::WHITE);
                    p.text(rb.center(), egui::Align2::CENTER_CENTER, "R", theme::bold(13.0 * ls), Color32::BLACK);
                    x = rb.right() + 4.0 * ls;
                }
                p.text(Pos2::new(x, b.center().y), egui::Align2::LEFT_CENTER, name, font.clone(), Color32::WHITE);
                p.text(Pos2::new(b.right() - 10.0 * ls, b.center().y), egui::Align2::RIGHT_CENTER, value, font, Color32::WHITE);
            } else {
                let hover = resp.hovered() && !lit;
                p.rect_filled(b, 1.5, if lit { fill } else if hover { Color32::from_gray(0x1e) } else { PAD_BG });
                if mode == PadMode::BeatLoop {
                    // rekordbox's BEAT LOOP pad: the size in the middle, white.
                    let text_col = if lit { Color32::BLACK } else if loaded { Color32::WHITE } else { Color32::from_gray(0x5a) };
                    p.text(b.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(16.0 * ls), text_col);
                } else {
                    let text_col = if lit { Color32::BLACK } else { Color32::from_gray(0x5a) };
                    p.text(Pos2::new(b.left() + 9.0 * ls, b.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(17.0 * ls), text_col);
                }
            }
        }
        if let Some(field) = comment_at {
            self.cue_comment(ui, field);
        }
        if let Some((cue, e)) = cue_edit {
            self.edit_cue(place, track_id, &cue, e);
        }
        if grid4 && (paged || keys) {
            // BEAT JUMP, KEY SHIFT and KEYBOARD page with < > at the far end of the pad mode's
            // row; grey at the first or last page (and KEYBOARD's without a hot cue).
            let (slot, last) = match mode {
                PadMode::BeatJump => (0, PAD_JUMPS.len() - 4),
                PadMode::KeyShift => (1, KEY_SHIFT_CTL.len() - 1),
                _ => (2, KEYBOARD_CTL.len() - 1),
            };
            let live = !keys || keyboard_cue(self.perf.decks[i].key_cue, c).is_some();
            let x0 = if right { pads_x0 } else { pads_x1 - 83.0 };
            for (n, label) in ["<", ">"].into_iter().enumerate() {
                let bx = x0 + n as f32 * 44.0;
                let r = low.r(bx, row_y(175.0), bx + 39.0, row_y(201.0));
                let page = self.perf.decks[i].pad_page[slot];
                let can = live && if n == 0 { page > 0 } else { page < last };
                let resp = flat(ui, r, ui.scope_id().with(("pad-page", n)), &[label], !can, Look::Box(Color32::from_gray(0x5a)), 14.0 * ls);
                if resp.clicked() && can {
                    self.perf.decks[i].pad_page[slot] = if n == 0 { page - 1 } else { page + 1 };
                }
            }
        } else if grid4 {
            // HOT CUE, BEAT LOOP and PAD FX: a thin bar at the right of the pads, two rows of
            // the four long; a click or a drag moves them there.
            if !matches!(mode, PadMode::MemoryCue | PadMode::Slicer | PadMode::SeqCall | PadMode::Censor | PadMode::Stems | PadMode::Scratch) {
                let bar = low.r(pads_x1 - 5.0, 18.0, pads_x1 - 1.0, 163.0);
                let max = cols as f32 - 2.0;
                let h = bar.height() * 2.0 / cols as f32;
                let y = bar.top() + (bar.height() - h) * scroll / max;
                ui.painter().rect_filled(Rect::from_min_size(Pos2::new(bar.left(), y), Vec2::new(bar.width(), h)), 1.0, Color32::from_gray(0x70));
                let resp = ui.interact(bar.expand2(Vec2::new(3.0 * ls, 0.0)), ui.scope_id().with("bank"), Sense::click_and_drag());
                if let Some(pt) = resp.interact_pointer_pos().filter(|_| resp.clicked() || resp.dragged()) {
                    let f = ((pt.y - bar.top() - h / 2.0) / (bar.height() - h)).clamp(0.0, 1.0);
                    self.perf.decks[i].pad_scroll = f * max;
                }
            }
        } else if one_list && !keys && !matches!(mode, PadMode::MemoryCue | PadMode::Slicer | PadMode::SeqCall | PadMode::Censor | PadMode::Stems | PadMode::Scratch) {
            // 2Deck Vertical: a thin bar beside the pads (on the jog's side), eight rows long.
            let (bx0, bx1) = if right { (pads_x0 - 6.0, pads_x0 - 2.0) } else { (pads_x1 + 2.0, pads_x1 + 6.0) };
            let bar = low.r(bx0, row0, bx1, row0 + 8.0 * row_dy - (row_dy - row_h));
            let max = cols as f32 - 2.0;
            let h = bar.height() * 2.0 / cols as f32;
            let y = bar.top() + (bar.height() - h) * scroll / max;
            ui.painter().rect_filled(Rect::from_min_size(Pos2::new(bar.left(), y), Vec2::new(bar.width(), h)), 1.0, Color32::from_gray(0x70));
            let resp = ui.interact(bar.expand2(Vec2::new(3.0 * ls, 0.0)), ui.scope_id().with("bank"), Sense::click_and_drag());
            if let Some(pt) = resp.interact_pointer_pos().filter(|_| resp.clicked() || resp.dragged()) {
                let f = ((pt.y - bar.top() - h / 2.0) / (bar.height() - h)).clamp(0.0, 1.0);
                self.perf.decks[i].pad_scroll = f * max;
            }
        } else if !matches!(mode, PadMode::MemoryCue | PadMode::Slicer | PadMode::SeqCall | PadMode::Censor | PadMode::Stems | PadMode::Scratch) {
            // The page bar under the pads: A–H or I–P.
            let bar = low.r(pads_x0, 158.0, pads_x1, 162.0);
            let p = ui.painter();
            p.rect_filled(bar, 0.0, Color32::from_gray(0x30));
            if keys {
                // KEYBOARD's scroll bar: a click or a drag moves the keys there.
                let max = (KEY_COLS - 2) as f32;
                let w = bar.width() * 2.0 / KEY_COLS as f32;
                let x = bar.left() + (bar.width() - w) * self.perf.decks[i].key_scroll / max;
                p.rect_filled(Rect::from_min_size(Pos2::new(x, bar.top()), Vec2::new(w, bar.height())), 0.0, Color32::from_gray(0x70));
                let hit = bar.expand2(Vec2::new(0.0, 4.0 * ls));
                let resp = ui.interact(hit, ui.scope_id().with("key-scroll"), Sense::click_and_drag());
                if let Some(pt) = resp.interact_pointer_pos().filter(|_| resp.clicked() || resp.dragged()) {
                    let f = ((pt.x - bar.left() - w / 2.0) / (bar.width() - w)).clamp(0.0, 1.0);
                    self.perf.decks[i].key_scroll = f * max;
                }
            } else {
                // The pads' scroll bar (A–H … I–P): a click or a drag moves them there.
                let max = cols as f32 - 2.0;
                let w = bar.width() * 2.0 / cols as f32;
                let x = bar.left() + (bar.width() - w) * scroll / max;
                p.rect_filled(Rect::from_min_size(Pos2::new(x, bar.top()), Vec2::new(w, bar.height())), 0.0, Color32::from_gray(0x70));
                let hit = bar.expand2(Vec2::new(0.0, 4.0 * ls));
                let resp = ui.interact(hit, ui.scope_id().with("bank"), Sense::click_and_drag()); 
                if let Some(pt) = resp.interact_pointer_pos().filter(|_| resp.clicked() || resp.dragged()) {
                    let f = ((pt.x - bar.left() - w / 2.0) / (bar.width() - w)).clamp(0.0, 1.0);
                    self.perf.decks[i].pad_scroll = f * max;
                }
            }
        }
        // Pad mode. In the PAD Display its button fits the mode's name, as rekordbox's.
        let mode_w = if grid4 { ui.painter().layout_no_wrap(mode.label().to_string(), theme::bold(14.0 * ls), Color32::WHITE).size().x / ls + 54.0 } else { 150.0 };
        {
            let (x0, x1) = if right { (pads_x1 - mode_w, pads_x1) } else { (pads_x0, pads_x0 + mode_w) };
            let dd = low.r(x0, dy0, x1, dy1);
            let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(dd));
            let btn = egui::Button::new("").fill(BTN).corner_radius(2.0).min_size(dd.size());
            let mut pick = None;
            egui::containers::menu::MenuButton::from_button(btn).ui(&mut cu, |ui| {
                ui.set_min_width(130.0);
                theme::rb_menu_style(ui);
                // rekordbox's list; the modes rekordcraft lacks are there, greyed.
                for (label, m) in PAD_MENU {
                    if theme::menu_tick(ui, m == mode, true, label) {
                        pick = Some(m);
                        ui.close();
                    }
                }
            });
            label_chevron(ui, dd, mode.label(), theme::bold(14.0 * ls), true, 10.0 * ls, 8.0 * ls);
            if let Some(m) = pick {
                self.perf.decks[i].pad_mode = m;
            }
        }
        // ACTIVE CENSOR's row: to the previous or next section, and the effect's beat.
        if mode == PadMode::Censor {
            // The PAD Display's row is wider (measured on the live app).
            let (ws, gaps) = if grid4 { ([44.0, 44.0, 39.0, 39.0], [13.0, 15.0, 5.0]) } else { ([48.0, 48.0, 30.0, 30.0], [3.0, 8.0, 3.0]) };
            let total: f32 = ws.iter().sum::<f32>() + gaps.iter().sum::<f32>();
            let mut x = if right { pads_x0 } else { pads_x1 - total };
            for (n, w) in ws.into_iter().enumerate() {
                let r = low.r(x, 174.0, x + w, 202.0);
                x += w + gaps.get(n).copied().unwrap_or(0.0);
                let (label, tip) = match n {
                    0 => ("◀", "Go to the previous censor section"),
                    1 => ("▶", "Go to the next censor section"),
                    2 => ("<", "TRANS's or V.BRAKE's beat in this section: shorter"),
                    _ => (">", "TRANS's or V.BRAKE's beat in this section: longer"),
                };
                let resp = flat(ui, r, ui.scope_id().with(("censor-row", n)), &[label], false, Look::Fill, 13.0 * ls).on_hover_text(tip);
                if resp.clicked() {
                    match n {
                        0 | 1 => self.censor_jump(i, n == 1),
                        _ => self.censor_step(i, n == 3),
                    }
                }
            }
        }
        // SLICER's row at the far end: Slicer Loop, the range back and on, its length in beats
        // and the roll's length.
        if mode == PadMode::Slicer {
            // The PAD Display's row is wider (measured on the live app).
            let (ws, gaps) = if grid4 { ([37.0, 24.0, 24.0, 101.0, 94.0], [13.0, 10.0, 15.0, 8.0]) } else { ([34.0, 30.0, 30.0, 96.0, 84.0], [6.0; 4]) };
            let total: f32 = ws.iter().sum::<f32>() + gaps.iter().sum::<f32>();
            let mut x = if right { pads_x0 } else { pads_x1 - total };
            let sl = self.perf.decks[i].slicer;
            for (n, w) in ws.into_iter().enumerate() {
                let r = low.r(x, 174.0, x + w, 202.0);
                x += w + gaps.get(n).copied().unwrap_or(0.0);
                let id = ui.scope_id().with(("slicer", n));
                let range = format!("‹⋯ {} ⋯›", sl.beats);
                let (label, tip): (&str, &str) = match n {
                    0 => ("", "Slicer Loop: at the end of the range the track goes back to its beginning"),
                    1 => ("◀", "Shift the range back by its length, the track with it"),
                    2 => ("▶", "Shift the range on by its length, the track with it"),
                    3 => (&range, "The slicer range in beats: click for longer, right-click for shorter"),
                    _ => ("", "The slice roll's length: click for longer, right-click for shorter"),
                };
                let resp = flat(ui, r, id, &[label], n == 0 && sl.looped, Look::Fill, 13.0 * ls).on_hover_text(tip);
                // The loop icons and the roll's "‹ 1/2 ⮐›", drawn as rekordbox's.
                let p = ui.painter();
                if n == 0 {
                    draw_return(p, r.center(), 6.5 * ls, Color32::WHITE);
                } else if n == 4 {
                    let font = theme::bold(13.0 * ls);
                    let g = p.layout_no_wrap(format!("‹ {}", beats_label(sl.roll)), font.clone(), Color32::WHITE);
                    let (iw, gap) = (13.0 * ls, 3.0 * ls);
                    let end = p.layout_no_wrap("›".into(), font, Color32::WHITE);
                    let total = g.size().x + gap + iw + end.size().x;
                    let x0 = r.center().x - total / 2.0;
                    let y = r.center().y;
                    let w = g.size().x;
                    p.galley(Pos2::new(x0, y - g.size().y / 2.0), g, Color32::WHITE);
                    draw_return(p, Pos2::new(x0 + w + gap + iw / 2.0, y), 6.0 * ls, Color32::WHITE);
                    p.galley(Pos2::new(x0 + w + gap + iw, y - end.size().y / 2.0), end, Color32::WHITE);
                }
                let up = resp.clicked();
                let down = resp.secondary_clicked();
                if up && n == 0 {
                    self.set_slicer_loop(i as u8, !sl.looped);
                } else if up && n < 3 {
                    self.shift_slicer(i, n == 2, &beat_s);
                }
                let d = &mut self.perf.decks[i].slicer;
                match n {
                    3 if up || down => {
                        let k = SLICER_RANGES.iter().position(|v| *v == d.beats).unwrap_or(0);
                        d.beats = SLICER_RANGES[if up { (k + 1).min(3) } else { k.saturating_sub(1) }];
                        d.start = None;
                    }
                    4 if up || down => {
                        let k = SLICER_ROLLS.iter().position(|v| *v == d.roll).unwrap_or(2);
                        d.roll = SLICER_ROLLS[if up { (k + 1).min(3) } else { k.saturating_sub(1) }];
                    }
                    _ => {}
                }
            }
        }
        // PAD FX: the settings gear beside the pad mode, and the banks 1 and 2 at the far end.
        if mode == PadMode::PadFx {
            let x = if right { pads_x1 - mode_w - 8.0 - 30.0 } else { pads_x0 + mode_w + 8.0 };
            let gear = low.r(x, dy0, x + 30.0, dy1);
            let editing = self.perf.decks[i].padfx.edit;
            let gresp = flat(ui, gear, ui.scope_id().with("padfx-gear"), &[""], editing, Look::Fill, 12.0 * ls).on_hover_text("PAD FX edit mode: choose the pads' effects and set them");
            draw_gear(ui.painter(), gear.center(), 7.0 * ls, if editing { Color32::BLACK } else { Color32::WHITE });
            if gresp.clicked() {
                self.padfx_off(i);
                self.perf.decks[i].padfx.edit = !editing;
            }
            let x0 = if right { pads_x0 } else { pads_x1 - 2.0 * 54.0 - 4.0 };
            for (n, bank) in [1u8, 2].into_iter().enumerate() {
                let bx = x0 + n as f32 * 58.0;
                let r = low.r(bx, row_y(174.0), bx + 54.0, row_y(202.0));
                let on = self.perf.decks[i].padfx_bank == bank;
                let resp = flat(ui, r, ui.scope_id().with(("padfx-bank", bank)), &[&bank.to_string()], on, Look::Fill, 13.0 * ls).on_hover_text(format!("PAD FX{bank}"));
                if resp.clicked() {
                    self.perf.decks[i].padfx_bank = bank;
                }
            }
        }
        // KEYBOARD: the Edit button (the pads then pick or set the hot cue) and the hot cue the
        // pads play, beside the pad mode, as rekordbox's.
        if mode == PadMode::Keyboard {
            let x = if right { pads_x1 - mode_w - 8.0 - 30.0 } else { pads_x0 + mode_w + 8.0 };
            let gear = low.r(x, dy0, x + 30.0, dy1);
            let editing = self.perf.decks[i].key_edit;
            let gresp = flat(ui, gear, ui.scope_id().with("key-edit"), &[""], editing, Look::Fill, 12.0 * ls).on_hover_text("KEYBOARD Edit button: Set or select a Hot Cue to use in a KEYBOARD function");
            draw_gear(ui.painter(), gear.center(), 7.0 * ls, if editing { Color32::BLACK } else { Color32::WHITE });
            if gresp.clicked() {
                self.perf.decks[i].key_edit = !editing;
            }
            let x2 = if right { x - 12.0 - 70.0 } else { x + 30.0 + 12.0 };
            let dd = low.r(x2, dy0, x2 + 70.0, dy1);
            let cue = keyboard_cue(self.perf.decks[i].key_cue, c);
            let resp = ui.interact(dd, ui.scope_id().with("key-cue"), Sense::click()).on_hover_text("Select a Hot Cue used in a KEYBOARD function");
            let p = ui.painter();
            p.rect_filled(dd, 2.0, if resp.hovered() { Color32::from_gray(0x3a) } else { BTN });
            let chip = Rect::from_center_size(Pos2::new(dd.left() + 22.0 * ls, dd.center().y), Vec2::splat(18.0 * ls));
            match cue {
                Some(h) => {
                    p.rect_filled(chip, 1.5, slot_cue(h).and_then(waveform::own_color).unwrap_or(waveform::hot_cue_color(h as u32 + 1)));
                    p.text(chip.center(), egui::Align2::CENTER_CENTER, ((b'A' + h as u8) as char).to_string(), theme::bold(13.0 * ls), Color32::BLACK);
                }
                None => {
                    p.text(chip.center(), egui::Align2::CENTER_CENTER, "–", theme::bold(13.0 * ls), Color32::from_gray(0x90));
                }
            }
            let o = Pos2::new(dd.right() - 18.0 * ls, dd.center().y);
            let st = Stroke::new(1.5, Color32::WHITE);
            p.line_segment([o + Vec2::new(-5.0, -2.5) * ls, o + Vec2::new(0.0, 2.5) * ls], st);
            p.line_segment([o + Vec2::new(0.0, 2.5) * ls, o + Vec2::new(5.0, -2.5) * ls], st);
            let mut pick = None;
            egui::Popup::menu(&resp).show(|ui| {
                theme::rb_menu_style(ui);
                let set: Vec<usize> = (0..16).filter(|&h| c.p.hotcues[h].enabled.get() > 0.0).collect();
                if set.is_empty() {
                    ui.label("If no Hot Cues are displayed, click a KEYBOARD Edit button to set a Hot Cue.");
                }
                for h in set {
                    let letter = ((b'A' + h as u8) as char).to_string();
                    if theme::menu_tick(ui, cue == Some(h), true, &letter) {
                        pick = Some(h);
                        ui.close();
                    }
                }
            });
            if let Some(h) = pick {
                self.perf.decks[i].key_cue = Some(h);
            }
        }
        // 2Deck Vertical moves the middle column's parts (rekordbox 7, measured): the loop
        // block and INT keep their order, squeezed down to 62 %, under a higher top; CUE and
        // PLAY likewise, lower down.
        let vy = |y: f32| if one_col { 0.62 * y + 23.1 } else { y };
        let vcue = |y: f32| if one_col { 0.62 * y + 54.5 } else { y };
        // Loop block: size (click: loop that many beats), halve / double, AUTO / MANUAL.
        {
            let (lx0, lx1) = mx(944.0, 1059.0);
            let manual = self.perf.decks[i].manual_loop;
            let looping = c.loop_enabled.get_bool();
            let size = c.beatloop_size.get();
            let box_r = low.r(lx0, vy(20.0), lx1, vy(72.0));
            let label = if manual { if looping { "EXIT".to_string() } else { "RELOOP".to_string() } } else { beats_label(size) };
            let resp = flat(ui, box_r, ui.scope_id().with("loopsize"), &[&label], looping, Look::Box(LOOP), if manual { 13.0 * ls } else { 19.0 * ls });
            if resp.clicked() {
                let ctrl = if manual { &c.reloop_toggle } else { &c.beatloop_toggle };
                press(ctrl, true);
                press(ctrl, false);
            }
            let half = (lx1 - lx0 - 5.0) / 2.0;
            let a = low.r(lx0, vy(77.0), lx0 + half, vy(129.0));
            let b = low.r(lx1 - half, vy(77.0), lx1, vy(129.0));
            if manual {
                // Lit while adjusting that point with the jog (pressed during a loop).
                let adjust = c.loop_adjust.get();
                hold(ui, a, &c.loop_in, "IN", adjust == 1.0, LOOP, 13.0 * ls);
                hold(ui, b, &c.loop_out, "OUT", adjust == 2.0, LOOP, 13.0 * ls);
            } else {
                for (rr, ctrl, fwd) in [(a, &c.loop_halve, false), (b, &c.loop_double, true)] {
                    let id = ui.scope_id().with(("hold", ctrl.id));
                    let resp = flat(ui, rr, id, &[""], false, Look::Fill, 1.0);
                    held(ui, &resp, id, ctrl);
                    chevron(ui.painter(), rr.center(), 6.0 * ls, fwd, Color32::WHITE);
                }
            }
            let au = low.r(lx0, vy(137.0), lx0 + half, vy(165.0));
            let ma = low.r(lx1 - half, vy(137.0), lx1, vy(165.0));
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
        {
            let rr = 30.0 * ls;
            let cue_c = low.p(cue_x, vcue(96.0));
            let resp = ui.interact(Rect::from_center_size(cue_c, Vec2::splat(rr * 2.0)), ui.scope_id().with("cue"), Sense::click_and_drag());
            held(ui, &resp, ui.scope_id().with("cue"), &c.cue_default);
            let p = ui.painter();
            let ring = if !loaded { CUE_DIM } else { CUE_ON };
            // As rekordbox: an orange ring, never filled; pressed, a little lighter inside.
            let down = resp.is_pointer_button_down_on();
            p.circle_filled(cue_c, rr, Color32::from_gray(if down { 0x33 } else { 0x1c }));
            p.circle_stroke(cue_c, rr - 1.0 * ls, Stroke::new(2.5 * ls, ring));
            let tc = if loaded { Color32::WHITE } else { CUE_DIM };
            p.text(cue_c, egui::Align2::CENTER_CENTER, "CUE", theme::bold(13.0 * ls), tc);

            let play_c = low.p(cue_x, vcue(175.0));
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
            play_icon(p, play_c, h, playing, tri);
        }
        // INT: the deck's control mode. Only INTERNAL here (no DVS): ABSOLUTE and RELATIVE are
        // locked, as rekordbox shows them without a DVS licence.
        {
            let ir = low.r(cue_x - 37.0, vy(20.0), cue_x + 37.0, vy(47.0));
            let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(ir));
            let btn = egui::Button::new("").fill(BTN).corner_radius(2.0).min_size(ir.size());
            egui::containers::menu::MenuButton::from_button(btn).ui(&mut cu, |ui| {
                ui.set_min_width(110.0);
                theme::rb_menu_style(ui);
                for label in ["ABSOLUTE", "RELATIVE"] {
                    let top = ui.cursor().top();
                    theme::menu_tick(ui, false, false, label);
                    let r = Rect::from_min_max(Pos2::new(ui.min_rect().left(), top), Pos2::new(ui.min_rect().right(), ui.cursor().top()));
                    ui.interact(r, ui.scope_id().with(("int-nr", label)), Sense::hover()).on_hover_text("DVS is not ready yet");
                }
                if theme::menu_tick(ui, true, true, "INTERNAL") {
                    ui.close();
                }
            });
            label_chevron(ui, ir, "INT", theme::bold(13.0 * ls), false, 8.0 * ls, 8.0 * ls);
        }
        // Jog: platter ring with the rotation marker, BPM, tempo and range in the centre.
        // 2Deck Vertical's jog is larger (129 units across against 92) and higher.
        let (jog_y, jog_k) = if one_col { (103.0, 129.0 / 92.0) } else { (112.0, 1.0) };
        self.jog(ui, low.p(jog_x, jog_y), 92.0 * ls * jog_k, i, loaded, pos, dur, ls * jog_k);
        // SLIP, Q and MT.
        {
            let (x0, x1) = slip_x;
            // With the key shifted, MT's place holds KEY RESET (rekordbox's VirtualDeckPanel
            // KeyResetButton): plain text; a click takes the key back to the track's.
            let shifted = loaded && c.p.pitch_adjust.get().round() != 0.0;
            if shifted {
                let r = if one_col { low.r(x0, 157.0, x1, 186.0) } else { low.r(x0, 168.0, x1, 210.0) };
                let resp = ui.interact(r, ui.scope_id().with("key-reset"), Sense::click()).on_hover_text("KEY RESET: back to the track's own key");
                let col = if resp.hovered() { Color32::WHITE } else { Color32::from_gray(0xe0) };
                let p = ui.painter();
                p.text(Pos2::new(r.center().x, r.center().y - 8.0 * ls), egui::Align2::CENTER_CENTER, "KEY", egui::FontId::proportional(14.0 * ls), col);
                p.text(Pos2::new(r.center().x, r.center().y + 8.0 * ls), egui::Align2::CENTER_CENTER, "RESET", egui::FontId::proportional(14.0 * ls), col);
                if resp.clicked() {
                    self.perf.decks[i].key_sync = false;
                    e().set(&c.p.pitch_adjust, 0.0);
                }
            }
            let rows: &[(f32, f32, &str, &Control)] = if one_col {
                &[(34.0, 52.0, "SLIP", &c.p.slip_enabled), (63.0, 81.5, "Q", &c.quantize), (163.5, 182.0, "MT", &c.keylock)]
            } else {
                &[(20.0, 47.0, "SLIP", &c.p.slip_enabled), (66.0, 96.0, "Q", &c.quantize), (175.0, 205.0, "MT", &c.keylock)]
            };
            for &(y0, y1, label, ctrl) in rows.iter().filter(|r| !(shifted && r.2 == "MT")) {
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
        if let Some(id) = dropped.and_then(|x| self.resolve_drop(x)) {
            self.perf_load(n, id);
        }
        if let Some(from) = doubled {
            self.instant_double(n, from);
        }
    }


    /// GRID EDIT and PHRASE EDIT in rekordbox's 3-row block. The controls are Export mode's
    /// (`grid_panel`), run on this deck's track and grid state; the extra ones (the bar count,
    /// coarse shift and interval, PLAY) are here.
    #[allow(clippy::too_many_arguments)]
    fn perf_grid(&mut self, ui: &mut egui::Ui, low: &Grid, right: bool, i: usize, pos: f64, dur: f64, loaded: bool, track: Option<&rekordcraft_core::library::Track>, a: Option<Arc<rekordcraft_core::analysis::Analysis>>) {
        let ls = low.s();
        let x0 = if right { 20.0 } else { 67.0 };
        let cells = crate::deck::GridCells { o: low.p(x0, 42.0), cell: 80.0 * low.sx, row: 45.0 * low.sy, gap: 8.0 * low.sx, font: 13.0 * ls };
        let area = Rect::from_min_max(low.p(x0 - 10.0, 0.0), low.p(x0 + 9.0 * 88.0, 220.0));
        let c = self.perf.decks[i].c();
        let playing = c.play.get_bool();
        // This deck's track and grid state stand in for Export mode's while the panel runs.
        let view = crate::deck::View {
            track: track.cloned(),
            analysis: a.clone(),
            cues: track.map(|t| t.cues.clone()).unwrap_or_default(),
            pos,
            dur,
            looping: self.perf.decks[i].player.looping(),
            loop_marks: self.perf.decks[i].player.loop_marks(),
            playing,
            loaded,
        };
        self.swap_grid_state(i);
        self.grid_cells = Some(cells);
        let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(area));
        self.grid_panel(&mut cu, &view);
        // Coarse shift and interval, beside the fine ones the panel has.
        let can_edit = a.is_some() && !self.grid_locked();
        let box_fill = Color32::from_gray(0x2a);
        for (col, row, label, tip) in [(2.0, 0.0, "◀◀◀", "Shift the beat grid well to the left"), (5.0, 0.0, "▶▶▶", "Shift the beat grid well to the right"), (2.0, 1.0, "▶▶◀◀", "Narrow the beat interval a lot"), (5.0, 1.0, "◀◀▶▶", "Widen the beat interval a lot")] {
            let rect = cells.rect(col, row, 0);
            let r = crate::deck::row_box(&mut cu, rect, label, box_fill, can_edit);
            let fg = if !can_edit { Color32::from_gray(0x55) } else if r.hovered() { Color32::WHITE } else { Color32::from_gray(0xe0) };
            grid_glyph(cu.painter(), rect, label, fg, ls);
            let hit = can_edit && crate::deck::pressed(&cu, &r);
            r.on_hover_text(tip);
            if hit {
                match label {
                    "◀◀◀" => self.grid_op(pos, |s, k, _| rekordcraft_core::analysis::shift_sections(s, k, -20.0)),
                    "▶▶▶" => self.grid_op(pos, |s, k, _| rekordcraft_core::analysis::shift_sections(s, k, 20.0)),
                    "▶▶◀◀" => self.grid_op(pos, |s, k, t| {
                        let b = s[k].bpm + 0.1;
                        rekordcraft_core::analysis::set_section_bpm(s, k, t, b)
                    }),
                    _ => self.grid_op(pos, |s, k, t| {
                        let b = s[k].bpm - 0.1;
                        rekordcraft_core::analysis::set_section_bpm(s, k, t, b)
                    }),
                }
            }
        }
        self.grid_cells = None;
        self.swap_grid_state(i);
        // The bar and beat at the playhead.
        let bars = a.as_ref().and_then(|a| a.bar_beat_at(pos * 1000.0)).map(|(b, k)| format!("{b}.{k}Bars")).unwrap_or_default();
        let br = cells.rect(0.0, 0.0, 0);
        let p = ui.painter();
        p.rect_filled(br, 2.0, Color32::from_gray(0x2a));
        p.text(br.center(), egui::Align2::CENTER_CENTER, bars, theme::bold(13.0 * ls), Color32::WHITE);
        // Auto Gain under it, while Preferences › Controller › Mixer has it on.
        let kr = cells.rect(0.0, 1.0, 0);
        self.auto_gain_knob(ui, i, kr.center(), kr.height() * 0.38);
        // PLAY, small, as the panel has it.
        let pc = cells.rect(0.0, 2.0, 0).center();
        let pr = cells.row * 0.42;
        let resp = ui.interact(Rect::from_center_size(pc, Vec2::splat(pr * 2.0)), ui.scope_id().with("grid-play"), Sense::click());
        if resp.clicked() && loaded {
            e().set(&c.play, if playing { 0.0 } else { 1.0 });
        }
        let p = ui.painter();
        let ring = if playing { theme::PLAY } else if loaded { PLAY_DIM.gamma_multiply(1.4) } else { PLAY_DIM };
        p.circle_stroke(pc, pr, Stroke::new(1.8 * ls, ring));
        let h = 5.0 * ls;
        let tri = if playing { theme::PLAY } else { Color32::from_gray(if loaded { 0x90 } else { 0x55 }) };
        play_icon(p, pc, h, playing, tri);
    }

    /// Trade this deck's track and GRID EDIT state with Export mode's deck (twice: back again).
    fn swap_grid_state(&mut self, i: usize) {
        let d = &mut self.perf.decks[i];
        let x = &mut self.deck;
        std::mem::swap(&mut x.track_id, &mut d.track);
        std::mem::swap(&mut x.grid_marker, &mut d.grid.marker);
        std::mem::swap(&mut x.taps, &mut d.grid.taps);
        std::mem::swap(&mut x.undo, &mut d.grid.undo);
        std::mem::swap(&mut x.redo, &mut d.grid.redo);
        std::mem::swap(&mut x.metronome, &mut d.grid.metronome);
        std::mem::swap(&mut x.metro_sig, &mut d.grid.metro_sig);
    }

    /// The jog: drag it to scratch; the ring turns with the track (33⅓ rpm, or 45). The centre shows
    /// the BPM, the tempo change and the tempo range (click the range for the next one).
    #[allow(clippy::too_many_arguments)]
    fn jog(&mut self, ui: &mut egui::Ui, c0: Pos2, r: f32, i: usize, loaded: bool, pos: f64, dur: f64, s: f32) {
        // Switch JOG Display: HOT CUE COUNTDOWN wants the time to the next hot cue ahead.
        let countdown = self.prefs.settings.jog_countdown;
        let next_hot = self.perf.decks[i]
            .track
            .and_then(|id| self.lib.track(id))
            .and_then(|t| t.cues.iter().filter(|c| c.hot_cue > 0).map(|c| f64::from(c.time_ms) / 1000.0 - pos).filter(|d| *d > 0.0).min_by(f64::total_cmp));
        let playing = self.perf.decks[i].player.is_playing();
        let d = &mut self.perf.decks[i];
        let c = d.c();
        // The seconds of a turn.
        let turn_s = if c.p.jog_45.get_bool() { 60.0 / 45.0 } else { 1.8 };
        let id = ui.scope_id().with("jog");
        let resp = ui.interact(Rect::from_center_size(c0, Vec2::splat(r * 2.0)), id, Sense::click_and_drag());
        if loaded {
            let frame = f64::from(ui.input(|i| i.stable_dt).clamp(1.0 / 240.0, 0.1));
            if resp.drag_started() {
                if d.coast.take().is_none() {
                    // Caught while coasting, the scrub (and what it resumes to) goes on.
                    d.scrub = Some(d.player.is_playing());
                    d.player.begin_scrub();
                }
                d.jog_vel = 0.0;
            }
            if resp.dragged() && d.scrub.is_some() {
                // Around the platter: the tangential part of the drag.
                let v = resp.drag_delta();
                let at = resp.interact_pointer_pos().unwrap_or(c0) - c0;
                let tangential = if at.length() > 1.0 { (at.x * v.y - at.y * v.x) / at.length() } else { v.x };
                let turn = std::f32::consts::TAU * r * 0.8;
                let dt = f64::from(tangential / turn) * turn_s;
                let from = d.player.scrub_target().unwrap_or(pos);
                d.player.scrub_to((from + dt).clamp(0.0, dur));
            }
            if resp.dragged() || resp.drag_stopped() {
                // The hand's speed around the platter, from the pointer's recent movement (the
                // last frames before letting go often have no movement at all).
                let v = ui.input(|i| i.pointer.velocity());
                let at = resp.interact_pointer_pos().unwrap_or(c0) - c0;
                let tangential = if at.length() > 1.0 { (at.x * v.y - at.y * v.x) / at.length() } else { v.x };
                let turn = std::f32::consts::TAU * r * 0.8;
                d.jog_vel = f64::from(tangential / turn) * turn_s;
            }
            if resp.drag_stopped() {
                if let Some(was) = d.scrub {
                    let goal = if was { c.rate_ratio.get() } else { 0.0 };
                    if (d.jog_vel - goal).abs() > 0.3 {
                        // The engine follows a scrub at up to 8× the normal speed.
                        d.coast = Some(d.jog_vel.clamp(-8.0, 8.0));
                    } else {
                        d.scrub = None;
                        d.player.end_scrub(was);
                    }
                }
            }
            // Coasting: the platter turns on; the motor pulls it to the track's speed (or to a
            // stop when the deck was paused) at a turntable's torque, then the scrub ends.
            if let (Some(v), Some(was)) = (d.coast, d.scrub) {
                let goal = if was { c.rate_ratio.get() } else { 0.0 };
                let v = rekordcraft_control::script::spin_down(v, goal, frame, 0.45);
                let from = d.player.scrub_target().unwrap_or(pos);
                let to = (from + v * frame).clamp(0.0, dur);
                d.player.scrub_to(to);
                let stuck = (to <= 0.0 && v < 0.0) || (to >= dur && v > 0.0);
                if (v - goal).abs() < 1e-9 || stuck {
                    d.coast = None;
                    d.scrub = None;
                    d.player.end_scrub(was);
                } else {
                    d.coast = Some(v);
                    ui.ctx().request_repaint();
                }
            }
        }
        let p = ui.painter();
        p.circle_filled(c0, r, Color32::from_gray(0x16));
        // As rekordbox: the white ring turns at 33⅓ rpm with a gap that marks the position, and a
        // red tick on the ring marks the cue point at the angle the position would have there.
        // Paused on the cue point, the gap starts at the tick.
        let ring_r = r - 3.5 * s;
        let ring_w = 7.0 * s;
        // 33⅓ rpm clockwise; the start of the track sits about 35° above 3 o'clock, as measured
        // on rekordbox's jog (seeking to several positions and reading the gap's angle).
        let angle = |t: f64| ((t * 360.0 / turn_s - 35.0).rem_euclid(360.0) as f32).to_radians();
        if loaded {
            // The gap is centred on the position, as rekordbox's: paused on the cue point, the
            // red mark sits in the middle of it.
            const GAP: f32 = 0.45; // radians, about 26°
            let a0 = angle(pos) + GAP / 2.0;
            let n = 72;
            let pts: Vec<Pos2> = (0..=n).map(|k| {
                // Clockwise from 3 o'clock, as egui's y points down.
                let a = a0 + (std::f32::consts::TAU - GAP) * k as f32 / n as f32;
                c0 + Vec2::new(a.cos(), a.sin()) * ring_r
            }).collect();
            p.add(egui::Shape::line(pts, Stroke::new(ring_w, Color32::WHITE)));
            // The band between the blue circle and the white ring, where the cue mark sits.
            let (inner, outer) = (r * 0.78 + 1.5 * s, ring_r - ring_w / 2.0 - 2.0 * s);
            let band = Stroke::new(outer - inner, RED);
            let mid = (inner + outer) / 2.0;
            let slip = c.p.slip_enabled.get_bool();
            if countdown {
                // As rekordbox: a red arc from 12 o'clock, anticlockwise, as long as the way to
                // the next hot cue out of 5 turns; none further away.
                if let Some(left) = next_hot.filter(|t| *t < 5.0 * turn_s) {
                    let sweep = (left / (5.0 * turn_s)) as f32 * std::f32::consts::TAU;
                    let top = -std::f32::consts::FRAC_PI_2;
                    let n = ((sweep / std::f32::consts::TAU) * 96.0).ceil().max(2.0) as usize;
                    let arc: Vec<Pos2> = (0..=n).map(|k| {
                        let a = top - sweep * k as f32 / n as f32;
                        c0 + Vec2::new(a.cos(), a.sin()) * mid
                    }).collect();
                    p.add(egui::Shape::line(arc, band));
                    // Paused, the arc only changes on a seek, which redraws anyway.
                    if playing {
                        ui.ctx().request_repaint();
                    }
                }
            } else if slip {
                // SLIP on: the whole band turns red and the cue mark yellow (rekordbox).
                p.circle_stroke(c0, mid, band);
            }
            let cue = c.cue_point.get();
            let rate = c.track_samplerate.get();
            if !countdown && cue >= 0.0 && rate > 0.0 {
                let a = angle(cue / 2.0 / rate);
                let dir = Vec2::new(a.cos(), a.sin());
                let tan = Vec2::new(-dir.y, dir.x);
                // A square between the blue circle and the white ring, clear of the ring, as
                // rekordbox's.
                let m = c0 + dir * mid;
                let h = (outer - inner) / 2.0;
                p.add(egui::Shape::convex_polygon(
                    vec![m - dir * h - tan * h, m - dir * h + tan * h, m + dir * h + tan * h, m + dir * h - tan * h],
                    if slip { SLIP_CUE } else { RED },
                    Stroke::NONE,
                ));
            }
        } else {
            p.circle_stroke(c0, ring_r, Stroke::new(ring_w, Color32::from_gray(0x33)));
        }
        p.circle_filled(c0, r * 0.78, Color32::from_gray(0x0c));
        p.circle_stroke(c0, r * 0.78, Stroke::new(3.0 * s, Color32::from_rgb(0x1f, 0x5f, 0xd0).gamma_multiply(if loaded { 1.0 } else { 0.6 })));
        // The tempo heard, pitch bend included.
        let bpm = c.visual_bpm.get();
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
        // A double-click on the BPM types a tempo, as rekordbox's: the tempo slider moves there,
        // within its range.
        let bpm_r = Rect::from_min_max(Pos2::new(x - 4.0 * s, y - 32.0 * s), Pos2::new(x + wg + fg + 4.0 * s, y + 2.0 * s));
        let editing = self.perf.decks[i].bpm_edit.is_some();
        if loaded {
            // A second click on the number within half a second (the Mac's own double-click
            // time is longer than egui's). It opens on the release, as the field must not see
            // the press that opened it.
            let resp = ui.interact(bpm_r, egui::Id::unique(("bpm-edit", i)), Sense::click_and_drag());
            // Held and dragged up or down, as rekordbox's: the tempo moves by the − / + step
            // (it follows the range) every 3 points, up faster, within the range.
            if resp.dragged() && !editing {
                let acc_id = egui::Id::unique(("bpm-drag", i));
                let acc = ui.data(|d| d.get_temp::<f32>(acc_id)).unwrap_or(0.0) - resp.drag_delta().y;
                let steps = (acc / 3.0).trunc();
                ui.data_mut(|d| d.insert_temp(acc_id, acc - steps * 3.0));
                let file = c.file_bpm.get();
                if steps != 0.0 && file > 0.0 {
                    let range = c.rate_range.get().max(1e-6);
                    let step_pct = if range >= 0.99 { 0.5 } else if range > 0.07 { 0.04 } else { 0.02 };
                    let pct = ((self.deck_bpm(i) / file - 1.0) * 100.0 / step_pct).round() + steps as f64;
                    let ratio = (1.0 + pct * step_pct / 100.0).clamp(1.0 - range, 1.0 + range);
                    self.set_deck_bpm(i, file * ratio);
                }
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            } else if resp.drag_stopped() {
                ui.data_mut(|d| d.remove::<f32>(egui::Id::unique(("bpm-drag", i))));
            }
            // Its hint is drawn above the jog, not as egui's tooltip: that one follows the
            // pointer and stays open when the pointer moves onto it, covering − / +.
            if resp.hovered() && !editing && self.perf.decks[i].bpm_notice.is_none() {
                let f = egui::FontId::proportional(11.0);
                let g = ui.fonts_mut(|fo| fo.layout_no_wrap("Double-click to directly enter the BPM value (a value within the tempo range).".into(), f, Color32::WHITE));
                let br = Rect::from_center_size(Pos2::new(c0.x, c0.y - r - 14.0 * s), g.size() + Vec2::new(12.0, 6.0));
                let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("bpm-hint")));
                p.rect_filled(br, 3.0, Color32::from_gray(0x20));
                p.rect_stroke(br, 3.0, Stroke::new(1.0, Color32::from_gray(0x50)), egui::StrokeKind::Inside);
                p.galley(br.center() - g.size() / 2.0, g, Color32::WHITE);
            }
            if resp.clicked() {
                let now = ui.input(|inp| inp.time);
                let last = egui::Id::unique(("bpm-last-click", i));
                // egui's own double-click too: both clicks can come in one frame.
                if resp.double_clicked() || ui.data(|d| d.get_temp::<f64>(last)).is_some_and(|t| now - t < 0.5) {
                    ui.data_mut(|d| d.remove::<f64>(last));
                    if !editing {
                        // As rekordbox's: the tempo opens selected, so the first key replaces it.
                        self.perf.decks[i].bpm_edit = Some(format!("{:.2}", c.bpm.get()));
                    }
                } else {
                    ui.data_mut(|d| d.insert_temp(last, now));
                }
            }
        } else {
            self.perf.decks[i].bpm_edit = None;
        }
        if let Some(mut text) = self.perf.decks[i].bpm_edit.take() {
            // rekordbox's field: a blue box, the selection light grey under dark text, typed
            // text white from the left.
            let fid = egui::Id::unique(("bpm-field", i));
            // As rekordbox's, the box is as wide as the tempo it opened with, a little margin
            // around it, and keeps that width while typing.
            let font = theme::bold(17.0 * s);
            let value_w = ui.fonts_mut(|fo| fo.layout_no_wrap(format!("{:.2}", c.bpm.get()), font.clone(), Color32::WHITE).size().x);
            let field = Rect::from_center_size(bpm_r.center(), Vec2::new(value_w + 8.0 * s, 24.0 * s));
            let blue = Color32::from_rgb(0x2b, 0x6c, 0xd9);
            // The box goes under the field where the field really stands (egui may make it wider
            // than asked, for the text, and centre it), so the two always line up.
            let under = ui.painter().add(egui::Shape::Noop);
            let out = ui
                .scope(|ui| {
                    let v = &mut ui.style_mut().visuals;
                    v.selection.bg_fill = Color32::from_gray(0xc8);
                    v.selection.stroke.color = Color32::from_gray(0x20);
                    v.text_cursor.stroke.color = Color32::WHITE;
                    let te = egui::TextEdit::singleline(&mut text)
                        .id(fid)
                        .frame(egui::Frame::NONE)
                        .text_color(Color32::WHITE)
                        .font(font)
                        .align(egui::Align2::LEFT_CENTER)
                        .margin(Vec2::new(3.0 * s, 1.0))
                        // The box's own width: wider (egui's default), the field would stand
                        // centred over it and its text start left of the blue.
                        .desired_width(field.width() - 6.0 * s);
                    ui.put(field, te)
                })
                .inner;
            ui.painter().set(under, egui::Shape::rect_filled(out.rect, 1.0, blue));
            if !out.has_focus() && !out.lost_focus() {
                out.request_focus();
            }
            // Opened (or the focus just come): everything selected. egui places the caret at the
            // end when the field takes the focus, so this is set after it.
            if out.gained_focus() {
                if let Some(mut st) = egui::text_edit::TextEditState::load(ui.ctx(), fid) {
                    let all = egui::text_selection::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()));
                    st.cursor.set_char_range(Some(all));
                    st.store(ui.ctx(), fid);
                    ui.ctx().request_repaint();
                }
            }
            // Enter (or a click away) sets it; Esc cancels. The field has taken the Enter key by
            // the time it lets go of the focus, so only Esc is looked for.
            if out.lost_focus() {
                // The Enter is the field's: the track list drawn after must not load the
                // selected track with it.
                ui.input_mut(|inp| inp.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                if !ui.input(|inp| inp.key_pressed(egui::Key::Escape)) {
                    let res = self.type_bpm(i, &text);
                    if let Some(msg) = res {
                        let until = ui.input(|inp| inp.time) + 4.0;
                        self.status = msg.clone();
                        self.perf.decks[i].bpm_notice = Some((msg, until));
                    }
                }
            } else {
                self.perf.decks[i].bpm_edit = Some(text);
            }
        }
        // A refused BPM, said over the deck for a few seconds.
        if let Some((msg, until)) = self.perf.decks[i].bpm_notice.clone() {
            let now = ui.input(|inp| inp.time);
            if now < until {
                let f = egui::FontId::proportional(12.0 * s);
                let g = ui.fonts_mut(|fo| fo.layout_no_wrap(msg, f, Color32::WHITE));
                let at = Pos2::new(c0.x, c0.y - r - 14.0 * s);
                let br = Rect::from_center_size(at, g.size() + Vec2::new(16.0 * s, 8.0 * s));
                let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("bpm-notice")));
                p.rect_filled(br, 3.0, Color32::from_rgb(0xb0, 0x20, 0x20));
                p.galley(br.center() - g.size() / 2.0, g, Color32::WHITE);
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(until - now));
            } else {
                self.perf.decks[i].bpm_notice = None;
            }
        }
        let p = ui.painter();
        if !editing {
            p.text(Pos2::new(x, y), egui::Align2::LEFT_BOTTOM, whole, big, col);
            p.text(Pos2::new(x + wg, y - 2.0 * s), egui::Align2::LEFT_BOTTOM, frac, small, col);
        }
        let file = c.file_bpm.get();
        let pct = if file > 0.0 { (bpm / file - 1.0) * 100.0 } else { (c.rate_ratio.get() - 1.0) * 100.0 };
        let range = c.rate_range.get();
        let range_t = if range >= 0.99 { "WIDE".to_string() } else { format!("±{:.0}", range * 100.0) };
        // One decimal, two when the tempo is between (its steps are 0.02 or 0.04 %).
        let pct_t = if ((pct * 10.0).round() - pct * 10.0).abs() > 1e-6 { format!("{pct:.2}%  ") } else { format!("{pct:.1}%  ") };
        let f = theme::bold(14.0 * s);
        let pw = ui.fonts_mut(|fo| fo.layout_no_wrap(pct_t.clone(), f.clone(), col).size().x);
        let rw = ui.fonts_mut(|fo| fo.layout_no_wrap(range_t.clone(), f.clone(), col).size().x);
        let ty = c0.y + 14.0 * s;
        let x = c0.x - (pw + rw) / 2.0;
        let pr = p.text(Pos2::new(x, ty), egui::Align2::LEFT_CENTER, pct_t, f.clone(), col);
        // A double-click on the rate resets the tempo (tempo reset).
        if ui.interact(pr.expand(3.0 * s), ui.scope_id().with("tempo-reset"), Sense::click()).on_hover_text("Double-click to reset the tempo").double_clicked() && loaded {
            self.reset_tempo(i);
        }
        let rr = p.text(Pos2::new(x + pw, ty), egui::Align2::LEFT_CENTER, range_t, f, if loaded { range_color(range) } else { dim });
        let hit = rr.expand(4.0 * s);
        if ui.interact(hit, ui.scope_id().with("range"), Sense::click()).on_hover_text("Tempo range").clicked() {
            next_range(c);
        }
        // With the pointer over it, as rekordbox: the "BPM" label, − / + to change the tempo
        // (held: repeating) by a step that follows the range, 0.02 % at ±6, 0.04 % at ±10 and
        // ±16, 0.5 % at WIDE (the manual's), and the pitch bend arrows on the ring at the lower left.
        let step_pct = if range >= 0.99 { 0.5 } else if range > 0.07 { 0.04 } else { 0.02 };
        let over = ui.rect_contains_pointer(Rect::from_center_size(c0, Vec2::splat(r * 2.0 + 24.0 * s)));
        let p = ui.painter();
        if over {
            p.text(Pos2::new(c0.x, c0.y - 44.0 * s), egui::Align2::CENTER_CENTER, "BPM", egui::FontId::proportional(12.0 * s), Color32::from_gray(0x9a));
        }
        for (k, (dx, step)) in [(-16.0, -1.0), (16.0, 1.0)].into_iter().enumerate() {
            let tip = format!("Tempo {}{step_pct}%", if step > 0.0 { "+" } else { "−" });
            let b = Rect::from_center_size(Pos2::new(c0.x + dx * s, c0.y + 38.0 * s), Vec2::splat(22.0 * s));
            let resp = ui.interact(b, ui.scope_id().with(("bpm-step", k)), Sense::click_and_drag());
            // A press steps once; held, it repeats after 0.4 s, every 0.08 s. A click whose
            // press and release come in one frame counts too.
            let down = resp.is_pointer_button_down_on() || resp.clicked();
            let rid = ui.scope_id().with(("bpm-repeat", k));
            let now = ui.input(|i| i.time);
            let fire = if down {
                match ui.data(|d| d.get_temp::<f64>(rid)) {
                    None => {
                        ui.data_mut(|d| d.insert_temp(rid, now + 0.4));
                        true
                    }
                    Some(next) if now >= next => {
                        ui.data_mut(|d| d.insert_temp(rid, now + 0.08));
                        true
                    }
                    Some(_) => false,
                }
            } else {
                ui.data_mut(|d| d.remove::<f64>(rid));
                false
            };
            if down {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(20));
            }
            let file = c.file_bpm.get();
            if fire && loaded && file > 0.0 {
                let range = c.rate_range.get().max(1e-6);
                // On the step's grid, in percent.
                let pct = ((self.deck_bpm(i) / file - 1.0) * 100.0 / step_pct).round() + step;
                let ratio = (1.0 + pct * step_pct / 100.0).clamp(1.0 - range, 1.0 + range);
                self.set_deck_bpm(i, file * ratio);
            }
            if over {
                let p = ui.painter();
                p.rect_filled(b, 2.0, if down { Color32::from_gray(0x60) } else if resp.hovered() { Color32::from_gray(0x48) } else { Color32::from_gray(0x33) });
                let w = Stroke::new(2.2 * s, Color32::WHITE);
                p.line_segment([b.center() - Vec2::new(6.0 * s, 0.0), b.center() + Vec2::new(6.0 * s, 0.0)], w);
                if k == 1 {
                    p.line_segment([b.center() - Vec2::new(0.0, 6.0 * s), b.center() + Vec2::new(0.0, 6.0 * s)], w);
                }
                resp.on_hover_text(tip);
            }
        }
        // Pitch bend: two small arrows on the ring at the lower left, held. The one turning
        // back (counter-clockwise) slows down, the one turning on speeds up.
        for (k, (deg, ctl, forward)) in [(112.0f32, &c.rate_temp[0], false), (158.0, &c.rate_temp[2], true)].into_iter().enumerate() {
            let a = deg.to_radians();
            let at = c0 + Vec2::new(a.cos(), a.sin()) * (r + 4.0 * s);
            let resp = ui.interact(Rect::from_center_size(at, Vec2::splat(28.0 * s)), ui.scope_id().with(("bend", k)), Sense::click_and_drag());
            held(ui, &resp, ui.scope_id().with(("bend-held", k)), ctl);
            if over || resp.is_pointer_button_down_on() {
                let down = resp.is_pointer_button_down_on();
                let col = if down { theme::ACCENT } else if resp.hovered() { Color32::WHITE } else { Color32::from_gray(0xd0) };
                // An arrowhead along the ring: clockwise is increasing angle on screen.
                let tangent = Vec2::new(-a.sin(), a.cos()) * if forward { 1.0 } else { -1.0 };
                let normal = Vec2::new(a.cos(), a.sin());
                let tip = at + tangent * 10.0 * s;
                let base = at;
                let p = ui.painter();
                p.add(egui::Shape::convex_polygon(vec![tip, base + normal * 8.0 * s, base - normal * 8.0 * s], col, Stroke::NONE));
                p.line_segment([base - tangent * 9.0 * s, base], Stroke::new(3.0 * s, col));
                resp.on_hover_text(if forward { "Pitch bend: faster while held" } else { "Pitch bend: slower while held" });
            }
        }
    }

    /// Under the decks: headphones mix and level left of the mixer, the crossfader under it,
    /// the master level, meters and recording on the right.
    fn bottom_bar(&mut self, ui: &mut egui::Ui, r: Rect, mixer: Option<Rect>, rec: bool, u: f32) {
        let m = &e().master;
        ui.painter().rect_filled(r, 0.0, DECK_BG);
        let cy = r.center().y;
        let kr = 7.5 * u;
        let lab = egui::FontId::proportional(8.5 * u);
        // The microphone, headphones and the crossfader belong to the mixer panel.
        if let Some(mixer) = mixer {
        self.mic_panel(ui, r, u);
        // rekordbox keeps these in one place whatever the layout: measured from the middle of
        // the window (the two-deck mixer's left edge, 42.5 units left of it).
        let x = r.center().x - 42.5 * u;
        let _ = mixer;
        // Locked without a controller, as rekordbox: dim labels, knobs without pointers.
        let external = self.external_mixer();
        let locked = external || !self.ctl.manager.as_ref().is_some_and(|m| m.any_open());
        let dim = Color32::from_gray(if locked { 0x50 } else { 0x80 });
        headphones(ui.painter(), Pos2::new(x - 194.0 * u, cy), 6.5 * u, Color32::from_gray(0x80));
        ui.painter().text(Pos2::new(x - 180.0 * u, cy), egui::Align2::CENTER_CENTER, "—", lab.clone(), dim);
        for (kx, ctl, tip) in [(162.0, &m.head_mix, "Headphones: cue / master mix"), (108.0, &m.head_gain, "Headphones level")] {
            let kc = Pos2::new(x - kx * u, cy);
            if locked {
                open_ring(ui.painter(), kc, kr, Color32::from_gray(0x30), None);
                if (ctl.get() - ctl.default).abs() > 1e-9 {
                    e().controls.reset(ctl);
                }
            } else {
                knob(ui, kc, kr, ctl, tip);
            }
        }
        ui.painter().text(Pos2::new(x - 150.0 * u, cy), egui::Align2::LEFT_CENTER, "MIX", lab.clone(), dim);
        ui.painter().text(Pos2::new(x - 126.0 * u, cy), egui::Align2::CENTER_CENTER, "—", lab.clone(), dim);
        ui.painter().text(Pos2::new(x - 96.0 * u, cy), egui::Align2::LEFT_CENTER, "LEVEL", lab.clone(), dim);
        // Crossfader under the mixer.
        // rekordbox's crossfader and assign buttons sit 3 points below the bar's middle.
        let xy = cy + 3.0 * u;
        // 77 units across in every layout (rekordbox 7, measured).
        let xf = Rect::from_center_size(Pos2::new(r.center().x, xy), Vec2::new(77.0 * u, 20.0 * u));
        // Without a controller rekordbox locks the crossfader too: the track only, centred, no
        // assign buttons, every deck back to its default side. Automix moves it all the same.
        if locked && !self.automix_on() {
            hfader_track(ui.painter(), xf);
            if m.crossfader.get().abs() > 1e-9 {
                e().controls.reset(&m.crossfader);
            }
            for n in 1..=4u8 {
                let c = e().deck(rekordcraft_engine::Channel::Deck(n));
                if (c.orientation.get() - c.orientation.default).abs() > 1e-9 {
                    e().controls.reset(&c.orientation);
                }
            }
        } else {
        hfader(ui, xf, &m.crossfader);
        // Crossfader assign, as rekordbox: decks 1–4 to the left of the crossfader, 1–4 to its
        // right; a lit deck is on that side (neither: through, not on the crossfader).
        for (side, x0) in [(0.0, xf.left() - 58.5 * u), (2.0, xf.right() + 12.5 * u)] {
            for n in 1..=4u8 {
                let c = e().deck(rekordcraft_engine::Channel::Deck(n));
                let (col, row) = (f32::from((n - 1) % 2), f32::from((n - 1) / 2));
                let b = Rect::from_min_size(Pos2::new(x0 + col * 24.0 * u, xy - 11.5 * u + row * 12.5 * u), Vec2::new(22.0 * u, 10.5 * u));
                let on = (c.orientation.get() - side).abs() < 0.5;
                let resp = flat(ui, b, ui.scope_id().with(("xf-assign", n, side as u8)), &[&n.to_string()], on, Look::Fill, 7.5 * u);
                if resp.on_hover_text(if side == 0.0 { "Crossfader assign: left" } else { "Crossfader assign: right" }).clicked() {
                    e().set(&c.orientation, if on { 1.0 } else { side });
                }
            }
        }
        }
        if external {
            let all = Rect::from_min_max(Pos2::new(x - 202.0 * u, r.top() + 1.0), Pos2::new(xf.right() + 4.0 * u, r.bottom()));
            self.outside(ui, all, "bottom", USE_MIXER);
        }
        }
        if rec {
            self.recording_controls(ui, r, u);
        }
    }

    /// Mixer Mode External at work: the mixing is done outside (Preferences › Audio).
    pub(crate) fn external_mixer(&self) -> bool {
        self.prefs.settings.external_mixer && self.performance()
    }

    fn release_opts(&self) -> ReleaseOpts {
        let c = &self.prefs.settings.controller;
        // One is for the master, which an external mixer makes.
        ReleaseOpts { one: c.release_one && !self.external_mixer(), cfx: c.release_cfx }
    }

    /// A panel that does nothing in Mixer Mode External: dimmed, and a click says why.
    fn outside(&mut self, ui: &mut egui::Ui, r: Rect, id: &str, why: &str) {
        ui.painter().rect_filled(r.shrink(1.0), 0.0, DECK_BG.gamma_multiply(0.6));
        if ui.interact(r, ui.scope_id().with(("outside", id)), Sense::click_and_drag()).on_hover_text(why).clicked() {
            self.status = why.into();
        }
    }

    /// The Rec panel: output, level knob, L/R meters, record button and time.
    pub(crate) fn recording_controls(&mut self, ui: &mut egui::Ui, r: Rect, u: f32) {
        let m = &e().master;
        let cy = r.center().y;
        let kr = 7.5 * u;
        let rx = r.right();
        // rekordbox shows Master Out only with a controller connected
        // (MasterLevelComp::showMasterOut); here also when another source is chosen.
        // Its menu is the Recording source: the master or one channel.
        if self.shows_record_source() {
            let mo = Rect::from_min_max(Pos2::new(rx - 320.0 * u, cy - 9.0 * u), Pos2::new(rx - 226.0 * u, cy + 9.0 * u));
            let resp = ui.interact(mo, ui.scope_id().with("master-out"), Sense::click()).on_hover_text("Recording source: select a channel to be recorded");
            if resp.clicked() {
                self.perf.line.look_again();
            }
            let names = self.record_sources();
            let (source, cur) = self.record_source();
            let p = ui.painter();
            if resp.hovered() {
                p.rect_filled(mo, 2.0, Color32::from_gray(0x2a));
            }
            p.text(Pos2::new(mo.right() - 16.0 * u, cy), egui::Align2::RIGHT_CENTER, cur, theme::bold(9.5 * u), Color32::WHITE);
            chevron_down(p, Pos2::new(mo.right() - 6.0 * u, cy), 3.0 * u, Color32::WHITE);
            let mut pick = None;
            egui::Popup::menu(&resp).show(|ui| {
                theme::rb_menu_style(ui);
                for (n, name) in &names {
                    if theme::menu_tick(ui, *n == source, self.perf.recorder.is_none(), name) {
                        pick = Some(*n);
                        ui.close();
                    }
                }
            });
            if let Some(n) = pick {
                self.prefs.settings.record_source = n;
                self.save_prefs();
                if n < linein::FIRST {
                    e().set_record_source(n);
                }
            }
        }
        let gain_center = Pos2::new(rx - 208.0 * u, cy);
        // An input has its own level, for the recording alone.
        let input = self.record_source().0 >= linein::FIRST;
        if input {
            knob(ui, gain_center, kr, &m.record_gain, "Recording level: adjusts the level of the input");
        } else if self.performance() {
            knob(ui, gain_center, kr, &m.gain, "Master level");
        } else {
            let rect = Rect::from_center_size(gain_center, Vec2::splat(20.0));
            let mut gain_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
            self.master_knob(&mut gain_ui);
        }
        let mw = 74.0 * u;
        let m0 = Rect::from_min_size(Pos2::new(rx - 195.0 * u, cy - 4.0 * u), Vec2::new(mw, 2.5 * u));
        let vu = if input { self.perf.line.vu } else { [m.vu_meter_left.get() as f32, m.vu_meter_right.get() as f32] };
        hmeter(ui.painter(), m0, vu[0]);
        hmeter(ui.painter(), m0.translate(Vec2::new(0.0, 5.0 * u)), vu[1]);
        if input && !self.perf.line.listens() {
            let hit = Rect::from_min_size(Pos2::new(m0.left(), cy - 8.0 * u), Vec2::new(mw, 16.0 * u));
            if ui.interact(hit, ui.scope_id().with("line-listen"), Sense::click()).on_hover_text("Click to see the level of the input").clicked() {
                self.perf.line.listen();
            }
        }
        let rec_c = Pos2::new(rx - 108.0 * u, cy);
        let recording = self.perf.recorder.as_ref().is_some_and(audio::Recorder::is_active);
        // Flashes while it waits for the first sound.
        let waiting = recording && self.perf.recorder.as_ref().is_some_and(audio::Recorder::is_waiting);
        // As it does while the input opens.
        let waiting = waiting || self.perf.line.starting();
        let lit = (recording || waiting) && (!waiting || ui.input(|i| i.time) % 1.0 < 0.5);
        let hit = Rect::from_center_size(rec_c, Vec2::splat(16.0 * u));
        let resp = ui.interact(hit, ui.scope_id().with("rec"), Sense::click());
        let p = ui.painter();
        p.rect_filled(hit, 2.0, if resp.hovered() { Color32::from_gray(0x3a) } else { Color32::from_gray(0x2a) });
        p.circle_filled(rec_c, 4.0 * u, if lit { RED } else { Color32::from_gray(0xb0) });
        let t = match &self.perf.recorder {
            Some(r) => clock_hms(r.seconds()),
            None => "00:00:00".into(),
        };
        // Match rekordbox’s displayed maximum per recording. WAV size is checked separately.
        let limit = "03:00:00";
        let lim = p.text(Pos2::new(rx - 10.0 * u, cy), egui::Align2::RIGHT_CENTER, limit, egui::FontId::proportional(9.5 * u), Color32::from_gray(0x70));
        let sl = p.text(Pos2::new(lim.left() - 4.0 * u, cy), egui::Align2::RIGHT_CENTER, "/", egui::FontId::proportional(9.5 * u), Color32::from_gray(0x70));
        p.text(Pos2::new(sl.left() - 4.0 * u, cy), egui::Align2::RIGHT_CENTER, t, egui::FontId::proportional(9.5 * u), if recording { Color32::WHITE } else { Color32::from_gray(0x90) });
        if resp.on_hover_text(if waiting { "Waiting for the first sound" } else if input { "Record the input to a WAV file" } else { "Record the mix to a WAV file" }).clicked() {
            self.toggle_recording();
        }
        if recording || waiting {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    /// Set a deck's tempo to a typed BPM, as rekordbox's: 40–499, and within the tempo slider's
    /// range. Returns the message for a refusal.
    fn type_bpm(&mut self, i: usize, text: &str) -> Option<String> {
        let v: f64 = text.trim().replace(',', ".").parse().ok()?;
        if !(40.0..=499.0).contains(&v) {
            return Some("Invalid operation. BPM should be between 40 to 499.".into());
        }
        let c = self.perf.decks[i].c();
        let file = c.file_bpm.get();
        if file <= 0.0 {
            return None;
        }
        if (v / file - 1.0).abs() > c.rate_range.get() + 1e-9 {
            return Some("Invalid Operation. Enter a BPM value within the Tempo Range.".into());
        }
        self.perf.decks[i].key_sync = false;
        self.set_deck_bpm(i, v);
        None
    }

    /// The deck's key after a key shift, in the library's notation.
    pub(crate) fn shifted_key(&self, key: &str, shift: i32) -> String {
        match rekordcraft_core::key::parse_key(key) {
            Some((pc, minor)) if shift != 0 || !self.prefs.key_original => {
                let pc = (pc as i32 + shift).rem_euclid(12) as usize;
                let major_pc = if minor { (pc + 3) % 12 } else { pc };
                let n = (7 * major_pc + 7) % 12 + 1;
                self.key_notation(&format!("{n}{}", if minor { 'A' } else { 'B' }))
            }
            _ => self.key_display(key),
        }
    }

    /// KEY SYNC, one switch for every deck as in rekordbox: whichever deck's button is pressed
    /// turns it on or off on all of them. Turning it off keeps the shifted key.
    pub(crate) fn set_key_sync(&mut self, on: bool) {
        for d in &mut self.perf.decks {
            d.key_sync = on;
        }
    }

    /// The deck the others' keys follow: the tempo master, else the first playing deck.
    fn key_reference(&self) -> Option<usize> {
        let n = self.perf.decks.len();
        let ready = |k: usize| self.perf.decks[k].player.is_ready();
        (0..n)
            .find(|&k| ready(k) && self.perf.decks[k].c().p.sync_mode.get() >= 2.0)
            .or_else(|| (0..n).find(|&k| ready(k) && self.perf.decks[k].player.is_playing()))
    }

    /// A deck's key as it sounds: the track's key moved by the key shift.
    fn sounding_key(&self, k: usize) -> Option<(usize, bool)> {
        let d = &self.perf.decks[k];
        let t = d.track.and_then(|id| self.lib.track(id))?;
        let (pc, minor) = rekordcraft_core::key::parse_key(&t.key)?;
        let shift = d.c().p.pitch_adjust.get().round() as i32;
        Some(((pc as i32 + shift).rem_euclid(12) as usize, minor))
    }

    /// KEY SYNC: each deck other than the reference takes the smallest key shift (up first on
    /// a tie) that makes its key compatible with the reference's; rekordbox does the same
    /// (5A against 1B goes +1 to 12A, 7A goes +1 to 2A).
    fn key_sync(&mut self) {
        let Some(r) = self.key_reference() else { return };
        let Some(target) = self.sounding_key(r) else { return };
        for k in 0..self.perf.decks.len() {
            if k == r || !self.perf.decks[k].key_sync || !self.perf.decks[k].player.is_ready() {
                continue;
            }
            let Some(own) = self.perf.decks[k].track.and_then(|id| self.lib.track(id)).and_then(|t| rekordcraft_core::key::parse_key(&t.key)) else {
                continue;
            };
            let Some(shift) = key_sync_shift(own, target) else { continue };
            let c = self.perf.decks[k].c();
            if (c.p.pitch_adjust.get() - f64::from(shift)).abs() > 1e-6 {
                e().set(&c.p.pitch_adjust, f64::from(shift));
            }
        }
    }

    /// Whether deck `k`'s key goes blue: KEY SYNC is off and its key is compatible with
    /// another loaded deck's, as rekordbox shows it.
    fn key_matches(&self, k: usize) -> bool {
        if self.perf.decks[k].key_sync {
            return false;
        }
        let Some(own) = self.sounding_key(k) else { return false };
        (0..self.perf.decks.len()).any(|j| j != k && self.perf.decks[j].player.is_ready() && self.sounding_key(j).is_some_and(|o| keys_compatible(own, o)))
    }

    /// The top bar's mode switch.
    pub fn mode_menu(&mut self, ui: &mut egui::Ui) {
        let label = if self.performance() { "PERFORMANCE" } else { "EXPORT" };
        let mut job = egui::text::LayoutJob::default();
        job.append(label, 0.0, egui::TextFormat { font_id: theme::bold(10.5), color: theme::TEXT, ..Default::default() });
        job.append("▾", 10.0, egui::TextFormat { font_id: egui::FontId::proportional(13.0), color: Color32::TRANSPARENT, ..Default::default() });
        let mode = egui::Button::new(job).frame(false);
        let mut pick = None;
        let (mresp, _) = egui::containers::menu::MenuButton::from_button(mode).ui(ui, |ui| {
            ui.set_min_width(140.0);
            theme::rb_menu_style(ui);
            for (m, label, on) in [(Some(Mode::Export), "EXPORT", true), (Some(Mode::Performance), "PERFORMANCE", true), (None, "LIGHTING", false), (None, "EDIT", false)] {
                if theme::menu_tick(ui, m == Some(self.prefs.mode), on, label) {
                    pick = m;
                    ui.close();
                }
            }
        });
        // rekordbox's chevron, drawn.
        let c = Pos2::new(mresp.rect.right() - 8.0, mresp.rect.center().y);
        ui.painter().add(egui::Shape::line(vec![c + Vec2::new(-4.0, -2.0), c + Vec2::new(0.0, 2.2), c + Vec2::new(4.0, -2.0)], Stroke::new(1.6, theme::TEXT)));
        if let Some(m) = pick {
            self.ask_mode(m);
        }
    }

    /// The top bar's layout switch in Performance mode, as rekordbox's: 2 or 4 decks,
    /// Horizontal or Vertical.
    pub fn perf_layout_menu(&mut self, ui: &mut egui::Ui) {
        let four = self.perf_four();
        let vertical = self.perf_vertical();
        let browse = self.perf_browse();
        let (resp, painter) = ui.allocate_painter(Vec2::new(34.0, 18.0), Sense::hover());
        let r = resp.rect;
        // Lines for decks (across for Horizontal, upright for Vertical), then a chevron.
        let lines = if four { 4 } else { 2 };
        let icon = Rect::from_min_size(r.min + Vec2::new(0.0, 4.0), Vec2::new(16.0, 10.0));
        if browse {
            // A window: a frame with a bar along its top.
            let w = icon.expand2(Vec2::new(0.0, 1.0));
            painter.rect_stroke(w, 0.0, Stroke::new(1.3, theme::TEXT), egui::StrokeKind::Inside);
            painter.line_segment([Pos2::new(w.left(), w.top() + 3.0), Pos2::new(w.right(), w.top() + 3.0)], Stroke::new(1.3, theme::TEXT));
        }
        for k in (0..lines).filter(|_| !browse) {
            if vertical {
                let w = if four { 10.0 } else { 6.0 };
                let x = icon.center().x - w / 2.0 + w * k as f32 / (lines - 1) as f32;
                painter.line_segment([Pos2::new(x, icon.top() - 1.0), Pos2::new(x, icon.bottom() + 1.0)], Stroke::new(1.5, theme::TEXT));
            } else {
                let y = icon.top() + icon.height() * (k as f32 + 0.5) / lines as f32;
                painter.line_segment([Pos2::new(icon.left(), y), Pos2::new(icon.right(), y)], Stroke::new(1.5, theme::TEXT));
            }
        }
        chevron_down(&painter, Pos2::new(r.right() - 8.0, r.center().y), 3.5, theme::TEXT);
        let mut pick = None;
        let b = egui::Button::new("").frame(false).min_size(r.size());
        let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(r));
        egui::containers::menu::MenuButton::from_button(b).ui(&mut cu, |ui| {
            ui.set_min_width(150.0);
            theme::rb_menu_style(ui);
            for (f, v, label) in [(false, false, "2Deck Horizontal"), (false, true, "2Deck Vertical"), (true, false, "4Deck Horizontal"), (true, true, "4Deck Vertical")] {
                if theme::menu_tick(ui, !browse && f == four && v == vertical, true, label) {
                    pick = Some((f, v));
                    ui.close();
                }
            }
            // Browse keeps the deck count chosen before.
            if theme::menu_tick(ui, browse, true, "Browse") {
                self.prefs.perf_browse = true;
                self.save_prefs();
                ui.close();
            }
        });
        if let Some((four, vertical)) = pick {
            self.set_perf_layout(four, vertical);
        }
    }

    pub(crate) fn set_perf_layout(&mut self, four: bool, vertical: bool) {
        self.prefs.perf_browse = false;
        self.prefs.perf_vertical = vertical;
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

/// Heights and widths of the Performance panel's parts.
struct PerfSizes {
    fx_h: f32,
    cfx_h: f32,
    /// MERGE FX's row; 0 when it is off or the FX panel is hidden.
    mfx_h: f32,
    wave_h: f32,
    bottom_h: f32,
    sampler_h: f32,
    mixer_w: f32,
    deck_w: f32,
    deck_h: f32,
    /// Vertical layouts: the height of the waveforms over the mixer.
    vwave_h: f32,
    /// The STEMS buttons' row, part of `deck_h`; 0 with STEMS off.
    stem_h: f32,
    /// GROOVE CIRCUIT's panel under each deck, part of `deck_h`; 0 when it does not show.
    groove_h: f32,
}

impl App {
    /// rekordbox's panel icons after the layout menu: Show/Hide the FX, MIX POINT LINK,
    /// Sampler, Mixer and Rec panels. A lit icon's panel is shown; MIX POINT LINK and the
    /// sampler have no panel yet.
    pub fn perf_panel_icons(&mut self, ui: &mut egui::Ui) {
        let pr = &self.prefs;
        // Browse has none of these panels: rekordbox greys the icons out.
        let browse = self.perf_browse();
        // Without pads and platters there is no mixer, GROOVE CIRCUIT or MIX POINT LINK either.
        let slim = self.perf_slim();
        let groove = self.groove_on().then_some((5, "Show/Hide GROOVE CIRCUIT panel", !pr.perf_hide_groove));
        let icons = [
            (0, "Show/Hide FX panel", !pr.perf_hide_fx),
            (1, "Show/Hide MIX POINT LINK panel", pr.perf_show_mpl),
            (2, "Show/Hide Sampler panel", pr.perf_show_sampler),
            (3, "Show/Hide Mixer panel", !pr.perf_hide_mixer),
            (4, "Show/Hide Rec panel", !pr.perf_hide_rec),
        ];
        let mpl = pr.settings.mpl.enable;
        for (k, tip, on) in icons.into_iter().filter(|i| i.0 != 1 || mpl).chain(groove) {
            let off = browse || (slim && matches!(k, 1 | 3 | 5));
            // rekordbox's 20-point icons: blue when the panel shows, dark grey when not.
            let (resp, p) = ui.allocate_painter(Vec2::new(20.0, 20.0), if off { Sense::hover() } else { Sense::click() });
            let r = resp.rect;
            let fill = if off { Color32::TRANSPARENT } else if on { theme::ACCENT } else if resp.hovered() { Color32::from_gray(0x3a) } else { Color32::from_gray(0x2a) };
            p.rect_filled(r, 2.0, fill);
            let w = if off { Color32::from_gray(0x50) } else { Color32::WHITE };
            let c = r.center();
            match k {
                0 => {
                    p.rect_stroke(r.shrink(3.0), 1.0, Stroke::new(1.3, w), egui::StrokeKind::Inside);
                    p.text(c, egui::Align2::CENTER_CENTER, "FX", theme::bold(7.5), w);
                }
                1 => {
                    // Two waveforms, one leaving at the top, one coming in at the bottom.
                    for (j, h) in [6.0f32, 4.5, 6.0, 3.5, 5.0, 2.5].iter().enumerate() {
                        let x = r.left() + 4.0 + j as f32 * 1.7;
                        p.line_segment([Pos2::new(x, r.top() + 3.5), Pos2::new(x, r.top() + 3.5 + h)], Stroke::new(1.1, w));
                    }
                    for (j, h) in [2.5f32, 4.0, 3.0, 5.5, 4.5, 6.0].iter().enumerate() {
                        let x = r.left() + 7.5 + j as f32 * 1.7;
                        p.line_segment([Pos2::new(x, r.bottom() - 3.5), Pos2::new(x, r.bottom() - 3.5 - h)], Stroke::new(1.1, w));
                    }
                }
                2 => {
                    for j in 0..3 {
                        for i in 0..3 {
                            p.rect_filled(Rect::from_center_size(c + Vec2::new((i as f32 - 1.0) * 4.6, (j as f32 - 1.0) * 4.6), Vec2::splat(3.6)), 0.3, w);
                        }
                    }
                }
                3 => {
                    for (j, y) in [7.0, 12.5, 9.0].iter().enumerate() {
                        let x = r.left() + 5.5 + j as f32 * 4.5;
                        p.line_segment([Pos2::new(x, r.top() + 3.5), Pos2::new(x, r.bottom() - 3.5)], Stroke::new(1.2, w));
                        p.rect_filled(Rect::from_center_size(Pos2::new(x, r.top() + y), Vec2::new(3.6, 2.2)), 0.3, w);
                    }
                }
                5 => {
                    // A drum with its sticks.
                    let st = Stroke::new(1.3, w);
                    p.add(egui::Shape::ellipse_stroke(c + Vec2::new(0.0, -0.5), Vec2::new(5.5, 2.0), st));
                    p.add(egui::Shape::line([(-5.5, -0.5), (-5.5, 4.0), (-2.5, 5.6), (2.5, 5.6), (5.5, 4.0), (5.5, -0.5)].map(|(x, y)| c + Vec2::new(x, y)).to_vec(), st));
                    p.line_segment([c + Vec2::new(-6.0, -6.5), c + Vec2::new(-1.0, -1.0)], st);
                    p.line_segment([c + Vec2::new(6.0, -6.5), c + Vec2::new(1.0, -1.0)], st);
                }
                _ => {
                    p.circle_stroke(c, 6.3, Stroke::new(1.6, w));
                    p.circle_filled(c, 3.8, w);
                }
            }
            if !off && resp.on_hover_text(tip).clicked() {
                if k == 1 {
                    self.mpl_show();
                }
                let p = &mut self.prefs;
                match k {
                    0 => p.perf_hide_fx ^= true,
                    3 => p.perf_hide_mixer ^= true,
                    2 => p.perf_show_sampler ^= true,
                    4 => p.perf_hide_rec ^= true,
                    5 => p.perf_hide_groove ^= true,
                    _ => {}
                }
                self.save_prefs();
            }
            ui.add_space(11.0);
        }
        ui.add_space(15.0);
        self.link_button(ui);
    }
}

/// Maps positions measured in fixed units on rekordbox's screen onto a rect.
#[derive(Clone, Copy)]
struct Grid {
    o: Pos2,
    sx: f32,
    sy: f32,
    /// A deck's lower part in 2Deck Vertical: x bent piecewise (rekordbox's pads are narrower
    /// there and the loop block, CUE / PLAY and the jog move left), mirrored for the right-hand
    /// decks.
    warp: Option<bool>,
}

/// 2Deck Vertical's lower part against 2Deck Horizontal's, in 1430 units across (rekordbox 7,
/// measured): the side column stays, the pads end at 823 instead of 925 and the rest spreads
/// over what is left.
const V2_WARP: [(f32, f32); 5] = [(0.0, 0.0), (46.0, 46.0), (64.0, 70.0), (925.0, 823.0), (1430.0, 1430.0)];

fn warp_x(x: f32) -> f32 {
    for w in V2_WARP.windows(2) {
        let ((a0, b0), (a1, b1)) = (w[0], w[1]);
        if x <= a1 {
            return b0 + (x - a0) * (b1 - b0) / (a1 - a0);
        }
    }
    x
}

impl Grid {
    fn p(&self, x: f32, y: f32) -> Pos2 {
        let x = match self.warp {
            Some(false) => warp_x(x),
            Some(true) => 1430.0 - warp_x(1430.0 - x),
            None => x,
        };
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
    Keyboard,
    MemoryCue,
    PadFx,
    Slicer,
    SeqCall,
    Censor,
    Stems,
    /// A controller's only: not in the menu.
    Scratch,
}

/// rekordbox's pad mode menu, in its order.
const PAD_MENU: [(&str, PadMode); 11] = [
    ("HOT CUE", PadMode::HotCue),
    ("PAD FX", PadMode::PadFx),
    ("SLICER", PadMode::Slicer),
    ("BEAT JUMP", PadMode::BeatJump),
    ("BEAT LOOP", PadMode::BeatLoop),
    ("KEYBOARD", PadMode::Keyboard),
    ("KEY SHIFT", PadMode::KeyShift),
    ("SEQ. CALL", PadMode::SeqCall),
    ("ACT. CENSR", PadMode::Censor),
    ("STEMS", PadMode::Stems),
    ("MEMORY CUE", PadMode::MemoryCue),
];

impl App {
    /// Deck `n`'s pads on screen follow the controller's pad mode, as rekordbox's do, and take
    /// the place of the GRID EDIT panel. `mode` is as in `AppAction::PadMode`.
    pub fn controller_pad_mode(&mut self, n: u8, mode: u8) {
        let Some(d) = self.perf.decks.get_mut(usize::from(n).wrapping_sub(1)) else { return };
        let Some((m, bank)) = ctl_pads::mode_numbered(mode) else { return };
        d.pad_mode = m;
        d.padfx_bank = bank.unwrap_or(d.padfx_bank);
        d.grid_tab = false;
        if m == PadMode::Slicer {
            self.set_slicer_loop(n - 1, mode == ctl_pads::SLICER_LOOP);
        }
    }

    /// The controller's pads of deck `n` went to SAMPLER, or to another mode. With Auto Panel Mode
    /// the sampler's panel is there while some deck's are at SAMPLER.
    pub(crate) fn controller_sampler_mode(&mut self, n: u8, on: bool) {
        let bit = 1u8 << (n.clamp(1, 4) - 1);
        self.perf.sampler_decks = if on { self.perf.sampler_decks | bit } else { self.perf.sampler_decks & !bit };
        let show = self.perf.sampler_decks != 0;
        if self.prefs.settings.sampler.auto_panel && self.performance() && self.prefs.perf_show_sampler != show {
            self.prefs.perf_show_sampler = show;
            self.save_prefs();
        }
    }

    /// Slicer Loop on or off; on, it ends a playing loop, as rekordbox's.
    fn set_slicer_loop(&mut self, i: u8, on: bool) {
        let d = &mut self.perf.decks[usize::from(i)];
        d.slicer.looped = on;
        if on && d.player.looping().is_some() {
            d.player.set_loop(None);
        }
    }

    /// SLICER's range follows the playhead from one to the next, or keeps the deck in it.
    fn slicer_tick(&mut self, i: usize) {
        let d = &self.perf.decks[i];
        let on = d.pad_mode == PadMode::Slicer && self.performance() && d.player.is_ready();
        let id = d.track.filter(|_| on);
        let a = id.and_then(|id| self.analysis_for(id)).filter(|a| a.beats.len() > 8);
        let d = &mut self.perf.decks[i];
        let (Some(id), Some(a)) = (id, a) else {
            (d.slicer.start, d.slicer.from, d.slicer.held) = (None, None, false);
            return d.keep_in_slicer(None);
        };
        let beats: Vec<f64> = a.beats.iter().map(|b| f64::from(b.time_ms) / 1000.0).collect();
        let pos = d.player.position_s();
        let at = beats.partition_point(|b| *b <= pos).saturating_sub(1);
        let sl = &mut d.slicer;
        if sl.from.is_none_or(|f| f.0 != id) {
            (sl.start, sl.from) = (None, Some((id, at)));
        }
        // Stopped by a slice pad held, the range waits; in Slicer Loop it stays for good.
        if sl.start.is_none_or(|st| !(sl.held || sl.looped || (st..st + sl.beats).contains(&at))) {
            sl.start = Some(sl.range_at(at));
        }
        let range = sl.seconds(&beats).filter(|_| sl.looped);
        d.keep_in_slicer(range);
    }

    /// Move SLICER's range by its length, and the track with it.
    fn shift_slicer(&mut self, i: usize, on: bool, beats: &[f64]) {
        let d = &mut self.perf.decks[i];
        let pos = d.player.position_s();
        let at = beats.partition_point(|b| *b <= pos).saturating_sub(1);
        let to = if on { (at + d.slicer.beats).min(beats.len().saturating_sub(2)) } else { at.saturating_sub(d.slicer.beats) };
        if to == at || at >= beats.len() {
            return;
        }
        d.slicer.start = Some(d.slicer.range_at(to));
        // The engine takes the new range first, or it would keep the track in the old one.
        let range = d.slicer.seconds(beats).filter(|_| d.slicer.looped);
        d.keep_in_slicer(range);
        d.player.seek(beats[to] + (pos - beats[at]).max(0.0));
    }

    /// A controller's pad of deck `n` in one of the app's own pad modes.
    pub fn controller_pad(&mut self, n: u8, kind: PadKind, pad: u8, down: bool) {
        let i = usize::from(n).wrapping_sub(1);
        if i >= self.perf.decks.len() || pad > 7 {
            return;
        }
        match kind {
            PadKind::Fx(bank) => self.padfx_pad(i, bank, pad.into(), down),
            PadKind::Screen | PadKind::ScreenShift => self.mode_pad(i, self.perf.decks[i].pad_mode, pad.into(), kind == PadKind::ScreenShift, down),
            PadKind::Mode(n) | PadKind::ModeShift(n) => {
                if let Some((mode, _)) = ctl_pads::mode_numbered(n) {
                    self.mode_pad(i, mode, pad.into(), kind == PadKind::ModeShift(n), down);
                }
            }
            // PAD FX has beats where others have pages.
            PadKind::Page(n @ (2 | 12)) if down => self.padfx_beat(i, if n == 2 { 1 } else { 2 }, pad == 0),
            PadKind::Page(n) if down => {
                if let Some((mode, _)) = ctl_pads::mode_numbered(n) {
                    self.pad_page(i, mode, pad == 0);
                }
            }
            PadKind::Memory if down => self.memory_pad(i, pad),
            PadKind::Stem if down && pad < 4 => self.stem_part(i, pad.into()),
            PadKind::StemFx if down && pad < 4 => self.stem_part(i, usize::from(pad) + 4),
            PadKind::SeqCall if down => self.seq_call(pad),
            PadKind::SeqStop if down => e().set(&e().seq.play, 0.0),
            PadKind::Slicer => {
                // The SLICER pads on screen know the range: they play the slice.
                let d = &mut self.perf.decks[i];
                let was = d.ctl_slices;
                d.ctl_slices = if down { was | 1 << pad } else { was & !(1 << pad) };
                if was != 0 && d.ctl_slices == 0 {
                    e().set(&d.c().p.slice, -1.0);
                }
            }
            _ => {}
        }
    }

    /// A KEY SHIFT pad of deck `i`.
    fn key_pad(&mut self, i: usize, pad: KeyPad) {
        let d = &mut self.perf.decks[i];
        let to = match pad {
            KeyPad::Sync => {
                let on = !d.key_sync;
                return self.set_key_sync(on);
            }
            KeyPad::Semis(v) => v,
            KeyPad::Up | KeyPad::Down => {
                let step = if pad == KeyPad::Up { 1.0 } else { -1.0 };
                (d.c().p.pitch_adjust.get() + step).clamp(-12.0, 12.0)
            }
            KeyPad::Reset => 0.0,
        };
        d.key_sync = false;
        e().set(&d.c().p.pitch_adjust, to);
    }

    /// SEQUENCE CALL: load saved sequence `k` and play it; the one playing stops.
    fn seq_call(&mut self, k: u8) {
        let q = &e().seq;
        if self.prefs.perf_sampler_seqs.get(usize::from(k)).is_none_or(|s| s.hits.is_empty()) {
            return;
        }
        if q.rec.get_bool() {
            self.status = "Invalid operation. Not available during sequencer playback/recording.".into();
        } else if q.play.get_bool() && self.prefs.perf_sampler_pattern == k {
            e().set(&q.play, 0.0);
        } else {
            self.load_pattern(k);
            e().set(&q.play, 1.0);
        }
    }

    #[cfg(test)]
    pub fn pad_pages(&self, i: usize) -> [usize; 3] {
        self.perf.decks[i].pad_page
    }

    /// Deck `i`'s pad mode and PAD FX bank.
    #[cfg(test)]
    pub fn pad_mode_label(&self, i: usize) -> (&'static str, u8) {
        let d = &self.perf.decks[i];
        (d.pad_mode.label(), d.padfx_bank)
    }
}

impl PadMode {

    fn label(self) -> &'static str {
        match self {
            PadMode::HotCue => "HOT CUE",
            PadMode::BeatLoop => "BEAT LOOP",
            PadMode::BeatJump => "BEAT JUMP",
            PadMode::KeyShift => "KEY SHIFT",
            PadMode::Keyboard => "KEYBOARD",
            PadMode::MemoryCue => "MEMORY CUE",
            PadMode::PadFx => "PAD FX",
            PadMode::Slicer => "SLICER",
            PadMode::SeqCall => "SEQ. CALL",
            PadMode::Censor => "ACT. CENSR",
            PadMode::Stems => "STEMS",
            PadMode::Scratch => "SP.SCRATCH",
        }
    }
}

/// SLICER, as rekordbox's: the beats from `start` (a beat of the grid) split into eight slices;
/// a pad held rolls its slice with slip on.
#[derive(Clone, Copy)]
struct Slicer {
    /// The first beat of the range, once the deck plays in it.
    start: Option<usize>,
    /// The range in beats: 8, 16, 32 or 64.
    beats: usize,
    /// The roll's length, a part of a slice.
    roll: f64,
    /// Slicer Loop: the track stays in the range.
    looped: bool,
    /// The beat the ranges are counted from: where the playhead was when SLICER was chosen for
    /// this track.
    from: Option<(u32, usize)>,
    /// A slice pad is held: the range stays.
    held: bool,
    /// The range the engine keeps the deck in, in seconds.
    sent: Option<(f64, f64)>,
}

impl Slicer {
    /// The range beat `at` is in.
    fn range_at(&self, at: usize) -> usize {
        let from = self.from.map_or(0, |f| f.1);
        (at as i64 - (at as i64 - from as i64).rem_euclid(self.beats as i64)).max(0) as usize
    }

    /// The range from `start` in seconds, as far as the grid goes.
    fn seconds(&self, beats: &[f64]) -> Option<(f64, f64)> {
        let a = self.start?;
        Some((*beats.get(a)?, *beats.get((a + self.beats).min(beats.len() - 1))?)).filter(|(a, b)| b > a)
    }
}

impl Default for Slicer {
    fn default() -> Self {
        Slicer { start: None, beats: 8, roll: 0.5, looped: false, from: None, held: false, sent: None }
    }
}

const SLICER_RANGES: [usize; 4] = [8, 16, 32, 64];
const SLICER_ROLLS: [f64; 4] = [0.125, 0.25, 0.5, 1.0];

/// Loop sizes (beats) of pads A–H in BEAT LOOP mode.
// The pads of each mode, A to P (two banks of eight), as rekordbox's pad tables
// (Resources/pad/*.pad.csv).
/// BEAT LOOP: loop sizes in beats.
const PAD_LOOPS: [f64; 16] = [1.0 / 64.0, 1.0 / 32.0, 1.0 / 16.0, 0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0, 256.0, 512.0];
/// BEAT JUMP on screen: a ◀/▶ pair per pad, in columns of four (0 is FINE, 5 ms). The pad
/// table (`BeatJump.pad.csv`, −1, +1, …) is the controller's layout, not the screen's.
const PAD_JUMPS: [f64; 12] = [0.0, 0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0];

/// A KEY SHIFT pad on screen.
#[derive(Clone, Copy, PartialEq)]
enum KeyPad {
    Semis(f64),
    Up,
    Down,
    Sync,
    Reset,
}

/// KEY SHIFT on screen, in columns of four as rekordbox 7 shows them (read off the live app):
/// +12 … −12, then −12, −5, +12, +7, then SEMITONE UP / DOWN, KEY SYNC, KEY RESET.
const KEY_SHIFT_PADS: [KeyPad; 32] = {
    use KeyPad::*;
    [
        Semis(12.0), Semis(11.0), Semis(10.0), Semis(9.0), Semis(8.0), Semis(7.0), Semis(6.0), Semis(5.0),
        Semis(4.0), Semis(3.0), Semis(2.0), Semis(1.0), Semis(0.0), Semis(-1.0), Semis(-2.0), Semis(-3.0),
        Semis(-4.0), Semis(-5.0), Semis(-6.0), Semis(-7.0), Semis(-8.0), Semis(-9.0), Semis(-10.0), Semis(-11.0),
        Semis(-12.0), Semis(-5.0), Semis(12.0), Semis(7.0), Up, Down, Sync, Reset,
    ]
};

/// KEY SHIFT with a controller: pages of eight, four across and two down, as the live app
/// shows them with a DDJ-RB (the middle three pages are `KeyShift.pad.csv`). It opens on the
/// second page.
const KEY_SHIFT_CTL: [[Option<KeyPad>; 8]; 5] = {
    use KeyPad::*;
    const fn s(v: f64) -> Option<KeyPad> {
        Some(Semis(v))
    }
    [
        [s(12.0), None, None, None, s(8.0), s(9.0), s(10.0), s(11.0)],
        [s(4.0), s(5.0), s(6.0), s(7.0), s(0.0), s(1.0), s(2.0), s(3.0)],
        [s(-4.0), s(-3.0), s(-2.0), s(-1.0), s(-8.0), s(-7.0), s(-6.0), s(-5.0)],
        [s(-12.0), s(-11.0), s(-10.0), s(-9.0), None, None, None, None],
        [Some(Sync), Some(Up), s(7.0), s(12.0), Some(Reset), Some(Down), s(-5.0), s(-12.0)],
    ]
};

/// KEYBOARD with a controller: its keys in pages of eight (`Keyboard.pad.csv` for the middle
/// two; the outer two as KEY SHIFT's), opening on the second.
const KEYBOARD_CTL: [[Option<f64>; 8]; 4] = [
    [Some(12.0), None, None, None, Some(8.0), Some(9.0), Some(10.0), Some(11.0)],
    [Some(4.0), Some(5.0), Some(6.0), Some(7.0), Some(0.0), Some(1.0), Some(2.0), Some(3.0)],
    [Some(-4.0), Some(-3.0), Some(-2.0), Some(-1.0), Some(-8.0), Some(-7.0), Some(-6.0), Some(-5.0)],
    [Some(-12.0), Some(-11.0), Some(-10.0), Some(-9.0), None, None, None, None],
];

/// Columns of four pads a mode has on screen (two are shown at a time).
fn pad_cols(mode: PadMode) -> usize {
    match mode {
        PadMode::BeatJump => PAD_JUMPS.len() / 4,
        PadMode::KeyShift => KEY_SHIFT_PADS.len() / 4,
        _ => 4,
    }
}
/// KEYBOARD's keys on screen: +12 down to −12 in columns of four (rekordbox's KeyboardView),
/// two columns shown at a time.
const KEY_VALUES: [f64; 25] = [12.0, 11.0, 10.0, 9.0, 8.0, 7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0, 0.0, -1.0, -2.0, -3.0, -4.0, -5.0, -6.0, -7.0, -8.0, -9.0, -10.0, -11.0, -12.0];
const KEY_COLS: usize = KEY_VALUES.len().div_ceil(4);

/// The hot cue KEYBOARD plays: the one picked if it is set, else the first set one.
fn keyboard_cue(picked: Option<usize>, c: &DeckControls) -> Option<usize> {
    let set = |h: usize| c.p.hotcues.get(h).is_some_and(|x| x.enabled.get() > 0.0);
    picked.filter(|&h| set(h)).or_else(|| (0..16).find(|&h| set(h)))
}

/// A gear (settings) icon.
fn draw_gear(p: &egui::Painter, o: Pos2, r: f32, col: Color32) {
    for k in 0..8 {
        let a = k as f32 * std::f32::consts::TAU / 8.0;
        let d = Vec2::new(a.cos(), a.sin());
        p.line_segment([o + d * r * 0.7, o + d * r * 1.05], Stroke::new(r * 0.38, col));
    }
    p.circle_stroke(o, r * 0.62, Stroke::new(r * 0.3, col));
}

/// rekordbox's loop icon (an Enter-key arrow): a stem down on the right, then left to an
/// arrowhead, `h` half its width.
fn draw_return(p: &egui::Painter, c: Pos2, h: f32, col: Color32) {
    let st = Stroke::new(h * 0.4, col);
    let (r, y) = (c.x + h, c.y + h * 0.3);
    p.line_segment([Pos2::new(r, c.y - h * 0.7), Pos2::new(r, y)], st);
    p.line_segment([Pos2::new(r, y), Pos2::new(c.x - h * 0.35, y)], st);
    p.add(egui::Shape::convex_polygon(vec![Pos2::new(c.x - h, y), Pos2::new(c.x - h * 0.3, y - h * 0.55), Pos2::new(c.x - h * 0.3, y + h * 0.55)], col, Stroke::NONE));
}

/// MEMORY CUE: cells shown at once, and per column (rekordbox shows five rows in two columns).
const MEM_CELLS: usize = 10;
const MEM_PER_COL: usize = 5;

/// An FX unit as drawn: x offset, name, assigned channel, three effects with their beat value.
/// rekordbox's FX1 and FX2 units, on the engine's effect units 1 and 2: channel assign, three
/// effects each with its level knob (the slot's meta) and beat value, then the release FX and
/// AUTO / TAP. A click on an effect's name turns it on; its arrow picks the effect.
fn fx_rows(ui: &mut egui::Ui, r: Rect, u: f32, stem: bool, opts: ReleaseOpts, external: bool) {
    let p = ui.painter().clone();
    p.rect_filled(r, 0.0, DECK_BG);
    p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
    let g = Grid { o: r.min, sx: u, sy: u, warp: None };
    let y1 = 10.0;
    let y2 = 29.0;
    let small = theme::bold(7.0 * u);
    let fx = &e().fx;
    // STEM FX takes the right end: both units are narrower then and stand to the right
    // (measured on rekordbox 7).
    let at = |wide: f32, narrow: f32| if stem { narrow } else { wide };
    let second = 692.0 - if opts.one { at(RELEASE_W.0, RELEASE_W.1) } else { 0.0 };
    for (n, ox, name) in [(0usize, at(0.0, 86.6), "FX1"), (1, second, "FX2")] {
        let unit = &fx.units[n];
        if n > 0 {
            p.line_segment([g.p(ox - 2.0, 0.0), g.p(ox - 2.0, 40.0)], Stroke::new(1.0, Color32::BLACK));
        }
        p.text(g.p(ox + 8.0, y1), egui::Align2::LEFT_CENTER, name, theme::bold(8.5 * u), Color32::from_gray(0x80));
        // Channel assign: 1 2 S over 3 4 M. As in rekordbox 7, decks and the sampler add up
        // (1, 2 and S lit together); M, the whole mix, goes alone.
        for (k, (label, route)) in [("1", 0usize), ("2", 1), ("S", SAMPLER_ROUTE), ("3", 2), ("4", 3), ("M", 4)].into_iter().enumerate() {
            let x = ox + at(72.0, 59.5) + 19.0 * (k % 3) as f32;
            let y = if k < 3 { y1 + 1.5 } else { y2 - 1.5 };
            let b = g.r(x, y - 8.0, x + 18.0, y + 8.0);
            // M needs the mix, which an external mixer makes.
            let off = external && route == 4;
            let resp = ui.interact(b, ui.scope_id().with(("fx-assign", n, k)), if off { Sense::hover() } else { Sense::click() });
            let lit = unit.routes[route].get_bool();
            if resp.clicked() {
                assign(unit, route);
            }
            // rekordbox's own tooltips.
            let tip = match route {
                4 => "FX assign (Master): Click M to apply FX to Master.".to_string(),
                SAMPLER_ROUTE => "FX assign (Sampler): Click S to apply FX to Sampler.".to_string(),
                i => format!("FX assign (Deck): Deck {}", i + 1),
            };
            resp.on_hover_text(tip);
            // rekordbox's assign grid: dark boxes edge to edge, the ones in use blue.
            let fill = if lit { theme::ACCENT } else if resp_hover(ui, b) && !off { BTN_HOVER } else { Color32::from_gray(0x2a) };
            p.rect_filled(b.shrink(0.6), 0.0, fill);
            let col = if off { Color32::from_gray(0x50) } else { Color32::WHITE };
            p.text(b.center(), egui::Align2::CENTER_CENTER, label, small.clone(), col);
        }
        // Multi / single FX mode, as rekordbox's: the mode in use filled blue, the other framed.
        let m = g.r(ox + at(144.0, 123.0), y1 - 7.0, ox + at(166.0, 145.0), y1 + 7.0);
        let single = unit.is_single();
        mode_box(&p, m, "•••", !single, u);
        let to_multi = ui.interact(m, ui.scope_id().with(("fx-multi", n)), Sense::click()).on_hover_text("Multi mode: three effects");
        let one = g.r(ox + at(144.0, 123.0), y2 - 7.0, ox + at(166.0, 145.0), y2 + 7.0);
        mode_box(&p, one, "•", single, u);
        let to_single = ui.interact(one, ui.scope_id().with(("fx-single", n)), Sense::click()).on_hover_text("Single mode: one effect with two parameters");
        if let Some(c) = unit.single.as_ref().filter(|_| to_multi.clicked() || to_single.clicked()) {
            e().set(&c.mode, to_single.clicked() as u8 as f64);
        }
        if single {
            singlefx::panel(ui, &g, u, n, ox + at(176.0, 153.8), at(309.0, 305.4), unit);
        }
        // Three effects: name (on / off) with its menu; level knob, ‹ beat ›.
        for (k, sc) in unit.slots.iter().enumerate().filter(|_| !single) {
            let x = ox + at(176.0, 153.8) + at(103.0, 101.8) * k as f32;
            let loaded = rekordcraft_engine::fx::effect(sc.loaded_effect.get());
            let on = sc.enabled.get_bool();
            let name_r = g.r(x, y1 - 7.0, x + 92.0, y1 + 7.0);
            let toggle_r = Rect::from_min_max(name_r.min, Pos2::new(name_r.right() - 14.0 * u, name_r.bottom()));
            let resp = ui.interact(toggle_r, ui.scope_id().with(("fx-on", n, k)), Sense::click());
            if resp.clicked() && loaded.is_some() {
                e().set(&sc.enabled, (!on) as u8 as f64);
            }
            // As rekordbox: a grey field, filled blue while the effect is on, and the menu's ⌄
            // in a field of its own.
            let lit = on && loaded.is_some();
            p.rect_filled(toggle_r, 1.0, if lit { theme::ACCENT } else if resp.hovered() { BTN_HOVER } else { FIELD });
            p.rect_filled(Rect::from_min_max(Pos2::new(toggle_r.right() + 1.5 * u, name_r.top()), name_r.max), 1.0, FIELD);
            let label = loaded.map(|m| m.name.to_uppercase()).unwrap_or_else(|| "—".into());
            p.text(toggle_r.center(), egui::Align2::CENTER_CENTER, label, small.clone(), Color32::WHITE);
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
            chevron_down(&p, Pos2::new(name_r.right() - 6.5 * u, name_r.center().y), 3.0 * u, Color32::WHITE);
            // Its blue arc runs from the minimum, as rekordbox's level knobs.
            ui.push_id(("fx-knob", n, k), |ui| knob_from(ui, g.p(x + 10.0, y2), 6.5 * u, &sc.meta, "LEVEL/DEPTH", Some(0.0), None));
            // The beat value, for effects that keep time.
            let beat = loaded.and_then(|m| m.beat_param());
            let steps = rekordcraft_engine::fx::BEATS.len();
            let idx = beat.map(|b| (sc.params[b].get() * (steps - 1) as f64).round().clamp(0.0, (steps - 1) as f64) as usize);
            // Effects that don't keep time show a setting of theirs in percent, as rekordbox's
            // REVERB; the knob stays the depth.
            let pct_k = loaded.and_then(|m| m.pct_param());
            let pct = pct_k.is_some();
            let col = if beat.is_some() || pct { Color32::WHITE } else { Color32::from_gray(0x60) };
            for (dx, right, by) in [(34.0, false, -1i64), (82.0, true, 1)] {
                let c = g.p(x + dx, y2);
                let ar = Rect::from_center_size(c, Vec2::splat(12.0 * u));
                let resp = ui.interact(ar, ui.scope_id().with(("fx-beat", n, k, right)), Sense::click());
                if let (true, Some(b), Some(i)) = (resp.clicked(), beat, idx) {
                    let to = (i as i64 + by).clamp(0, steps as i64 - 1) as f64;
                    e().set(&sc.params[b], to / (steps - 1) as f64);
                } else if let (true, Some(k)) = (resp.clicked(), pct_k) {
                    let v = ((sc.params[k].get() * 10.0).round() + by as f64).clamp(0.0, 10.0) / 10.0;
                    e().set(&sc.params[k], v);
                }
                chevron(&p, c, 3.0 * u, right, if resp.hovered() && (beat.is_some() || pct) { theme::ACCENT } else { col });
            }
            let level = pct_k.map(|k| format!("{:.0}%", sc.params[k].get() * 100.0)).unwrap_or_default();
            let text = match idx {
                Some(i) => rekordcraft_engine::fx::BEAT_LABELS[i],
                None if pct => level.as_str(),
                None => "-",
            };
            p.text(g.p(x + 61.0, y2), egui::Align2::CENTER_CENTER, text, small.clone(), col);
        }
        // Release FX (with one for the master it is not here), AUTO and TAP.
        let bx = ox + at(492.0, 470.5);
        // rekordbox's thin lines either side of it.
        let lines = if opts.one { vec![] } else { vec![bx - 6.0, ox + 582.0] };
        for lx in lines.into_iter().filter(|_| !stem) {
            p.line_segment([g.p(lx, 2.0), g.p(lx, 38.0)], Stroke::new(1.0, Color32::from_gray(0x0a)));
        }
        let tap_bpm = &fx.units[n].tap_bpm;
        if !opts.one {
            if let Some((kind, beats)) = release_box(ui, &g, u, n, bx) {
                release_fx_fire(ui, &release_decks(unit), kind, beats, tap_bpm.get(), opts);
            }
        }
        let tx = if opts.one { bx - 2.0 } else { ox + at(588.0, 563.5) };
        if let Some(to) = tempo_box(ui, &g, u, n, (tx, tx + at(97.0, 32.0)), tap_bpm.get()) {
            e().set(tap_bpm, to);
        }
    }
    if opts.one {
        // One release FX, for the whole mix, with a tempo of its own.
        let bx = second + at(692.0 - RELEASE_W.0, 605.4 - RELEASE_W.1) + 4.0;
        p.line_segment([g.p(bx - 5.0, 0.0), g.p(bx - 5.0, 40.0)], Stroke::new(1.0, Color32::BLACK));
        let id = release_tap_id();
        let tap: f64 = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        if let Some((kind, beats)) = release_box(ui, &g, u, 2, bx) {
            release_fx_fire(ui, &[0, 1, 2, 3], kind, beats, tap, opts);
        }
        if let Some(to) = tempo_box(ui, &g, u, 2, (bx + 94.0, bx + 94.0 + at(92.0, 32.0)), tap) {
            ui.data_mut(|d| d.insert_temp(id, to));
        }
    }
}

/// How much narrower the FX units are without their release FX, with and without room to spare.
const RELEASE_W: (f32, f32) = (98.0, 93.0);

/// Where release FX `n` (FX1's, FX2's or the master's) keeps its effect and its beats.
fn release_ids(n: usize) -> (egui::Id, egui::Id) {
    (egui::Id::unique(("release-fx-kind", n)), egui::Id::unique(("release-fx-beat", n)))
}

/// The tempo tapped for the master's.
fn release_tap_id() -> egui::Id {
    egui::Id::unique("release-fx-tap")
}

/// The effect and the beats chosen, as indexes.
fn release_state(ctx: &egui::Context, n: usize) -> (usize, usize) {
    let (kind, beat) = release_ids(n);
    ctx.data_mut(|d| ((*d.get_persisted_mut_or(kind, 0usize)).min(RELEASE_FX.len() - 1), (*d.get_persisted_mut_or(beat, 4usize)).min(RELEASE_BEATS.len() - 1)))
}

/// The decks an FX unit's release FX ends.
fn release_decks(unit: &rekordcraft_engine::fx::UnitControls) -> Vec<usize> {
    let master = unit.routes.get(4).is_some_and(|c| c.get_bool());
    (0..4).filter(|&i| master || unit.routes[i].get_bool()).collect()
}

/// As rekordbox: a black field framed in grey (the effect; a click fires it), its ⌄ (VINYL BRAKE,
/// ECHO, BACK SPIN) and ‹ beat › under it (1/16 … 32, 3/4 at first). `n`: FX1's, FX2's or the
/// master's. The effect and its beats, if it was clicked.
fn release_box(ui: &mut egui::Ui, g: &Grid, u: f32, n: usize, bx: f32) -> Option<(usize, f64)> {
    let p = ui.painter().clone();
    let (y1, y2) = (10.0, 29.0);
    let small = theme::bold(7.0 * u);
    let (kind_id, beat_id) = release_ids(n);
    let (kind, beat_i) = release_state(ui, n);
    let bfx = g.r(bx, y1 - 7.0, bx + 76.0, y1 + 7.0);
    let fire = ui.interact(bfx, ui.scope_id().with(("fx-release", n)), Sense::click());
    p.rect_filled(bfx, 1.5, if fire.hovered() { BTN_HOVER } else { Color32::from_gray(0x0c) });
    p.rect_stroke(bfx, 1.5, Stroke::new(1.0, Color32::from_gray(0xb0)), egui::StrokeKind::Inside);
    p.text(bfx.center(), egui::Align2::CENTER_CENTER, RELEASE_FX[kind].0, small.clone(), Color32::WHITE);
    let tip = if n == 2 { "Release FX: ends the sound of all decks with this effect over the beat below, then pauses them and stops the sampler" } else { "Release FX: ends the sound of the assigned deck with this effect over the beat below, then pauses it" };
    let fired = fire.on_hover_text(tip).clicked().then_some((kind, RELEASE_BEATS[beat_i]));
    let cell = g.r(bx + 77.5, y1 - 7.0, bx + 90.0, y1 + 7.0);
    let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(cell).id_salt(("release-menu", n)));
    let btn = egui::Button::new("").fill(Color32::TRANSPARENT).stroke(Stroke::NONE).min_size(cell.size());
    egui::containers::menu::MenuButton::from_button(btn).ui(&mut cu, |ui| {
        ui.set_min_width(130.0);
        theme::rb_menu_style(ui);
        for (k, (label, ..)) in RELEASE_FX.iter().enumerate() {
            if theme::menu_tick(ui, k == kind, true, label) {
                ui.data_mut(|d| d.insert_persisted(kind_id, k));
                ui.close();
            }
        }
    });
    chevron_down(&p, cell.center(), 3.0 * u, Color32::WHITE);
    for (dx, right, by) in [(14.0, false, -1i64), (62.0, true, 1)] {
        let c = g.p(bx + dx, y2);
        let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(12.0 * u)), ui.scope_id().with(("release-beat", n, right)), Sense::click());
        if resp.clicked() {
            let to = (beat_i as i64 + by).clamp(0, RELEASE_BEATS.len() as i64 - 1) as usize;
            ui.data_mut(|d| d.insert_persisted(beat_id, to));
        }
        chevron(&p, c, 3.0 * u, right, if resp.hovered() { theme::ACCENT } else { Color32::WHITE });
    }
    p.text(g.p(bx + 38.0, y2), egui::Align2::CENTER_CENTER, padfx::beat_label(RELEASE_BEATS[beat_i]), small, Color32::WHITE);
    fired
}

/// rekordbox's tempo modes: AUTO (BPM auto mode, the deck's tempo) and TAP (BPM tap mode, the
/// tempo of the taps on TAP), between `x`. Lit is the mode in use: `bpm` is the taps', 0 in AUTO.
/// What it is to be now, if that changed.
fn tempo_box(ui: &mut egui::Ui, g: &Grid, u: f32, n: usize, x: (f32, f32), bpm: f64) -> Option<f64> {
    let (y1, y2) = (10.0, 29.0);
    let tapping = bpm > 0.0;
    let mut to = None;
    let auto = g.r(x.0, y1 - 7.0, x.1, y1 + 7.0);
    if ui.interact(auto, ui.scope_id().with(("fx-auto", n)), Sense::click()).on_hover_text("BPM auto mode: beat values follow the tempo of the assigned deck").clicked() {
        to = Some(0.0);
    }
    // As rekordbox: the mode in use filled blue, the other framed in grey.
    let mode_btn = |p: &egui::Painter, r: Rect, t: &str, lit: bool| {
        if lit {
            p.rect_filled(r, 1.5, theme::ACCENT);
        } else {
            p.rect_filled(r, 1.5, Color32::from_gray(0x0c));
            p.rect_stroke(r, 1.5, Stroke::new(1.0, Color32::from_gray(0x80)), egui::StrokeKind::Inside);
        }
        p.text(r.center(), egui::Align2::CENTER_CENTER, t, theme::bold(7.0 * u), Color32::WHITE);
    };
    mode_btn(ui.painter(), auto, "AUTO", !tapping);
    let tap = g.r(x.0, y2 - 7.0, x.1, y2 + 7.0);
    let tresp = ui.interact(tap, ui.scope_id().with(("fx-tap", n)), Sense::click());
    if tresp.clicked() {
        // The mean of the last taps' intervals; a pause of 2 s starts again.
        let id = ui.scope_id().with(("fx-taps", n));
        let now = ui.input(|i| i.time);
        let mut taps: Vec<f64> = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        if taps.last().is_some_and(|t| now - t > 2.0) {
            taps.clear();
        }
        taps.push(now);
        if taps.len() > 5 {
            taps.remove(0);
        }
        if taps.len() >= 2 {
            let each = (taps[taps.len() - 1] - taps[0]) / (taps.len() - 1) as f64;
            to = Some((60.0 / each).clamp(40.0, 300.0));
        }
        ui.data_mut(|d| d.insert_temp(id, taps));
    }
    tresp.on_hover_text(if tapping { format!("BPM tap mode: {bpm:.1} BPM") } else { "BPM tap mode: tap to set the tempo".to_string() });
    mode_btn(ui.painter(), tap, "TAP", tapping);
    to
}

/// The FX panel's release FX, as rekordbox's list: its name, the engine's effect standing in
/// (BACK SPIN is the brake, as on the PAD FX pads) and that effect's settings.
type FxParams = &'static [(&'static str, f64)];

const RELEASE_FX: [(&str, &str, FxParams); 3] = [
    ("VINYL BRAKE", "Vinyl Brake", &[("Mix", 1.0)]),
    ("ECHO", "Echo", &[("Feedback", 0.6), ("Send", 1.0)]),
    ("BACK SPIN", "Vinyl Brake", &[("Mix", 1.0)]),
];

/// The release FX's beats, as rekordbox steps them.
const RELEASE_BEATS: [f64; 11] = [1.0 / 16.0, 1.0 / 8.0, 1.0 / 4.0, 1.0 / 2.0, 3.0 / 4.0, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0];

/// Release FX fired: (deck, when to pause it), and when the master's stops the sampler.
#[derive(Clone, Default)]
struct ReleaseFx {
    decks: Vec<(usize, f64)>,
    sampler: Option<f64>,
}

/// rekordbox's words.
const USE_MIXER: &str = "Invalid operation. Use connected DJ mixer/controller in External Mixer mode.";

/// Preferences › Controller › Effect › RELEASE FX.
#[derive(Clone, Copy, Default)]
struct ReleaseOpts {
    /// One, for the master, instead of FX1's and FX2's.
    one: bool,
    /// The Sound Color FX go off with it.
    cfx: bool,
}

/// Fire release FX `kind` on those of `decks` that play: the deck's PAD FX unit runs the effect,
/// and after `beats` (at the taps' tempo, if any) the deck pauses.
fn release_fx_fire(ctx: &egui::Context, decks: &[usize], kind: usize, beats: f64, tap: f64, opts: ReleaseOpts) {
    let (_, effect, params) = RELEASE_FX[kind];
    let now = ctx.input(|i| i.time);
    let mut fired = ctx.data(|d| d.get_temp::<ReleaseFx>(egui::Id::unique("release-fx"))).unwrap_or_default();
    let mut last = None;
    for &i in decks {
        let c = e().deck(rekordcraft_engine::Channel::Deck(i as u8 + 1));
        if !c.play.get_bool() {
            continue;
        }
        let bpm = c.bpm.get();
        let secs = if tap > 0.0 { beats * 60.0 / tap } else if bpm > 0.0 { beats * 60.0 / bpm } else { 0.5 };
        // The unit counts in the deck's beats.
        let own = if tap > 0.0 && bpm > 0.0 { secs * bpm / 60.0 } else { beats };
        let own = rekordcraft_engine::fx::BEATS.into_iter().min_by(|a, b| (a / own).ln().abs().total_cmp(&(b / own).ln().abs()));
        let pad = padfx::Pad { name: RELEASE_FX[kind].0, beat: own, release: true, act: padfx::Act::Fx { effect, params } };
        padfx::set(i, c, &pad, true);
        fired.decks.retain(|(d, _)| *d != i);
        fired.decks.push((i, now + secs));
        last = Some(last.map_or(now + secs, |t: f64| t.max(now + secs)));
    }
    if opts.one {
        let secs = beats * 60.0 / if tap > 0.0 { tap } else { 120.0 };
        fired.sampler = Some(last.unwrap_or(now + secs));
    }
    if opts.cfx {
        for ch in &e().cfx.channels {
            if ch.enabled.get_bool() {
                e().set(&ch.enabled, 0.0);
            }
        }
    }
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("release-fx"), fired));
}

/// Release FX whose beats are over (all of them with `all`, on leaving PERFORMANCE): the deck
/// pauses and its effect goes off. Run every frame of PERFORMANCE, whatever panels show.
fn release_fx_tick(ctx: &egui::Context, all: bool) {
    let id = egui::Id::unique("release-fx");
    let Some(mut fired) = ctx.data(|d| d.get_temp::<ReleaseFx>(id)) else { return };
    if fired.decks.is_empty() && fired.sampler.is_none() {
        return;
    }
    let now = ctx.input(|i| i.time);
    if fired.sampler.take_if(|at| now >= *at || all).is_some() {
        for n in 1..=16 {
            let c = e().deck(rekordcraft_engine::Channel::Sampler(n));
            if c.play.get_bool() {
                e().set(&c.play, 0.0);
            }
        }
    }
    fired.decks.retain(|&(i, at)| {
        if now < at && !all {
            return true;
        }
        let c = e().deck(rekordcraft_engine::Channel::Deck(i as u8 + 1));
        e().set(&c.play, 0.0);
        let (name, effect, params) = RELEASE_FX[0];
        padfx::set(i, c, &padfx::Pad { name, beat: None, release: true, act: padfx::Act::Fx { effect, params } }, false);
        false
    });
    ctx.request_repaint();
    ctx.data_mut(|d| d.insert_temp(id, fired));
}

/// rekordbox's CFX choices (its `CFX_MULTI_SINGLE`, `CFX_DEFAULT_USER`, `CFX_USER_ID_0`,
/// `MULTI_CFX_ID_CHn`, `CFX_PARAMETER_KNOB`), kept between runs.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CfxPrefs {
    pub multi: bool,
    pub user: bool,
    /// The USER bank's effect (single mode), an index of `cfx::NAMES`.
    pub user_fx: usize,
    /// Each channel's effect in multi mode: decks 1–4, the sampler, the master.
    pub multi_fx: [usize; 6],
    pub param: f64,
}

impl Default for CfxPrefs {
    fn default() -> Self {
        CfxPrefs { multi: false, user: false, user_fx: 0, multi_fx: [0; 6], param: 0.5 }
    }
}

/// The CFX row, as rekordbox's: settings (•••, multi mode) and • (single mode); in single mode
/// the DEFAULT / USER banks, the effect (USER: chosen from the list), PARAM and a knob per
/// channel (S, 3, 1, 2, 4, M); in multi mode PARAM, then per channel its effect and knob.
/// Without a DJ controller the master's CFX is off (dimmed), as in rekordbox.
fn cfx_bar(ui: &mut egui::Ui, r: Rect, u: f32, cfg: &mut CfxPrefs, locked: bool, stem: bool) {
    use rekordcraft_engine::cfx;
    let p = ui.painter();
    p.rect_filled(r, 0.0, DECK_BG);
    p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
    let cy = r.center().y;
    let x = |v: f32| r.left() + v * u;
    // With STEM FX at the right end the row starts further right (measured on rekordbox 7).
    let at = |wide: f32, narrow: f32| if stem { narrow } else { wide };
    let row = |x0: f32, x1: f32| Rect::from_min_max(Pos2::new(x(x0), r.top() + 3.0 * u), Pos2::new(x(x1), r.bottom() - 3.0 * u));
    p.text(Pos2::new(x(at(8.0, 95.0)), cy), egui::Align2::LEFT_CENTER, "CFX", theme::bold(8.5 * u), Color32::from_gray(0x80));
    let cc = &e().cfx;
    // PARAM starts from the saved value; after that the engine's (knob, MIDI) is saved.
    let loaded = ui.scope_id().with("cfx-param-loaded");
    if !ui.ctx().data(|d| d.get_temp::<bool>(loaded).unwrap_or(false)) {
        e().set(&cc.param, cfg.param.clamp(0.0, 1.0));
        ui.ctx().data_mut(|d| d.insert_temp(loaded, true));
    }
    cfg.param = cc.param.get();
    // Each channel's effect, as the mode and bank say.
    for (n, ch) in cc.channels.iter().enumerate() {
        let k = if cfg.multi { cfg.multi_fx[n] } else if cfg.user { cfg.user_fx } else { cfx::FILTER };
        let k = k.min(cfx::NAMES.len() - 1) as f64;
        if ch.kind.get() != k {
            e().set(&ch.kind, k);
        }
    }
    // The master: off without a controller.
    let master = &cc.channels[cfx::MASTER];
    if locked && (master.knob.get() - 0.5).abs() > 1e-9 {
        e().controls.reset(&master.knob);
    }
    let more = row(at(76.0, 153.0), at(95.0, 170.5));
    mode_box(ui.painter(), more, "•••", cfg.multi, u);
    if ui.interact(more, ui.scope_id().with("cfx-more"), Sense::click()).on_hover_text("Multi CFX mode: an effect for each channel").clicked() {
        cfg.multi = true;
    }
    let mode = row(at(100.0, 171.5), at(117.0, 189.0));
    mode_box(ui.painter(), mode, "•", !cfg.multi, u);
    if ui.interact(mode, ui.scope_id().with("cfx-mode"), Sense::click()).on_hover_text("Single CFX mode: one effect on every channel").clicked() {
        cfg.multi = false;
    }
    let painter = ui.painter().clone();
    let label = |t: &str, cx: f32, dim: bool| {
        painter.text(Pos2::new(x(cx), cy), egui::Align2::CENTER_CENTER, t, theme::bold(7.5 * u), Color32::from_gray(if dim { 0x5a } else { 0xff }));
    };
    // The effect's box (on/off) and, when it can be chosen, its ▾ list.
    let effect = |ui: &mut egui::Ui, bx: Rect, chev: Option<Rect>, chans: &[usize], pick: &mut usize, id: &str, dim: bool| {
        let on = chans.iter().all(|&n| cc.channels[n].enabled.get_bool());
        let name = cfx::NAMES[(*pick).min(cfx::NAMES.len() - 1)];
        if dim {
            ui.painter().rect_filled(bx, 2.0, Color32::from_gray(0x1c));
            ui.painter().text(bx.center(), egui::Align2::CENTER_CENTER, name, theme::bold(7.0 * u), Color32::from_gray(0x5a));
            if let Some(cr) = chev {
                chevron_down(ui.painter(), cr.center(), 2.6 * u, Color32::from_gray(0x5a));
            }
            ui.interact(bx.union(chev.unwrap_or(bx)), ui.scope_id().with((id, "dim")), Sense::hover()).on_hover_text("The master's CFX works with a DJ controller connected, as in rekordbox");
            return;
        }
        // As rekordbox: a grey field, framed in blue while on.
        let resp = ui.interact(bx, ui.scope_id().with((id, "on")), Sense::click()).on_hover_text("CFX on or off");
        ui.painter().rect_filled(bx, 2.0, if resp.hovered() { BTN_HOVER } else { FIELD });
        if on {
            ui.painter().rect_stroke(bx.shrink(0.5), 2.0, Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
        }
        ui.painter().text(bx.center(), egui::Align2::CENTER_CENTER, name, theme::bold(7.0 * u), Color32::WHITE);
        if resp.clicked() {
            for &n in chans {
                e().set(&cc.channels[n].enabled, if on { 0.0 } else { 1.0 });
            }
        }
        if let Some(cr) = chev {
            let cresp = ui.interact(cr, ui.scope_id().with((id, "list")), Sense::click()).on_hover_text("Choose the CFX");
            ui.painter().rect_filled(cr, 2.0, if cresp.hovered() { BTN_HOVER } else { FIELD });
            chevron_down(ui.painter(), cr.center(), 2.6 * u, Color32::WHITE);
            egui::Popup::menu(&cresp).show(|ui| {
                theme::rb_menu_style(ui);
                for (k, nm) in cfx::NAMES.iter().enumerate() {
                    if theme::menu_tick(ui, *pick == k, true, nm) {
                        *pick = k;
                        ui.close();
                    }
                }
            });
        }
    };
    let chan_knob = |ui: &mut egui::Ui, n: usize, cx: f32, dim: bool| {
        let c = Pos2::new(x(cx), cy);
        let rr = 5.5 * u;
        if dim {
            open_ring(ui.painter(), c, rr, Color32::from_gray(0x26), None);
            return;
        }
        knob(ui, c, rr, &cc.channels[n].knob, "CFX: turn left or right from the middle; the middle is off");
    };
    // The channels in the mixer's order: sampler, 3, 1, 2, 4, master.
    let order: [(usize, &str); 6] = [(cfx::SAMPLER, "S"), (2, "3"), (0, "1"), (1, "2"), (3, "4"), (cfx::MASTER, "M")];
    let param_knob = |ui: &mut egui::Ui, cx: f32| {
        knob(ui, Pos2::new(x(cx), cy), 5.5 * u, &cc.param, "PARAM: the CFX's parameter");
    };
    if cfg.multi {
        // Measured on rekordbox: PARAM, then a channel every 151 units from S at 251.
        let dx = at(0.0, 86.6);
        label("PARAM", 189.0 + dx, false);
        param_knob(ui, 212.0 + dx);
        for (k, (n, name)) in order.iter().enumerate() {
            let l = 251.0 + dx + 151.0 * k as f32;
            let dim = *n == cfx::MASTER && locked;
            label(name, l, dim);
            let mut pick = cfg.multi_fx[*n];
            effect(ui, row(l + 17.0, l + 91.0), Some(row(l + 92.0, l + 117.0)), &[*n], &mut pick, &format!("cfx-ch{n}"), dim);
            cfg.multi_fx[*n] = pick;
            chan_knob(ui, *n, l + 126.0, dim);
        }
        return;
    }
    let def = row(at(164.0, 229.7), at(237.0, 293.5));
    let user = row(at(238.0, 294.3), at(310.0, 357.3));
    for (b, t, lit, tip) in [(def, "DEFAULT", !cfg.user, "CFX bank: DEFAULT (the filter without a DJ controller)"), (user, "USER", cfg.user, "CFX bank: USER (choose from nine effects)")] {
        let resp = ui.interact(b, ui.scope_id().with(("cfx-bank", t)), Sense::click()).on_hover_text(tip);
        if lit {
            ui.painter().rect_filled(b, 0.0, theme::ACCENT);
        } else {
            ui.painter().rect_filled(b, 0.0, Color32::from_gray(0x0c));
            ui.painter().rect_stroke(b, 0.0, Stroke::new(1.0, Color32::from_gray(0x80)), egui::StrokeKind::Inside);
        }
        ui.painter().text(b.center(), egui::Align2::CENTER_CENTER, t, theme::bold(7.0 * u), Color32::WHITE);
        if resp.clicked() {
            cfg.user = t == "USER";
        }
    }
    let all: Vec<usize> = (0..cfx::CHANNELS).filter(|&n| n != cfx::MASTER || !locked).collect();
    if cfg.user {
        let mut pick = cfg.user_fx;
        effect(ui, row(at(350.0, 391.0), at(412.0, 452.0)), Some(row(at(413.0, 453.0), at(430.0, 470.0))), &all, &mut pick, "cfx-single", false);
        cfg.user_fx = pick;
    } else {
        let mut pick = cfx::FILTER;
        effect(ui, row(at(350.0, 391.0), at(412.0, 452.0)), None, &all, &mut pick, "cfx-single", false);
    }
    label("PARAM", at(500.0, 536.5), false);
    param_knob(ui, at(534.0, 570.5));
    // rekordbox's positions: S, 3, 1, 2, 4, M.
    for ((n, name), cx) in order.iter().zip(if stem { [630.0, 714.5, 799.8, 883.0, 968.0, 1052.6] } else { [591.0, 674.0, 761.0, 847.0, 934.0, 1024.0] }) {
        let dim = *n == cfx::MASTER && locked;
        label(name, cx, dim);
        chan_knob(ui, *n, cx + if stem { 24.0 } else { 21.0 }, dim);
    }
}

/// The mixer: per channel TRIM, HIGH, MID, LOW, headphone cue, level meter and fader, in the
/// order of a four-channel mixer (3 1 2 4).
fn perf_mixer(ui: &mut egui::Ui, r: Rect, four: bool, locked: bool, stem: Option<StemStrip>) {
    ui.painter().rect_filled(r, 0.0, DECK_BG);
    // rekordbox's mixer works only with a controller connected: without one its knobs lose
    // their pointers, CUE and the fader caps go, and the channels play at unity.
    if locked {
        ui.interact(r, ui.scope_id().with("mixer-locked"), Sense::hover()).on_hover_text("The mixer works with a DJ controller connected, as in rekordbox");
    }
    ui.painter().rect_stroke(r, 0.0, Stroke::new(2.0, Color32::BLACK), egui::StrokeKind::Inside);
    let strips: &[u8] = if four { &[3, 1, 2, 4] } else { &[1, 2] };
    // Unit grids measured on rekordbox: 180 × 383 for two channels, 280 × 594 for four.
    let (uw, uh) = if four { (280.0, 594.0) } else { (180.0, 383.0) };
    // STEMS: the mixer grows with the decks' rows, and STEM goes under the faders.
    let uh = uh * r.height() / (r.height() - stem.map_or(0.0, |s| s.extra)).max(1.0);
    let stem = stem.filter(|s| s.shown);
    let g = Grid { o: r.min, sx: r.width() / uw, sy: r.height() / uh, warp: None };
    let s = g.s();
    // rekordbox's four strips are 64 units apart, 2.5 right of the middle; two fill their halves.
    let pitch = if four { 64.0 } else { uw / strips.len() as f32 };
    let first = if four { uw / 2.0 + 2.5 - 1.5 * pitch } else { pitch / 2.0 };
    // Two channels measured again on rekordbox 7 at 1440 points: knobs 29 units across, the
    // labels 17 units high in white, CUE 52 × 26, the fader cap 48 wide.
    let (knobs, cue_y, fader) = if four {
        // Measured on rekordbox 7 (4Deck Horizontal): knobs 62.5 units apart, the fader from
        // 346.5 to 549.5.
        ([67.5, 130.0, 192.5, 255.0], 296.0, (346.5, 549.5))
    } else {
        // Measured again with a DDJ-RB connected (the mixer is live only then): rows 56
        // units apart, CUE and fader lower.
        ([32.5, 88.0, 143.5, 200.0], 263.5, (285.0, if stem.is_some() { 374.5 } else { 381.0 }))
    };
    let label_dy = if four { 22.0 } else { 24.0 };
    // Sizes follow the width: our two-channel mixer is shorter than rekordbox's (the decks are),
    // and with the smaller scale its parts came out too small.
    let s = if four { s } else { g.sx };
    let (knob_r, label_size, cue_size, cue_font, fader_half) = if four { (15.0, 13.0, (34.0, 22.0), 11.0, 22.0) } else { (14.5, 14.0, (52.0, 26.0), 14.0, 24.0) };
    for (k, &n) in strips.iter().enumerate() {
        let c = e().deck(rekordcraft_engine::Channel::Deck(n));
        // rekordbox's two strips sit 2.5 units in from the middle of their halves.
        let cx = first + pitch * k as f32 + if four { 0.0 } else if k == 0 { 2.5 } else { -2.5 };
        if four {
            ui.painter().text(g.p(cx, 25.5), egui::Align2::CENTER_CENTER, n.to_string(), theme::bold(19.0 * s), Color32::WHITE);
        }
        let iso = stem.is_some() && c.stem_iso_mode.get_bool();
        let controls = mixer_knobs(c, stem.filter(|_| iso));
        if locked {
            for ctl in [&c.pregain, &c.eq[0], &c.eq[1], &c.eq[2], &c.eq_kill[0], &c.eq_kill[1], &c.eq_kill[2], &c.volume, &c.pfl].into_iter().chain(&c.stem_iso) {
                if (ctl.get() - ctl.default).abs() > 1e-9 {
                    e().controls.reset(ctl);
                }
            }
        }
        for (j, (ctrl, label, tint)) in controls.iter().enumerate() {
            let kc = g.p(cx, knobs[j]);
            // HIGH, MID and LOW: a click on the word turns the band off (rekordbox turns the
            // word blue; while lit, the knob does nothing).
            let kill = (j > 0 && !iso).then(|| &c.eq_kill[3 - j]);
            let killed = kill.is_some_and(|k| k.get_bool());
            if locked {
                // Locked, rekordbox keeps TRIM's white pointer (at the top) and draws only
                // the rings of the EQ knobs.
                // Four channels: the rings are fainter (8 levels above the panel, measured).
                let ring = Color32::from_gray(if four { 0x2b } else { 0x30 });
                open_ring(ui.painter(), kc, knob_r * s, ring, (j == 0).then_some(Color32::WHITE));
            } else if killed {
                // rekordbox dims the knob: its pointer goes grey and stays put.
                let r = knob_r * s;
                open_ring(ui.painter(), kc, r, Color32::from_gray(0x3c), None);
                let a = std::f32::consts::PI * (0.75 + 1.5 * ctrl.get_param() as f32);
                let dir = Vec2::new(a.cos(), a.sin());
                ui.painter().line_segment([kc + dir * (r * 0.5), kc + dir * r], Stroke::new((r * 0.22).max(1.4), Color32::from_gray(0x6a)));
            } else {
                knob_from(ui, kc, knob_r * s, ctrl, label, None, *tint);
            }
            let col = if j == 0 || (!four && !locked) { Color32::WHITE } else if locked { Color32::from_gray(0x58) } else { Color32::from_gray(0x80) };
            let lp = g.p(cx, knobs[j] + label_dy);
            if let (Some(kill), false) = (kill, locked) {
                let font = theme::bold(label_size * s);
                let w = ui.painter().layout_no_wrap(label.to_string(), font.clone(), col).size().x;
                let lr = Rect::from_center_size(lp, Vec2::new(w + 6.0 * s, label_size * s * 1.25));
                let resp = ui.interact(lr, ui.scope_id().with(("eq-kill", n, j)), Sense::click());
                ui.painter().text(lp, egui::Align2::CENTER_CENTER, *label, font, if killed { theme::ACCENT } else { col });
                if resp.on_hover_text(format!("{label} off (kill): click to turn the band off or on")).clicked() {
                    e().set(kill, if killed { 0.0 } else { 1.0 });
                }
                continue;
            }
            // INST/BA. is wider than the strip in the four-channel mixer.
            let size = if four && label.len() > 6 { 11.0 } else { label_size };
            ui.painter().text(lp, egui::Align2::CENTER_CENTER, *label, theme::bold(size * s), col);
        }
        if stem.is_some() {
            // Measured on rekordbox 7 with two channels: 54 × 34 units, 7.5 under the fader.
            let (h, font) = if four { (26.0, 11.0) } else { (34.0, 15.0) };
            let (w, y) = (if four { 22.0 } else { 27.25 }, fader.1 + 7.5);
            let b = g.r(cx - w, y, cx + w, y + h);
            stem_button(ui, b, n, c, font * s);
        }
        // Level meter along the channel's inner edge.
        let mxp = if four { cx - 28.0 } else if k == 0 { cx + 32.0 } else { cx - 32.0 };
        let (top, bot) = if four { (17.0, 17.0) } else { (17.5, 8.0) };
        let vu = g.r(mxp - 1.5, knobs[0] - top, mxp + 1.5, knobs[3] + label_dy + bot);
        if locked {
            ui.painter().line_segment([vu.center_top(), vu.center_bottom()], Stroke::new(1.5, Color32::from_gray(0x40)));
        } else {
            meter(ui.painter(), vu, c.vu_meter.get() as f32);
        }
        if locked {
            fader_track(ui.painter(), g.r(cx - fader_half, fader.0, cx + fader_half, fader.1), true, 0.39, true);
            continue;
        }
        // Headphone cue.
        let cue = Rect::from_center_size(g.p(cx, cue_y), Vec2::new(cue_size.0 * s, cue_size.1 * s));
        let on = c.pfl.get_bool();
        let resp = flat(ui, cue, ui.scope_id().with(("pfl", n)), &["CUE"], on, Look::Fill, cue_font * s);
        if resp.on_hover_text("Headphone cue").clicked() {
            press(&c.pfl, true);
        }
        vfader(ui, g.r(cx - fader_half, fader.0, cx + fader_half, fader.1), &c.volume, true, false);
    }
}

/// STEMS in the mixer: whether the bass is a part of its own, and how much taller the mixer is
/// for the decks' STEMS rows beside it.
#[derive(Clone, Copy)]
struct StemStrip {
    four: bool,
    /// STEM ISO has INST over VOCAL.
    inst_first: bool,
    /// The mixer shows STEM and its knobs.
    shown: bool,
    extra: f32,
}

/// A channel's four knobs with their names and, for STEM ISO's, their colours: the equalizer's,
/// or with STEM ISO on the parts' volumes.
fn mixer_knobs(c: &DeckControls, iso: Option<StemStrip>) -> [(&Arc<Control>, &'static str, Option<Color32>); 4] {
    let trim = (&c.pregain, "TRIM", None);
    match iso {
        Some(s) => {
            let part = |k: usize| Some(stems::PARTS[k].2);
            let vocal = (&c.stem_iso[0], "VOCAL", part(0));
            let inst = (&c.stem_iso[1], if s.four { "INST/BA." } else { "INST" }, part(1));
            let (first, second) = if s.inst_first { (inst, vocal) } else { (vocal, inst) };
            [trim, first, second, (&c.stem_iso[2], "DRUMS", part(3))]
        }
        None => [trim, (&c.eq[2], "HIGH", None), (&c.eq[1], "MID", None), (&c.eq[0], "LOW", None)],
    }
}

/// The STEM button under channel `n`'s fader. It works without a controller too.
fn stem_button(ui: &mut egui::Ui, r: Rect, n: u8, c: &DeckControls, size: f32) {
    let on = c.stem_iso_mode.get_bool();
    let resp = flat(ui, r, ui.scope_id().with(("stem-iso", n)), &["STEM"], on, Look::Fill, size);
    if resp.on_hover_text("STEM ISO Mode: on, the knobs set the volume of each Stem; off, HIGH, MID and LOW").clicked() {
        e().set(&c.stem_iso_mode, if on { 0.0 } else { 1.0 });
    }
}

/// (x, y, y) in a mixer strip: a knob's centre and its label, or a fader's or meter's ends.
type Spot = (f32, f32, f32);

/// The Vertical layouts' mixer, under the waveforms: two channels with TRIM over the fader
/// on the outside and HIGH / MID / LOW inside, or four narrow strips 3 1 2 4. Measured on
/// rekordbox 7 in a column 192 points across (locked, without a controller).
fn perf_vmixer(ui: &mut egui::Ui, r: Rect, four: bool, locked: bool, stem: Option<StemStrip>) {
    ui.painter().rect_filled(r, 0.0, DECK_BG);
    let stem = stem.filter(|s| s.shown);
    if locked {
        ui.interact(r, ui.scope_id().with("mixer-locked"), Sense::hover()).on_hover_text("The mixer works with a DJ controller connected, as in rekordbox");
    }
    ui.painter().rect_stroke(r, 0.0, Stroke::new(2.0, Color32::BLACK), egui::StrokeKind::Inside);
    let s = r.width() / 192.0;
    let at = |x: f32, y: f32| Pos2::new(r.left() + x * s, r.top() + y * s);
    let strips: &[u8] = if four { &[3, 1, 2, 4] } else { &[1, 2] };
    let font = theme::bold(6.8 * s);
    let knob_r = if four { 7.2 } else { 6.2 } * s;
    for (k, &n) in strips.iter().enumerate() {
        let c = e().deck(rekordcraft_engine::Channel::Deck(n));
        if locked {
            for ctl in [&c.pregain, &c.eq[0], &c.eq[1], &c.eq[2], &c.eq_kill[0], &c.eq_kill[1], &c.eq_kill[2], &c.volume, &c.pfl].into_iter().chain(&c.stem_iso) {
                if (ctl.get() - ctl.default).abs() > 1e-9 {
                    e().controls.reset(ctl);
                }
            }
        }
        // Where each knob and its label go, the fader (x, top, bottom) and the meter's x and
        // its top and bottom.
        let (places, fader, vu): ([Spot; 4], Spot, Spot) = if four {
            let cx = 26.5 + 47.2 * k as f32;
            ([(cx, 7.8, 21.2), (cx, 35.7, 45.6), (cx, 59.3, 70.0), (cx, 83.0, 94.0)], (cx, 119.6, 150.0), (cx - 14.6, 2.9, 108.0))
        } else {
            let m = |x: f32| if k == 0 { x } else { 192.0 - x };
            ([(m(35.6), 13.5, 24.5), (m(64.2), 13.5, 24.5), (m(64.2), 39.4, 51.6), (m(64.2), 65.0, 77.5)], (m(35.6), 54.6, 89.0), (m(15.0), 6.0, 89.0))
        };
        let iso = stem.is_some() && c.stem_iso_mode.get_bool();
        let controls = mixer_knobs(c, stem.filter(|_| iso));
        for (j, (ctrl, label, tint)) in controls.iter().enumerate() {
            let (x, ky, ly) = places[j];
            let kc = at(x, ky);
            if locked {
                open_ring(ui.painter(), kc, knob_r, Color32::from_gray(0x2b), (j == 0).then_some(Color32::WHITE));
            } else {
                knob_from(ui, kc, knob_r, ctrl, label, None, *tint);
            }
            let col = if j == 0 || !locked { Color32::WHITE } else { Color32::from_gray(0x58) };
            let font = if four && label.len() > 6 { theme::bold(5.8 * s) } else { font.clone() };
            ui.painter().text(at(x, ly), egui::Align2::CENTER_CENTER, *label, font, col);
        }
        if stem.is_some() {
            stem_button(ui, Rect::from_center_size(at(fader.0, fader.2 + 13.0), Vec2::new(26.0, 13.0) * s), n, c, 6.8 * s);
        }
        let vr = Rect::from_min_max(at(vu.0 - 1.2, vu.1), at(vu.0 + 1.2, vu.2));
        if locked {
            ui.painter().line_segment([vr.center_top(), vr.center_bottom()], Stroke::new(1.5, Color32::from_gray(0x40)));
        } else {
            meter(ui.painter(), vr, c.vu_meter.get() as f32);
        }
        let fr = Rect::from_min_max(at(fader.0 - 9.0, fader.1), at(fader.0 + 9.0, fader.2));
        if locked {
            fader_track(ui.painter(), fr, true, 0.5, true);
        } else {
            vfader(ui, fr, &c.volume, true, false);
        }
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
    /// Outlined; lit, the outline takes the colour (rekordbox's CFX effect).
    Ring(Color32),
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
        Look::Ring(c) => (if hover { BTN_HOVER } else { DECK_BG }, Some(if lit { c } else { Color32::from_gray(0x8c) }), Color32::WHITE),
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
/// The coarse GRID EDIT icons: triangles and beat lines, as rekordbox's (`◀◀◀|||` and so on).
fn grid_glyph(p: &egui::Painter, r: Rect, which: &str, c: Color32, s: f32) {
    let o = r.center();
    let tri = |x: f32, right: bool| {
        let d = if right { 1.0 } else { -1.0 };
        p.add(egui::Shape::convex_polygon(vec![o + Vec2::new(x - 2.5 * d, -3.5) * s, o + Vec2::new(x + 2.5 * d, 0.0) * s, o + Vec2::new(x - 2.5 * d, 3.5) * s], c, Stroke::NONE));
    };
    let bars = |x: f32| {
        for k in -1..=1 {
            let bx = x + k as f32 * 2.5;
            p.line_segment([o + Vec2::new(bx, -5.0) * s, o + Vec2::new(bx, 5.0) * s], Stroke::new(1.0 * s, c));
        }
    };
    match which {
        "◀◀◀" => {
            for x in [-13.0, -8.0, -3.0] {
                tri(x, false);
            }
            bars(6.0);
        }
        "▶▶▶" => {
            bars(-6.0);
            for x in [3.0, 8.0, 13.0] {
                tri(x, true);
            }
        }
        "▶▶◀◀" => {
            tri(-14.0, true);
            tri(-9.0, true);
            bars(0.0);
            tri(9.0, false);
            tri(14.0, false);
        }
        _ => {
            tri(-14.0, false);
            tri(-9.0, false);
            bars(0.0);
            tri(9.0, true);
            tri(14.0, true);
        }
    }
}

/// PLAY's icon: a triangle, or two bars (pause) while the deck plays, as rekordbox.
fn play_icon(p: &egui::Painter, c: Pos2, h: f32, playing: bool, col: Color32) {
    if playing {
        let w = h * 0.45;
        for dx in [-h * 0.5, h * 0.5] {
            p.rect_filled(Rect::from_center_size(c + Vec2::new(dx, 0.0), Vec2::new(w, h * 1.8)), 0.5, col);
        }
    } else {
        p.add(egui::Shape::convex_polygon(vec![c + Vec2::new(-h * 0.6, -h), c + Vec2::new(h, 0.0), c + Vec2::new(-h * 0.6, h)], col, Stroke::NONE));
    }
}

/// The ✕ at a hot cue pad's right end.
fn pad_clear_rect(b: Rect, ls: f32) -> Rect {
    Rect::from_center_size(Pos2::new(b.right() - 18.0 * ls, b.center().y), Vec2::splat(22.0 * ls))
}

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

/// The grey field of rekordbox's FX menus.
const FIELD: Color32 = Color32::from_gray(0x2a);

/// rekordbox's FX mode buttons (••• and •): filled blue when in use, else framed in grey.
fn mode_box(p: &egui::Painter, r: Rect, t: &str, lit: bool, u: f32) {
    if lit {
        p.rect_filled(r, 2.0, theme::ACCENT);
    } else {
        p.rect_filled(r, 2.0, Color32::from_gray(0x0c));
        p.rect_stroke(r, 2.0, Stroke::new(1.0, Color32::from_gray(0x9a)), egui::StrokeKind::Inside);
    }
    p.text(r.center(), egui::Align2::CENTER_CENTER, t, theme::bold(8.0 * u), Color32::WHITE);
}

fn chevron_down(p: &egui::Painter, c: Pos2, h: f32, col: Color32) {
    p.add(egui::Shape::line(vec![c + Vec2::new(-h, -h * 0.5), c + Vec2::new(0.0, h * 0.5), c + Vec2::new(h, -h * 0.5)], Stroke::new(1.4, col)));
}

/// A menu button's label and rekordbox's ⌄ after it (drawn: the font's is thin), on the
/// button `r`; left-aligned or centred. Called after the button, whose own text is empty.
fn label_chevron(ui: &egui::Ui, r: Rect, label: &str, font: egui::FontId, left: bool, gap: f32, h: f32) {
    let lw = ui.fonts_mut(|f| f.layout_no_wrap(label.to_string(), font.clone(), Color32::WHITE).size().x);
    let x0 = if left { r.left() + gap } else { r.center().x - (lw + gap + 2.0 * h) / 2.0 };
    let p = ui.painter();
    p.text(Pos2::new(x0, r.center().y), egui::Align2::LEFT_CENTER, label, font, Color32::WHITE);
    let c = Pos2::new(x0 + lw + gap + h, r.center().y);
    p.add(egui::Shape::line(vec![c + Vec2::new(-h, -h * 0.35), c + Vec2::new(0.0, h * 0.4), c + Vec2::new(h, -h * 0.35)], Stroke::new(1.4, Color32::WHITE)));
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
pub(crate) fn knob(ui: &mut egui::Ui, center: Pos2, r: f32, c: &Control, tip: &str) {
    knob_from(ui, center, r, c, tip, None, None);
}

/// [`knob`] whose blue arc starts at `base` (0–1) instead of the default, or all of whose parts
/// are shades of `tint` (STEM ISO).
fn knob_from(ui: &mut egui::Ui, center: Pos2, r: f32, c: &Control, tip: &str, base: Option<f32>, tint: Option<Color32>) {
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
    // rekordbox's knob: an open grey ring, from 7 o'clock round to 5 o'clock, on the panel.
    let ring = match tint {
        Some(t) => DECK_BG.lerp_to_gamma(t, if resp.hovered() { 0.5 } else { 0.4 }),
        None => Color32::from_gray(if resp.hovered() { 0x58 } else { 0x3c }),
    };
    let ring_w = (r * 0.28).max(1.2);
    let arc = |t0: f32, t1: f32, rad: f32| -> Vec<Pos2> {
        let n = ((t1 - t0) * 48.0).ceil().max(2.0) as usize;
        (0..=n)
            .map(|k| {
                let a = std::f32::consts::PI * (0.75 + 1.5 * (t0 + (t1 - t0) * k as f32 / n as f32));
                center + Vec2::new(a.cos(), a.sin()) * rad
            })
            .collect()
    };
    painter.add(egui::Shape::line(arc(0.0, 1.0, r - ring_w / 2.0), Stroke::new(ring_w, ring)));
    // rekordbox's value arc: blue, from the default (centre or minimum) to the value.
    let p0 = base.unwrap_or(c.behavior.value_to_param(c.default) as f32);
    if (p as f32 - p0).abs() > 0.005 {
        let (a0, a1) = (p0.min(p as f32), p0.max(p as f32));
        painter.add(egui::Shape::line(arc(a0, a1, r - ring_w / 2.0), Stroke::new(ring_w, tint.unwrap_or(theme::ACCENT))));
    }
    // Pointer: from 7 o'clock (0) round to 5 o'clock (1).
    let a = std::f32::consts::PI * (0.75 + 1.5 * p as f32);
    let dir = Vec2::new(a.cos(), a.sin());
    let _ = changed;
    // The pointer: a short white tick across the ring.
    painter.line_segment([center + dir * (r * 0.5), center + dir * r], Stroke::new((r * 0.22).max(1.4), tint.unwrap_or(Color32::WHITE)));
    if resp.hovered() || resp.dragged() {
        resp.on_hover_text(format!("{tip}: {:.2}", c.get()));
    }
}

/// A knob's open ring (7 to 5 o'clock) and, if given, its pointer straight up.
fn open_ring(p: &egui::Painter, c: Pos2, r: f32, ring: Color32, tick: Option<Color32>) {
    let w = (r * 0.28).max(1.2);
    let pts: Vec<Pos2> = (0..=48)
        .map(|k| {
            let a = std::f32::consts::PI * (0.75 + 1.5 * k as f32 / 48.0);
            c + Vec2::new(a.cos(), a.sin()) * (r - w / 2.0)
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(w, ring)));
    if let Some(t) = tick {
        p.line_segment([c - Vec2::new(0.0, r * 0.5), c - Vec2::new(0.0, r)], Stroke::new((r * 0.22).max(1.4), t));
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
    // A channel fader's ticks are narrower than its cap, as rekordbox's.
    fader_track(painter, r, center_mark || up_raises, if up_raises && !center_mark { 0.39 } else { 0.5 }, false);
    let frac = if up_raises { 1.0 - p as f32 } else { p as f32 };
    let y = top + span * frac;
    if up_raises {
        // rekordbox fills a channel fader blue below its cap.
        painter.line_segment([Pos2::new(x, y), Pos2::new(x, top + span)], Stroke::new(3.0, theme::ACCENT));
    }
    let cap = Rect::from_center_size(Pos2::new(x, y), Vec2::new(r.width() * 1.1, 3.0));
    painter.rect_filled(cap, 0.5, Color32::from_gray(if resp.dragged() { 0xff } else if resp.hovered() { 0xe0 } else { 0xc8 }));
}

/// A vertical fader's track without its cap: the line, end ticks and, if asked, the middle one.
fn fader_track(painter: &egui::Painter, r: Rect, middle: bool, tick: f32, dim: bool) {
    let cap_h = (r.width() * 0.32).clamp(5.0, 10.0);
    let span = (r.height() - cap_h).max(1.0);
    let x = r.center().x;
    let top = r.top() + cap_h / 2.0;
    // Locked (no controller), rekordbox draws the whole track in one dim grey.
    let line = Color32::from_gray(if dim { 0x44 } else { 0x5a });
    painter.line_segment([Pos2::new(x, top), Pos2::new(x, top + span)], Stroke::new(if dim { 1.5 } else { 2.0 }, Color32::from_gray(if dim { 0x44 } else { 0x3c })));
    let tick = r.width() * tick;
    for y in [top, top + span] {
        painter.line_segment([Pos2::new(x - tick, y), Pos2::new(x + tick, y)], Stroke::new(1.0, line));
    }
    if middle {
        let y = top + span / 2.0;
        painter.line_segment([Pos2::new(x - tick, y), Pos2::new(x + tick, y)], Stroke::new(1.0, line));
    }
}

/// The crossfader's track without its cap.
fn hfader_track(painter: &egui::Painter, r: Rect) {
    let cap_w = (r.height() * 0.45).clamp(5.0, 10.0);
    let span = (r.width() - cap_w).max(1.0);
    let y = r.center().y;
    let left = r.left() + cap_w / 2.0;
    let line = Color32::from_gray(0x5a);
    painter.line_segment([Pos2::new(left, y), Pos2::new(left + span, y)], Stroke::new(2.0, Color32::from_gray(0x3c)));
    for x in [left, left + span / 2.0, left + span] {
        painter.line_segment([Pos2::new(x, r.top()), Pos2::new(x, r.bottom())], Stroke::new(1.0, line));
    }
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
    hfader_track(painter, r);
    let x = left + span * p as f32;
    let cap = Rect::from_center_size(Pos2::new(x, y), Vec2::new(3.0, r.height() * 0.9));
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

/// Whether the pointer is over `r` (for a hover colour where the response is used later).
fn resp_hover(ui: &egui::Ui, r: Rect) -> bool {
    ui.rect_contains_pointer(r)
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

/// The four decks' Enlarged Waveforms in order (Preferences › View › Enlarged Waveform). Auto,
/// as rekordbox 7: 1-2-3-4 in the horizontal layouts, 3-1-2-4 (the mixer's strips) down the
/// Vertical one. Custom: `h` / `v` pick 0 "1-2-3-4" or 1 "3-1-2-4".
fn wave_order(vertical: bool, custom: bool, h: u8, v: u8) -> [u8; 4] {
    let pick = if custom { if vertical { v } else { h } } else { vertical as u8 };
    if pick == 1 { [3, 1, 2, 4] } else { [1, 2, 3, 4] }
}

/// A click on `route` of an FX unit's assign buttons.
fn assign(unit: &rekordcraft_engine::fx::UnitControls, route: usize) {
    let now: Vec<bool> = unit.routes.iter().map(|c| c.get_bool()).collect();
    for (c, on) in unit.routes.iter().zip(fx_assign(&now, route)) {
        if on != c.get_bool() {
            e().set(c, f64::from(on));
        }
    }
}

/// An FX unit's routes after its assign button `route` is clicked: decks and the sampler toggle
/// and add up (and leave M), M toggles alone (and clears the rest), as in rekordbox 7.
fn fx_assign(now: &[bool], route: usize) -> Vec<bool> {
    const M: usize = 4;
    let mut out = now.to_vec();
    if route == M {
        let on = !now[M];
        for (j, o) in out.iter_mut().enumerate() {
            *o = j == M && on;
        }
    } else {
        out[route] = !now[route];
        out[M] = false;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Preferences › View › Enlarged Waveform: Auto stacks 1-2-3-4 across and 3-1-2-4 down
    /// the Vertical layout's column; Custom picks either order for each.
    /// A click at `pos` on the FX row; `after` seconds later one more frame.
    fn fx_click(ctx: &egui::Context, time: f64, pos: Pos2, opts: ReleaseOpts) {
        let row = Rect::from_min_size(Pos2::ZERO, Vec2::new(1383.0, 40.0));
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        for (k, ev) in [vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)]].into_iter().enumerate() {
            let input = egui::RawInput { screen_rect: Some(row), time: Some(time + k as f64 * 0.01), events: ev, ..Default::default() };
            ctx.run_ui(input, |ui| fx_rows(ui, row, 1.0, false, opts, false)).textures_delta.clear();
        }
    }

    #[test]
    fn one_release_fx_ends_every_deck_and_the_sampler() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let ctx = egui::Context::default();
        let decks = [1, 2, 3].map(|n| e().deck(rekordcraft_engine::Channel::Deck(n)));
        let slot = e().deck(rekordcraft_engine::Channel::Sampler(5));
        let unit = |i: usize| &e().fx.units[rekordcraft_engine::fx::UNITS + i].slots[0].enabled;
        let cfx = &e().cfx.channels;
        let start = |play: [f64; 3]| {
            for (d, on) in decks.iter().zip(play) {
                d.play.publish(on);
                d.bpm.publish(120.0);
            }
            slot.play.publish(1.0);
            cfx.iter().for_each(|c| e().set(&c.enabled, 1.0));
        };
        for (k, r) in e().fx.units[0].routes.iter().enumerate() {
            e().set(r, f64::from(u8::from(k == 0)));
        }
        // Two units: FX1's is for deck 1 alone, at its place; the CFX stay.
        start([1.0, 1.0, 0.0]);
        fx_click(&ctx, 1.0, Pos2::new(530.0, 10.0), ReleaseOpts::default());
        assert!(unit(0).get_bool() && !unit(1).get_bool());
        assert!(cfx.iter().all(|c| c.enabled.get_bool()));
        release_fx_tick(&ctx, true);
        assert_eq!([decks[0].play.get(), decks[1].play.get(), slot.play.get()], [0.0, 1.0, 1.0]);
        // One: nothing in FX1, whose AUTO is there now; the master's is right of FX2.
        start([1.0, 1.0, 0.0]);
        let one = ReleaseOpts { one: true, cfx: true };
        fx_click(&ctx, 2.0, Pos2::new(530.0, 10.0), one);
        assert!(!unit(0).get_bool());
        fx_click(&ctx, 3.0, Pos2::new(1230.0, 10.0), one);
        assert!(unit(0).get_bool() && unit(1).get_bool() && !unit(2).get_bool(), "the decks that play");
        assert!(cfx.iter().all(|c| !c.enabled.get_bool()), "the CFX go with it");
        // Three quarters of a beat at 120: 0.375 s.
        let at = |t: f64| {
            let input = egui::RawInput { time: Some(t), ..Default::default() };
            ctx.run_ui(input, |ui| release_fx_tick(ui.ctx(), false)).textures_delta.clear();
            [decks[0].play.get(), decks[1].play.get(), slot.play.get()]
        };
        assert_eq!(at(3.3), [1.0; 3]);
        assert_eq!(at(3.45), [0.0; 3]);
        assert!(!unit(0).get_bool() && !unit(1).get_bool());
        cfx.iter().for_each(|c| e().controls.reset(&c.enabled));
        e().fx.units[0].routes.iter().for_each(|r| e().controls.reset(r));
    }

    #[test]
    fn pads_and_platters_hide_in_the_horizontal_layouts() {
        let _lock = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        fn texts(s: &egui::Shape, v: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) => v.push(t.galley.text().to_string()),
                egui::Shape::Vec(l) => l.iter().for_each(|s| texts(s, v)),
                _ => {}
            }
        }
        let shown = |app: &mut App| {
            let ctx = egui::Context::default();
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1383.0, 900.0));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let top = ui.cursor().top();
                let h = app.perf_height(ui.available_width());
                app.perf_panel(ui);
                assert!((ui.cursor().top() - top - h).abs() < 1.0, "as tall as it says");
            });
            out.textures_delta.clear();
            let mut v = Vec::new();
            out.shapes.iter().for_each(|s| texts(&s.shape, &mut v));
            v
        };
        let count = |v: &[String], what: &str| v.iter().filter(|t| *t == what).count();
        let mut app = App::test_app();
        for (four, decks) in [(false, 2), (true, 4)] {
            app.set_perf_layout(four, false);
            app.prefs.perf_hide_pads = false;
            let (full, before) = (app.perf_height(1383.0), shown(&mut app));
            assert!(count(&before, "HOT CUE") >= decks && count(&before, "KEY SYNC") == decks);
            app.toggle_pads();
            let after = shown(&mut app);
            assert_eq!((count(&after, "HOT CUE"), count(&after, "KEY SYNC"), count(&after, "Not Loaded.")), (0, decks, decks), "headers only");
            let s = app.perf_sizes(1383.0);
            assert_eq!((s.deck_h, s.mixer_w), (72.6, 0.0));
            assert!(s.wave_h > 0.0 && s.fx_h > 0.0 && s.bottom_h > 0.0, "the rest stays");
            assert!(app.perf_height(1383.0) < full - 70.0);
        }
        // The Vertical layouts and Browse have no such choice, and keep the one made.
        app.set_perf_layout(false, true);
        app.toggle_pads();
        assert!(app.prefs.perf_hide_pads && !app.perf_slim() && app.perf_sizes(1383.0).deck_h > 200.0);
        app.prefs.perf_browse = true;
        app.toggle_pads();
        assert!(app.prefs.perf_hide_pads && !app.perf_slim());
        app.set_perf_layout(false, false);
        assert!(app.perf_slim());
        // MIX POINT LINK's panel is away with them.
        app.prefs.settings.mpl.enable = true;
        app.prefs.perf_show_mpl = true;
        assert!(!app.mpl_shown());
        app.toggle_pads();
        assert!(app.mpl_shown());
    }

    #[test]
    fn enlarged_waveform_order_as_rekordbox() {
        assert_eq!(wave_order(false, false, 1, 0), [1, 2, 3, 4]);
        assert_eq!(wave_order(true, false, 1, 0), [3, 1, 2, 4]);
        assert_eq!(wave_order(false, true, 1, 0), [3, 1, 2, 4]);
        assert_eq!(wave_order(true, true, 1, 0), [1, 2, 3, 4]);
    }

    /// rekordbox 7's FX assign: 1, 2 and S light together; M goes alone.
    #[test]
    fn fx_assign_adds_decks_and_the_sampler_as_rekordbox() {
        let none = [false; 7];
        let a = fx_assign(&none, 0);
        let a = fx_assign(&a, 1);
        let a = fx_assign(&a, SAMPLER_ROUTE);
        assert_eq!(a, vec![true, true, false, false, false, false, true]);
        let m = fx_assign(&a, 4);
        assert_eq!(m, vec![false, false, false, false, true, false, false], "M alone");
        let d = fx_assign(&m, 2);
        assert_eq!(d, vec![false, false, true, false, false, false, false], "a deck leaves M");
        assert_eq!(fx_assign(&d, 2), none.to_vec(), "a second click turns it off");
    }

    #[test]
    fn a_track_counts_as_played_after_the_set_time_without_a_pause() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        let d = &mut app.perf.decks[0];
        let mut run = |secs: usize, playing: bool, after: u8| (0..secs).filter(|_| d.count_play(playing, 1.0, after)).count();
        assert_eq!(run(59, true, 60), 0);
        run(1, false, 60);
        assert_eq!(run(59, true, 60), 0, "a pause starts it again");
        assert_eq!(run(200, true, 60), 1, "once");
        run(1, false, 60);
        assert_eq!(run(200, true, 60), 0, "once per load");
        app.perf.decks[0].recorded = false;
        app.perf.decks[0].played_s = 0.0;
        assert_eq!((0..5).position(|_| app.perf.decks[0].count_play(true, 1.0, 3)), Some(2));
    }

    #[test]
    fn load_resets_grid_history_on_track_change() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
        audio::init_offline();
        let mut d = PerfDeck::new(1);
        d.reset_for_track(1);
        d.grid.undo.push(vec![]);
        d.grid.redo.push(vec![]);
        d.grid.marker = Some(5.0);
        d.grid.taps.push(2.0);
        d.grid.metronome = true;
        d.reset_for_track(2);
        assert!(d.grid.undo.is_empty() && d.grid.redo.is_empty());
        assert!(d.grid.marker.is_none() && d.grid.taps.is_empty());
        assert!(d.grid.metronome);
    }
}

#[test]
fn key_sync_takes_the_nearest_compatible_key() {
    let k = |c: &str| rekordcraft_core::key::parse_key(c).unwrap();
    // Seen in rekordbox 7 with 1B on the master deck.
    assert_eq!(key_sync_shift(k("5A"), k("1B")), Some(1), "5A goes to 12A");
    assert_eq!(key_sync_shift(k("7A"), k("1B")), Some(1), "7A goes to 2A, up on a tie");
    assert_eq!(key_sync_shift(k("12A"), k("1B")), Some(0), "already compatible");
    assert!(keys_compatible(k("2A"), k("1B")) && keys_compatible(k("12A"), k("1B")) && !keys_compatible(k("5A"), k("1B")));
}

#[test]
fn key_sync_is_one_switch_and_instant_doubles_copy_the_deck() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    let mut app = App::test_app();
    app.set_key_sync(true);
    assert!(app.perf.decks.iter().all(|d| d.key_sync));
    let (a, b) = (app.perf.decks[0].c(), app.perf.decks[1].c());
    e().set(&a.p.pitch_adjust, 3.0);
    app.set_key_sync(false);
    assert_eq!(a.p.pitch_adjust.get(), 3.0, "turning KEY SYNC off keeps the key");
    e().set(&a.rate, 0.25);
    e().set(&a.loop_start, 1000.0);
    e().set(&a.loop_end, 9000.0);
    e().set(&a.p.slip_enabled, 1.0);
    app.perf.decks[0].pad_mode = PadMode::KeyShift;
    app.copy_deck_state(0, 1);
    assert_eq!((b.rate.get(), b.p.pitch_adjust.get(), b.p.slip_enabled.get()), (0.25, 3.0, 1.0));
    assert_eq!((b.loop_start.get(), b.loop_end.get()), (1000.0, 9000.0));
    assert!(app.perf.decks[1].pad_mode == PadMode::KeyShift);
    for x in [&a.rate, &a.p.pitch_adjust, &a.p.slip_enabled, &b.rate, &b.p.pitch_adjust, &b.p.slip_enabled] {
        e().set(x, 0.0);
    }
    for x in [&a.loop_start, &a.loop_end, &b.loop_start, &b.loop_end] {
        e().set(x, -1.0);
    }
}

#[test]
fn recording_status_does_not_repeat_queued_press() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    let mut app = App::test_app();
    let reg = &e().controls;
    let surface = rekordcraft_control::surface::Surface::register(reg);
    let button = reg.find("[Recording]", "toggle_recording").unwrap();
    reg.set(&button, 1.0);
    surface.note(&button, button.get());
    assert_eq!(surface.take_app_actions(), [rekordcraft_control::surface::AppAction::ToggleRecording]);
    app.update_recording_status();
    assert!(app.status.is_empty(), "a second toggle tried to open a file");
}

#[test]
fn regression_sampler_exit() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    let mut app = crate::App::test_app();
    e().set(&e().seq.play, 1.0);
    e().set(&e().seq.rec, 1.0);
    app.perf.sampler.players[0].controls().play.publish(1.0);
    app.set_mode(Mode::Export);
    assert!(!e().seq.play.get_bool() && !e().seq.rec.get_bool());
    assert!(!app.perf.sampler.players[0].is_playing());
}

/// rekordbox's loop icon (a saved loop in the MEMORY list): a line from the right that turns
/// back under itself, with an arrowhead at the top pointing left. `r` is half its width.
pub(crate) fn loop_icon(p: &egui::Painter, c: Pos2, r: f32, color: Color32) {
    let st = Stroke::new(r * 0.28, color);
    let (top, bottom) = (c.y - r * 0.55, c.y + r * 0.55);
    let turn = r * 0.55;
    let right = c.x + r - turn;
    let mut pts = vec![Pos2::new(c.x - r * 0.55, top), Pos2::new(right, top)];
    pts.extend((1..=8).map(|k| {
        let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * k as f32 / 8.0;
        Pos2::new(right + turn * a.cos(), c.y + turn * a.sin())
    }));
    pts.push(Pos2::new(c.x - r, bottom));
    p.add(egui::Shape::line(pts, st));
    let tip = Pos2::new(c.x - r, top);
    p.add(egui::Shape::convex_polygon(vec![tip, Pos2::new(c.x - r * 0.35, top - r * 0.45), Pos2::new(c.x - r * 0.35, top + r * 0.45)], color, Stroke::NONE));
}

/// The cue mark on the jog while SLIP is on (rekordbox's yellow).
const SLIP_CUE: Color32 = Color32::from_rgb(0xf0, 0xa8, 0x28);

/// Drag-and-drop payload: a deck's title, for INSTANT DOUBLES.
#[derive(Clone)]
struct DragDeck(u8);

/// A key's Camelot number (1–12), from its pitch class and whether it is minor.
fn camelot_number((pc, minor): (usize, bool)) -> usize {
    let major_pc = if minor { (pc + 3) % 12 } else { pc };
    (7 * major_pc + 7) % 12 + 1
}

/// Click on the waveform for PLAY and CUE: the left button.
fn play_pause(play: &Control) {
    e().set(play, if play.get_bool() { 0.0 } else { 1.0 });
}

/// The right button is the CUE button while held on deck `n`'s waveform.
fn wave_cue(ui: &egui::Ui, n: u8, cue: &Control, down: bool) {
    let key = egui::Id::unique(("wave-cue", n));
    if ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false) != down {
        ui.data_mut(|d| d.insert_temp(key, down));
        press(cue, down);
    }
}

/// Keys rekordbox treats as compatible (its traffic light, and what KEY SYNC aims for): the
/// same Camelot number or one next to it, minor or major.
fn keys_compatible(a: (usize, bool), b: (usize, bool)) -> bool {
    matches!((camelot_number(a) + 12 - camelot_number(b)) % 12, 0 | 1 | 11)
}

/// The KEY SYNC shift for a track in key `own` against the key `target`: the smallest one
/// (−6…+6, up first on a tie) that makes the keys compatible.
pub(crate) fn key_sync_shift(own: (usize, bool), target: (usize, bool)) -> Option<i32> {
    (0..=6).flat_map(|m| if m == 0 { vec![0] } else { vec![m, -m] }).find(|&s| keys_compatible(((own.0 as i32 + s).rem_euclid(12) as usize, own.1), target))
}
