//! SAMPLE SCRATCH (rekordbox's manual, p. 206): a controller's pad puts the sample of its
//! sampler slot on the deck, to be scratched there. One Shot plays, Loop plays in a loop of its
//! whole length, Gate sounds while the pad is held. With SHIFT the pad takes its sample off.

use super::sampler::SLOTS;
use super::{e, press};
use crate::App;

/// A loop that ends with the sample would stop there: a deck stops just short of a file's end.
const LOOP_END_S: f64 = 0.0004;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Play {
    OneShot,
    /// With the slot's SYNC.
    Loop(bool),
    Gate,
}

/// A deck's sample.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Scratch {
    /// The bank and the slot its sample came from.
    from: Option<(u8, usize)>,
    /// How it is played once it is loaded, and from where, in seconds.
    waits: Option<(Play, f64)>,
    /// Gate: the slot whose pad is held, CUE being pressed for it.
    held: Option<usize>,
}

impl Scratch {
    pub(crate) fn on_deck(&self) -> bool {
        self.from.is_some()
    }
}

impl App {
    /// The slot of pad `k` on deck `i`: decks 1 and 3 have the left eight, 2 and 4 the right;
    /// with 8 slots all have those.
    pub(super) fn scratch_slot(i: usize, k: usize) -> usize {
        let right = i % 2 == 1 && e().master.sampler_slots.get() > 8.0;
        if right { k + SLOTS / 2 } else { k }
    }

    /// Whether the sample of pad `k` is on deck `i`.
    pub(super) fn scratch_lit(&self, i: usize, k: usize) -> bool {
        self.perf.decks[i].scratch.from == Some((self.prefs.perf_sampler_bank, Self::scratch_slot(i, k)))
    }

    /// Pad `k` of deck `i` pressed.
    pub(super) fn scratch_pad(&mut self, i: usize, k: usize, shift: bool) {
        if !self.performance() || i >= if self.perf_four() { 4 } else { 2 } {
            return;
        }
        let (n, slot, lit) = (i as u8 + 1, Self::scratch_slot(i, k), self.scratch_lit(i, k));
        if shift {
            if lit && !self.load_locked(n) {
                self.scratch_let_go(i);
                let d = &mut self.perf.decks[i];
                d.player.unload();
                d.keep_in_slicer(None);
                d.gain_set = None;
                d.track = None;
                d.scratch = Scratch::default();
            }
            return;
        }
        let Some(id) = self.slot_track(slot) else { return };
        if self.load_locked(n) {
            return;
        }
        self.scratch_let_go(i);
        let d = &self.perf.decks[i];
        // Already there: it starts again at once.
        if !(lit && d.track == Some(id) && d.player.is_ready()) {
            let focus = self.list_focus;
            let loaded = self.perf_load(n, id);
            self.list_focus = focus;
            if !loaded {
                return;
            }
        }
        let start = f64::from(self.slot_start(slot)) / 1000.0;
        let play = if self.slot_loop(slot) {
            Play::Loop(self.slot_sync(slot))
        } else if self.slot_gate(slot) {
            Play::Gate
        } else {
            Play::OneShot
        };
        let keylock = f64::from(u8::from(self.slot_mt(slot)));
        let bank = self.prefs.perf_sampler_bank;
        let d = &mut self.perf.decks[i];
        e().set(&d.c().keylock, keylock);
        d.cue_point = start;
        d.scratch = Scratch { from: Some((bank, slot)), waits: Some((play, start)), held: (play == Play::Gate).then_some(slot) };
    }

    /// Pad `k` of deck `i` let go: a Gate sample goes back to its start.
    pub(super) fn scratch_release(&mut self, i: usize, k: usize) {
        if self.perf.decks[i].scratch.held == Some(Self::scratch_slot(i, k)) {
            self.scratch_let_go(i);
        }
    }

    fn scratch_let_go(&mut self, i: usize) {
        let d = &mut self.perf.decks[i];
        // Not playing yet: it stays on its cue point.
        if d.scratch.held.take().is_some() && d.scratch.waits.take().is_none() {
            press(&d.c().cue_default, false);
        }
    }

    /// Per frame, after the deck took its grid and its cue point: play what has loaded.
    pub(super) fn scratch_tick(&mut self, i: usize) {
        let d = &mut self.perf.decks[i];
        if d.player.is_loading() {
            return;
        }
        let Some((play, start)) = d.scratch.waits.take() else { return };
        if !d.player.is_ready() {
            d.scratch = Scratch::default();
            return;
        }
        let p = &d.player;
        p.set_playing(false);
        p.set_loop(match play {
            Play::Loop(_) => Some((0.0, p.duration_s() - LOOP_END_S)),
            _ => None,
        });
        p.seek(start);
        match play {
            // CUE held at the cue point: the Cue Point Sampler.
            Play::Gate => press(&d.c().cue_default, true),
            Play::OneShot => p.set_playing(true),
            Play::Loop(sync) => {
                e().set(&d.c().p.sync_enabled, f64::from(u8::from(sync)));
                p.set_playing(true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::ENGINE_TEST;
    use rekordcraft_core::library::Track;

    const RATE: u32 = 8000;

    /// Slots 1–3 of bank 1: One Shot from 0.5 s, Loop with SYNC, Gate; slot 9: One Shot. A
    /// second each.
    fn app(dir: &std::path::Path) -> App {
        let mut app = App::test_app();
        app.prefs.mode = crate::perform::Mode::Performance;
        app.prefs.perf_sampler_bank = 0;
        let path = crate::audio::write_wav(dir, "a.wav", RATE, &[0.1; 2 * RATE as usize]).unwrap();
        for k in [0, 1, 2, 8] {
            let t = Track { title: format!("Sample {k}"), path: path.clone(), duration_s: 1.0, ..Default::default() };
            let id = app.lib.add_drive_track(t, Default::default());
            app.put_in_slot(k, Some(id));
        }
        app.prefs.perf_sampler_start = vec![500];
        (app.prefs.perf_sampler_loop, app.prefs.perf_sampler_slot_sync, app.prefs.perf_sampler_gate) = (1 << 1, 1 << 1, 1 << 2);
        for d in &app.perf.decks[..2] {
            d.c().play.publish(0.0);
            d.c().cue_default.publish(0.0);
            d.c().p.sync_enabled.publish(0.0);
        }
        app
    }

    fn settle(app: &mut App, i: usize) {
        while app.perf.decks[i].player.is_loading() {
            assert_eq!(app.perf.decks[i].player.poll(), None);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.scratch_tick(i);
    }

    fn playing(app: &App, i: usize) -> bool {
        app.perf.decks[i].player.is_playing()
    }

    #[test]
    fn a_pad_plays_its_slots_sample_as_the_slot_does() {
        let _guard = ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.mode_pad(0, super::super::PadMode::Scratch, 0, false, true);
        assert!(!playing(&app, 0), "not loaded yet");
        settle(&mut app, 0);
        assert!(playing(&app, 0) && app.scratch_lit(0, 0));
        assert!((app.perf.decks[0].player.position_s() - 0.5).abs() < 0.01, "from the slot's start point");
        assert_eq!(app.perf.decks[0].player.looping(), None);
        app.mode_pad(0, super::super::PadMode::Scratch, 0, false, false);
        assert!(playing(&app, 0), "One Shot plays on");
        // Loop: a loop of the whole sample, with the slot's SYNC.
        app.scratch_pad(0, 1, false);
        settle(&mut app, 0);
        let (a, b) = app.perf.decks[0].player.looping().unwrap();
        assert!(a == 0.0 && (0.999..1.0).contains(&b));
        assert!(playing(&app, 0) && app.perf.decks[0].c().p.sync_enabled.get_bool() && app.scratch_lit(0, 1) && !app.scratch_lit(0, 0));
        // An empty slot does nothing; deck 2 has the right half.
        let track = app.perf.decks[0].track;
        app.scratch_pad(0, 5, false);
        assert_eq!(app.perf.decks[0].track, track);
        app.scratch_pad(1, 0, false);
        settle(&mut app, 1);
        assert_eq!(app.perf.decks[1].track, app.slot_track(8));
        // SHIFT takes off its own sample only.
        app.scratch_pad(0, 0, true);
        assert_eq!(app.perf.decks[0].track, track);
        app.scratch_pad(0, 1, true);
        assert_eq!(app.perf.decks[0].track, None);
        assert!(!app.scratch_lit(0, 1) && !app.perf.decks[0].player.is_ready());
        app.perf.decks[1].player.unload();
    }

    #[test]
    fn a_gate_sample_sounds_while_the_pad_is_held() {
        let _guard = ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let cue = app.perf.decks[0].c().cue_default.clone();
        app.scratch_pad(0, 2, false);
        assert!(!cue.get_bool());
        settle(&mut app, 0);
        assert!(cue.get_bool());
        app.scratch_release(0, 1);
        assert!(cue.get_bool(), "another pad");
        app.scratch_release(0, 2);
        assert!(!cue.get_bool());
        // Let go before it loaded: it does not start.
        app.perf.decks[0].player.unload();
        app.perf.decks[0].track = None;
        app.scratch_pad(0, 2, false);
        app.scratch_release(0, 2);
        settle(&mut app, 0);
        assert!(!cue.get_bool() && !playing(&app, 0));
        // On the deck already, it starts again at once; Eject/Load Lock keeps a playing deck.
        app.scratch_pad(0, 2, false);
        assert!(app.perf.decks[0].player.is_ready());
        app.scratch_tick(0);
        assert!(cue.get_bool());
        app.scratch_release(0, 2);
        app.prefs.settings.controller.load_lock = true;
        app.perf.decks[0].c().play.publish(1.0);
        app.scratch_pad(0, 0, false);
        app.scratch_pad(0, 2, true);
        assert!(app.scratch_lit(0, 2) && app.perf.decks[0].track == app.slot_track(2));
        app.perf.decks[0].player.unload();
    }
}
