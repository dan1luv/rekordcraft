//! ACTIVE STEM: the VOCAL / INST / BASS / DRUMS buttons under a deck's overview, and the
//! separation of the loaded track behind them (`crate::stems`).

use super::e;
use crate::stems::{Status, Track};
use crate::App;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use rekordcraft_engine::stems::{BASS, DRUMS, INST, VOCAL};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;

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

impl App {
    /// STEMS: have deck `i`'s track separated, while the function is on.
    pub(super) fn stems_tick(&mut self, i: usize) {
        let s = &self.prefs.settings.stems;
        if !s.enabled {
            // STEM ISO goes with the function, back to the middle.
            let c = self.perf.decks[i].c();
            for k in c.stem_iso.iter().chain([&c.stem_iso_mode]).filter(|k| k.get() != k.default) {
                e().controls.reset(k);
            }
        }
        let track = self.perf.decks[i].player.wave.as_ref().filter(|_| self.stems_setup.ready(s) && self.perf.decks[i].player.is_ready()).map(|w| (w.samples.clone(), w.rate));
        let Some((samples, rate)) = track else {
            if self.perf.decks[i].stems.take().is_some() {
                self.perf.decks[i].player.set_stems(None);
            }
            return;
        };
        let config = s.config();
        let four = s.four;
        let fits = |t: &&Arc<Track>| t.fits(&samples, four, &config);
        if self.perf.decks[i].stems.as_ref().filter(fits).is_none() {
            let t = Arc::new(Track::start(&samples, rate, four, &config, self.ctx.clone()));
            self.perf.decks[i].player.set_stems(Some(t.stems.clone()));
            self.perf.decks[i].stems = Some(t);
        }
        let d = &self.perf.decks[i];
        if let Some(t) = &d.stems {
            t.stems.playhead.store((d.player.position_s() * f64::from(rate)) as u64, Relaxed);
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
        let parts: Vec<_> = PARTS.into_iter().filter(|p| four || p.0 != BASS).collect();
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
