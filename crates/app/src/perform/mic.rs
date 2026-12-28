//! The microphone panel, at the left of PERFORMANCE's bottom bar (rekordbox's manual, p. 169).
//! rekordbox shows it with DJ equipment that has a microphone; here an input chosen in
//! Preferences does. The engine has the sound (`rekordcraft_engine::mic`).

use super::{chevron_down, e, flat, hmeter, knob, Look};
use crate::{theme, App};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use rekordcraft_engine::control::{db2ratio, Control};
use rekordcraft_engine::mic::FX;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// How far Level goes, in dB.
pub(crate) const LEVEL: std::ops::RangeInclusive<f32> = -12.0..=24.0;
const REDUCERS: [&str; 2] = ["LIGHT", "HEAVY"];

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MicSettings {
    /// The input by name, empty for the system's default; None: no microphone, no panel.
    pub input: Option<String>,
    /// Its channel, from 0.
    pub channel: u16,
    /// dB.
    pub level: f32,
    /// Talkover Mode and Level.
    pub advanced: bool,
    pub talkover_db: i8,
    // The panel's, but MIC ON: rekordcraft never starts listening on its own.
    eq: [f64; 3],
    fx_on: bool,
    fx: u8,
    fx_level: f64,
    talkover: bool,
    reducer: bool,
    heavy: bool,
}

impl Default for MicSettings {
    fn default() -> Self {
        MicSettings { input: None, channel: 0, level: 0.0, advanced: true, talkover_db: -18, eq: [0.5; 3], fx_on: false, fx: 0, fx_level: 0.5, talkover: false, reducer: false, heavy: false }
    }
}

#[derive(Default)]
pub(super) struct MicUi {
    /// The engine has the settings; from then on the panel's are read from it.
    loaded: bool,
    /// The input that is open, or being opened.
    open: Option<(String, u16)>,
    /// Changed on the panel and not saved yet.
    unsaved: bool,
}

/// An input is being opened or closed: the system may be asking about the microphone.
static BUSY: AtomicBool = AtomicBool::new(false);

fn open(input: Option<(String, u16)>, ctx: egui::Context) {
    // Tests listen to nobody.
    if cfg!(test) {
        return;
    }
    BUSY.store(true, Relaxed);
    std::thread::spawn(move || {
        e().set_mic(input.as_ref().map(|(name, channel)| ((!name.is_empty()).then_some(name.as_str()), *channel)));
        BUSY.store(false, Relaxed);
        ctx.request_repaint();
    });
}

fn set(c: &Control, v: f64) {
    if (c.get() - v).abs() > 1e-9 {
        e().set(c, v);
    }
}

fn bit(on: bool) -> f64 {
    f64::from(u8::from(on))
}

impl App {
    /// Every frame: the settings to the engine and the panel's back, and the input open while
    /// MIC ON is on.
    pub(crate) fn mic_tick(&mut self) {
        if !crate::audio::engine_running() {
            return;
        }
        let m = &e().mic;
        let s = &mut self.prefs.settings.mic;
        if !std::mem::replace(&mut self.perf.mic.loaded, true) {
            for (c, v) in m.eq.iter().zip(s.eq) {
                set(c, v);
            }
            for (c, v) in [(&m.fx_on, bit(s.fx_on)), (&m.fx, f64::from(s.fx)), (&m.fx_level, s.fx_level), (&m.talkover, bit(s.talkover)), (&m.reducer, bit(s.reducer)), (&m.heavy, bit(s.heavy))] {
                set(c, v);
            }
        }
        set(&m.gain, db2ratio(f64::from(s.level)));
        set(&m.advanced, bit(s.advanced));
        set(&m.duck, db2ratio(f64::from(s.talkover_db)));
        let now = MicSettings {
            eq: std::array::from_fn(|k| m.eq[k].get()),
            fx_on: m.fx_on.get_bool(),
            fx: m.fx.get() as u8,
            fx_level: m.fx_level.get(),
            talkover: m.talkover.get_bool(),
            reducer: m.reducer.get_bool(),
            heavy: m.heavy.get_bool(),
            ..s.clone()
        };
        if *s != now {
            *s = now;
            self.perf.mic.unsaved = true;
        }
        if self.perf.mic.unsaved && !self.ctx.input(|i| i.pointer.any_down()) {
            self.perf.mic.unsaved = false;
            self.save_prefs();
        }

        if let Some(why) = e().take_mic_error() {
            self.status = format!("The microphone does not work: {why}");
            set(&m.on, 0.0);
        }
        let s = &self.prefs.settings.mic;
        // An external mixer has its own.
        if !self.performance() || s.input.is_none() || self.external_mixer() {
            set(&m.on, 0.0);
        }
        let want = if m.on.get_bool() { s.input.clone().map(|i| (i, s.channel)) } else { None };
        if want != self.perf.mic.open && !BUSY.load(Relaxed) {
            self.perf.mic.open = want.clone();
            open(want, self.ctx.clone());
        }
        if m.on.get_bool() || m.vu.get() > 0.0 {
            // The meter moves.
            self.ctx.request_repaint();
        }
    }

    /// The panel in the bottom bar `r`; positions are rekordbox's, from its manual's picture.
    pub(super) fn mic_panel(&mut self, ui: &mut egui::Ui, r: Rect, u: f32) {
        if self.prefs.settings.mic.input.is_none() || self.external_mixer() {
            return;
        }
        let m = &e().mic;
        let at = |x: f32, y: f32| Pos2::new(r.left() + x * u, r.center().y + y * u);
        let bx = |x0: f32, x1: f32, h: f32| Rect::from_min_max(at(x0, -h), at(x1, h));
        let lab = egui::FontId::proportional(7.0 * u);
        let dim = Color32::from_gray(0x80);
        let press = |c: &Control| e().set(c, bit(!c.get_bool()));

        // MIC ON and its level.
        let on = m.on.get_bool();
        let resp = ui.interact(bx(12.0, 66.0, 10.0), ui.scope_id().with("mic-on"), Sense::click());
        let col = if on { theme::ACCENT } else if resp.hovered() { Color32::WHITE } else { dim };
        let p = ui.painter();
        p.circle_filled(at(22.0, -3.0), 3.6 * u, col);
        p.line_segment([at(19.6, -0.6), at(14.0, 5.5)], Stroke::new(2.4 * u, col));
        p.text(at(31.0, 0.0), egui::Align2::LEFT_CENTER, "MIC ON", egui::FontId::proportional(8.5 * u), col);
        if resp.on_hover_text("Turns the microphone On/Off").clicked() {
            press(&m.on);
        }
        // From -48 dB to full scale.
        let db = 20.0 * m.vu.get().max(1e-6).log10() as f32;
        hmeter(ui.painter(), bx(72.0, 114.0, 1.2), db / 48.0 + 1.0);

        for (x, c, name, tip) in [
            (133.5, &m.eq[0], "LOW", "Adjusts the low frequency of the microphone audio"),
            (160.0, &m.eq[1], "MID", "Adjusts the mid frequency of the microphone audio"),
            (187.0, &m.eq[2], "HI", "Adjusts the high frequency of the microphone audio"),
            (290.0, &m.fx_level, "FX", "Adjusts MIC FX level"),
        ] {
            knob(ui, at(x, -3.5), 7.0 * u, c, tip);
            ui.painter().text(at(x, 8.5), egui::Align2::CENTER_CENTER, name, lab.clone(), dim);
        }
        for x in [147.0, 173.5, 277.5] {
            ui.painter().text(at(x, -1.0), egui::Align2::CENTER_CENTER, "–", lab.clone(), dim);
        }

        let kind = (m.fx.get() as usize).min(FX.len() - 1);
        if flat(ui, bx(207.0, 258.5, 8.0), ui.scope_id().with("mic-fx"), &[FX[kind]], m.fx_on.get_bool(), Look::Fill, 8.5 * u).on_hover_text("MIC FX On/Off").clicked() {
            press(&m.fx_on);
        }
        if let Some(k) = choose(ui, bx(259.5, 273.0, 8.0), u, "mic-fx-type", "MIC FX: select MIC FX to apply", &FX, kind) {
            e().set(&m.fx, k as f64);
        }

        let r = bx(310.0, 334.0, 10.0);
        let resp = ui.interact(r, ui.scope_id().with("mic-talkover"), Sense::click());
        let col = if m.talkover.get_bool() { theme::ACCENT } else if resp.hovered() { Color32::WHITE } else { dim };
        for (y, t) in [(-3.8, "TALK"), (3.8, "OVER")] {
            ui.painter().text(at(322.0, y), egui::Align2::CENTER_CENTER, t, lab.clone(), col);
        }
        if resp.on_hover_text("TALKOVER: the other sound gets quieter while someone speaks").clicked() {
            press(&m.talkover);
        }

        let heavy = usize::from(m.heavy.get_bool());
        if flat(ui, bx(345.0, 396.5, 8.0), ui.scope_id().with("mic-reducer"), &[REDUCERS[heavy]], m.reducer.get_bool(), Look::Fill, 8.5 * u).on_hover_text("FEEDBACK REDUCER ON/OFF: reduces feedback from the microphone").clicked() {
            press(&m.reducer);
        }
        let types = REDUCERS.map(|t| format!("{t} - FEEDBACK REDUCER"));
        let types = [types[0].as_str(), types[1].as_str()];
        if let Some(k) = choose(ui, bx(397.5, 411.0, 8.0), u, "mic-reducer-type", "LIGHT keeps the sound better, for singing. HEAVY cuts more, for speech.", &types, heavy) {
            e().set(&m.heavy, k as f64);
        }
    }
}

/// The ⌄ beside a button and its menu; what was picked.
fn choose(ui: &mut egui::Ui, r: Rect, u: f32, id: &str, tip: &str, names: &[&str], now: usize) -> Option<usize> {
    let resp = flat(ui, r, ui.scope_id().with(id), &[], false, Look::Fill, 8.0 * u);
    chevron_down(ui.painter(), r.center() + Vec2::new(0.0, 0.5 * u), 3.0 * u, Color32::WHITE);
    let resp = resp.on_hover_text(tip);
    let mut pick = None;
    egui::Popup::menu(&resp).show(|ui| {
        theme::rb_menu_style(ui);
        for (k, name) in names.iter().enumerate() {
            if theme::menu_tick(ui, k == now, true, name) {
                pick = Some(k);
                ui.close();
            }
        }
    });
    pick
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::perform::Mode;

    /// The bottom bar 1383 points wide, so a unit is a point.
    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) -> Vec<String> {
        app.mic_tick();
        let r = Rect::from_min_size(Pos2::ZERO, Vec2::new(1383.0, 30.0));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1383.0, 300.0))), events, ..Default::default() }, |ui| app.mic_panel(ui, r, 1.0));
        out.textures_delta.clear();
        out.shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.text().to_string()) } else { None }).collect()
    }

    fn click(app: &mut App, ctx: &egui::Context, pos: Pos2) -> Vec<String> {
        let b = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(app, ctx, vec![egui::Event::PointerMoved(pos)]);
        frame(app, ctx, vec![b(true)]);
        frame(app, ctx, vec![b(false)]);
        frame(app, ctx, vec![])
    }

    #[test]
    fn the_panel_is_there_with_an_input_and_keeps_its_settings() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        crate::audio::init_offline();
        let (mut app, ctx) = (App::test_app(), egui::Context::default());
        app.set_mode(Mode::Performance);
        let m = &e().mic;
        assert!(frame(&mut app, &ctx, vec![]).is_empty(), "no input, no panel");
        // A controller cannot turn on what is not there.
        e().set(&m.on, 1.0);
        frame(&mut app, &ctx, vec![]);
        assert!(!m.on.get_bool() && app.perf.mic.open.is_none());

        app.prefs.settings.mic = MicSettings { input: Some(String::new()), channel: 1, level: 6.0, talkover_db: -6, advanced: false, ..Default::default() };
        let texts = frame(&mut app, &ctx, vec![]);
        for t in ["MIC ON", "LOW", "MID", "HI", "ECHO", "FX", "TALK", "OVER", "LIGHT"] {
            assert!(texts.iter().any(|x| x == t), "{t}: {texts:?}");
        }
        assert!((m.gain.get() - 2.0).abs() < 0.01 && (m.duck.get() - 0.5).abs() < 0.01 && !m.advanced.get_bool());
        assert_eq!(app.perf.mic.open, None, "not before MIC ON");
        for x in [40.0, 230.0, 322.0, 370.0] {
            click(&mut app, &ctx, Pos2::new(x, 15.0));
        }
        assert_eq!(app.perf.mic.open, Some((String::new(), 1)));
        // PITCH and HEAVY from their menus.
        for (x, name, control) in [(266.0, "PITCH", &m.fx), (404.0, "HEAVY - FEEDBACK REDUCER", &m.heavy)] {
            let menu = click(&mut app, &ctx, Pos2::new(x, 15.0));
            assert!(menu.iter().any(|t| t == name), "{menu:?}");
            for y in (30..140).step_by(6) {
                if control.get() < 0.5 {
                    click(&mut app, &ctx, Pos2::new(x + 12.0, y as f32));
                    if control.get() < 0.5 {
                        click(&mut app, &ctx, Pos2::new(x, 15.0));
                    }
                }
            }
            assert!(control.get() > 0.5, "{name}");
        }
        e().set(&m.fx, 2.0);
        frame(&mut app, &ctx, vec![]);
        let s = app.prefs.settings.mic.clone();
        assert!(s.fx_on && s.fx == 2 && s.talkover && s.reducer && s.heavy);

        // Saved and read, without MIC ON; EXPORT has no microphone.
        let back: MicSettings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(back == s);
        app.set_mode(Mode::Export);
        app.mic_tick();
        assert!(!m.on.get_bool() && app.perf.mic.open.is_none());
        app.perf.mic.loaded = false;
        app.prefs.settings.mic = Default::default();
        app.mic_tick();
        assert!(!m.fx_on.get_bool() && !m.heavy.get_bool() && !m.reducer.get_bool() && m.fx.get() == 0.0);
    }
}
