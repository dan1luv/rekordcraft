//! SEQUENCE LOAD (rekordbox's manual, p. 196): the sequencer dragged from the sampler onto a
//! deck is a track there, "PATTERN 7(1)", with the sampler's tempo as its grid. While the
//! sequence plays or records, it loads as the marker reaches the right edge, with all that was
//! recorded until then. The track is for the session only: it does not join the collection.

use super::sampler::{PATTERNS, SLOTS};
use crate::App;
use eframe::egui::{self, Rect, Stroke};
use rekordcraft_core::analysis::{Analysis, GridSection};
use rekordcraft_core::library::Track;
use rekordcraft_engine::seq::{self, SeqSlot};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::Duration;

/// The sequencer, dragged from the sampler panel.
pub(super) struct DragSequence;

/// What a deck waits for.
enum Step {
    /// The marker reaching the right edge; where it was last seen, in beats.
    Edge(f64),
    /// The sequence's file and its analysis.
    File(Receiver<Result<(PathBuf, Analysis), String>>),
    /// The track, to loop its pass (this long, in seconds) and play it: Load the sequence and
    /// automatically play.
    Deck(u32, f64),
}

struct Load {
    /// The deck, from 1.
    deck: u8,
    /// The sequence's name and tempo, once it is being written.
    title: String,
    bpm: f64,
    step: Step,
}

#[derive(Default)]
pub struct SeqLoads {
    loads: Vec<Load>,
    /// Tracks made of each pattern: the number in brackets.
    made: [u32; PATTERNS],
}

impl SeqLoads {
    pub(super) fn clear(&mut self) {
        self.loads.clear();
    }
}

/// Frames of the pass repeated after its end.
const TAIL: usize = 16;

const NONE: &str = "SEQUENCE LOAD is invalid. No loaded sequence.";

/// Where the sequences' files are: temporary, those of earlier days go.
fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join("rekordcraft-sequences");
    for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let old = f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|d| d > Duration::from_secs(24 * 3600)));
        if old && f.path().extension().is_some_and(|x| x == "wav") {
            let _ = std::fs::remove_file(f.path());
        }
    }
    dir
}

fn write(dir: &Path, title: &str, slots: &[SeqSlot], hits: &[(u8, f64)], (bpm, beats): (f64, f64), rate: u32) -> Result<(PathBuf, Analysis), String> {
    let mut samples = seq::render(slots, hits, bpm, beats, rate);
    let pass = samples.len();
    // The pass goes on for a moment: a deck stops just short of a file's end, and a loop that
    // ends there would stop with it.
    samples.extend_from_within(..pass.min(2 * TAIL));
    let path = crate::audio::write_wav(dir, &format!("{title}.wav"), rate, &samples)?;
    let mut a = rekordcraft_core::analysis::analyze_file(&path, Some(bpm as f32)).map_err(|e| format!("{e:#}"))?;
    a.duration_s = (pass / 2) as f64 / f64::from(rate);
    a.set_sections(&[GridSection { start_ms: 0.0, bpm: bpm as f32, number: 1 }]);
    Ok((path, a))
}

impl App {
    /// The sequencer let go over `r` loads into deck `n`.
    pub(super) fn sequence_drop(&mut self, ui: &mut egui::Ui, r: Rect, n: u8) {
        if !egui::DragAndDrop::has_payload_of_type::<DragSequence>(ui.ctx()) || !ui.input(|i| i.pointer.hover_pos().is_some_and(|p| r.contains(p))) {
            return;
        }
        ui.painter().rect_stroke(r.shrink(1.0), 0.0, Stroke::new(2.0, crate::theme::ACCENT), egui::StrokeKind::Inside);
        if ui.input(|i| i.pointer.any_released()) {
            egui::DragAndDrop::clear_payload(ui.ctx());
            self.perf.focus = n;
            self.sequence_load(n);
        }
    }

    /// The shown sequence into deck `n` (from 1).
    pub(crate) fn sequence_load(&mut self, n: u8) {
        if n == 0 || n > if self.perf_four() { 4 } else { 2 } {
            return;
        }
        let q = &super::e().seq;
        let playing = q.play.get_bool();
        if !playing && self.sequence_heard().0.is_empty() {
            self.status = NONE.into();
            return;
        }
        if playing {
            self.status = "SEQUENCE LOAD is Stand-by. Track will be loaded when the beat counter marker reaches the far right.".into();
        }
        self.perf.sequences.loads.retain(|l| l.deck != n);
        self.perf.sequences.loads.push(Load { deck: n, title: String::new(), bpm: 0.0, step: Step::Edge(q.beat.get()) });
    }

    /// The sequence's hits that sound, and the slots they play as they are set now.
    fn sequence_heard(&self) -> (Vec<(u8, f64)>, Vec<SeqSlot>) {
        let q = &super::e().seq;
        let (mute, beats) = (q.mute.get() as u64, q.length());
        let mut hits = self.perf.sampler.pattern().to_vec();
        hits.retain(|h| mute >> h.0 & 1 == 0 && h.1 < beats);
        let slots: Vec<SeqSlot> = (0..SLOTS as u8)
            .filter(|k| hits.iter().any(|h| h.0 == *k))
            .filter_map(|k| {
                let p = &self.perf.sampler.players[usize::from(k)];
                let (w, c) = (p.wave.as_ref()?, p.controls());
                Some(SeqSlot { slot: k, samples: w.samples.clone(), rate: w.rate, gain: c.pregain.get(), start: c.start_point.get(), looping: c.repeat.get_bool(), keylock: c.keylock.get_bool(), speed: c.rate_ratio.get() })
            })
            .collect();
        hits.retain(|h| slots.iter().any(|s| s.slot == h.0));
        (hits, slots)
    }

    /// Per frame, after the hits just recorded came in: what the decks wait for.
    pub(super) fn sequence_load_tick(&mut self, ctx: &egui::Context) {
        for mut l in std::mem::take(&mut self.perf.sequences.loads) {
            let i = usize::from(l.deck) - 1;
            let next = match &l.step {
                Step::Edge(last) => {
                    let q = &super::e().seq;
                    let now = q.beat.get();
                    let samples_loading = self.perf.sampler.players.iter().any(|p| p.is_loading());
                    if samples_loading || (q.play.get_bool() && now >= *last) {
                        Some(Step::Edge(now))
                    } else {
                        self.write_sequence(&mut l, ctx)
                    }
                }
                Step::File(rx) => match rx.try_recv() {
                    Ok(Ok((path, a))) => self.sequence_to_deck(&l, path, a),
                    Ok(Err(e)) => {
                        self.status = format!("SEQUENCE LOAD: {e}");
                        None
                    }
                    Err(TryRecvError::Empty) => {
                        self.perf.sequences.loads.push(l);
                        continue;
                    }
                    Err(TryRecvError::Disconnected) => {
                        self.status = "SEQUENCE LOAD failed".into();
                        None
                    }
                },
                Step::Deck(id, length) => {
                    let d = &mut self.perf.decks[i];
                    if d.track != Some(*id) || !(d.player.is_loading() || d.player.is_ready()) {
                        None
                    } else if d.player.is_loading() {
                        Some(Step::Deck(*id, *length))
                    } else {
                        // With the sequence still playing, in step with it: the file took a
                        // moment to write.
                        let q = &super::e().seq;
                        let at = if q.play.get_bool() { q.beat.get() * 60.0 / q.bpm.get().max(1.0) } else { 0.0 };
                        d.player.seek(at.rem_euclid(length.max(0.001)));
                        d.player.set_loop(Some((0.0, *length)));
                        // Played once its grid is there, for BEAT SYNC.
                        d.autoplay = true;
                        None
                    }
                }
            };
            if let Some(step) = next {
                self.perf.sequences.loads.push(Load { step, ..l });
            }
        }
        if !self.perf.sequences.loads.is_empty() {
            ctx.request_repaint();
        }
    }

    fn write_sequence(&mut self, l: &mut Load, ctx: &egui::Context) -> Option<Step> {
        let (hits, slots) = self.sequence_heard();
        if hits.is_empty() {
            self.status = NONE.into();
            return None;
        }
        let k = usize::from(self.prefs.perf_sampler_pattern) % PATTERNS;
        self.perf.sequences.made[k] += 1;
        l.title = format!("PATTERN {}({})", k + 1, self.perf.sequences.made[k]);
        let q = &super::e().seq;
        l.bpm = q.bpm.get();
        let (time, title, ctx) = ((l.bpm, q.length()), l.title.clone(), ctx.clone());
        let rate = super::e().sample_rate().unwrap_or(44_100);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(write(&folder(), &title, &slots, &hits, time, rate));
            ctx.request_repaint();
        });
        Some(Step::File(rx))
    }

    fn sequence_to_deck(&mut self, l: &Load, path: PathBuf, a: Analysis) -> Option<Step> {
        let length = a.duration_s;
        let track = Track {
            title: l.title.clone(),
            bpm: l.bpm as f32,
            duration_s: a.duration_s as f32,
            sample_rate: a.sample_rate,
            bit_depth: a.bit_depth,
            file_size: std::fs::metadata(&path).map_or(0, |m| m.len()),
            date_added: chrono::Local::now().format("%Y-%m-%d").to_string(),
            path,
            ..Default::default()
        };
        let id = self.lib.add_drive_track(track, a);
        let loaded = self.perf_load(l.deck, id);
        if loaded {
            self.status = format!("{} loaded to deck {}.", l.title, l.deck);
        }
        (loaded && self.prefs.settings.sampler.sequence_play).then_some(Step::Deck(id, length))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Pos2, Vec2};
    use rekordcraft_core::library::{Library, TrackType};

    const RATE: u32 = 44_100;
    /// The panel, below a deck.
    const PANEL: Rect = Rect { min: Pos2::new(0.0, 200.0), max: Pos2::new(1383.0, 292.0) };
    const DECK: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1383.0, 100.0) };

    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        ctx.run_ui(input, |ui| {
            app.perf_tick(ui);
            app.sampler_panel(ui, PANEL, 1.0);
            app.sequence_drop(ui, DECK, 2);
        })
        .textures_delta
        .clear();
    }

    fn until(app: &mut App, ctx: &egui::Context, what: &str, done: impl Fn(&App) -> bool) {
        for _ in 0..800 {
            frame(app, ctx, vec![]);
            if done(app) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("never: {what}: {}", app.status);
    }

    fn drag(app: &mut App, ctx: &egui::Context, from: Pos2, to: Pos2) {
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(app, ctx, vec![egui::Event::PointerMoved(from)]);
        frame(app, ctx, vec![button(from, true)]);
        frame(app, ctx, vec![egui::Event::PointerMoved(from - Vec2::new(0.0, 30.0))]);
        frame(app, ctx, vec![egui::Event::PointerMoved(to)]);
        frame(app, ctx, vec![button(to, false)]);
        frame(app, ctx, vec![]);
    }

    /// The "PATTERN 1" button of the sequencer.
    fn pattern_button() -> Pos2 {
        let slot_w = (PANEL.width() - 72.0) / 8.0;
        Pos2::new(5.0 + 4.0 * slot_w + 31.0 - 3.0 + 50.0 + 115.0, PANEL.bottom() - 10.0)
    }

    /// Slot 1 holds a tenth of a second of sound; pattern 1 is empty.
    fn app(dir: &Path) -> (App, egui::Context) {
        let mut app = App::test_app();
        app.lib = Library::open(&dir.join("lib")).unwrap();
        app.prefs.settings.auto_cue = Some([false; 4]);
        app.prefs.perf_sampler.clear();
        app.prefs.perf_sampler_seqs.clear();
        (app.prefs.perf_sampler_bank, app.prefs.perf_sampler_pattern, app.prefs.perf_sampler_bars) = (0, 0, 2);
        (app.prefs.perf_sampler_bpm, app.prefs.perf_sampler_sync) = (120.0, false);
        let path = crate::audio::write_wav(dir, "hit.wav", RATE, &vec![0.5; RATE as usize / 5]).unwrap();
        let id = app.lib.add_track(Track { path, title: "Hit".into(), track_type: TrackType::OneShot, analyzed: true, ..Default::default() });
        app.put_in_slot(0, Some(id));
        let ctx = egui::Context::default();
        until(&mut app, &ctx, "sample loaded", |a| a.perf.sampler.players[0].is_ready());
        (app, ctx)
    }

    fn done(mut app: App) {
        let c = app.perf.decks[1].c();
        app.perf.decks[1].player.unload();
        c.loop_start.publish(-1.0);
        c.loop_end.publish(-1.0);
        c.play.publish(0.0);
        super::super::e().seq.beat.publish(0.0);
        app.perf.sampler.stop_all();
    }

    #[test]
    fn a_sequence_dropped_on_a_deck_loops_there() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx) = app(dir.path());
        drag(&mut app, &ctx, pattern_button(), DECK.center());
        assert_eq!(app.status, NONE, "nothing recorded");
        assert!(app.perf.decks[1].track.is_none());

        app.prefs.perf_sampler_seqs = vec![crate::SavedSeq { bars: 2, hits: vec![(0, 0.0), (0, 5.0), (3, 1.0)] }];
        app.load_pattern(0);
        drag(&mut app, &ctx, pattern_button(), DECK.center());
        assert_eq!(app.prefs.perf_sampler_pattern, 0, "the button is not pressed by it");
        until(&mut app, &ctx, "playing", |a| a.perf.decks[1].player.is_playing());
        let d = &app.perf.decks[1];
        let t = app.lib.track(d.track.unwrap()).unwrap().clone();
        assert_eq!((t.title.as_str(), t.bpm, t.sample_rate), ("PATTERN 1(1)", 120.0, RATE));
        assert!(app.lib.tracks.len() == 1 && Library::is_drive_track(t.id), "not in the collection");
        let (from, to) = d.player.looping().unwrap();
        assert!(from == 0.0 && (to - 4.0).abs() < 1e-6, "{from}..{to}");
        let a = app.lib.load_analysis(t.id).unwrap();
        assert_eq!(a.beats.iter().map(|b| b.time_ms).collect::<Vec<_>>(), [0, 500, 1000, 1500, 2000, 2500, 3000, 3500]);
        assert_eq!(a.beats[4].number, 1);
        // The engine clears the tempo as it unloads the track before, after the load here.
        d.c().file_bpm.publish(0.0);
        frame(&mut app, &ctx, vec![]);
        let d = &app.perf.decks[1];
        assert_eq!(d.c().file_bpm.get(), 120.0);
        let w = d.player.wave.clone().unwrap();
        assert_eq!(w.samples.len() / 2, 4 * RATE as usize + TAIL);
        let at = |s: f64| w.samples[(s * f64::from(RATE)) as usize * 2];
        assert!(at(0.05) > 0.4 && at(2.55) > 0.4 && at(0.5).abs() < 1e-3, "{} {} {}", at(0.05), at(2.55), at(0.5));

        // Without the setting it waits at its start, as any track; the next one is number 2.
        app.prefs.settings.sampler.sequence_play = false;
        app.perf.decks[1].player.unload();
        app.perf.decks[1].c().play.publish(0.0);
        app.sequence_load(2);
        let first = t.id;
        until(&mut app, &ctx, "loaded", |a| a.perf.decks[1].track != Some(first) && a.perf.decks[1].player.is_ready());
        let d = &app.perf.decks[1];
        assert_eq!(app.lib.track(d.track.unwrap()).unwrap().title, "PATTERN 1(2)");
        assert!(!d.player.is_playing() && app.perf.sequences.loads.is_empty());
        for f in [t.path, app.lib.track(d.track.unwrap()).unwrap().path.clone()] {
            let _ = std::fs::remove_file(f);
        }
        done(app);
    }

    #[test]
    fn a_playing_sequence_loads_as_it_comes_round() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx) = app(dir.path());
        let q = &super::super::e().seq;
        super::super::e().set(&q.play, 1.0);
        q.beat.publish(3.0);
        app.sequence_load(2);
        assert!(app.status.starts_with("SEQUENCE LOAD is Stand-by."), "{}", app.status);
        // Recorded after the drop.
        app.prefs.perf_sampler_seqs = vec![crate::SavedSeq { bars: 2, hits: vec![(0, 4.0)] }];
        app.load_pattern(0);
        for beat in [3.5, 6.0, 7.9] {
            q.beat.publish(beat);
            frame(&mut app, &ctx, vec![]);
            assert!(matches!(app.perf.sequences.loads[..], [Load { step: Step::Edge(_), .. }]), "at {beat}");
        }
        q.beat.publish(0.1);
        until(&mut app, &ctx, "playing", |a| a.perf.decks[1].player.is_playing());
        let _ = std::fs::remove_file(&app.lib.track(app.perf.decks[1].track.unwrap()).unwrap().path);
        // A slot that is muted is not in it.
        super::super::e().set(&q.play, 0.0);
        super::super::e().set(&q.mute, 1.0);
        app.sequence_load(2);
        assert_eq!(app.status, NONE);
        super::super::e().set(&q.mute, 0.0);
        done(app);
    }
}
