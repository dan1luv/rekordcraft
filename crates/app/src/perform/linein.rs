//! Recording an audio input (rekordbox's manual, pp. 118 and 173): the input chosen in
//! Preferences is among the recording sources, with a level knob and meter of its own.
//!
//! It is open only while the recording panel shows it as the source or it is being recorded,
//! and after a start not before it is asked for: rekordcraft does not listen on its own.

use super::e;
use crate::App;
use rekordcraft_engine::control::{db2ratio, ratio2db};
use rekordcraft_engine::linein::{Line, LineIn};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

/// The recording source that is the input's first pair of channels; the next pairs follow.
pub(crate) const FIRST: u8 = 10;

/// A device's name (empty: the default) and the pair of its channels.
type Which = (String, u8);

#[derive(Default)]
pub(super) struct LineUi {
    open: Option<(Which, LineIn)>,
    opening: Option<(Which, Receiver<Result<LineIn, String>>)>,
    /// It may be listened to.
    asked: bool,
    /// REC was pressed; the recording starts when the input is open.
    start: bool,
    /// The source at the last look; a change asks for it.
    seen: Option<Option<Which>>,
    /// The device's channels, as they were when it was chosen or the menu opened.
    channels: Option<(String, u16)>,
    /// The engine has the level from the settings.
    level: bool,
    unsaved: bool,
    pub vu: [f32; 2],
}

impl LineUi {
    pub fn listens(&self) -> bool {
        self.open.is_some() || self.opening.is_some()
    }

    pub fn starting(&self) -> bool {
        self.start
    }

    pub fn listen(&mut self) {
        self.asked = true;
    }

    /// The device may have been plugged in meanwhile.
    pub fn look_again(&mut self) {
        self.channels = None;
    }
}

fn label(pair: u8, channels: u16) -> String {
    let left = 2 * u16::from(pair) + 1;
    if channels == left { format!("Input {left}") } else { format!("Input {left}–{}", left + 1) }
}

fn open((name, pair): &Which, ctx: eframe::egui::Context) -> Receiver<Result<LineIn, String>> {
    let (tx, rx) = channel();
    let (name, pair) = (name.clone(), *pair);
    // Tests listen to nobody.
    if cfg!(test) {
        let _ = tx.send(if name == "away" { Err("it is not connected".into()) } else { Ok(LineIn::offline(pair)) });
        return rx;
    }
    std::thread::spawn(move || {
        let _ = tx.send(LineIn::open((!name.is_empty()).then_some(name.as_str()), pair));
        ctx.request_repaint();
    });
    rx
}

impl App {
    /// The chosen input's pairs of channels as recording sources. The one in use stays when the
    /// device is away: a recording must not take the mix for it.
    pub(super) fn line_sources(&self) -> Vec<(u8, String)> {
        let s = &self.prefs.settings;
        if s.record_input.is_none() {
            return vec![];
        }
        let channels = self.perf.line.channels.as_ref().map_or(0, |c| c.1);
        let used = s.record_source.checked_sub(FIRST);
        (0..64u8).filter(|p| 2 * u16::from(*p) < channels || Some(*p) == used).map(|p| (FIRST + p, label(p, channels))).collect()
    }

    fn line_chosen(&self) -> Option<Which> {
        let s = &self.prefs.settings;
        Some((s.record_input.clone()?, s.record_source.checked_sub(FIRST)?))
    }

    /// REC for the input: its sound if it is open; otherwise it opens and the recording starts
    /// then.
    pub(super) fn line_for_recording(&mut self) -> Option<Arc<Line>> {
        let which = self.line_chosen();
        let l = &mut self.perf.line;
        if let Some((_, i)) = l.open.as_ref().filter(|(w, i)| Some(w) == which.as_ref() && i.line.error().is_none()) {
            l.start = false;
            return Some(i.line.clone());
        }
        l.start = !l.start;
        l.asked |= l.start;
        self.status = if l.start { "Opening the audio input".into() } else { String::new() };
        None
    }

    /// Every frame: the input open while it is wanted, its level and its meter.
    pub(crate) fn line_tick(&mut self) {
        let s = &self.prefs.settings;
        let which = self.line_chosen();
        let l = &mut self.perf.line;
        if l.channels.as_ref().map(|c| &c.0) != s.record_input.as_ref() {
            l.channels = s.record_input.clone().map(|name| {
                let n = if cfg!(test) { 4 } else { rekordcraft_engine::input_channels((!name.is_empty()).then_some(name.as_str())) };
                (name, n)
            });
        }
        if l.seen.as_ref() != Some(&which) {
            // At the start it is only remembered.
            l.asked = l.seen.is_some();
            l.start = false;
            l.seen = Some(which.clone());
        }
        let recording = self.perf.recorder.as_ref().is_some_and(crate::audio::Recorder::is_active);
        let shown = if self.performance() { !self.prefs.perf_hide_rec } else { self.prefs.export_show_rec };
        let l = &mut self.perf.line;
        let want = which.filter(|_| l.asked && (shown || recording || l.start));

        let mut opened = false;
        if let Some((w, rx)) = &l.opening {
            match rx.try_recv() {
                Ok(Ok(i)) => {
                    l.open = Some((w.clone(), i));
                    l.opening = None;
                    opened = true;
                }
                Err(TryRecvError::Empty) => {}
                bad => {
                    let why = if let Ok(Err(why)) = bad { why } else { "it did not open".into() };
                    (l.opening, l.asked, l.start) = (None, false, false);
                    self.status = format!("The audio input does not work: {why}");
                    return;
                }
            }
        }
        if let Some(why) = l.open.as_ref().and_then(|(_, i)| i.line.error()) {
            // The recording ends by itself with what there is.
            (l.open, l.asked, l.start) = (None, false, false);
            self.status = format!("The audio input stopped: {why}");
            return;
        }
        if l.open.is_some() && l.open.as_ref().map(|o| &o.0) != want.as_ref() && !recording {
            l.open = None;
        }
        if let Some(w) = want.filter(|_| l.open.is_none() && l.opening.is_none()) {
            l.opening = Some((w.clone(), open(&w, self.ctx.clone())));
        }

        let Some((_, i)) = &l.open else {
            l.vu = [0.0; 2];
            self.line_level();
            return;
        };
        i.line.set_gain(e().master.record_gain.get() as f32);
        // As the master's: a quarter of a second to fall.
        let fall = (self.ctx.input(|i| i.stable_dt) * 4.0).min(1.0);
        for (v, p) in l.vu.iter_mut().zip(i.line.take_peaks()) {
            *v = p.min(1.0).max(*v - *v * fall);
        }
        self.ctx.request_repaint();
        let start = opened && std::mem::take(&mut l.start);
        self.line_level();
        if start && self.perf.recorder.is_none() {
            self.toggle_recording();
        }
    }

    /// The level knob is the engine's control; the settings keep it.
    fn line_level(&mut self) {
        if self.prefs.settings.record_input.is_none() || !crate::audio::engine_running() {
            return;
        }
        let c = &e().master.record_gain;
        if !std::mem::replace(&mut self.perf.line.level, true) {
            e().set(c, db2ratio(f64::from(self.prefs.settings.record_level)));
        }
        let db = ratio2db(c.get().max(1e-3)) as f32;
        if (db - self.prefs.settings.record_level).abs() > 0.01 {
            self.prefs.settings.record_level = db;
            self.perf.line.unsaved = true;
        }
        if self.perf.line.unsaved && !self.ctx.input(|i| i.pointer.any_down()) {
            self.perf.line.unsaved = false;
            self.save_prefs();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::perform::Mode;
    use eframe::egui::{self, Pos2, Rect, Vec2};

    fn frame(app: &mut App, events: Vec<egui::Event>) -> Vec<String> {
        app.line_tick();
        let ctx = app.ctx.clone();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| app.recording_controls(ui, Rect::from_min_size(Pos2::new(40.0, 0.0), Vec2::new(320.0, 20.0)), 1.0));
        out.textures_delta.clear();
        out.shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.text().to_string()) } else { None }).collect()
    }

    fn click(app: &mut App, x: f32) {
        let pos = Pos2::new(x, 10.0);
        let b = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(app, vec![egui::Event::PointerMoved(pos)]);
        frame(app, vec![b(true)]);
        frame(app, vec![b(false)]);
    }

    fn app_with(input: &str, source: u8, dir: &std::path::Path) -> App {
        crate::audio::init_offline();
        let mut app = App::test_app();
        app.set_mode(Mode::Export);
        app.prefs.export_show_rec = true;
        let s = &mut app.prefs.settings;
        s.record_input = Some(input.into());
        s.record_source = source;
        s.recordings_folder = Some(dir.to_path_buf());
        s.recording = crate::recordings::RecordingSettings { start_on_sound: false, stop_on_silence: false, tag_window: false, separate: false, ..Default::default() };
        app
    }

    fn wavs(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect()
    }

    #[test]
    fn an_input_is_a_source_and_is_open_only_when_asked_for() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = app_with("card", FIRST + 1, dir.path());
        let texts = frame(&mut app, vec![]);
        assert!(texts.iter().any(|t| t == "Input 3–4"), "{texts:?}");
        let names: Vec<_> = app.record_sources().into_iter().map(|s| s.1).collect();
        assert_eq!(names, ["Master Out", "Deck 1", "Deck 2", "Input 1–2", "Input 3–4"]);
        frame(&mut app, vec![]);
        assert!(!app.perf.line.listens(), "a start listens to nothing");

        // The meter, and hidden controls close it again.
        click(&mut app, 200.0);
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        assert!(app.perf.line.open.is_some());
        app.prefs.export_show_rec = false;
        frame(&mut app, vec![]);
        assert!(!app.perf.line.listens());
        app.prefs.export_show_rec = true;
        // The mix again, then the other pair, which is a choice and so opens it.
        app.prefs.settings.record_source = 0;
        frame(&mut app, vec![]);
        app.prefs.settings.record_source = FIRST;
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        assert_eq!(app.perf.line.open.as_ref().unwrap().0, ("card".to_string(), 0));
        // No input at all: the source is the mix.
        app.prefs.settings.record_input = None;
        frame(&mut app, vec![]);
        assert!(!app.perf.line.listens());
        assert_eq!(app.record_source().0, 0);
    }

    #[test]
    fn rec_opens_the_input_and_records_it() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = app_with("card", FIRST, dir.path());
        app.prefs.settings.record_level = 6.0;
        frame(&mut app, vec![]);
        app.toggle_recording();
        assert!(app.perf.recorder.is_none() && app.perf.line.starting());
        app.toggle_recording();
        assert!(!app.perf.line.starting(), "never mind");
        app.toggle_recording();
        for _ in 0..3 {
            frame(&mut app, vec![]);
        }
        assert!(app.perf.recorder.is_some(), "{}", app.status);
        let line = app.perf.line.open.as_ref().unwrap().1.line.clone();
        line.feed(&[0.25, -0.25].repeat(1000));
        frame(&mut app, vec![]);
        assert!((app.perf.line.vu[0] - 0.5).abs() < 0.01, "{:?}", app.perf.line.vu);
        // The panel hidden, or unplugged: what was recorded stays.
        app.prefs.export_show_rec = false;
        frame(&mut app, vec![]);
        assert!(app.perf.line.open.is_some());
        line.fail("unplugged");
        frame(&mut app, vec![]);
        assert!(app.status.contains("unplugged"));
        let t = std::time::Instant::now();
        while app.perf.recorder.as_ref().unwrap().is_active() && t.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        app.toggle_recording();
        let files = wavs(dir.path());
        assert_eq!(files.len(), 1);
        assert!(files[0].file_name().unwrap().to_string_lossy().starts_with("input "));
        let b = std::fs::read(&files[0]).unwrap();
        assert_eq!(b.len(), 44 + 1000 * 6);
        let left = i32::from_le_bytes([0, b[44], b[45], b[46]]) as f32 / 2f32.powi(31);
        assert!((left - 0.499).abs() < 0.01, "{left}");
        e().set(&e().master.record_gain, 1.0);
    }

    #[test]
    fn an_input_that_is_away_records_nothing() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = app_with("away", FIRST, dir.path());
        frame(&mut app, vec![]);
        app.toggle_recording();
        for _ in 0..4 {
            frame(&mut app, vec![]);
        }
        assert!(app.status.contains("not connected"), "{}", app.status);
        assert!(app.perf.recorder.is_none() && !app.perf.line.listens() && !app.perf.line.starting());
        assert!(wavs(dir.path()).is_empty());
    }
}
