//! ACTIVE STEM: the VOCAL / INST / BASS / DRUMS buttons under a deck's overview, and the
//! separation of the loaded track behind them (`crate::stems`); the STEM FX buttons, which
//! choose the parts the effects are for; and the waveform of the parts that sound.

use super::e;
use crate::stems::layout::{StemLayout, StemOrder, DRUMS_FIRST};
use crate::stems::{Status, Track};
use crate::App;
use crate::wave::{Frame, WaveData};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use rekordcraft_core::analysis::Analysis;
use rekordcraft_core::wave_creator::{WaveCreator, Waves};
use rekordcraft_engine::stems::{Stems, BASS, DRUMS, INST, VOCAL};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The row's height with the black line under it, in units of 1/1383 of the window (measured on
/// rekordbox 7, as all sizes here).
pub const ROW: f32 = 16.1;
const LINE: f32 = 2.3;
/// A button's size, and from one to the next.
const BUTTON: Vec2 = Vec2::new(33.8, 12.2);
const PITCH: f32 = 38.4;
/// From the label's middle to the first button.
const LABEL: f32 = 20.0;

const LABEL_COLOR: Color32 = Color32::from_gray(0x96);
/// A muted part's name; it has no frame.
const MUTED: Color32 = Color32::from_gray(0x87);

pub(super) const PARTS: [(usize, &str, Color32); 4] = [
    (VOCAL, "VOCAL", Color32::from_rgb(0x00, 0xda, 0x0d)),
    (INST, "INST", Color32::from_rgb(0xda, 0x1c, 0x01)),
    (BASS, "BASS", Color32::from_rgb(0xd6, 0x00, 0x94)),
    (DRUMS, "DRUMS", Color32::from_rgb(0x46, 0x55, 0xff)),
];

/// The buttons in `order`; with three Stems the bass has none.
fn shown(order: [usize; 4], four: bool) -> Vec<(usize, &'static str, Color32)> {
    order.into_iter().filter(|&p| four || p != BASS).map(|p| PARTS[p]).collect()
}

/// The mutes after a click on part `k`. SOLO: that part alone, or all again when it was alone.
fn clicked(mutes: [bool; 4], k: usize, solo: bool, four: bool) -> [bool; 4] {
    let mut m = mutes;
    if !four {
        // Without the bass apart it goes with the instruments.
        m[BASS] = m[INST];
    }
    if solo {
        let alone = |j: usize| j == k || (!four && k == INST && j == BASS);
        let only: [bool; 4] = std::array::from_fn(|j| !alone(j));
        return if m == only { [false; 4] } else { only };
    }
    m[k] = !m[k];
    if !four {
        m[BASS] = m[INST];
    }
    m
}

/// Whether the effects are for part `k` now.
pub(super) fn fx_on(k: usize) -> bool {
    let m = &e().master;
    m.stem_fx_all.get_bool() || m.stem_fx[k].get_bool()
}

/// A click on part `k`'s STEM FX button or pad. While the effects are for every part anyway
/// the buttons do nothing.
pub(super) fn fx_click(k: usize) {
    let m = &e().master;
    if !m.stem_fx_all.get_bool() {
        e().set(&m.stem_fx[k], if m.stem_fx[k].get_bool() { 0.0 } else { 1.0 });
    }
}

/// STEM Waveform Display: a deck's waveform with only the parts that sound. The shape changes at
/// once, read from the parts; the colours are worked out aside and follow.
pub(super) struct Sounding {
    on: [bool; 4],
    stems: Arc<Stems>,
    /// How many of the track's pieces the colours were worked out with, and when.
    pieces: usize,
    at: Instant,
    pub wave: Arc<WaveData>,
    waves: Option<Waves>,
    job: Option<Receiver<(Vec<Frame>, Waves)>>,
    /// The analysis with these colours, and the one it was made from.
    over: Option<(Arc<Analysis>, Arc<Analysis>)>,
}

impl Sounding {
    fn new(wave: &WaveData, stems: &Arc<Stems>, on: [bool; 4]) -> Sounding {
        let wave = WaveData {
            samples: wave.samples.clone(),
            rate: wave.rate,
            frames: wave.frames.clone(),
            // Against the whole track's levels, so a quiet part stays low.
            max_band: wave.max_band,
            loud_peak: wave.loud_peak,
            parts: Some((stems.clone(), on)),
        };
        Sounding { on, stems: stems.clone(), pieces: 0, at: Instant::now(), wave: Arc::new(wave), waves: None, job: None, over: None }
    }

    /// Take the finished colours, and start on them again when more of the parts are there.
    fn tick(&mut self, ctx: &egui::Context) {
        if let Some(Ok((frames, waves))) = self.job.as_ref().map(|j| j.try_recv()) {
            let w = &self.wave;
            self.wave = Arc::new(WaveData { samples: w.samples.clone(), rate: w.rate, frames, max_band: w.max_band, loud_peak: w.loud_peak, parts: w.parts.clone() });
            (self.waves, self.job, self.over) = (Some(waves), None, None);
        }
        let there = (0..self.stems.pieces()).filter(|&k| self.stems.has(k)).count();
        if self.job.is_some() || there == self.pieces {
            return;
        }
        if self.pieces > 0 && there < self.stems.pieces() && self.at.elapsed() < Duration::from_secs(3) {
            ctx.request_repaint_after(Duration::from_secs(1));
            return;
        }
        (self.pieces, self.at) = (there, Instant::now());
        let (tx, rx) = channel();
        self.job = Some(rx);
        let (wave, ctx) = (self.wave.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(colours(&wave));
            ctx.request_repaint();
        });
    }

    /// `a` with the waveforms of the parts that sound.
    pub fn over(&mut self, a: &Arc<Analysis>) -> Arc<Analysis> {
        let Some(w) = &self.waves else { return a.clone() };
        if let Some((_, over)) = self.over.as_ref().filter(|(of, _)| Arc::ptr_eq(of, a)) {
            return over.clone();
        }
        let mut o = (**a).clone();
        o.detail = w.pwv3.clone();
        o.color_detail = w.pwv5.as_chunks::<2>().0.iter().map(|&b| u16::from_be_bytes(b)).collect();
        // The three bands are stored against their own loudest; back to the whole track's.
        let gain = |k: usize| a.wave_gain.map_or(1.0, |g| f32::from(g[k]) / f32::from(w.pwvc[k].max(1)));
        let gains = [gain(0), gain(1), gain(2)];
        o.three_band = w.pwv7.iter().enumerate().map(|(i, v)| (f32::from(*v) * gains[i % 3]).min(127.0) as u8).collect();
        let o = Arc::new(o);
        self.over = Some((a.clone(), o.clone()));
        o
    }
}

/// The envelope and rekordbox's waveforms of what `w` draws.
fn colours(w: &WaveData) -> (Vec<Frame>, Waves) {
    let n = w.samples.len() / 2;
    std::thread::scope(|s| {
        let frames = s.spawn(|| crate::wave::envelope(n, w.rate, |i| w.at(i)));
        let mut c = WaveCreator::new(w.rate);
        let mut buf = Vec::with_capacity(8_192);
        for from in (0..n).step_by(8_192) {
            buf.clear();
            buf.extend((from..n.min(from + 8_192)).map(|i| w.at(i).map(|x| (x * 32_768.0) as i16)));
            c.push(&buf);
        }
        (frames.join().unwrap_or_default(), c.finish())
    })
}

impl App {
    /// The Layout setting's order now; STEM ISO's part of it is for the controllers too. Without
    /// the display the pads keep Auto's order.
    pub(super) fn stem_order_tick(&mut self) {
        let s = &self.prefs.settings.stems;
        let layout = match s.layout {
            StemLayout::Custom => s.custom_layout,
            _ if self.ctl.manager.as_ref().is_some_and(|m| m.any_named(&DRUMS_FIRST)) => 1,
            _ => crate::stems::layout::DEFAULT,
        };
        self.perf.stem_order = StemOrder::of(layout);
        let c = &e().master.stem_iso_inst_first;
        let first = f64::from(u8::from(self.perf.stem_order.iso_inst_first));
        if c.get() != first {
            e().set(c, first);
        }
    }

    /// STEMS: have deck `i`'s track separated, while the function is on.
    pub(super) fn stems_tick(&mut self, i: usize) {
        let s = &self.prefs.settings.stems;
        if !s.enabled {
            // STEM ISO goes with the function, back to the middle.
            let c = self.perf.decks[i].c();
            for k in c.stem_iso.iter().chain([&c.stem_iso_mode]).chain(&e().master.stem_fx).filter(|k| k.get() != k.default) {
                e().controls.reset(k);
            }
        }
        let track = self.perf.decks[i].player.wave.as_ref().filter(|_| self.stems_setup.ready(s) && self.perf.decks[i].player.is_ready()).map(|w| (w.samples.clone(), w.rate));
        let Some((samples, rate)) = track else {
            if self.perf.decks[i].stems.take().is_some() {
                self.perf.decks[i].player.set_stems(None);
            }
            self.perf.decks[i].sounding = None;
            return;
        };
        let config = s.config();
        let four = s.four;
        let fits = |t: &&Arc<Track>| t.fits(&samples, four, &config);
        if self.perf.decks[i].stems.as_ref().filter(fits).is_none() {
            let t = Arc::new(Track::start(&samples, rate, four, &config, self.ctx.clone()));
            self.perf.decks[i].player.set_stems(Some(t.stems.clone()));
            self.perf.decks[i].stems = Some(t);
            self.perf.decks[i].sounding = None;
        }
        self.sounding_tick(i);
        let d = &self.perf.decks[i];
        if let Some(t) = &d.stems {
            t.stems.playhead.store((d.player.position_s() * f64::from(rate)) as u64, Relaxed);
        }
    }

    /// STEM Waveform Display: deck `i`'s waveform of the parts that sound.
    fn sounding_tick(&mut self, i: usize) {
        let show = self.prefs.settings.stems.waveform;
        let d = &mut self.perf.decks[i];
        let (Some(t), Some(w)) = (&d.stems, &d.player.wave) else { return };
        let c = d.player.controls();
        let mut on: [bool; 4] = std::array::from_fn(|k| !c.stem_mute[k].get_bool());
        if !t.four {
            on[BASS] = on[INST];
        }
        if !show || on == [true; 4] || w.frames.is_empty() {
            d.sounding = None;
            return;
        }
        if d.sounding.as_ref().is_none_or(|s| s.on != on) {
            d.sounding = Some(Sounding::new(w, &t.stems, on));
        }
        if let Some(s) = &mut d.sounding {
            s.tick(&self.ctx);
        }
    }

    /// While ACTIVE CENSOR is on the effects are for every part, as in rekordbox.
    pub(super) fn stem_fx_force(&self) {
        let all = self.prefs.settings.stems.enabled && self.perf.decks.iter().any(|d| d.censor.on);
        let c = &e().master.stem_fx_all;
        if c.get_bool() != all {
            e().set(c, all as u8 as f64);
        }
    }

    /// The STEM FX buttons at the right of FX2 and CFX: two by two, or three in a column
    /// (measured on rekordbox 7). With the FX row hidden they stand in the CFX row, side by side.
    pub(super) fn stem_fx_panel(&self, ui: &mut egui::Ui, r: Rect, u: f32, tall: bool) {
        let four = self.prefs.settings.stems.four;
        let parts = shown(self.perf.stem_order.fx, four);
        let cols = match (tall, four) {
            (true, true) => 2,
            (true, false) => 1,
            (false, _) => parts.len(),
        };
        let wide = if tall { 85.5 } else { 38.0 * parts.len() as f32 + 1.0 };
        let r = Rect::from_min_max(Pos2::new(r.right() - wide * u, r.top()), r.max);
        let p = ui.painter().clone();
        p.rect_filled(Rect::from_min_max(r.min - Vec2::new(1.5 * u, 0.0), r.max), 0.0, Color32::BLACK);
        p.rect_filled(Rect::from_min_max(r.min, r.max - Vec2::new(0.0, 1.0)), 0.0, super::DECK_BG);
        let (gap, edge) = (1.8 * u, 1.8 * u);
        let rows = parts.len().div_ceil(cols);
        let size = Vec2::new((r.width() - 2.0 * edge - gap * (cols - 1) as f32) / cols as f32, (r.height() - 2.0 * edge - gap * (rows - 1) as f32) / rows as f32);
        let all = e().master.stem_fx_all.get_bool();
        for (j, (k, name, color)) in parts.into_iter().enumerate() {
            let at = r.min + Vec2::splat(edge) + Vec2::new((size.x + gap) * (j % cols) as f32, (size.y + gap) * (j / cols) as f32);
            let b = Rect::from_min_size(at, size);
            let resp = ui.interact(b, ui.scope_id().with(name), Sense::click());
            let on = fx_on(k);
            p.rect_filled(b, 1.8 * u, if resp.hovered() && !all { Color32::from_gray(0x28) } else { Color32::BLACK });
            if on {
                p.rect_stroke(b, 1.8 * u, Stroke::new(0.8 * u, color), egui::StrokeKind::Inside);
            }
            p.text(b.center(), egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(7.6 * u), if on { color } else { MUTED });
            if resp.on_hover_text(format!("STEM FX ({name}): the effects are for this part")).clicked() {
                fx_click(k);
            }
        }
    }

    /// A click on part `k` of deck `i`, on its button or its pad.
    pub(super) fn stem_click(&self, i: usize, k: usize) {
        let s = &self.prefs.settings.stems;
        let d = &self.perf.decks[i];
        if !d.player.is_ready() {
            return;
        }
        let c = d.c();
        let mutes: [bool; 4] = std::array::from_fn(|k| c.stem_mute[k].get_bool());
        for (m, v) in c.stem_mute.iter().zip(clicked(mutes, k, s.solo, s.four)) {
            e().set(m, v as u8 as f64);
        }
    }

    /// The question and the progress of getting the STEMS Engine.
    pub(crate) fn stems_window(&mut self, ctx: &egui::Context) {
        self.stems_setup.show(ctx, &mut self.prefs.settings.stems);
    }

    /// The buttons: at the inner end of the left-hand decks' row, mirrored on the right.
    pub(super) fn stem_buttons(&mut self, ui: &mut egui::Ui, row: Rect, i: usize) {
        let s = &self.prefs.settings.stems;
        let (four, solo) = (s.four, s.solo);
        let u = row.height() / ROW;
        let d = &self.perf.decks[i];
        let (error, done) = d.stems.as_ref().map_or((None, 0.0), |t| (t.error(), t.stems.done()));
        let loaded = d.player.is_ready();
        let parts = shown(self.perf.stem_order.active, four);
        let font = egui::FontId::proportional(7.6 * u);
        let p = ui.painter().clone();
        p.rect_filled(Rect::from_min_max(Pos2::new(row.left(), row.bottom() - LINE * u), row.max), 0.0, Color32::BLACK);
        let y = row.center().y - LINE / 2.0 * u;
        // Left-hand decks: the last button near the mixer. Right-hand: the label at the mixer.
        let left = i.is_multiple_of(2);
        let wide = PITCH * (parts.len() - 1) as f32 + BUTTON.x;
        let x0 = if left { row.right() - (5.4 + wide) * u } else { row.left() + 36.5 * u };
        p.text(Pos2::new(x0 - LABEL * u, y), egui::Align2::CENTER_CENTER, if solo { "SOLO" } else { "MUTE" }, font.clone(), LABEL_COLOR);
        // How far the separation is, on the label's outer side.
        let note = if !loaded || d.stems.is_none() {
            String::new()
        } else if let Some(why) = &error {
            // The whole of it is in the buttons' hint.
            why.chars().take(32).collect()
        } else if done < 1.0 {
            match crate::stems::status() {
                Status::Starting => "Starting Stemd…".into(),
                Status::Downloading(p) => format!("Downloading the model: {p}%"),
                _ => format!("{:.0}%", done * 100.0),
            }
        } else {
            String::new()
        };
        let (at, align) = if left { (x0 - (LABEL + 16.0) * u, egui::Align2::RIGHT_CENTER) } else { (x0 + (wide + 6.0) * u, egui::Align2::LEFT_CENTER) };
        p.text(Pos2::new(at, y), align, note, font.clone(), LABEL_COLOR);
        if loaded && d.stems.is_some() && error.is_none() && done < 1.0 {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
        let c = d.c();
        let mutes: [bool; 4] = std::array::from_fn(|k| c.stem_mute[k].get_bool());
        let (mut retry, mut click) = (false, None);
        for (j, (k, name, color)) in parts.into_iter().enumerate() {
            let b = Rect::from_min_size(Pos2::new(x0 + PITCH * j as f32 * u, y - BUTTON.y / 2.0 * u), BUTTON * u);
            let resp = ui.interact(b, ui.scope_id().with(name), Sense::click());
            let usable = loaded && error.is_none();
            // Lit on an empty deck too, as rekordbox's.
            let line = if error.is_none() { color } else { Color32::from_gray(0x38) };
            let muted = mutes[k] && error.is_none();
            p.rect_filled(b, 1.8 * u, if resp.hovered() && usable { Color32::from_gray(0x28) } else { Color32::BLACK });
            if !muted {
                p.rect_stroke(b, 1.8 * u, Stroke::new(0.8 * u, line), egui::StrokeKind::Inside);
            }
            p.text(b.center(), egui::Align2::CENTER_CENTER, name, font.clone(), if muted { MUTED } else { line });
            click = click.or((resp.clicked() && usable).then_some(k));
            if let Some(why) = error.as_ref().filter(|_| loaded) {
                retry |= resp.clicked();
                resp.on_hover_text(format!("{why}. See Preferences > Extensions > STEMS; click to try again."));
            }
        }
        if let Some(k) = click {
            self.stem_click(i, k);
        }
        if retry {
            self.perf.decks[i].stems = None;
        }
    }
}

#[test]
fn stem_clicks_mute_or_solo() {
    let all = [false; 4];
    let only = |k: usize| std::array::from_fn(|j| j != k);
    assert_eq!(clicked(all, VOCAL, false, true), [true, false, false, false]);
    assert_eq!(clicked(clicked(all, VOCAL, false, true), VOCAL, false, true), all);
    // SOLO: one, another one, then all.
    assert_eq!(clicked(all, BASS, true, true), only(BASS));
    assert_eq!(clicked(only(BASS), DRUMS, true, true), only(DRUMS));
    assert_eq!(clicked(only(DRUMS), DRUMS, true, true), all);
    // Three parts: the bass follows the instruments.
    assert_eq!(clicked(all, INST, false, false), [false, true, true, false]);
    assert_eq!(clicked(all, INST, true, false), [true, false, false, true]);
    assert_eq!(clicked([true, false, true, true], INST, true, false), all);
}

#[test]
fn stem_fx_pads_and_buttons() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    crate::audio::init_offline();
    let m = &e().master;
    assert!((0..4).all(fx_on));
    fx_click(BASS);
    assert!(!fx_on(BASS) && fx_on(INST));
    // Forced (ACTIVE CENSOR): every part, clicks do nothing, and the choice comes back.
    e().set(&m.stem_fx_all, 1.0);
    fx_click(VOCAL);
    assert!((0..4).all(fx_on));
    e().set(&m.stem_fx_all, 0.0);
    assert!(!fx_on(BASS) && fx_on(VOCAL));
    fx_click(BASS);
}

#[test]
fn the_waveform_follows_the_parts_that_sound() {
    use rekordcraft_engine::stems::PIECE;
    let n = PIECE * 2;
    let bass = |i: usize| (i as f32 * 0.01).sin() * 0.5;
    let drum = |i: usize| (i as f32 * 0.9).sin() * 0.25;
    let mix: Vec<f32> = (0..n).flat_map(|i| [bass(i) + drum(i); 2]).collect();
    let whole = crate::wave::compute(Arc::new(mix), 44_100);
    let stems = Arc::new(Stems::new(n, true));
    stems.set_scale(1.0 / 32_767.0);
    // Only the first half is separated.
    let part: Vec<i16> = stems.range(0).flat_map(|i| [(bass(i) * 32_767.0) as i16; 2]).collect();
    assert!(stems.set(0, vec![vec![0; PIECE * 2], vec![0; PIECE * 2], part]));

    let only = |k: usize| Sounding::new(&whole, &stems, std::array::from_fn(|j| j == k)).wave;
    let near = |a: f32, b: f32| (a - b).abs() < 0.001;
    let (b, d, v) = (only(BASS), only(DRUMS), only(VOCAL));
    for i in [100, 5_000, PIECE - 1] {
        assert!(near(b.at(i)[0], bass(i)) && near(d.at(i)[0], drum(i)) && near(v.at(i)[0], 0.0));
    }
    // Not separated yet: the whole track.
    assert_eq!(b.at(PIECE + 7), whole.at(PIECE + 7));
    // A short span is read from the parts at once, without waiting for the envelope.
    assert!(near(d.peak(0.5, 0.505), 0.25));

    // The colours: only the bass band is left of the bass, in the half that is separated.
    let sum = |w: &Waves, k: usize| w.pwv7.as_chunks::<3>().0.iter().take(200).map(|c| u32::from(c[k])).sum::<u32>();
    let (lows, highs) = (colours(&b).1, colours(&whole).1);
    assert!(sum(&lows, 0) > 0);
    assert!(sum(&lows, 1) + sum(&lows, 2) < sum(&highs, 1) + sum(&highs, 2));
}

/// Layout: the buttons and the pads follow it, a key for a part does not, and "Do not display"
/// takes the rows away.
#[test]
fn the_layout_orders_the_buttons_and_the_pads() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    fn texts(s: &egui::Shape, v: &mut Vec<(String, Pos2)>) {
        match s {
            egui::Shape::Text(t) => v.push((t.galley.text().to_string(), t.visual_bounding_rect().center())),
            egui::Shape::Vec(l) => l.iter().for_each(|s| texts(s, v)),
            _ => {}
        }
    }
    let mut app = App::test_app();
    app.prefs.settings.stems.enabled = true;
    let ctx = egui::Context::default();
    let drawn = |app: &mut App| {
        app.stem_order_tick();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1383.0, 900.0));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.perf_panel(ui));
        out.textures_delta.clear();
        let mut v = Vec::new();
        out.shapes.iter().for_each(|s| texts(&s.shape, &mut v));
        v
    };
    let names = ["VOCAL", "INST", "BASS", "DRUMS"];
    // ACTIVE STEM's row on deck 1: right of its MUTE.
    let row = |v: &[(String, Pos2)]| -> Vec<String> {
        let mute = v.iter().find(|t| t.0 == "MUTE").expect("the row").1;
        let mut on: Vec<_> = v.iter().filter(|t| names.contains(&t.0.as_str()) && (t.1.y - mute.y).abs() < 2.0 && (0.0..250.0).contains(&(t.1.x - mute.x))).collect();
        on.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
        on.iter().map(|t| t.0.clone()).collect()
    };
    assert_eq!(row(&drawn(&mut app)), ["VOCAL", "INST", "BASS", "DRUMS"]);
    let tall = app.perf_height(1383.0);
    app.prefs.settings.stems.layout = StemLayout::Custom;
    app.prefs.settings.stems.custom_layout = 1;
    assert_eq!(row(&drawn(&mut app)), ["DRUMS", "VOCAL", "INST", "BASS"]);
    assert_eq!(e().master.stem_iso_inst_first.get(), 1.0);
    assert_eq!([0, 1, 4, 5].map(|k| app.stem_at(k)), [DRUMS, VOCAL, DRUMS + 4, VOCAL + 4]);
    // The fifth pad is the effects for the drums; MIDI's FX VOCAL stays the vocal's.
    app.stem_part(0, app.stem_at(4));
    assert!(!fx_on(DRUMS) && fx_on(VOCAL));
    app.stem_part(0, app.stem_at(4));
    app.stem_part(0, VOCAL + 4);
    assert!(fx_on(DRUMS) && !fx_on(VOCAL));
    app.stem_part(0, VOCAL + 4);
    app.prefs.settings.stems.four = false;
    assert_eq!(row(&drawn(&mut app)), ["DRUMS", "VOCAL", "INST"]);
    app.prefs.settings.stems.layout = StemLayout::Hidden;
    let v = drawn(&mut app);
    assert!(!v.iter().any(|t| names.contains(&t.0.as_str()) || t.0 == "STEM"));
    assert!(app.perf_height(1383.0) < tall);
    assert_eq!(e().master.stem_iso_inst_first.get(), 0.0);
}
