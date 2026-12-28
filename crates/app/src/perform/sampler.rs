//! The SAMPLER panel of Performance mode, laid out as rekordbox's (`GrooveCircuitView`,
//! `SamplerSlot%d`): two rows of eight slots, four either side of the sampler's GAIN, CUE,
//! volume fader and BPM, and under them BANK 1–4 and the sequencer's row.
//!
//! The 16 slots of the shown bank play on the engine's sixteen `[SamplerN]` channels; the four
//! banks' tracks are kept in the preferences. The sequencer (the engine's `seq`) records the
//! slots played while REC is on and plays them back in time; eight sequences can be saved. A
//! track dropped on a slot loads into it. Each slot plays One Shot or Loop, optionally Gate
//! (only while held), with its own Master Tempo, SYNC (Loop only) and BPM /2 x2, set in its
//! editor (EDIT); the sampler's Q starts slots on the next beat.

use super::capture::Cut;
use super::seqload::DragSequence;
use super::{e, flat, knob_from, press, vfader, Look, DECK_BG};
use crate::audio::Player;
use crate::{theme, App};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use rekordcraft_engine::control::{Behavior, Control};
use rekordcraft_engine::Channel;
use std::sync::{Arc, OnceLock};

/// Slots in a bank and banks.
pub const SLOTS: usize = 16;
pub const BANKS: usize = 4;

/// The panel's height in rekordbox's units (the window is 1383 wide).
pub const HEIGHT: f32 = 92.0;

/// What a click on a slot does: play it, or (the sequencer's MUTE and ERASE) mute or erase its
/// part of the sequence.
#[derive(Clone, Copy, PartialEq, Default)]
pub enum SlotMode {
    #[default]
    Play,
    Mute,
    Erase,
}

pub struct Sampler {
    pub players: Vec<Player>,
    /// The sequence the engine plays: (slot, beat) hits.
    pattern: Vec<(u8, f64)>,
    /// Recorded (or erased) since it was saved or loaded.
    changed: bool,
    /// The engine has the shown pattern.
    sent: bool,
    pub mode: SlotMode,
    /// The slot whose editor (EDIT) is open, shown in a neighbouring column.
    pub edit: Option<usize>,
    /// Slots clicked while another bank's sample played on them: they start once the shown
    /// bank's track has loaded.
    start_when_loaded: u16,
    /// The bank whose slot gains the GAIN knobs show.
    gain_bank: Option<u8>,
    /// A slot's gain or start point changed and is not saved yet (saved once the mouse is up).
    unsaved: bool,
}

impl Sampler {
    /// The sequence the engine plays: (slot, beat) hits.
    pub(super) fn pattern(&self) -> &[(u8, f64)] {
        &self.pattern
    }

    pub(super) fn stop_all(&mut self) {
        e().set(&e().seq.play, 0.0);
        e().set(&e().seq.rec, 0.0);
        e().set(&e().seq.master, 0.0);
        e().set(&e().seq.metronome, 0.0);
        self.start_when_loaded = 0;
        for player in &mut self.players {
            player.unload();
        }
    }
}

impl Default for Sampler {
    fn default() -> Self {
        Sampler { players: (1..=SLOTS as u8).map(Player::sampler).collect(), pattern: Vec::new(), changed: false, sent: false, mode: SlotMode::Play, edit: None, start_when_loaded: 0, gain_bank: None, unsaved: false }
    }
}

/// The sequencer's lengths, as rekordbox's 1Bar button steps through them.
const BARS: [u8; 3] = [1, 2, 4];

/// Saved sequences at most ("Up to eight sequences can be saved").
pub(super) const PATTERNS: usize = 8;

/// The controls every slot shares follow slot 1's: the panel's CUE and fader set those.
fn shared() -> &'static rekordcraft_engine::deck::DeckControls {
    e().deck(Channel::Sampler(1))
}

/// The panel's GAIN as rekordbox's knob: -12..+12 dB, unity at the centre.
const GAIN: Behavior = Behavior::AudioTaper { min_db: -12.0, max_db: 12.0, neutral: 0.5 };

/// The panel's GAIN (`[Sampler],pregain`, the app's own): it scales every slot.
fn panel_gain() -> &'static Control {
    static C: OnceLock<Arc<Control>> = OnceLock::new();
    C.get_or_init(|| e().controls.add("[Sampler]", "pregain", GAIN, 1.0, false))
}

/// A slot's own GAIN (`[SamplerN],rekordcraft_slot_gain`), as the slot editor's knob. A slot
/// plays at the panel's GAIN times its own, through the channel's `pregain`.
fn slot_gain(k: usize) -> &'static Control {
    static C: OnceLock<Vec<Arc<Control>>> = OnceLock::new();
    &C.get_or_init(|| (1..=SLOTS).map(|n| e().controls.add(&format!("[Sampler{n}]"), "rekordcraft_slot_gain", GAIN, 1.0, false)).collect())[k]
}

/// A slot's play mode (Loop?) after a track is loaded: a sample's Track Type sets it, a normal
/// track keeps the slot's own.
fn loop_after_load(t: rekordcraft_core::library::TrackType, looping: bool) -> bool {
    use rekordcraft_core::library::TrackType;
    match t {
        TrackType::Normal => looping,
        TrackType::OneShot => false,
        TrackType::Loop => true,
    }
}

/// The column (0–7) and the row of slot `k` in the panel, as rekordbox's: slots 1–8 are the left
/// half, 9–16 the right one, as a controller's pads. Eight slots are one row in the middle.
fn place(k: usize, shown: usize) -> (usize, f32) {
    if shown <= 8 {
        (k, 0.5)
    } else {
        (k % 4 + k / 8 * 4, (k % 8 / 4) as f32)
    }
}

impl App {
    /// The track in a slot of the shown bank.
    pub(super) fn slot_track(&self, k: usize) -> Option<u32> {
        let i = usize::from(self.prefs.perf_sampler_bank) * SLOTS + k;
        self.prefs.perf_sampler.get(i).copied().filter(|id| *id != 0)
    }

    pub(crate) fn load_sampler_slot(&mut self, n: usize, id: u32, play: bool) {
        if !self.performance() || !(1..=SLOTS).contains(&n) {
            return;
        }
        let k = n - 1;
        if !self.slot_free(k) {
            return self.say_slot_locked();
        }
        self.perf.sampler.players[k].unload();
        self.set_slot_track(k, Some(id));
        self.perf.sampler.start_when_loaded &= !(1 << k);
        if play {
            self.perf.sampler.start_when_loaded |= 1 << k;
        }
    }

    pub(super) fn set_slot_track(&mut self, k: usize, id: Option<u32>) {
        self.put_in_slot(usize::from(self.prefs.perf_sampler_bank) * SLOTS + k, id);
    }

    /// A track into slot `i` of the four banks' 64, or none.
    pub(super) fn put_in_slot(&mut self, i: usize, id: Option<u32>) {
        if let Some(t) = id.and_then(|id| self.lib.track(id)) {
            let bit = 1u64 << i;
            if loop_after_load(t.track_type, self.prefs.perf_sampler_loop & bit != 0) {
                self.prefs.perf_sampler_loop |= bit;
            } else {
                self.prefs.perf_sampler_loop &= !bit;
            }
        }
        if self.prefs.perf_sampler.len() < SLOTS * BANKS {
            self.prefs.perf_sampler.resize(SLOTS * BANKS, 0);
        }
        // Another track starts at its beginning.
        if self.prefs.perf_sampler[i] != id.unwrap_or(0) {
            if let Some(s) = self.prefs.perf_sampler_start.get_mut(i) {
                *s = 0;
            }
        }
        self.prefs.perf_sampler[i] = id.unwrap_or(0);
        self.save_prefs();
    }

    /// A slot's bit in the per-slot settings of the four banks.
    fn bit(&self, k: usize) -> u64 {
        1 << (usize::from(self.prefs.perf_sampler_bank) * SLOTS + k)
    }

    pub(super) fn slot_sync(&self, k: usize) -> bool {
        self.prefs.perf_sampler_slot_sync & self.bit(k) != 0
    }

    pub(super) fn slot_loop(&self, k: usize) -> bool {
        self.prefs.perf_sampler_loop & self.bit(k) != 0
    }

    pub(super) fn slot_gate(&self, k: usize) -> bool {
        self.prefs.perf_sampler_gate & self.bit(k) != 0
    }

    pub(super) fn slot_mt(&self, k: usize) -> bool {
        self.prefs.perf_sampler_mt_off & self.bit(k) == 0
    }

    /// Slot `k`'s colour in the shown bank (its play button).
    pub(super) fn slot_color(&self, k: usize) -> Color32 {
        let i = self.prefs.perf_sampler_color.get(usize::from(self.prefs.perf_sampler_bank) * SLOTS + k).copied().unwrap_or(0);
        if i == 0 { PURPLE } else { SLOT_COLORS.get(usize::from(i) - 1).copied().unwrap_or(PURPLE) }
    }

    /// A slot's saved GAIN (linear; 1 is 0 dB).
    fn stored_slot_gain(&self, k: usize) -> f64 {
        self.prefs.perf_sampler_slot_gain.get(usize::from(self.prefs.perf_sampler_bank) * SLOTS + k).map_or(1.0, |g| f64::from(*g))
    }

    /// The slot channels' `pregain`: the panel's GAIN times the slot's. The knobs show the
    /// shown bank's gains; a changed one is saved once the mouse is up.
    fn sync_slot_gains(&mut self, pointer_down: bool) {
        let bank = self.prefs.perf_sampler_bank;
        if self.perf.sampler.gain_bank != Some(bank) {
            for k in 0..SLOTS {
                e().set(slot_gain(k), self.stored_slot_gain(k));
            }
            self.perf.sampler.gain_bank = Some(bank);
        }
        let panel = panel_gain().get();
        for k in 0..SLOTS {
            let g = slot_gain(k).get();
            if (g - self.stored_slot_gain(k)).abs() > 1e-9 {
                let i = usize::from(bank) * SLOTS + k;
                if self.prefs.perf_sampler_slot_gain.len() < SLOTS * BANKS {
                    self.prefs.perf_sampler_slot_gain.resize(SLOTS * BANKS, 1.0);
                }
                self.prefs.perf_sampler_slot_gain[i] = g as f32;
                self.perf.sampler.unsaved = true;
            }
            // A sample of another bank still playing keeps its gain until it ends.
            let pl = &self.perf.sampler.players[k];
            if pl.is_playing() && pl.track_id != self.slot_track(k) {
                continue;
            }
            let c = e().deck(Channel::Sampler(k as u8 + 1));
            let want = c.pregain.behavior.filter(panel * g);
            if c.pregain.get() != want {
                e().set(&c.pregain, want);
            }
        }
        if self.perf.sampler.unsaved && !pointer_down {
            self.perf.sampler.unsaved = false;
            self.save_prefs();
        }
    }

    /// A slot's start point in milliseconds (One Shot only, as rekordbox's).
    pub(super) fn slot_start(&self, k: usize) -> u32 {
        if self.slot_loop(k) {
            return 0;
        }
        self.prefs.perf_sampler_start.get(usize::from(self.prefs.perf_sampler_bank) * SLOTS + k).copied().unwrap_or(0)
    }

    /// Move a slot's start point by `ms`; it stays inside the sample.
    fn move_slot_start(&mut self, k: usize, forward: bool, ms: u32) {
        let pl = &self.perf.sampler.players[k];
        if self.slot_loop(k) || !pl.is_ready() || pl.track_id != self.slot_track(k) {
            return;
        }
        let i = usize::from(self.prefs.perf_sampler_bank) * SLOTS + k;
        if self.prefs.perf_sampler_start.len() < SLOTS * BANKS {
            self.prefs.perf_sampler_start.resize(SLOTS * BANKS, 0);
        }
        let at = &mut self.prefs.perf_sampler_start[i];
        let last = ((pl.duration_s() * 1000.0).ceil() as u32).saturating_sub(1);
        *at = if forward { (*at + ms).min(last) } else { at.saturating_sub(ms) };
        let at = f64::from(*at) / 1000.0;
        // Stopped, it shows where it will start.
        if !pl.is_playing() {
            pl.seek(at);
        }
        self.perf.sampler.unsaved = true;
    }

    /// The slot BPM's /2 and x2 steps.
    fn bpm_shift(&self, k: usize) -> i8 {
        self.prefs.perf_sampler_bpm_shift.get(usize::from(self.prefs.perf_sampler_bank) * SLOTS + k).copied().unwrap_or(0)
    }

    fn set_bpm_shift(&mut self, k: usize, n: i8) {
        let i = usize::from(self.prefs.perf_sampler_bank) * SLOTS + k;
        if self.prefs.perf_sampler_bpm_shift.len() < SLOTS * BANKS {
            self.prefs.perf_sampler_bpm_shift.resize(SLOTS * BANKS, 0);
        }
        self.prefs.perf_sampler_bpm_shift[i] = n.clamp(-3, 3);
        self.save_prefs();
    }

    /// The slot's BPM: its track's, halved or doubled.
    fn slot_bpm(&self, k: usize) -> f64 {
        self.perf.sampler.players[k].controls().file_bpm.get() * 2f64.powi(i32::from(self.bpm_shift(k)))
    }

    /// The saved sequence shown, if any.
    fn saved_seq(&self) -> Option<&crate::SavedSeq> {
        self.prefs.perf_sampler_seqs.get(usize::from(self.prefs.perf_sampler_pattern)).filter(|s| !s.hits.is_empty())
    }

    /// Show a pattern: the saved one (or an empty one) goes to the engine.
    pub(super) fn load_pattern(&mut self, n: u8) {
        self.prefs.perf_sampler_pattern = n;
        let saved = self.saved_seq().cloned().unwrap_or_default();
        if saved.bars != 0 {
            self.prefs.perf_sampler_bars = saved.bars;
        }
        self.perf.sampler.pattern = saved.hits.clone();
        self.perf.sampler.changed = false;
        e().send_seq(rekordcraft_engine::seq::SeqCmd::Pattern(std::sync::Arc::new(saved.hits)));
        self.perf.sampler.sent = true;
        self.save_prefs();
    }

    /// The sequencer's own state, per frame: the engine follows the preferences (tempo, MASTER,
    /// length), and what it recorded comes back into the pattern.
    fn sequencer_tick(&mut self) {
        if !self.perf.sampler.sent {
            self.load_pattern(self.prefs.perf_sampler_pattern);
        }
        let q = &e().seq;
        let link = self.link_on();
        let set = |c: &rekordcraft_engine::control::Control, v: f64| {
            if (c.get() - v).abs() > 1e-9 {
                e().set(c, v);
            }
        };
        set(&q.bpm, self.prefs.perf_sampler_bpm);
        // Link is the sync master while it is on.
        set(&q.link, if link && self.prefs.perf_sampler_sync { 1.0 } else { 0.0 });
        set(&q.master, if self.prefs.perf_sampler_master && !link { 1.0 } else { 0.0 });
        set(&q.bars, f64::from(self.prefs.perf_sampler_bars));
        set(&q.quantize, if self.prefs.perf_sampler_q { 1.0 } else { 0.0 });
        while let Some(hit) = e().take_seq_hit() {
            self.perf.sampler.pattern.push(hit);
            self.perf.sampler.changed = true;
        }
    }

    /// Per frame: slots hold the shown bank's tracks (loading, or ejecting, as it changes), and
    /// every slot follows slot 1's gain, volume and cue. As on rekordbox, a sample playing when
    /// the bank changes plays on in the background until it ends or its slot is played in the
    /// shown bank.
    pub fn sampler_tick(&mut self, ctx: &egui::Context) {
        self.capture_tick(ctx);
        for k in 0..SLOTS {
            let want = self.slot_track(k);
            let have = self.perf.sampler.players[k].track_id;
            let background = have.is_some() && self.perf.sampler.players[k].is_playing();
            if want != have && !background {
                match want.and_then(|id| self.lib.track(id).map(|t| (id, t.path.clone()))) {
                    Some((id, path)) => self.perf.sampler.players[k].load(id, path, ctx.clone()),
                    None => self.perf.sampler.players[k].unload(),
                }
            }
            if let Some(err) = self.perf.sampler.players[k].poll() {
                self.status = format!("Could not load the sample: {err}");
            }
            let bit = 1u16 << k;
            if self.perf.sampler.start_when_loaded & bit != 0 && want.is_some() && self.perf.sampler.players[k].track_id == want && self.perf.sampler.players[k].is_ready() {
                self.perf.sampler.start_when_loaded &= !bit;
                let c = self.perf.sampler.players[k].controls();
                press(&c.start_play, true);
                press(&c.start_play, false);
            } else if want.is_none() {
                self.perf.sampler.start_when_loaded &= !bit;
            }
        }
        // BPM SYNC: the sampler takes the master deck's tempo (not while it is the master).
        if self.link_on() {
            if self.prefs.perf_sampler_sync {
                self.prefs.perf_sampler_bpm = (e().link.bpm() * 100.0).round() / 100.0;
            }
        } else if self.prefs.perf_sampler_sync && !self.prefs.perf_sampler_master {
            if let Some(b) = self.perf_traffic_deck().map(|k| self.perf.decks[k].c().bpm.get()).filter(|b| *b > 0.0) {
                self.prefs.perf_sampler_bpm = (b * 100.0).round() / 100.0;
            }
        }
        // Each slot's grid, and its speed: a Loop slot with SYNC on plays at the sampler's
        // tempo (SYNC is not available in One Shot), the others at their own; Master Tempo
        // keeps the key, Loop plays on from the start.
        let bpm = self.prefs.perf_sampler_bpm;
        for k in 0..SLOTS {
            let Some(id) = self.perf.sampler.players[k].track_id else { continue };
            let a = self.analysis_for(id);
            let looping = self.slot_loop(k);
            let synced = self.slot_sync(k) && looping;
            let mt = self.slot_mt(k);
            // Another bank's sample playing on keeps its own.
            let (start, own) = (f64::from(self.slot_start(k)), self.slot_track(k) == Some(id));
            let shift = 2f64.powi(i32::from(self.bpm_shift(k)));
            let pl = &mut self.perf.sampler.players[k];
            if !pl.is_ready() {
                continue;
            }
            if let Some(a) = a {
                let sig = (a.beats.len(), a.beats.iter().map(|b| u64::from(b.time_ms) * 8 + u64::from(b.number)).sum());
                pl.set_grid(sig, a.grid_bpm(), || a.beats.iter().map(|b| (f64::from(b.time_ms) / 1000.0, b.number == 1)).collect());
            }
            let c = pl.controls();
            if own && c.start_point.get() != start {
                e().set(&c.start_point, start);
            }
            let file = c.file_bpm.get() * shift;
            let speed = if synced && file > 0.0 { bpm / file } else { 1.0 };
            pl.set_speed(speed);
            if c.keylock.get_bool() != mt {
                e().set(&c.keylock, if mt { 1.0 } else { 0.0 });
            }
            if c.repeat.get_bool() != looping {
                e().set(&c.repeat, if looping { 1.0 } else { 0.0 });
            }
        }
        self.sequencer_tick();
        self.sequence_load_tick(ctx);
        self.sync_slot_gains(ctx.input(|i| i.pointer.any_down()));
        let s = shared();
        for n in 2..=SLOTS as u8 {
            let c = e().deck(Channel::Sampler(n));
            for (from, to) in [(&s.volume, &c.volume), (&s.pfl, &c.pfl)] {
                if to.get() != from.get() {
                    e().set(to, from.get());
                }
            }
        }
        if self.perf.sampler.players.iter().any(|p| p.is_playing() || p.is_loading()) || e().seq.play.get_bool() {
            ctx.request_repaint();
        }
    }

    /// The panel in `r`; `u` is the Performance panel's unit.
    pub fn sampler_panel(&mut self, ui: &mut egui::Ui, r: Rect, u: f32) {
        let p = ui.painter();
        p.rect_filled(r, 0.0, DECK_BG);
        p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, Color32::BLACK));
        // Columns as rekordbox's: four slots, the centre block, four slots.
        let w = r.width();
        let centre_w = 62.0 * u;
        let slot_w = (w - centre_w - 10.0 * u) / 8.0;
        let (row0, row_h) = (r.top() + 6.0 * u, 29.0 * u);
        let x_of = |col: usize| {
            let left = r.left() + 5.0 * u + col as f32 * slot_w;
            if col < 4 { left } else { left + centre_w }
        };
        let shown = self.prefs.settings.sampler.slots();
        let slot_r = |k: usize| {
            let (col, row) = place(k, shown);
            Rect::from_min_size(Pos2::new(x_of(col), row0 + row * (row_h + 5.0 * u)), Vec2::new(slot_w - 6.0 * u, row_h))
        };
        for k in 0..shown {
            self.sampler_slot(ui, slot_r(k), k, u);
        }
        // CAPTURE's loop or slices dragged from a waveform.
        if let Some(cut) = egui::DragAndDrop::payload::<Cut>(ui.ctx()) {
            let at = ui.input(|i| i.pointer.interact_pos());
            if let Some(k) = (0..shown).find(|k| at.is_some_and(|pt| slot_r(*k).contains(pt))) {
                let slots = cut.slots(k);
                for k in slots.iter().filter(|k| self.slot_free(**k)) {
                    ui.painter().rect_stroke(slot_r(*k), 1.5, Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Inside);
                }
                if ui.input(|i| i.pointer.any_released()) {
                    egui::DragAndDrop::clear_payload(ui.ctx());
                    self.capture_to((*cut).clone(), &slots);
                }
            }
        }
        // A slot's editor covers the next column (the one before, at the end of a side), both rows.
        if let Some(k) = self.perf.sampler.edit {
            if k >= shown || self.perf.sampler.players[k].track_id.is_none() {
                self.perf.sampler.edit = None;
            } else {
                let (col, _) = place(k, shown);
                let nc = if col % 4 == 3 { col - 1 } else { col + 1 };
                let er = Rect::from_min_size(Pos2::new(x_of(nc), row0), Vec2::new(slot_w - 6.0 * u, row_h * 2.0 + 5.0 * u));
                ui.push_id("slot-editor", |ui| self.slot_editor(ui, er, k, u));
            }
        }
        // Centre: GAIN, CUE, the volume fader and the BPM.
        let cx = r.left() + 5.0 * u + 4.0 * slot_w + centre_w / 2.0 - 3.0 * u;
        let s = shared();
        knob_from(ui, Pos2::new(cx - 12.0 * u, row0 + 7.0 * u), 6.5 * u, panel_gain(), "Sampler gain", Some(0.0), None);
        ui.painter().text(Pos2::new(cx - 12.0 * u, row0 + 18.0 * u), egui::Align2::CENTER_CENTER, "GAIN", egui::FontId::proportional(6.5 * u), Color32::from_gray(0xb0));
        let cue = Rect::from_center_size(Pos2::new(cx - 12.0 * u, row0 + 28.0 * u), Vec2::new(18.0 * u, 9.0 * u));
        if flat(ui, cue, ui.scope_id().with("sampler-cue"), &["CUE"], s.pfl.get_bool(), Look::Fill, 6.5 * u).on_hover_text("Sampler to the headphones").clicked() {
            e().set(&s.pfl, if s.pfl.get_bool() { 0.0 } else { 1.0 });
        }
        let fader = Rect::from_min_size(Pos2::new(cx + 6.0 * u, row0), Vec2::new(12.0 * u, 34.0 * u));
        vfader(ui, fader, &s.volume, true, false);
        let bpm_text = format!("{:.2}", self.prefs.perf_sampler_bpm);
        ui.painter().text(Pos2::new(cx, row0 + 50.0 * u), egui::Align2::CENTER_CENTER, bpm_text, theme::bold(10.5 * u), Color32::WHITE);
        // The bottom row: BANK 1–4, then the sequencer's controls (not ready).
        let by = r.bottom() - 10.0 * u;
        let dim = Color32::from_gray(0x9a);
        ui.painter().text(Pos2::new(r.left() + 6.0 * u, by), egui::Align2::LEFT_CENTER, "BANK", egui::FontId::proportional(7.0 * u), dim);
        for bank in 0..BANKS {
            let b = Rect::from_min_size(Pos2::new(r.left() + 32.0 * u + bank as f32 * 17.0 * u, by - 3.0 * u), Vec2::new(15.0 * u, 6.0 * u));
            let on = usize::from(self.prefs.perf_sampler_bank) == bank;
            let resp = ui.interact(b, ui.scope_id().with(("sampler-bank", bank)), Sense::click());
            let fill = if on { theme::ACCENT } else if resp.hovered() { Color32::from_gray(0x4a) } else { Color32::from_gray(0x33) };
            ui.painter().rect_filled(b, 1.0, fill);
            if resp.on_hover_text(format!("Sampler bank {}", bank + 1)).clicked() && !on {
                self.prefs.perf_sampler_bank = bank as u8;
                self.save_prefs();
            }
        }
        // OUTPUT: the sampler's channels in Mixer Mode External.
        {
            let external = self.external_mixer();
            let x0 = r.left() + 150.0 * u;
            let faint = Color32::from_gray(0x50);
            ui.painter().text(Pos2::new(x0, by), egui::Align2::LEFT_CENTER, "OUTPUT", egui::FontId::proportional(7.0 * u), if external { dim } else { faint });
            for k in 0..6u8 {
                let b = Rect::from_min_size(Pos2::new(x0 + (34.0 + 15.0 * f32::from(k)) * u, by - 5.0 * u), Vec2::new(13.0 * u, 10.0 * u));
                let resp = ui.interact(b, ui.scope_id().with(("sampler-output", k)), if external { Sense::click() } else { Sense::hover() });
                let to = &mut self.prefs.settings.external_pairs[rekordcraft_engine::external::SAMPLER];
                let on = external && *to == Some(k);
                let fill = if on { theme::ACCENT } else if external && resp.hovered() { Color32::from_gray(0x4a) } else { Color32::from_gray(if external { 0x33 } else { 0x26 }) };
                ui.painter().rect_filled(b, 1.0, fill);
                ui.painter().text(b.center(), egui::Align2::CENTER_CENTER, k + 1, egui::FontId::proportional(7.0 * u), if external { Color32::WHITE } else { faint });
                if resp.on_hover_text(format!("Select audio output of the sampler deck. Channels {}–{}, in External Mixer mode.", 2 * k + 1, 2 * k + 2)).clicked() {
                    *to = Some(k);
                    self.prefs.settings.apply(&self.ctx);
                    self.save_prefs();
                }
            }
        }
        let mid = r.left() + 5.0 * u + 4.0 * slot_w;
        // Q: the sampler's quantize.
        {
            let on = self.prefs.perf_sampler_q;
            let b = Rect::from_center_size(Pos2::new(mid - 162.0 * u, by), Vec2::new(12.0 * u, 9.0 * u));
            let resp = ui.interact(b, ui.scope_id().with("sampler-q"), Sense::click());
            let col = if on { theme::ACCENT } else if resp.hovered() { Color32::WHITE } else { dim };
            ui.painter().text(b.center(), egui::Align2::CENTER_CENTER, "Q", egui::FontId::proportional(7.5 * u), col);
            if resp.on_hover_text("Quantize On/Off button for the sampler deck.").clicked() {
                self.prefs.perf_sampler_q ^= true;
                self.save_prefs();
            }
        }
        // BPM SYNC (the master deck's tempo), and the tempo a step up or down by hand.
        {
            let (sync, link) = (self.prefs.perf_sampler_sync, self.link_on());
            let b = Rect::from_center_size(Pos2::new(mid - 120.0 * u, by), Vec2::new(40.0 * u, 9.0 * u));
            let resp = ui.interact(b, ui.scope_id().with("sampler-bpm-sync"), Sense::click());
            let col = if sync { theme::ACCENT } else if resp.hovered() { Color32::WHITE } else { dim };
            ui.painter().text(b.center(), egui::Align2::CENTER_CENTER, if link { "LINK" } else { "BPM SYNC" }, theme::bold(7.0 * u), col);
            if resp.on_hover_text(if link { "Link: the BPM and beat position of the sampler sequence are automatically synchronised with those of Ableton Link." } else { "Sampler BPM follows the master deck" }).clicked() {
                self.prefs.perf_sampler_sync ^= true;
                self.save_prefs();
            }
            for (dx, label, step) in [(-12.0, "+", 1.0), (6.0, "−", -1.0)] {
                let b = Rect::from_center_size(Pos2::new(cx + dx * u, by), Vec2::new(14.0 * u, 9.0 * u));
                let resp = ui.interact(b, ui.scope_id().with(("sampler-bpm", label)), Sense::click());
                let col = if resp.hovered() { Color32::WHITE } else { dim };
                ui.painter().text(b.center(), egui::Align2::CENTER_CENTER, label, theme::bold(8.0 * u), col);
                if resp.on_hover_text(if step > 0.0 { "Sampler BPM up" } else { "Sampler BPM down" }).clicked() {
                    // By hand the tempo is the sampler's own again.
                    self.prefs.perf_sampler_sync = false;
                    let b = (self.prefs.perf_sampler_bpm.round() + step).clamp(40.0, 300.0);
                    self.prefs.perf_sampler_bpm = b;
                    self.save_prefs();
                }
            }
        }
        // A text button of the bottom row: lit in its colour, white under the pointer.
        let text_btn = |ui: &mut egui::Ui, x: f32, w: f32, label: &str, lit: Option<Color32>, tip: &str| {
            let b = Rect::from_center_size(Pos2::new(x, by), Vec2::new(w * u, 9.0 * u));
            let resp = ui.interact(b, ui.scope_id().with(("sampler-btn", label.to_string())), Sense::click());
            let col = lit.unwrap_or(if resp.hovered() { Color32::WHITE } else { dim });
            ui.painter().text(b.center(), egui::Align2::CENTER_CENTER, label, theme::bold(7.0 * u), col);
            resp.on_hover_text(tip).clicked()
        };
        if !self.link_on() && text_btn(ui, mid - 60.0 * u, 30.0, "MASTER", self.prefs.perf_sampler_master.then_some(Color32::from_rgb(0xe0, 0x8a, 0x1e)), "Sets sampler deck as Sync Master to sync the sampler deck with a track in the deck.") {
            self.sampler_master();
        }
        // The sequencer: REC, play, SAVE, the pattern, its length, MUTE and ERASE.
        let q = &e().seq;
        let (playing, recording) = (q.play.get_bool(), q.rec.get_bool());
        let x0 = cx + 50.0 * u;
        let red = Color32::from_rgb(0xe0, 0x30, 0x30);
        // SEQUENCE LOAD: the sequencer dragged onto a deck. Its buttons lie over this.
        let whole = Rect::from_min_max(Pos2::new(x0 - 12.0 * u, by - 7.0 * u), Pos2::new(x0 + 428.0 * u, by + 7.0 * u));
        let drag = ui.interact(whole, ui.scope_id().with("sequencer-drag"), Sense::drag());
        drag.dnd_set_drag_payload(DragSequence);
        if egui::DragAndDrop::has_payload_of_type::<DragSequence>(ui.ctx()) {
            super::capture::drag_label(ui.ctx(), &format!("PATTERN {}", self.prefs.perf_sampler_pattern + 1));
        }
        if text_btn(ui, x0, 14.0, "●", recording.then_some(red), "Rec Sampler Sequence") {
            self.record_sequence();
        }
        if text_btn(ui, x0 + 20.0 * u, 14.0, "▶", playing.then_some(theme::ACCENT), "Play Sampler sequence") {
            self.play_sequence();
        }
        if text_btn(ui, x0 + 60.0 * u, 26.0, "SAVE", None, "Save Sampler sequence") {
            self.save_sequence();
        }
        // The pattern's name: white when saved, grey when not, with a red dot when just recorded.
        {
            let n = self.prefs.perf_sampler_pattern;
            let saved = self.saved_seq().is_some() && !self.perf.sampler.changed;
            let col = if saved { Color32::WHITE } else { Color32::from_gray(0x70) };
            let x = x0 + 115.0 * u;
            let area = Rect::from_center_size(Pos2::new(x, by), Vec2::new(74.0 * u, 11.0 * u));
            ui.painter().rect_filled(area, 1.0, Color32::BLACK);
            let mut go = None;
            for (dx, label, to) in [(-32.0, "<", n + PATTERNS as u8 - 1), (32.0, ">", n + 1)] {
                if text_btn(ui, x + dx * u, 9.0, label, None, "Select sequence to Rec/Play") {
                    go = Some(to % PATTERNS as u8);
                }
            }
            if text_btn(ui, x, 44.0, &format!("PATTERN {}", n + 1), Some(col), "Select sequence to Rec/Play (gray: not saved; red circle: temporarily recorded)") {
                go = Some((n + 1) % PATTERNS as u8);
            }
            // The saved sequence's ×, under the pointer.
            let over = self.saved_seq().is_some() && !egui::DragAndDrop::has_any_payload(ui.ctx()) && ui.rect_contains_pointer(area);
            let delete = over && text_btn(ui, x + 23.0 * u, 8.0, "×", None, "Delete the saved sequence");
            if delete {
                self.delete_sequence();
            } else if let Some(to) = go {
                if playing || recording {
                    self.status = "Invalid operation. Not available during sequencer playback/recording.".into();
                } else {
                    self.load_pattern(to);
                }
            }
            if self.perf.sampler.changed && !self.perf.sampler.pattern.is_empty() {
                ui.painter().circle_filled(Pos2::new(x - 24.0 * u, by), 2.0 * u, red);
            }
        }
        // The length, and the position marker moving along it while the sequence plays.
        {
            let bars = self.prefs.perf_sampler_bars;
            let label = if bars == 1 { "1Bar".to_string() } else { format!("{bars}Bars") };
            let x = x0 + 170.0 * u;
            if text_btn(ui, x, 30.0, &label, None, "Change sequence length") {
                let k = BARS.iter().position(|b| *b == bars).map_or(0, |k| (k + 1) % BARS.len());
                self.prefs.perf_sampler_bars = BARS[k];
                self.save_prefs();
            }
            let track = Rect::from_min_size(Pos2::new(x + 20.0 * u, by - 1.0 * u), Vec2::new(120.0 * u, 2.0 * u));
            ui.painter().rect_filled(track, 0.0, Color32::from_gray(0x30));
            for beat in 1..(4 * bars) {
                let tx = track.left() + track.width() * f32::from(beat) / f32::from(4 * bars);
                ui.painter().line_segment([Pos2::new(tx, track.top() - 1.5 * u), Pos2::new(tx, track.bottom() + 1.5 * u)], Stroke::new(1.0, Color32::from_gray(if beat % 4 == 0 { 0x80 } else { 0x48 })));
            }
            if playing {
                let f = (q.beat.get() / f64::from(4 * bars)).clamp(0.0, 1.0) as f32;
                let mx = track.left() + track.width() * f;
                ui.painter().rect_filled(Rect::from_center_size(Pos2::new(mx, track.center().y), Vec2::new(2.0 * u, 6.0 * u)), 0.0, if recording { red } else { Color32::WHITE });
            }
        }
        for (dx, label, mode, tip) in [(370.0, "MUTE", SlotMode::Mute, "Sequence Mute mode: a click on a slot mutes or unmutes its part"), (400.0, "ERASE", SlotMode::Erase, "Sequence Erase mode: Erase Sampler sequence per Sampler Slot.")] {
            let on = self.perf.sampler.mode == mode;
            if text_btn(ui, x0 + (dx - 30.0) * u, 28.0, label, on.then_some(theme::ACCENT), tip) {
                self.perf.sampler.mode = if on { SlotMode::Play } else { mode };
            }
        }
        // The metronome and its volume, the one of GRID EDIT.
        {
            let icon = |ui: &mut egui::Ui, dx: f32, name: &str, icon: crate::deck::GridIcon, lit: bool| {
                let b = Rect::from_center_size(Pos2::new(x0 + dx * u, by), Vec2::new(14.0 * u, 11.0 * u));
                let resp = ui.interact(b, ui.scope_id().with(name), Sense::click());
                crate::deck::draw_grid_icon(ui.painter(), b, icon, if lit || resp.hovered() { Color32::WHITE } else { dim });
                resp
            };
            let on = q.metronome.get_bool();
            if icon(ui, 398.0, "sampler-metronome", crate::deck::GridIcon::Metronome, on).on_hover_text("Metronome On/Off: clicks on the sequence's beats, or on the playing deck's").clicked() {
                e().set(&q.metronome, if on { 0.0 } else { 1.0 });
            }
            let level = self.prefs.settings.click_level.min(2);
            let tip = format!("Metronome volume: {}", ["Small", "Middle", "Large"][usize::from(level)]);
            if icon(ui, 416.0, "sampler-metronome-volume", crate::deck::GridIcon::MetronomeVolume(level), false).on_hover_text(tip).clicked() {
                self.prefs.settings.click_level = (level + 1) % 3;
                crate::audio::CLICK_LEVEL.store(self.prefs.settings.click_level, std::sync::atomic::Ordering::Relaxed);
                self.save_prefs();
            }
        }
        if self.perf.sampler.players.iter().any(|p| p.is_playing()) {
            ui.ctx().request_repaint();
        }
    }

    /// One slot, as rekordbox's: the sample's waveform on top, the play-mode button and the
    /// title under it, the volume bar on the right edge; under the pointer, MUTE, eject and
    /// EDIT. A track dropped on it loads. A click plays it from the start (again: from the start
    /// again), One Shot to its end, Loop on and on; Shift-click stops it; Gate plays while held.
    /// The mute icon silences the slot.
    fn sampler_slot(&mut self, ui: &mut egui::Ui, b: Rect, k: usize, u: f32) {
        let id = self.slot_track(k);
        let title = id.and_then(|id| self.lib.track(id)).map(|t| t.title.clone()).unwrap_or_default();
        let thumb = id.and_then(|id| self.thumbs.get(id));
        if let (Some(id), None) = (id, &thumb) {
            self.thumbs.request([id]);
        }
        let (looping, gate) = (self.slot_loop(k), self.slot_gate(k));
        let editing = self.perf.sampler.edit == Some(k);
        let pl = &self.perf.sampler.players[k];
        // The player may still hold another bank's sample, playing on in the background.
        let own = pl.track_id == id;
        let background = !own && pl.is_playing();
        let (ready, playing, loading) = (own && pl.is_ready(), own && pl.is_playing(), (own && pl.is_loading()) || self.perf.sampler.start_when_loaded >> k & 1 == 1);
        let frac = if ready && pl.duration_s() > 0.0 { (pl.position_s() / pl.duration_s()).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let resp = ui.interact(b, ui.scope_id().with(("sampler-slot", k)), Sense::click_and_drag());
        let hover = resp.hover_pos();
        let show_tools = id.is_some() && (resp.hovered() || editing);
        // The parts of the bottom row.
        let row_y = b.bottom() - 7.0 * u;
        let play_b = Rect::from_center_size(Pos2::new(b.left() + 9.0 * u, row_y), Vec2::new(14.0 * u, 8.0 * u));
        let mute_b = Rect::from_center_size(Pos2::new(play_b.right() + 7.0 * u, row_y), Vec2::new(8.0 * u, 8.0 * u));
        let eject_b = Rect::from_center_size(Pos2::new(mute_b.right() + 7.0 * u, row_y), Vec2::new(8.0 * u, 8.0 * u));
        let edit_b = Rect::from_center_size(Pos2::new(b.right() - 16.0 * u, row_y), Vec2::new(18.0 * u, 8.0 * u));
        let on = |r: Rect| show_tools && hover.is_some_and(|pt| r.contains(pt));
        let (over_mute, over_eject, over_edit) = (on(mute_b), on(eject_b), on(edit_b));
        let p = ui.painter();
        p.rect_filled(b, 1.5, Color32::BLACK);
        p.rect_stroke(b, 1.5, Stroke::new(1.0, Color32::from_gray(if playing { 0x60 } else { 0x26 })), egui::StrokeKind::Inside);
        // The level meter on the right edge: green while the slot plays, grey while another
        // bank's sample plays on it in the background.
        let bar = Rect::from_min_size(Pos2::new(b.right() - 4.0 * u, b.top() + 2.0 * u), Vec2::new(2.0 * u, b.height() - 4.0 * u));
        p.rect_filled(bar, 0.5, Color32::from_gray(0x55));
        if playing || background {
            let v = (pl.controls().vu_meter.get() as f32).clamp(0.0, 1.0);
            let lit = Rect::from_min_max(Pos2::new(bar.left(), bar.bottom() - bar.height() * v), bar.max);
            p.rect_filled(lit, 0.5, if background { Color32::from_gray(0xb0) } else { Color32::from_rgb(0x3c, 0xd0, 0x50) });
        }
        if id.is_some() {
            // The waveform, dimmed where it has played.
            let wr = Rect::from_min_max(Pos2::new(b.left() + 2.0 * u, b.top() + 2.0 * u), Pos2::new(b.right() - 8.0 * u, b.top() + 13.0 * u));
            if let Some(t) = &thumb {
                crate::waveform::list_thumb(p, wr, t, self.prefs.wave_color());
            }
            if ready && frac > 0.0 {
                let done = Rect::from_min_max(wr.min, Pos2::new(wr.left() + wr.width() * frac, wr.bottom()));
                p.rect_filled(done, 0.0, Color32::from_black_alpha(140));
                p.line_segment([Pos2::new(done.right(), wr.top()), Pos2::new(done.right(), wr.bottom())], Stroke::new(1.0, Color32::WHITE));
            }
        }
        // The play-mode button: purple with the mode's icon when loaded, grey when empty.
        let lit = playing || (id.is_some() && hover.is_some_and(|pt| play_b.contains(pt)));
        let own = if self.prefs.settings.sampler_color_sync { thumb.as_ref().and_then(|t| crate::waveform::thumb_color(t)) } else { None }.unwrap_or_else(|| self.slot_color(k));
        let fill = if id.is_none() { Color32::from_gray(0x3a) } else if lit { own.gamma_multiply(1.35) } else { own };
        p.rect_filled(play_b, 1.5, fill);
        if id.is_some() {
            mode_icon(p, play_b.center(), u * 0.8, looping, gate, Color32::WHITE);
            if show_tools {
                let st = |over: bool| if over { Color32::WHITE } else { Color32::from_gray(0xc0) };
                let muted = pl.controls().mute.get_bool();
                p.rect_filled(mute_b, 1.0, if muted { Color32::from_rgb(0xc0, 0x30, 0x30) } else { Color32::from_gray(0x2e) });
                speaker_off(p, mute_b.center(), u, st(over_mute));
                p.rect_filled(eject_b, 1.0, Color32::from_gray(0x2e));
                let c = eject_b.center();
                let col = st(over_eject);
                p.add(egui::Shape::convex_polygon(vec![c + Vec2::new(-2.5, 0.5) * u, c + Vec2::new(0.0, -2.5) * u, c + Vec2::new(2.5, 0.5) * u], col, Stroke::NONE));
                p.rect_filled(Rect::from_min_max(c + Vec2::new(-2.5, 1.5) * u, c + Vec2::new(2.5, 2.5) * u), 0.0, col);
                p.rect_filled(edit_b, 1.5, if editing { theme::ACCENT } else if over_edit { Color32::from_gray(0x48) } else { Color32::from_gray(0x2e) });
                p.text(edit_b.center(), egui::Align2::CENTER_CENTER, "EDIT", theme::bold(5.5 * u), Color32::WHITE);
            } else {
                let col = if playing { Color32::WHITE } else { Color32::from_gray(0xd8) };
                let clip = p.with_clip_rect(Rect::from_min_max(b.min, Pos2::new(b.right() - 8.0 * u, b.bottom())));
                clip.text(Pos2::new(play_b.right() + 4.0 * u, row_y), egui::Align2::LEFT_CENTER, if loading { "…" } else { title.as_str() }, egui::FontId::proportional(7.0 * u), col);
            }
        }
        // A track dragged from the browser loads into the slot.
        if egui::DragAndDrop::has_payload_of_type::<crate::DragTracks>(ui.ctx()) && ui.input(|i| i.pointer.hover_pos().is_some_and(|pt| b.contains(pt))) {
            ui.painter().rect_stroke(b, 1.5, Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Inside);
            if ui.input(|i| i.pointer.any_released()) {
                if let Some(t) = egui::DragAndDrop::take_payload::<crate::DragTracks>(ui.ctx()).and_then(|pl| pl.0.first().copied()) {
                    if self.slot_free(k) {
                        self.set_slot_track(k, Some(t));
                    } else {
                        self.say_slot_locked();
                    }
                }
            }
        }
        let muted = (e().seq.mute.get() as u64) >> k & 1 == 1;
        let in_seq = self.perf.sampler.pattern.iter().any(|h| usize::from(h.0) == k);
        if in_seq {
            // The slot has a part in the sequence: a small mark, red when that part is muted.
            ui.painter().circle_filled(Pos2::new(b.right() - 7.0 * u, b.top() + 5.0 * u), 1.6 * u, if muted { Color32::from_rgb(0xe0, 0x30, 0x30) } else { Color32::from_gray(0xb0) });
        }
        let mode = self.perf.sampler.mode;
        let tip = if mode == SlotMode::Mute {
            "Mute or unmute this slot's part of the sequence"
        } else if mode == SlotMode::Erase {
            "Erase this slot's part of the sequence"
        } else if over_mute {
            "Mute: silence this Sampler Slot"
        } else if over_eject {
            "Eject sample audio from the Sampler Slot."
        } else if over_edit {
            "Edit the slot: play mode, Master Tempo, SYNC and BPM"
        } else if id.is_none() {
            "Drag a track here to load it into the Sampler Slot. While a loop plays on a deck, a click captures it"
        } else if gate {
            "Gate mode: Playback the sampler audio while pressing/clicking Play button (Pad)."
        } else if looping {
            "Play mode (Loop): click to play the sample over and over, again to restart it; Shift-click stops it"
        } else {
            "Play mode (Oneshot): click to play the sample to its end, again to restart it; Shift-click stops it"
        };
        let resp = resp.on_hover_text(tip);
        // rekordbox's colour menu on the play button's right-click: Reset, then a 4 × 4 palette.
        let right_on_play = resp.secondary_clicked() && id.is_some() && hover.is_some_and(|pt| play_b.contains(pt));
        let mut pick = None;
        egui::Popup::from_response(&resp)
            .id(ui.scope_id().with(("slot-color", k)))
            .open_memory(right_on_play.then_some(egui::SetOpenCommand::Bool(true)))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .at_pointer_fixed()
            .show(|ui| {
                theme::rb_menu_style(ui);
                if ui.button("Reset").clicked() {
                    pick = Some(0u8);
                }
                let sz = 18.0;
                for row in 0..4 {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for col in 0..4 {
                            let n = row * 4 + col;
                            let (r, cell) = ui.allocate_exact_size(Vec2::splat(sz), Sense::click());
                            ui.painter().rect_filled(r, 1.5, SLOT_COLORS[n]);
                            if cell.hovered() {
                                ui.painter().rect_stroke(r, 1.5, Stroke::new(1.5, Color32::WHITE), egui::StrokeKind::Inside);
                            }
                            if cell.clicked() {
                                pick = Some(n as u8 + 1);
                            }
                        }
                    });
                }
            });
        if let Some(c) = pick {
            let i = usize::from(self.prefs.perf_sampler_bank) * SLOTS + k;
            let v = &mut self.prefs.perf_sampler_color;
            if v.len() <= i {
                v.resize(i + 1, 0);
            }
            v[i] = c;
            self.save_prefs();
            egui::Popup::close_id(ui.ctx(), ui.scope_id().with(("slot-color", k)));
        }
        let tool = over_mute || over_eject || over_edit;
        // Gate: it plays while the button is held.
        if gate && mode == SlotMode::Play && id.is_some() && ready && !tool {
            let down = resp.is_pointer_button_down_on();
            let key = ui.scope_id().with(("gate-down", k));
            let was = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
            if down != was {
                ui.data_mut(|d| d.insert_temp(key, down));
                let c = self.perf.sampler.players[k].controls();
                if down {
                    press(&c.start_play, true);
                    press(&c.start_play, false);
                } else {
                    press(&c.stop, true);
                    press(&c.stop, false);
                }
            }
            return;
        }
        if !resp.clicked() {
            return;
        }
        if mode == SlotMode::Mute {
            let m = e().seq.mute.get() as u64 ^ (1 << k);
            e().set(&e().seq.mute, m as f64);
        } else if over_mute {
            let c = self.perf.sampler.players[k].controls();
            e().set(&c.mute, if c.mute.get_bool() { 0.0 } else { 1.0 });
        } else if mode == SlotMode::Erase {
            e().send_seq(rekordcraft_engine::seq::SeqCmd::Erase(k as u8));
            let before = self.perf.sampler.pattern.len();
            self.perf.sampler.pattern.retain(|h| usize::from(h.0) != k);
            if self.perf.sampler.pattern.len() != before {
                self.perf.sampler.changed = true;
            }
        } else if over_edit {
            self.perf.sampler.edit = if editing { None } else { Some(k) };
        } else if over_eject {
            self.perf.sampler.players[k].set_playing(false);
            self.set_slot_track(k, None);
        } else if id.is_some() {
            // Shift as held now or as the button came up, whichever the frame saw.
            let shift = ui.input(|i| i.modifiers.shift || i.events.iter().any(|ev| matches!(ev, egui::Event::PointerButton { pressed: false, modifiers, .. } if modifiers.shift)));
            self.slot_press(k, shift);
        } else {
            self.capture_loop(k);
        }
    }

    /// Start slot `k` of the bank shown, or stop it.
    pub(super) fn slot_press(&mut self, k: usize, stop: bool) {
        let id = self.slot_track(k);
        let pl = &self.perf.sampler.players[k];
        let own = pl.track_id == id;
        let c = pl.controls();
        if !own && pl.is_playing() {
            // Playing the slot in the shown bank stops the background sample; the shown
            // bank's track then loads and starts.
            press(&c.stop, true);
            press(&c.stop, false);
            self.perf.sampler.players[k].set_playing(false);
            if !stop && id.is_some() {
                self.perf.sampler.start_when_loaded |= 1 << k;
            }
        } else if stop {
            press(&c.stop, true);
            press(&c.stop, false);
        } else if id.is_some() && own && pl.is_ready() {
            press(&c.start_play, true);
            press(&c.start_play, false);
        }
    }

    /// Play or stop the sequence; stopping ends its recording too.
    pub(super) fn play_sequence(&mut self) {
        let q = &e().seq;
        let playing = q.play.get_bool();
        e().set(&q.play, if playing { 0.0 } else { 1.0 });
        if playing {
            e().set(&q.rec, 0.0);
        }
    }

    /// REC: record into the sequence, playing it, or stop recording.
    pub(super) fn record_sequence(&mut self) {
        let q = &e().seq;
        let recording = q.rec.get_bool();
        e().set(&q.rec, if recording { 0.0 } else { 1.0 });
        if !recording && !q.play.get_bool() {
            e().set(&q.play, 1.0);
        }
    }

    pub(super) fn save_sequence(&mut self) {
        let n = usize::from(self.prefs.perf_sampler_pattern);
        if self.prefs.perf_sampler_seqs.len() <= n {
            self.prefs.perf_sampler_seqs.resize(n + 1, crate::SavedSeq::default());
        }
        self.prefs.perf_sampler_seqs[n] = crate::SavedSeq { bars: self.prefs.perf_sampler_bars, hits: self.perf.sampler.pattern.clone() };
        self.perf.sampler.changed = false;
        self.save_prefs();
    }

    /// Delete the saved sequence on screen, not while one plays or is recorded.
    pub(super) fn delete_sequence(&mut self) {
        let q = &e().seq;
        if self.saved_seq().is_none() {
            return;
        }
        if q.play.get_bool() || q.rec.get_bool() {
            self.status = "Invalid operation. Not available during sequencer playback/recording.".into();
            return;
        }
        let n = self.prefs.perf_sampler_pattern;
        self.prefs.perf_sampler_seqs[usize::from(n)] = crate::SavedSeq::default();
        self.load_pattern(n);
    }

    /// MASTER: the sampler leads the tempo, and no longer follows one.
    pub(super) fn sampler_master(&mut self) {
        self.prefs.perf_sampler_master ^= true;
        if self.prefs.perf_sampler_master {
            self.prefs.perf_sampler_sync = false;
        }
        self.save_prefs();
    }

    /// The next or the previous pattern, not while one plays or is recorded.
    pub(super) fn step_pattern(&mut self, next: bool) {
        let q = &e().seq;
        if q.play.get_bool() || q.rec.get_bool() {
            self.status = "Invalid operation. Not available during sequencer playback/recording.".into();
            return;
        }
        let n = self.prefs.perf_sampler_pattern + if next { 1 } else { PATTERNS as u8 - 1 };
        self.load_pattern(n % PATTERNS as u8);
    }

    /// The slot editor (rekordbox's EDIT): One Shot / Loop / Gate, MT, SYNC; GAIN and the
    /// slot's BPM; the start point's ←| |→ and the BPM's /2 x2.
    fn slot_editor(&mut self, ui: &mut egui::Ui, r: Rect, k: usize, u: f32) {
        // It takes the pointer from the slots under it.
        let _ = ui.interact(r, ui.scope_id().with("editor-bg"), Sense::click());
        let p = ui.painter();
        p.rect_filled(r, 2.0, Color32::from_gray(0x16));
        p.rect_stroke(r, 2.0, Stroke::new(1.0, Color32::from_gray(0x33)), egui::StrokeKind::Inside);
        let at = |fx0: f32, fx1: f32, fy: f32| Rect::from_center_size(Pos2::new(r.left() + r.width() * (fx0 + fx1) / 2.0, r.top() + r.height() * fy), Vec2::new(r.width() * (fx1 - fx0), r.height() * 0.145));
        let (looping, gate, mt, sync) = (self.slot_loop(k), self.slot_gate(k), self.slot_mt(k), self.slot_sync(k));
        let bit = self.bit(k);
        // A button: lit blue, or dark; dimmed when not available. Returns whether it was clicked.
        let button = |ui: &mut egui::Ui, b: Rect, name: &str, lit: bool, enabled: bool, tip: &str, draw: &dyn Fn(&egui::Painter, Pos2, Color32)| -> bool {
            let resp = ui.interact(b, ui.scope_id().with(name), Sense::click());
            let p = ui.painter();
            let fill = if lit && enabled { theme::ACCENT } else if lit { Color32::from_rgb(0x1c, 0x3a, 0x6a) } else if resp.hovered() && enabled { Color32::from_gray(0x40) } else { Color32::from_gray(0x2a) };
            p.rect_filled(b, 1.5, fill);
            let col = if enabled { Color32::WHITE } else { Color32::from_gray(0x60) };
            draw(p, b.center(), col);
            resp.on_hover_text(tip).clicked()
        };
        let text = |label: &'static str| move |p: &egui::Painter, c: Pos2, col: Color32| {
            p.text(c, egui::Align2::CENTER_CENTER, label, theme::bold(6.5 * u), col);
        };
        if button(ui, at(0.186, 0.271, 0.17), "oneshot", !looping, true, "Play mode (Oneshot): The play mode is set at Oneshot mode.", &|p, c, col| mode_icon(p, c, u * 0.8, false, false, col)) {
            self.prefs.perf_sampler_loop &= !bit;
            self.save_prefs();
        }
        if button(ui, at(0.281, 0.381, 0.17), "loop", looping, true, "Play mode (Loop): The play mode is set at Loop mode.", &|p, c, col| mode_icon(p, c, u * 0.8, true, false, col)) {
            self.prefs.perf_sampler_loop |= bit;
            self.save_prefs();
        }
        if button(ui, at(0.40, 0.48, 0.17), "gate", gate, true, "Gate mode: Playback the sampler audio while pressing/clicking Play button (Pad).", &|p, c, col| gate_icon(p, c, u * 0.8, col)) {
            self.prefs.perf_sampler_gate ^= bit;
            self.save_prefs();
        }
        if button(ui, at(0.512, 0.65, 0.17), "mt", mt, true, "Master Tempo: If Master Tempo is active, Loop samples are always played with the original pitch.", &text("MT")) {
            self.prefs.perf_sampler_mt_off ^= bit;
            self.save_prefs();
        }
        if button(ui, at(0.67, 0.81, 0.17), "sync", sync, looping, "Slot Sync: If slot SYNC is active, LOOP samples are synced with the BPM of the Sampler Deck.", &text("SYNC")) {
            if looping {
                self.prefs.perf_sampler_slot_sync ^= bit;
                self.save_prefs();
            } else {
                self.status = "Beat Sync error. Beat Sync is not available in Oneshot mode.".into();
            }
        }
        // The slot's GAIN and BPM.
        {
            let c = Pos2::new(r.left() + r.width() * 0.34, r.top() + r.height() * 0.47);
            knob_from(ui, c, r.height() * 0.1, slot_gain(k), "Slot Gain: Adjust volume of sample audio.", Some(0.0), None);
            ui.painter().text(Pos2::new(c.x, r.top() + r.height() * 0.66), egui::Align2::CENTER_CENTER, "GAIN", egui::FontId::proportional(6.0 * u), Color32::from_gray(0x9a));
        }
        let bpm = self.slot_bpm(k);
        ui.painter().text(Pos2::new(r.left() + r.width() * 0.67, r.top() + r.height() * 0.5), egui::Align2::CENTER_CENTER, if bpm > 0.0 { format!("{bpm:.2}") } else { "--.--".into() }, egui::FontId::proportional(11.0 * u), Color32::from_gray(0xc8));
        // The start point (One Shot only), a millisecond a click and on while held, and the BPM
        // halved or doubled.
        for (x0, x1, forward, name) in [(0.18, 0.32, false, "start-back"), (0.34, 0.48, true, "start-fwd")] {
            let tip = format!("Adjustment of playback start point: Adjusts playback start position of sample audio (Only available for Oneshot mode).\nNow: {} ms", self.slot_start(k));
            button(ui, at(x0, x1, 0.85), name, false, !looping, &tip, &|p, c, col| start_icon(p, c, u * 0.8, forward, col));
            let id = ui.scope_id().with(name);
            let held = ui.ctx().read_response(id).is_some_and(|r| r.is_pointer_button_down_on());
            let next = id.with("next");
            if !held {
                ui.data_mut(|d| d.remove::<f64>(next));
                continue;
            }
            let now = ui.input(|i| i.time);
            // As rekordbox's: on after a second, a step every 10 ms.
            let (ms, due) = match ui.data(|d| d.get_temp::<f64>(next)) {
                None => (1, now + 1.0),
                Some(t) if now >= t => {
                    let n = ((now - t) / 0.01).floor() + 1.0;
                    (n as u32, t + n * 0.01)
                }
                Some(t) => (0, t),
            };
            if ms > 0 {
                self.move_slot_start(k, forward, ms);
                ui.data_mut(|d| d.insert_temp(next, due));
            }
            ui.ctx().request_repaint();
        }
        if button(ui, at(0.51, 0.65, 0.85), "half", false, true, "Halve BPM.", &text("/2")) {
            self.set_bpm_shift(k, self.bpm_shift(k) - 1);
        }
        if button(ui, at(0.67, 0.81, 0.85), "double", false, true, "Double BPM.", &text("x2")) {
            self.set_bpm_shift(k, self.bpm_shift(k) + 1);
        }
    }
}

/// The slot's default colour (rekordbox's Reset).
const PURPLE: Color32 = Color32::from_rgb(0x96, 0x2e, 0xd2);

/// rekordbox's slot colour palette, its 4 × 4 menu row by row (sampled from the screen).
const SLOT_COLORS: [Color32; 16] = [
    Color32::from_rgb(0xb8, 0x3c, 0xac),
    Color32::from_rgb(0x96, 0x2e, 0xd2),
    Color32::from_rgb(0x8e, 0x61, 0xd2),
    Color32::from_rgb(0x56, 0x62, 0xd2),
    Color32::from_rgb(0x2c, 0x4e, 0xd2),
    Color32::from_rgb(0x46, 0x96, 0xd2),
    Color32::from_rgb(0x0b, 0xb9, 0xd2),
    Color32::from_rgb(0x1e, 0x88, 0x7b),
    Color32::from_rgb(0x13, 0x94, 0x64),
    Color32::from_rgb(0x27, 0xbb, 0x17),
    Color32::from_rgb(0x8a, 0xba, 0x17),
    Color32::from_rgb(0x97, 0x9e, 0x07),
    Color32::from_rgb(0xa2, 0x92, 0x09),
    Color32::from_rgb(0xba, 0x56, 0x1b),
    Color32::from_rgb(0xbe, 0x26, 0x25),
    Color32::from_rgb(0xd2, 0x14, 0x68),
];

/// The play mode's icon: an arrow (One Shot) or a loop (Loop), dashed in Gate mode.
fn mode_icon(p: &egui::Painter, c: Pos2, s: f32, looping: bool, gate: bool, col: Color32) {
    let st = Stroke::new(1.3 * s, col);
    let line = |a: Vec2, b: Vec2| {
        if gate {
            // Dashed: two pieces with a gap.
            let m = a + (b - a) * 0.45;
            let n = a + (b - a) * 0.6;
            p.line_segment([c + a * s, c + m * s], st);
            p.line_segment([c + n * s, c + b * s], st);
        } else {
            p.line_segment([c + a * s, c + b * s], st);
        }
    };
    if looping {
        // ⟲: along the top, down the right, back along the bottom to an arrowhead.
        line(Vec2::new(-3.5, -2.5), Vec2::new(3.0, -2.5));
        p.line_segment([c + Vec2::new(3.0, -2.5) * s, c + Vec2::new(4.0, -1.5) * s], st);
        p.line_segment([c + Vec2::new(4.0, -1.5) * s, c + Vec2::new(4.0, 1.5) * s], st);
        p.line_segment([c + Vec2::new(4.0, 1.5) * s, c + Vec2::new(3.0, 2.5) * s], st);
        line(Vec2::new(3.0, 2.5), Vec2::new(-3.5, 2.5));
        p.line_segment([c + Vec2::new(-3.5, -2.5) * s, c + Vec2::new(-1.5, -4.5) * s], st);
        p.line_segment([c + Vec2::new(-3.5, -2.5) * s, c + Vec2::new(-1.5, -0.5) * s], st);
    } else {
        line(Vec2::new(-5.0, 0.0), Vec2::new(4.5, 0.0));
        p.add(egui::Shape::convex_polygon(vec![c + Vec2::new(5.5, 0.0) * s, c + Vec2::new(2.0, -2.5) * s, c + Vec2::new(2.0, 2.5) * s], col, Stroke::NONE));
    }
}

/// Gate mode's icon: a bar, a dotted line and an arrowhead (`|··→`).
fn gate_icon(p: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    let st = Stroke::new(1.3 * s, col);
    p.line_segment([c + Vec2::new(-5.0, -2.5) * s, c + Vec2::new(-5.0, 2.5) * s], st);
    for x in [-3.0f32, -1.0, 1.0] {
        p.line_segment([c + Vec2::new(x, 0.0) * s, c + Vec2::new(x + 1.0, 0.0) * s], st);
    }
    p.add(egui::Shape::convex_polygon(vec![c + Vec2::new(5.0, 0.0) * s, c + Vec2::new(2.0, -2.5) * s, c + Vec2::new(2.0, 2.5) * s], col, Stroke::NONE));
}

/// The start point's ←| and |→.
fn start_icon(p: &egui::Painter, c: Pos2, s: f32, right: bool, col: Color32) {
    let d = if right { 1.0 } else { -1.0 };
    let st = Stroke::new(1.2 * s, col);
    p.line_segment([c + Vec2::new(-3.5 * d, -2.5) * s, c + Vec2::new(-3.5 * d, 2.5) * s], st);
    p.line_segment([c + Vec2::new(-3.5 * d, 0.0) * s, c + Vec2::new(3.0 * d, 0.0) * s], st);
    p.add(egui::Shape::convex_polygon(vec![c + Vec2::new(4.5 * d, 0.0) * s, c + Vec2::new(1.5 * d, -2.0) * s, c + Vec2::new(1.5 * d, 2.0) * s], col, Stroke::NONE));
}

/// A crossed-out speaker (MUTE).
fn speaker_off(p: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    p.add(egui::Shape::convex_polygon(
        vec![c + Vec2::new(-3.0, -1.0) * s, c + Vec2::new(-1.5, -1.0) * s, c + Vec2::new(0.5, -3.0) * s, c + Vec2::new(0.5, 3.0) * s, c + Vec2::new(-1.5, 1.0) * s, c + Vec2::new(-3.0, 1.0) * s],
        col,
        Stroke::NONE,
    ));
    let st = Stroke::new(0.9 * s, col);
    p.line_segment([c + Vec2::new(1.5, -1.5) * s, c + Vec2::new(3.5, 1.5) * s], st);
    p.line_segment([c + Vec2::new(1.5, 1.5) * s, c + Vec2::new(3.5, -1.5) * s], st);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// rekordbox's Track Type (track list > right click): a Oneshot or Loop sample loaded into a
    /// slot sets the slot's play mode; a normal track leaves the slot's mode as it was.
    #[test]
    fn a_sample_track_sets_the_slot_play_mode_as_rekordbox() {
        use rekordcraft_core::library::TrackType;
        assert!(loop_after_load(TrackType::Loop, false));
        assert!(!loop_after_load(TrackType::OneShot, true));
        assert!(loop_after_load(TrackType::Normal, true));
        assert!(!loop_after_load(TrackType::Normal, false));
    }

    #[test]
    fn a_new_track_and_a_loop_start_at_the_beginning() {
        let mut app = crate::App::test_app();
        app.prefs.perf_sampler_bank = 1;
        app.set_slot_track(2, Some(7));
        app.prefs.perf_sampler_start = vec![0; SLOTS * BANKS];
        app.prefs.perf_sampler_start[SLOTS + 2] = 40;
        assert_eq!(app.slot_start(2), 40);
        // One Shot only: a Loop slot plays all of its sample.
        app.prefs.perf_sampler_loop |= app.bit(2);
        assert_eq!(app.slot_start(2), 0);
        app.prefs.perf_sampler_loop = 0;
        // Per bank, and kept when the same track goes in again.
        app.prefs.perf_sampler_bank = 0;
        assert_eq!(app.slot_start(2), 0);
        app.prefs.perf_sampler_bank = 1;
        app.set_slot_track(2, Some(7));
        assert_eq!(app.slot_start(2), 40);
        app.set_slot_track(2, Some(8));
        assert_eq!(app.slot_start(2), 0);
        // Nothing loaded: the buttons do nothing.
        app.move_slot_start(2, true, 1);
        assert_eq!(app.slot_start(2), 0);
    }

    #[test]
    fn a_slot_plays_at_the_panel_gain_times_its_own_per_bank() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
        let mut app = crate::App::test_app();
        let pregain = |n: u8| e().deck(Channel::Sampler(n)).pregain.get();
        app.prefs.perf_sampler_bank = 0;
        app.sync_slot_gains(false);
        e().set(panel_gain(), 2.0);
        e().set(slot_gain(2), 0.5);
        app.sync_slot_gains(false);
        assert!((pregain(3) - 1.0).abs() < 1e-9, "2 × 0.5");
        assert!((pregain(1) - 2.0).abs() < 1e-9, "the panel alone");
        // Another bank has its own gains, and coming back brings the first one's.
        app.prefs.perf_sampler_bank = 1;
        app.sync_slot_gains(false);
        assert!((slot_gain(2).get() - 1.0).abs() < 1e-9);
        assert!((pregain(3) - 2.0).abs() < 1e-9);
        app.prefs.perf_sampler_bank = 0;
        app.sync_slot_gains(false);
        assert!((slot_gain(2).get() - 0.5).abs() < 1e-9);
        // The product stays in the knob's range (+12 dB at most).
        e().set(panel_gain(), 4.0);
        e().set(slot_gain(2), 4.0);
        app.sync_slot_gains(false);
        assert!(pregain(3) < 4.0);
        for k in 0..SLOTS {
            e().set(slot_gain(k), 1.0);
        }
        e().set(panel_gain(), 1.0);
        app.sync_slot_gains(false);
    }
}
