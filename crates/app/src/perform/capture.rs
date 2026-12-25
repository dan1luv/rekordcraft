//! CAPTURE (rekordbox's manual, pp. 200–202): with the scissors on, the playing loop, SLICER's
//! range or one of its slices is dragged from an enlarged waveform to the sampler. Its sound is
//! written to a WAV file, which joins the library as a sample (Sampler › Capture in the tree)
//! and loads into the slot.

use super::sampler::{BANKS, SLOTS};
use super::{PadMode, PerfDeck};
use crate::{theme, App};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use rekordcraft_core::analysis::{Analysis, GridSection};
use rekordcraft_core::library::{Track, TrackType};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

const BLUE: Color32 = Color32::from_rgb(0x3c, 0x8c, 0xf0);

/// Preferences › Controller › Sampler.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SamplerSettings {
    /// Do not overwrite the loaded Slot.
    pub slot_lock: bool,
    /// Where the captured files go, when not to the usual place.
    pub folder: Option<PathBuf>,
    /// Capture the loop in an empty slot.
    pub loop_to_empty: bool,
    /// Load the sequence and automatically play.
    pub sequence_play: bool,
    /// 16 slots, else 8.
    pub sixteen: bool,
    /// Location of a Bank for Slicer Capture, 1–4: for the controller's button.
    pub slicer_bank: u8,
    /// Auto Panel Mode: the controller's SAMPLER button shows the panel, its other pad modes
    /// hide it.
    pub auto_panel: bool,
}

impl Default for SamplerSettings {
    fn default() -> Self {
        SamplerSettings { slot_lock: false, folder: None, loop_to_empty: true, sequence_play: true, sixteen: true, slicer_bank: 4, auto_panel: false }
    }
}

impl SamplerSettings {
    pub fn slots(&self) -> usize {
        if self.sixteen { SLOTS } else { SLOTS / 2 }
    }

    pub fn capture_dir(&self) -> PathBuf {
        self.folder.clone().unwrap_or_else(|| crate::audio::recordings_dir().with_file_name("Capture"))
    }
}

/// What can be captured from a deck, and what is dragged to the sampler.
#[derive(Clone)]
pub struct Cut {
    track: u32,
    samples: Arc<Vec<f32>>,
    rate: u32,
    /// The loop, or the slices, in seconds.
    parts: Vec<(f64, f64)>,
    /// The number of the first of the slices (from 0); `None` for a loop.
    slice: Option<usize>,
}

impl Cut {
    /// The slots that get the parts when dropped on slot `k`: that one, or for a slicer's whole
    /// range the eight of its half of the panel.
    pub(super) fn slots(&self, k: usize) -> Vec<usize> {
        if self.parts.len() == 1 {
            return vec![k];
        }
        (0..self.parts.len()).map(|n| k / 8 * 8 + n).collect()
    }

    fn label(&self) -> String {
        match self.slice {
            None => "LOOP".into(),
            Some(n) if self.parts.len() == 1 => format!("SLICE {}", n + 1),
            Some(_) => "SLICER".into(),
        }
    }
}

/// Files being written, for slots of the sampler (of all banks).
struct Pending {
    track: u32,
    slices: bool,
    /// The slot and the part of the track it gets, in seconds.
    parts: Vec<(usize, (f64, f64))>,
    done: Receiver<Result<Vec<PathBuf>, String>>,
}

#[derive(Default)]
pub struct Capture {
    /// The scissors are on.
    on: bool,
    pending: Vec<Pending>,
    /// Empty slots whose pad is held, one bit each.
    held: u16,
}

/// The loop playing on a deck, or the slices when its pads are SLICER's.
fn cut_of(d: &PerfDeck, a: Option<&Analysis>) -> Option<Cut> {
    let track = d.track.filter(|id| d.player.is_ready() && d.player.track_id == Some(*id))?;
    let w = d.player.wave.as_ref()?;
    let (parts, slice) = if d.pad_mode == PadMode::Slicer {
        let (start, beats, per) = (d.slicer.start?, &a?.beats, (d.slicer.beats / 8).max(1));
        let at = |k: usize| beats.get(start + k * per).map(|b| f64::from(b.time_ms) / 1000.0);
        ((0..8).map_while(|k| Some((at(k)?, at(k + 1)?))).collect(), Some(0))
    } else {
        (vec![d.player.looping()?], None)
    };
    (!parts.is_empty()).then(|| Cut { track, samples: w.samples.clone(), rate: w.rate, parts, slice })
}

/// The part `from..to` (seconds) of stereo samples.
fn part(samples: &[f32], rate: u32, (from, to): (f64, f64)) -> &[f32] {
    let at = |t: f64| ((t.max(0.0) * f64::from(rate)).round() as usize).min(samples.len() / 2) * 2;
    &samples[at(from)..at(to).max(at(from))]
}

/// The track's grid from the first beat in `from..to`, for a file that starts at `from`.
fn grid_from(a: &Analysis, (from, to): (f64, f64)) -> Option<GridSection> {
    let ms = |t: f64| t * 1000.0;
    // Beats are whole milliseconds, a loop's ends are not.
    let b = a.beats.iter().find(|b| f64::from(b.time_ms) >= ms(from) - 2.0).filter(|b| f64::from(b.time_ms) < ms(to))?;
    Some(GridSection { start_ms: (f64::from(b.time_ms) - ms(from)).max(0.0), bpm: a.bpm_at(f64::from(b.time_ms)), number: b.number })
}

fn write(dir: &Path, names: &[String], cut: &Cut) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for (name, range) in names.iter().zip(&cut.parts) {
        let samples = part(&cut.samples, cut.rate, *range);
        let file = if samples.is_empty() { Err("the range is past the end of the track".into()) } else { crate::audio::write_wav(dir, name, cut.rate, samples) };
        match file {
            Ok(f) => files.push(f),
            Err(e) => {
                // All or nothing.
                for f in files {
                    let _ = std::fs::remove_file(f);
                }
                return Err(e);
            }
        }
    }
    Ok(files)
}

/// Name what is being dragged at the pointer.
pub(super) fn drag_label(ctx: &egui::Context, label: &str) {
    let Some(pos) = ctx.pointer_hover_pos() else { return };
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("capture-drag")));
    let text = p.layout_no_wrap(label.into(), theme::bold(11.0), Color32::WHITE);
    let r = Rect::from_min_size(pos + Vec2::new(12.0, 8.0), text.size() + Vec2::new(12.0, 6.0));
    p.rect_filled(r, 3.0, BLUE);
    p.galley(r.min + Vec2::new(6.0, 3.0), text, Color32::WHITE);
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
}

/// The scissors.
fn icon(p: &egui::Painter, c: Pos2, u: f32, col: Color32) {
    let at = |x: f32, y: f32| c + Vec2::new(x, y) * u;
    for s in [-1.0, 1.0] {
        p.line_segment([at(-3.8 * s, -5.0), at(2.2 * s, 2.6)], Stroke::new(1.4 * u, col));
        p.circle_stroke(at(3.2 * s, 4.0), 1.8 * u, Stroke::new(1.2 * u, col));
    }
}

impl App {
    /// The scissors' button in the waveforms' tool column.
    pub(super) fn capture_button(&mut self, ui: &mut egui::Ui, c: Pos2, u: f32) {
        let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(18.0 * u)), ui.scope_id().with("scissors"), Sense::click());
        let on = self.perf.capture.on;
        icon(ui.painter(), c, u, if on { theme::ACCENT } else if resp.hovered() { Color32::WHITE } else { Color32::from_gray(0xb0) });
        if resp.on_hover_text("CAPTURE: drag the playing loop, or SLICER's range or numbers, to the sampler").clicked() {
            self.perf.capture.on = !on;
            if !on && !self.prefs.perf_show_sampler {
                self.prefs.perf_show_sampler = true;
                self.save_prefs();
            }
        }
    }

    /// What the scissors can take from the deck (index `i`), while they are on.
    pub(super) fn cut_on(&mut self, i: usize) -> Option<Cut> {
        if !self.perf.capture.on {
            return None;
        }
        let a = self.perf.decks[i].track.and_then(|id| self.analysis_for(id));
        cut_of(&self.perf.decks[i], a.as_deref())
    }

    /// The sampler takes something into slot `k` of the shown bank now.
    pub(super) fn slot_free(&self, k: usize) -> bool {
        !self.prefs.settings.sampler.slot_lock || self.slot_track(k).is_none()
    }

    pub(super) fn say_slot_locked(&mut self) {
        self.status = "The sampler slot is loaded (Preferences › Controller › Sampler › SLOT)".into();
    }

    /// The parts of `cut` into slots of the shown bank, through files.
    pub(super) fn capture_to(&mut self, mut cut: Cut, slots: &[usize]) {
        let title = self.lib.track(cut.track).map(|t| t.title.clone()).unwrap_or_default();
        let title = rekordcraft_core::export::sanitize(&title, "Track");
        let bank = usize::from(self.prefs.perf_sampler_bank) * SLOTS;
        let (mut parts, mut names) = (Vec::new(), Vec::new());
        for (n, (k, range)) in slots.iter().zip(&cut.parts).enumerate() {
            if self.slot_free(*k) {
                parts.push((bank + k, *range));
                names.push(cut.slice.map_or_else(|| format!("{title} Loop.wav"), |s| format!("{title} Slice {}.wav", s + n + 1)));
            }
        }
        if parts.is_empty() {
            return self.say_slot_locked();
        }
        cut.parts = parts.iter().map(|p| p.1).collect();
        let (tx, done) = channel();
        self.perf.capture.pending.push(Pending { track: cut.track, slices: cut.slice.is_some(), parts, done });
        let (dir, ctx) = (self.prefs.settings.sampler.capture_dir(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(write(&dir, &names, &cut));
            ctx.request_repaint();
        });
    }

    /// The controller's SLICER CAPTURE of deck `n`: its eight slices into the left half of the bank
    /// set for it (decks 1 and 3) or the right one, which is shown then.
    pub(crate) fn slicer_capture(&mut self, n: u8) {
        let i = usize::from(n).wrapping_sub(1);
        if !self.perf.decks.get(i).is_some_and(|d| d.pad_mode == PadMode::Slicer) {
            return;
        }
        let bank = self.prefs.settings.sampler.slicer_bank.clamp(1, BANKS as u8) - 1;
        if self.prefs.perf_sampler_bank != bank {
            self.prefs.perf_sampler_bank = bank;
            self.save_prefs();
        }
        let a = self.perf.decks[i].track.and_then(|id| self.analysis_for(id));
        let Some(cut) = cut_of(&self.perf.decks[i], a.as_deref()).filter(|c| c.parts.len() == 8) else { return };
        let slots: Vec<usize> = (0..8).map(|k| Self::scratch_slot(i, k)).collect();
        // All eight or none.
        if slots.iter().any(|k| !self.slot_free(*k)) {
            self.status = "Invalid operation. Empty 8 slots for Slicer Capture.".into();
            return;
        }
        self.capture_to(cut, &slots);
    }

    /// Capture the loop in an empty slot: the loop playing on the deck in focus, else on
    /// another one, into slot `k`. False when none plays or the setting is off.
    pub(super) fn capture_loop(&mut self, k: usize) -> bool {
        if !self.prefs.settings.sampler.loop_to_empty || self.slot_track(k).is_some() {
            return false;
        }
        let focus = usize::from(self.perf.focus) - 1;
        let decks = &self.perf.decks;
        let playing = std::iter::once(focus).chain((0..decks.len()).filter(|i| *i != focus)).find(|i| decks[*i].player.is_playing() && decks[*i].player.looping().is_some());
        let Some((d, range)) = playing.and_then(|i| Some((&decks[i], decks[i].player.looping()?))) else { return false };
        let (Some(track), Some(w)) = (d.track.filter(|id| d.player.track_id == Some(*id)), &d.player.wave) else { return false };
        // The same slot is not asked for twice while its file is being written.
        let slot = usize::from(self.prefs.perf_sampler_bank) * SLOTS + k;
        if self.perf.capture.pending.iter().any(|p| p.parts.iter().any(|x| x.0 == slot)) {
            return false;
        }
        let cut = Cut { track, samples: w.samples.clone(), rate: w.rate, parts: vec![range], slice: None };
        self.capture_to(cut, &[k]);
        true
    }

    /// Per frame: written files go into their slots, a controller's pad on an empty slot
    /// captures the playing loop, and what is dragged is named at the pointer.
    pub(super) fn capture_tick(&mut self, ctx: &egui::Context) {
        let mut wait = Vec::new();
        for p in std::mem::take(&mut self.perf.capture.pending) {
            match p.done.try_recv() {
                Ok(Ok(files)) => self.captured(&p, files),
                Ok(Err(e)) => self.status = format!("CAPTURE: {e}"),
                Err(TryRecvError::Empty) => wait.push(p),
                Err(TryRecvError::Disconnected) => self.status = "CAPTURE failed".into(),
            }
        }
        self.perf.capture.pending.append(&mut wait);
        let before = self.perf.capture.held;
        for k in 0..SLOTS {
            let bit = 1u16 << k;
            if !self.perf.sampler.players[k].controls().start_play.get_bool() {
                self.perf.capture.held &= !bit;
            } else {
                self.perf.capture.held |= bit;
                if before & bit == 0 {
                    self.capture_loop(k);
                }
            }
        }
        if let Some(cut) = egui::DragAndDrop::payload::<Cut>(ctx) {
            drag_label(ctx, &cut.label());
        }
    }

    /// The files join the library as samples and load into their slots.
    fn captured(&mut self, p: &Pending, files: Vec<PathBuf>) {
        let source = self.lib.track(p.track).cloned().unwrap_or_default();
        let a = self.analysis_for(p.track);
        let mut ids = Vec::new();
        for ((slot, range), path) in p.parts.iter().zip(files) {
            let grid = a.as_deref().and_then(|a| grid_from(a, *range));
            let id = self.lib.add_track(Track {
                title: path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
                artist: source.artist.clone(),
                genre: source.genre.clone(),
                key: source.key.clone(),
                bpm: grid.map_or(source.bpm, |g| g.bpm),
                duration_s: (range.1 - range.0) as f32,
                file_size: std::fs::metadata(&path).map_or(0, |m| m.len()),
                sample_rate: self.perf.decks.iter().find(|d| d.track == Some(p.track)).and_then(|d| d.player.wave.as_ref()).map_or(source.sample_rate, |w| w.rate),
                bit_depth: 24,
                date_added: chrono::Local::now().format("%Y-%m-%d").to_string(),
                imported_grid: grid.into_iter().collect(),
                track_type: if p.slices { TrackType::OneShot } else { TrackType::Loop },
                capture: true,
                path,
                ..Default::default()
            });
            debug_assert!(*slot < SLOTS * BANKS);
            self.put_in_slot(*slot, Some(id));
            ids.push(id);
        }
        self.save();
        self.analyze(ids);
    }
}

/// The ranges of `cut` over a waveform, ready to be dragged. `place` is where a range is drawn;
/// a slicer's numbers are along the bottom, or down the left side of a vertical one.
pub(super) fn layer(ui: &mut egui::Ui, n: u8, clip: Rect, cut: &Cut, vertical: bool, place: impl Fn(f64, f64) -> Rect) {
    let p = ui.painter().with_clip_rect(clip);
    let (Some(first), Some(last)) = (cut.parts.first(), cut.parts.last()) else { return };
    let whole = place(first.0, last.1);
    if !whole.intersects(clip) {
        return;
    }
    p.rect_filled(whole, 0.0, BLUE.gamma_multiply(0.35));
    let drag = |r: Rect, id: egui::Id, cut: Cut| {
        let r = r.intersect(clip);
        if r.is_positive() {
            let resp = ui.interact(r, id, Sense::drag()).on_hover_cursor(egui::CursorIcon::Grab);
            resp.dnd_set_drag_payload(cut);
        }
    };
    drag(whole, egui::Id::unique(("capture", n)), cut.clone());
    if let Some(from) = cut.slice {
        for (k, part) in cut.parts.iter().enumerate() {
            let r = place(part.0, part.1).shrink2(if vertical { Vec2::new(0.0, 0.5) } else { Vec2::new(0.5, 0.0) });
            let wide = 14.0f32.min(if vertical { r.width() } else { r.height() } * 0.25);
            let band = if vertical { Rect::from_min_max(r.min, Pos2::new(r.left() + wide, r.bottom())) } else { Rect::from_min_max(Pos2::new(r.left(), r.bottom() - wide), r.max) };
            p.rect_filled(band, 0.0, BLUE);
            p.text(band.center(), egui::Align2::CENTER_CENTER, (from + k + 1).to_string(), egui::FontId::proportional(wide * 0.8), Color32::BLACK);
            drag(band, egui::Id::unique(("capture-slice", n, k)), Cut { parts: vec![*part], slice: Some(from + k), ..cut.clone() });
        }
    }
    p.rect_stroke(whole, 0.0, Stroke::new(1.5, Color32::WHITE), egui::StrokeKind::Inside);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_core::library::Library;

    const RATE: u32 = 44_100;
    /// The panel, below a waveform 100 points high.
    const PANEL: Rect = Rect { min: Pos2::new(0.0, 200.0), max: Pos2::new(1383.0, 292.0) };
    const WAVE: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1383.0, 100.0) };

    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        ctx.run_ui(input, |ui| {
            app.perf_tick(ui);
            app.perf_wave(ui, WAVE, 1);
            app.sampler_panel(ui, PANEL, 1.0);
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
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("never: {what}: {}", app.status);
    }

    fn drag(app: &mut App, ctx: &egui::Context, from: Pos2, to: Pos2) {
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(app, ctx, vec![egui::Event::PointerMoved(from)]);
        frame(app, ctx, vec![button(from, true)]);
        frame(app, ctx, vec![egui::Event::PointerMoved(from + Vec2::new(0.0, 30.0))]);
        frame(app, ctx, vec![egui::Event::PointerMoved(to)]);
        frame(app, ctx, vec![button(to, false)]);
    }

    /// The middle of slot `k`, as `sampler_panel` lays them out.
    fn slot(k: usize) -> Pos2 {
        let w = (PANEL.width() - 72.0) / 8.0;
        let (col, row) = (k % 4 + k / 8 * 4, k % 8 / 4);
        Pos2::new(5.0 + (col as f32 + 0.4) * w + if col < 4 { 0.0 } else { 62.0 }, PANEL.top() + 6.0 + 14.0 + row as f32 * 34.0)
    }

    /// An 8 s track at 120 BPM on deck 1, its samples counting up, stopped at its start; the
    /// scissors are on.
    fn app(dir: &Path) -> (App, egui::Context, u32) {
        let mut app = App::test_app();
        app.lib = Library::open(&dir.join("lib")).unwrap();
        app.prefs.settings.auto_cue = Some([false; 4]);
        app.prefs.settings.sampler.folder = Some(dir.join("Capture"));
        app.prefs.perf_sampler.clear();
        app.prefs.perf_sampler_bank = 0;
        app.prefs.perf_show_sampler = true;
        let n = 8 * RATE as usize;
        let samples: Vec<f32> = (0..n).flat_map(|i| [i as f32 / n as f32; 2]).collect();
        let path = crate::audio::write_wav(dir, "a.wav", RATE, &samples).unwrap();
        let id = app.lib.add_track(Track { path, title: "Some/Song".into(), artist: "Someone".into(), bpm: 120.0, analyzed: true, ..Default::default() });
        let mut a = Analysis { bpm: 120.0, duration_s: 8.0, three_band: vec![1; 3600], color_detail: vec![Default::default(); 1200], wave: rekordcraft_core::analysis::WAVE, ..Default::default() };
        a.set_sections(&[GridSection { start_ms: 0.0, bpm: 120.0, number: 1 }]);
        app.lib.store_analysis(id, &a).unwrap();
        let ctx = egui::Context::default();
        app.perf_load(1, id);
        app.perf.capture.on = true;
        until(&mut app, &ctx, "loaded", |a| a.perf.decks[0].player.is_ready());
        (app, ctx, id)
    }

    fn set_loop(app: &App, from: f64, to: f64) {
        let c = app.perf.decks[0].c();
        c.loop_start.publish(from * 2.0 * f64::from(RATE));
        c.loop_end.publish(to * 2.0 * f64::from(RATE));
        c.loop_enabled.publish(1.0);
    }

    fn done(mut app: App) {
        let c = app.perf.decks[0].c();
        c.loop_start.publish(-1.0);
        c.loop_end.publish(-1.0);
        app.perf.decks[0].player.unload();
        c.play.publish(0.0);
        app.perf.sampler.stop_all();
    }

    fn analysed(app: &mut App, id: u32) {
        for _ in 0..800 {
            app.handle_messages();
            if app.lib.track(id).unwrap().analyzed {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("never analysed: {}", app.status);
    }

    fn sound(app: &App, id: u32) -> (usize, f32) {
        let mut out = Vec::new();
        rekordcraft_core::analysis::decode_file(&app.lib.track(id).unwrap().path, |b, _, _| out.extend_from_slice(b)).unwrap();
        (out.len() / 2, out[0])
    }

    #[test]
    fn a_loop_dragged_to_a_slot_is_a_loop_sample_there() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx, source) = app(dir.path());
        set_loop(&app, 0.5, 2.5);
        // 8 s are across the waveform, the playhead in the middle: 1 s is 173 points on.
        drag(&mut app, &ctx, Pos2::new(691.5 + 250.0, 40.0), slot(2));
        assert!(app.perf.decks[0].scrub.is_none(), "the track is not moved by it");
        until(&mut app, &ctx, "captured", |a| a.slot_track(2).is_some());
        let id = app.slot_track(2).unwrap();
        let t = app.lib.track(id).unwrap().clone();
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.track_type, t.capture), ("Some_Song Loop", "Someone", TrackType::Loop, true));
        assert!(app.prefs.perf_sampler_loop & 4 != 0);
        assert_eq!(t.path, dir.path().join("Capture/Some_Song Loop.wav"));
        let (frames, first) = sound(&app, id);
        assert_eq!(frames, 2 * RATE as usize);
        assert!((first - 0.5 / 8.0).abs() < 1e-4, "{first}");
        // Its grid is the track's, not a detected one.
        analysed(&mut app, id);
        let a = app.lib.load_analysis(id).unwrap_or_else(|| panic!("no analysis: {}", app.status));
        assert_eq!(a.beats.iter().map(|b| (b.time_ms, b.number)).collect::<Vec<_>>(), [(0, 2), (500, 3), (1000, 4), (1500, 1)]);
        // Not among the collection's tracks.
        app.view = crate::View::Collection;
        assert_eq!(app.visible_tracks(), [source]);
        app.view = crate::View::Captures;
        assert_eq!(app.visible_tracks(), [id]);
        done(app);
    }

    /// SLICER's range follows the playhead, counted from where SLICER was chosen; Slicer Loop
    /// keeps it, and ◀ ▶ move it with the track.
    #[test]
    fn slicers_range_starts_at_the_playhead_and_stays_in_slicer_loop() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, _ctx, _) = app(dir.path());
        let beats: Vec<f64> = (0..40).map(|i| f64::from(i) * 0.5).collect();
        let at = |app: &mut App, beat: f64| {
            // The engine of the tests does not run: the position is as published.
            let p = &app.perf.decks[0].player;
            p.controls().playposition.publish(beat * 0.5 / p.duration_s());
            app.slicer_tick(0);
            let s = app.perf.decks[0].slicer;
            (s.start.unwrap(), s.sent)
        };
        let len = app.perf.decks[0].player.duration_s();
        assert!(len > 5.5, "{len}");
        app.perf.decks[0].pad_mode = PadMode::Slicer;
        assert_eq!(at(&mut app, 1.2), (1, None), "from the playhead's beat");
        assert_eq!(at(&mut app, 8.9), (1, None));
        assert_eq!(at(&mut app, 9.1), (9, None), "the next range");
        assert_eq!(at(&mut app, 2.0), (1, None), "back again");
        app.set_slicer_loop(0, true);
        assert_eq!(at(&mut app, 2.0), (1, Some((0.5, 4.5))));
        assert_eq!(at(&mut app, 10.0), (1, Some((0.5, 4.5))), "it stays");
        at(&mut app, 2.0);
        app.shift_slicer(0, true, &beats);
        assert_eq!((app.perf.decks[0].slicer.start, app.perf.decks[0].slicer.sent.map(|s| s.0)), (Some(9), Some(4.5)));
        assert!((app.perf.decks[0].player.position_s() - 5.0).abs() < 0.01, "the track goes with it");
        app.shift_slicer(0, false, &beats);
        assert_eq!(app.perf.decks[0].slicer.start, Some(1));
        // Another pad mode ends it.
        app.perf.decks[0].pad_mode = PadMode::HotCue;
        app.slicer_tick(0);
        assert_eq!(app.perf.decks[0].slicer.sent, None);
        app.perf.decks[0].player.controls().playposition.publish(0.0);
        done(app);
    }

    #[test]
    fn slices_go_to_the_eight_slots_of_a_half_and_a_number_to_one() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx, source) = app(dir.path());
        app.perf.decks[0].pad_mode = PadMode::Slicer;
        app.perf.decks[0].slicer.start = Some(0);
        app.prefs.settings.sampler.slot_lock = true;
        app.set_slot_track(9, Some(source));
        drag(&mut app, &ctx, Pos2::new(691.5 + 250.0, 40.0), slot(14));
        until(&mut app, &ctx, "captured", |a| a.slot_track(15).is_some());
        assert_eq!(app.slot_track(9), Some(source), "a loaded slot is kept");
        let names: Vec<_> = [8, 10, 11, 12, 13, 14, 15].map(|k| app.lib.track(app.slot_track(k).unwrap()).unwrap().title.clone()).into();
        assert_eq!(names, [1, 3, 4, 5, 6, 7, 8].map(|n| format!("Some_Song Slice {n}")));
        assert!((0..8).all(|k| app.slot_track(k).is_none()));
        let (frames, first) = sound(&app, app.slot_track(15).unwrap());
        assert_eq!(frames, RATE as usize / 2);
        assert!((first - 3.5 / 8.0).abs() < 1e-4, "{first}");
        // Half a second is enough for a waveform on the slot.
        let last = app.slot_track(15).unwrap();
        analysed(&mut app, last);
        let thumb = app.lib.load_analysis(last).unwrap().list_thumb();
        assert!(!thumb.is_empty() && thumb.chunks(rekordcraft_core::analysis::THUMB_STRIDE).all(|c| c[0] > 20));
        // The second slice's number, 0.75 s after the playhead.
        drag(&mut app, &ctx, Pos2::new(691.5 + 130.0, 95.0), slot(0));
        until(&mut app, &ctx, "one slice", |a| a.slot_track(0).is_some());
        let t = app.lib.track(app.slot_track(0).unwrap()).unwrap();
        assert_eq!((t.title.as_str(), t.track_type), ("Some_Song Slice 2", TrackType::OneShot));
        done(app);
    }

    #[test]
    fn a_controller_captures_the_slices_into_its_bank() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx, source) = app(dir.path());
        app.perf.capture.on = false;
        app.slicer_capture(1);
        assert!(app.perf.capture.pending.is_empty() && app.prefs.perf_sampler_bank == 0, "the pads are not SLICER's");
        app.perf.decks[0].pad_mode = PadMode::Slicer;
        app.perf.decks[0].slicer.start = Some(0);
        // One loaded slot is enough to keep all eight when they are not to be overwritten.
        app.prefs.settings.sampler.slot_lock = true;
        app.prefs.perf_sampler_bank = 3;
        app.set_slot_track(7, Some(source));
        app.prefs.perf_sampler_bank = 0;
        app.slicer_capture(1);
        assert!(app.perf.capture.pending.is_empty() && app.status.contains("Empty 8 slots"), "{}", app.status);
        assert_eq!(app.prefs.perf_sampler_bank, 3, "the fourth bank at first");
        app.prefs.settings.sampler.slicer_bank = 2;
        app.slicer_capture(1);
        assert_eq!(app.prefs.perf_sampler_bank, 1);
        until(&mut app, &ctx, "captured", |a| a.slot_track(7).is_some());
        let names: Vec<_> = (0..8).map(|k| app.lib.track(app.slot_track(k).unwrap()).unwrap().title.clone()).collect();
        assert_eq!(names, [1, 2, 3, 4, 5, 6, 7, 8].map(|n| format!("Some_Song Slice {n}")));
        assert!((8..16).all(|k| app.slot_track(k).is_none()));
        done(app);
    }

    #[test]
    fn eight_slots_are_one_row_and_every_decks() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx, _) = app(dir.path());
        app.set_mode(crate::perform::Mode::Performance);
        assert_eq!([App::scratch_slot(0, 3), App::scratch_slot(1, 3)], [3, 11]);
        app.prefs.settings.sampler.sixteen = false;
        app.sync_controller_prefs();
        assert_eq!([App::scratch_slot(0, 3), App::scratch_slot(1, 3)], [3, 3]);
        app.perf.decks[0].pad_mode = PadMode::Slicer;
        app.perf.decks[0].slicer.start = Some(0);
        // The fifth slot is the first right of the middle; both rows' halves are below each other.
        let at = Pos2::new(slot(12).x, (slot(8).y + slot(12).y) / 2.0);
        drag(&mut app, &ctx, Pos2::new(691.5 + 130.0, 95.0), at);
        until(&mut app, &ctx, "one slice", |a| a.slot_track(4).is_some());
        app.prefs.settings.sampler.sixteen = true;
        app.sync_controller_prefs();
        done(app);
    }

    #[test]
    fn the_controllers_sampler_button_shows_the_panel() {
        let mut app = App::test_app();
        app.set_mode(crate::perform::Mode::Performance);
        app.prefs.perf_show_sampler = false;
        app.controller_sampler_mode(1, true);
        assert!(!app.prefs.perf_show_sampler, "off at first");
        app.controller_sampler_mode(1, false);
        app.prefs.settings.sampler.auto_panel = true;
        app.controller_sampler_mode(1, true);
        app.controller_sampler_mode(2, true);
        app.controller_sampler_mode(1, false);
        assert!(app.prefs.perf_show_sampler, "deck 2 is still at SAMPLER");
        app.controller_sampler_mode(2, false);
        assert!(!app.prefs.perf_show_sampler);
        // The pads on screen stay as they are.
        app.perf.decks[0].pad_mode = PadMode::BeatJump;
        app.controller_pad_mode(1, crate::perform::SAMPLER_MODE);
        assert!(app.perf.decks[0].pad_mode == PadMode::BeatJump);
    }

    #[test]
    fn a_pad_on_an_empty_slot_captures_the_playing_loop() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx, _) = app(dir.path());
        app.perf.capture.on = false;
        set_loop(&app, 1.0, 2.0);
        let pad = app.perf.sampler.players[3].controls().start_play.clone();
        let press = |app: &mut App| {
            pad.publish(1.0);
            frame(app, &ctx, vec![]);
            frame(app, &ctx, vec![]);
            pad.publish(0.0);
            frame(app, &ctx, vec![]);
        };
        press(&mut app);
        assert!(app.lib.tracks.len() == 1 && app.perf.capture.pending.is_empty(), "the deck is stopped");
        app.perf.decks[0].c().play.publish(1.0);
        app.prefs.settings.sampler.loop_to_empty = false;
        press(&mut app);
        assert!(app.lib.tracks.len() == 1 && app.perf.capture.pending.is_empty(), "switched off");
        app.prefs.settings.sampler.loop_to_empty = true;
        press(&mut app);
        until(&mut app, &ctx, "captured", |a| a.slot_track(3).is_some());
        assert_eq!(app.lib.tracks.len(), 2, "once");
        done(app);
    }
}
