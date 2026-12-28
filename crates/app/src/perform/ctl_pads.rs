//! A controller's pads that do what the pads on screen do (the MIDI setting's PAD1–8), and what
//! the lights of assigned pads and buttons show.

use super::*;
use rekordcraft_control::surface::{drum_controls, Drum, PadKind, MODE_PADS};
use rekordcraft_engine::control::Control;
use std::sync::Arc;

/// What a held pad does when it is let go.
pub(super) enum Release {
    Control(Arc<Control>),
    /// PAD FX: the bank and the pad.
    Fx(u8, usize),
    Slice,
    Scratch,
    /// Only lit while held.
    Nothing,
}

/// The controls the lights read, for one deck.
struct Lights {
    mode: Arc<Control>,
    pads: [Arc<Control>; 8],
    parts: [Arc<Control>; 4],
    fx: [Arc<Control>; 4],
    /// The pads of `MODE_PADS`.
    modes: Vec<(PadMode, Vec<Arc<Control>>)>,
    /// GROOVE CIRCUIT's.
    drums: Vec<(Drum, Arc<Control>)>,
    /// MIX POINT LINK and its SILENT.
    mpl: [Arc<Control>; 2],
}

impl Lights {
    fn find(n: usize) -> Option<Lights> {
        let g = format!("[Channel{n}]");
        let get = |item: String| e().controls.find(&g, &item);
        let mode = get("rekordcraft_pad_mode_shown".into())?;
        let all = |f: &dyn Fn(usize) -> String, len: usize| (0..len).map(|k| get(f(k + 1))).collect::<Option<Vec<_>>>();
        Some(Lights {
            mode,
            pads: all(&|k| format!("rekordcraft_pad_{k}_lit"), 8)?.try_into().ok()?,
            parts: all(&|k| format!("rekordcraft_active_part_{k}_lit"), 4)?.try_into().ok()?,
            modes: MODE_PADS.iter().map(|&m| Some((mode_numbered(m)?.0, all(&|k| format!("rekordcraft_mode_{m}_pad_{k}_lit"), 8)?))).collect::<Option<_>>()?,
            fx: all(&|k| format!("rekordcraft_fx_part_{k}_lit"), 4)?.try_into().ok()?,
            drums: drum_controls().into_iter().map(|(item, d)| Some((d, get(format!("{item}_lit"))?))).collect::<Option<_>>()?,
            mpl: [get("rekordcraft_mpl_linked".into())?, get("rekordcraft_mpl_silent_on".into())?],
        })
    }
}

impl App {
    /// Pad `k` (0–7) of deck `i` pressed or let go, as it works in pad mode `mode`.
    pub(super) fn mode_pad(&mut self, i: usize, mode: PadMode, k: usize, shift: bool, down: bool) {
        // Let go first: the mode may have changed while it was held.
        if let Some(r) = self.perf.decks[i].ctl_held[k].take() {
            match r {
                Release::Control(c) => press(&c, false),
                Release::Fx(bank, k) => self.padfx_pad(i, bank, k, false),
                Release::Slice => self.controller_pad(i as u8 + 1, PadKind::Slicer, k as u8, false),
                Release::Scratch => self.scratch_release(i, k),
                Release::Nothing => {}
            }
        }
        if !down {
            return;
        }
        let d = &self.perf.decks[i];
        let loaded = d.player.is_ready();
        let c = d.player.controls();
        let at = d.pad_scroll.floor() as usize * 4 + k;
        let mut hold = Release::Nothing;
        match mode {
            PadMode::HotCue => {
                if let Some(h) = c.p.hotcues.get(at) {
                    let a = if shift { &h.clear } else { &h.activate };
                    press(a, true);
                    hold = Release::Control(a.clone());
                }
            }
            PadMode::BeatLoop => {
                if let Some(j) = PAD_LOOPS.get(at).and_then(|&s| beat_size(s)) {
                    press(&c.beatloops[j][0], true);
                    hold = Release::Control(c.beatloops[j][0].clone());
                }
            }
            PadMode::BeatJump => {
                // Two pads a size: back, forward.
                let (size, fwd) = (PAD_JUMPS.get(d.pad_page[0] + k / 2).copied(), k % 2 == 1);
                match size {
                    Some(0.0) if loaded => {
                        let d = &mut self.perf.decks[i];
                        let to = (d.player.position_s() + if fwd { 0.005 } else { -0.005 }).max(0.0);
                        d.player.seek(to);
                    }
                    Some(s) => {
                        if let Some(j) = beat_size(s) {
                            let a = &c.beatloops[j][if fwd { 3 } else { 4 }];
                            press(a, true);
                            press(a, false);
                        }
                    }
                    None => {}
                }
            }
            PadMode::KeyShift => {
                if let Some(p) = KEY_SHIFT_CTL[d.pad_page[1].min(KEY_SHIFT_CTL.len() - 1)][k].filter(|_| loaded) {
                    self.key_pad(i, p);
                }
            }
            PadMode::Keyboard => {
                let v = KEYBOARD_CTL[d.pad_page[2].min(KEYBOARD_CTL.len() - 1)][k];
                if let (Some(v), Some(h)) = (v, keyboard_cue(d.key_cue, c)) {
                    self.perf.decks[i].key_sync = false;
                    e().set(&c.p.pitch_adjust, v);
                    press(&c.p.hotcues[h].gotoandplay, true);
                    press(&c.p.hotcues[h].gotoandplay, false);
                }
            }
            PadMode::PadFx => {
                // SHIFT: the other bank.
                let bank = if shift { 3 - d.padfx_bank } else { d.padfx_bank };
                self.padfx_pad(i, bank, k, true);
                hold = Release::Fx(bank, k);
            }
            PadMode::Slicer => {
                self.controller_pad(i as u8 + 1, PadKind::Slicer, k as u8, true);
                hold = Release::Slice;
            }
            PadMode::SeqCall if shift => e().set(&e().seq.play, 0.0),
            PadMode::SeqCall => self.seq_call(k as u8),
            PadMode::Censor if loaded => self.censor_pad(i, k),
            PadMode::Censor => {}
            PadMode::Stems => self.stem_part(i, self.stem_at(k)),
            PadMode::Scratch => {
                self.scratch_pad(i, k, shift);
                hold = Release::Scratch;
            }
            PadMode::MemoryCue => {
                let cue = self.memory_cues(i).get(d.mem_top + k).cloned();
                if let Some(cue) = cue.filter(|_| loaded) {
                    self.call_memory_cue(i, &cue);
                }
            }
        }
        self.perf.decks[i].ctl_held[k] = Some(hold);
    }

    /// The next or the page before of deck `i`'s pads in BEAT JUMP, KEYBOARD or KEY SHIFT.
    pub(super) fn pad_page(&mut self, i: usize, mode: PadMode, next: bool) {
        let (at, last) = match mode {
            PadMode::BeatJump => (0, PAD_JUMPS.len() - 4),
            PadMode::KeyShift => (1, KEY_SHIFT_CTL.len() - 1),
            PadMode::Keyboard => (2, KEYBOARD_CTL.len() - 1),
            _ => return,
        };
        let p = &mut self.perf.decks[i].pad_page[at];
        *p = if next { (*p + 1).min(last) } else { p.saturating_sub(1) };
    }

    /// Memory cues of deck `i`: call the next (0) or the one before (1), set one (2), delete the
    /// called one (3).
    pub(super) fn memory_pad(&mut self, i: usize, k: u8) {
        if !self.perf.decks[i].player.is_ready() {
            return;
        }
        let ms = |s: f64| (s * 1000.0).round() as i64;
        let now = ms(self.perf.decks[i].player.position_s());
        match k {
            0 | 1 => {
                let cues = self.memory_cues(i);
                let at = |c: &&Cue| i64::from(c.time_ms);
                // Just past a cue, "back" is the one before it.
                let cue = if k == 0 { cues.iter().find(|c| at(c) > now + 1) } else { cues.iter().rev().find(|c| at(c) < now - 1) };
                if let Some(cue) = cue.cloned() {
                    self.call_memory_cue(i, &cue);
                }
            }
            2 => self.set_memory_cue(i),
            _ => {
                let called = ms(self.perf.decks[i].cue_point);
                self.edit_memory_cue(i, |c| c.retain(|c| c.hot_cue != 0 || (i64::from(c.time_ms) - called).abs() > 1));
            }
        }
    }

    /// STEMS pad `k` in the layout's order: a part (0–3), or the effects for it (4–7).
    pub(super) fn stem_at(&self, k: usize) -> usize {
        self.perf.stem_order.pads(self.prefs.settings.stems.four)[k % 4] + k / 4 * 4
    }

    /// STEMS: mutes part `k` of deck `i`; from 4 on, chooses the parts the effects are for.
    pub(super) fn stem_part(&self, i: usize, k: usize) {
        let part = stems::PARTS[k % 4].0;
        let s = &self.prefs.settings.stems;
        if !s.enabled || (!s.four && part == rekordcraft_engine::stems::BASS) {
            return;
        }
        if k < 4 {
            self.stem_click(i, part);
        } else {
            stems::fx_click(part);
        }
    }

    fn part_lit(&self, i: usize, k: usize) -> bool {
        let part = stems::PARTS[k % 4].0;
        let s = &self.prefs.settings.stems;
        s.enabled && (s.four || part != rekordcraft_engine::stems::BASS) && if k < 4 { !self.perf.decks[i].c().stem_mute[part].get_bool() } else { stems::fx_on(part) }
    }

    /// Whether pad `k` is lit in pad mode `mode`.
    fn pad_lit(&self, i: usize, mode: PadMode, k: usize) -> bool {
        let d = &self.perf.decks[i];
        let c = d.c();
        let at = d.pad_scroll.floor() as usize * 4 + k;
        match mode {
            PadMode::HotCue => c.p.hotcues.get(at).is_some_and(|h| h.enabled.get() > 0.0),
            PadMode::BeatLoop => PAD_LOOPS.get(at).and_then(|&s| beat_size(s)).is_some_and(|j| c.beatloops[j][2].get_bool()),
            PadMode::KeyShift => match KEY_SHIFT_CTL[d.pad_page[1].min(KEY_SHIFT_CTL.len() - 1)][k] {
                Some(KeyPad::Semis(v)) => (c.p.pitch_adjust.get() - v).abs() < 1e-6,
                Some(KeyPad::Sync) => d.key_sync,
                _ => d.ctl_held[k].is_some(),
            },
            PadMode::SeqCall => e().seq.play.get_bool() && usize::from(self.prefs.perf_sampler_pattern) == k,
            PadMode::Censor => match k {
                0..4 => d.censor.fx == k,
                4 => d.censor.pending.is_some() || d.censor.adjusting_in(),
                5 => d.censor.adjusting_out(),
                7 => d.censor.on,
                _ => d.ctl_held[k].is_some(),
            },
            PadMode::Stems => self.part_lit(i, self.stem_at(k)),
            PadMode::Scratch => self.scratch_lit(i, k),
            PadMode::MemoryCue => d.track.and_then(|id| self.lib.track(id)).is_some_and(|t| t.cues.iter().filter(|c| c.hot_cue == 0).count() > d.mem_top + k),
            PadMode::PadFx => d.padfx.lit(d.padfx_bank, k),
            PadMode::BeatJump | PadMode::Keyboard | PadMode::Slicer => d.ctl_held[k].is_some(),
        }
    }

    /// The pad mode on screen as the controllers number it (`AppAction::PadMode`).
    pub(crate) fn pad_mode_number(&self, i: usize) -> u8 {
        let d = &self.perf.decks[i];
        let at = PAD_MENU.iter().position(|m| m.1 == d.pad_mode).map_or(0, |p| p as u8 + 1);
        match d.pad_mode {
            PadMode::PadFx if d.padfx_bank == 2 => 12,
            PadMode::Slicer if d.slicer.looped => SLICER_LOOP,
            PadMode::Scratch => SCRATCH,
            _ => at,
        }
    }

    /// Tell the controllers what is lit.
    pub fn controller_lights(&mut self) {
        let blink = self.ctx.input(|i| i.time).fract() < 0.5;
        if self.perf.groove.capturing() {
            self.ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        for i in 0..self.perf.decks.len() {
            let Some(l) = Lights::find(i + 1) else { return };
            let show = |c: &Arc<Control>, v: f64| {
                if c.get() != v {
                    e().set(c, v);
                }
            };
            show(&l.mode, self.pad_mode_number(i).into());
            for (k, c) in l.pads.iter().enumerate() {
                show(c, self.pad_lit(i, self.perf.decks[i].pad_mode, k) as u8 as f64);
            }
            for (mode, pads) in &l.modes {
                for (k, c) in pads.iter().enumerate() {
                    show(c, self.pad_lit(i, *mode, k) as u8 as f64);
                }
            }
            for k in 0..4 {
                show(&l.parts[k], self.part_lit(i, k) as u8 as f64);
                show(&l.fx[k], self.part_lit(i, k + 4) as u8 as f64);
            }
            for (c, on) in l.mpl.iter().zip(self.mpl_lit(i)) {
                show(c, on as u8 as f64);
            }
            for (drum, c) in &l.drums {
                show(c, self.drum_lit(i, *drum, blink) as u8 as f64);
            }
        }
    }
}

/// SAMPLE SCRATCH, which the menu on screen does not have.
const SCRATCH: u8 = 14;
/// The controller's SAMPLER mode, which the pads on screen do not have.
pub(crate) const SAMPLER_MODE: u8 = 15;
/// SLICER with its loop on, as a controller's SLICER LOOP.
pub(super) const SLICER_LOOP: u8 = 13;

/// The pad mode with a number of `AppAction::PadMode`, and its PAD FX bank.
pub(super) fn mode_numbered(n: u8) -> Option<(PadMode, Option<u8>)> {
    let (at, bank) = match n {
        2 => (2, Some(1)),
        12 => (2, Some(2)),
        SLICER_LOOP => (3, None),
        SCRATCH => return Some((PadMode::Scratch, None)),
        m => (m, None),
    };
    PAD_MENU.get(usize::from(at).wrapping_sub(1)).map(|m| (m.1, bank))
}

fn beat_size(size: f64) -> Option<usize> {
    BEAT_SIZES.iter().position(|s| (*s - size).abs() < 1e-9)
}
