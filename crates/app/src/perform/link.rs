//! Ableton Link in PERFORMANCE: the LINK button of the top bar, its small window (the
//! "subscreen"), and what does not go together with it. The engine has the rest
//! (`rekordcraft_engine::link`).

use super::{e, Mode};
use crate::{theme, App};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Vec2};

/// The phase is shown over this many beats.
const BAR: f64 = 4.0;
/// + and − of the window, held: again after, and then every (seconds).
const REPEAT: (f64, f64) = (0.5, 0.05);

/// What cannot be while Link is on, or keeps it from turning on, and is asked about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ask {
    /// Link on: Automix would stop.
    On,
    /// Automix: Link would go off.
    Automix,
    /// Another mode: the same.
    Leave(Mode),
}

#[derive(Default)]
pub(super) struct LinkUi {
    /// The small window is shown (while Link is on).
    panel: bool,
    pub ask: Option<Ask>,
    /// The BPM being typed.
    edit: Option<String>,
    taps: Vec<f64>,
}

fn button_text(peers: u32) -> String {
    match peers {
        0 => "LINK".into(),
        1 => "1 LINK".into(),
        2..=99 => format!("{peers} LINKS"),
        _ => "99+ LINKS".into(),
    }
}

/// The next tenth of a BPM up or down.
fn step_bpm(bpm: f64, steps: i32) -> f64 {
    let tenths = bpm * 10.0;
    // On the way to it, as rekordbox: 120.04 goes up to 120.1.
    let from = if (tenths - tenths.round()).abs() < 0.01 {
        tenths.round()
    } else if steps > 0 {
        tenths.floor()
    } else {
        tenths.ceil()
    };
    (from + f64::from(steps)) / 10.0
}

impl App {
    pub(crate) fn link_on(&self) -> bool {
        e().link.on()
    }

    /// The LINK button, or its key.
    pub(crate) fn link_toggle(&mut self) {
        if self.link_on() {
            self.link_off();
        } else if self.automix_on() {
            self.perf.link.ask = Some(Ask::On);
        } else if self.performance() {
            self.mpl_close();
            e().link.set_start_stop(self.prefs.settings.controller.link_start_stop);
            e().link.set_on(true);
            self.perf.link.panel = self.prefs.settings.controller.link_panel;
        }
    }

    pub(super) fn link_off(&mut self) {
        e().link.set_on(false);
        self.perf.link.edit = None;
    }

    /// Leave PERFORMANCE; with Link on only after asking.
    pub(super) fn ask_mode(&mut self, m: Mode) {
        if self.link_on() && m != self.prefs.mode {
            self.perf.link.ask = Some(Ask::Leave(m));
        } else {
            self.set_mode(m);
        }
    }

    pub(super) fn link_tick(&mut self, ctx: &egui::Context) {
        e().link.set_start_stop(self.prefs.settings.controller.link_start_stop);
        if self.link_on() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
    }

    /// Whether deck `i` takes its tempo from Link.
    pub(super) fn follows_link(&self, i: usize) -> bool {
        self.link_on() && self.perf.decks[i].c().p.sync_enabled.get_bool()
    }

    /// Deck `i`'s tempo against Link's: 1, or 2 or ½ with SYNC RATE.
    fn link_ratio(&self, i: usize) -> f64 {
        let r = self.perf.decks[i].c().bpm.get() / e().link.bpm();
        if r > 0.0 { r.log2().round().clamp(-1.0, 1.0).exp2() } else { 1.0 }
    }

    /// Deck `i`'s tempo to change from.
    pub(super) fn deck_bpm(&self, i: usize) -> f64 {
        // Link's own: the deck gets there a moment later.
        if self.follows_link(i) { e().link.bpm() * self.link_ratio(i) } else { self.perf.decks[i].c().bpm.get() }
    }

    /// Set deck `i`'s tempo by hand; that of a deck on LINK is everybody's.
    pub(super) fn set_deck_bpm(&mut self, i: usize, bpm: f64) {
        if self.follows_link(i) {
            e().link.set_bpm(bpm / self.link_ratio(i));
        } else {
            e().set(&self.perf.decks[i].c().bpm, bpm);
        }
    }

    pub(super) fn reset_tempo(&mut self, i: usize) {
        if self.follows_link(i) {
            self.status = "Invalid operation. TEMPO RESET cannot be operated on decks with Ableton Link enabled.".into();
        } else {
            e().controls.reset(&self.perf.decks[i].c().rate);
        }
    }

    /// + and − of the window, a key or a controller, by tenths of a BPM.
    pub(crate) fn link_step(&mut self, steps: i32) {
        if self.link_on() {
            e().link.set_bpm(step_bpm(e().link.bpm(), steps));
        }
    }

    pub(crate) fn link_tap(&mut self) {
        if !self.link_on() {
            return;
        }
        let now = self.ctx.input(|i| i.time);
        if let Some(bpm) = crate::deck::tap_tempo(&mut self.perf.link.taps, now) {
            e().link.set_bpm((bpm * 100.0).round() / 100.0);
        }
    }

    /// The top bar's button: click on and off, right-click for the window.
    pub(super) fn link_button(&mut self, ui: &mut egui::Ui) {
        let on = self.link_on();
        let text = button_text(e().link.peers());
        let g = ui.fonts_mut(|f| f.layout_no_wrap(text, theme::bold(14.0), if on { Color32::WHITE } else { theme::TEXT }));
        let (r, _) = ui.allocate_exact_size(Vec2::new(g.size().x + 4.0, 24.0), Sense::hover());
        let resp = ui.interact(r, egui::Id::unique("ableton-link"), Sense::click());
        ui.painter().galley(r.center() - g.size() / 2.0, g, theme::TEXT);
        meter(ui, Rect::from_min_size(Pos2::new(r.left(), r.bottom() - 2.0), Vec2::new(r.width(), 2.0)), on);
        let resp = resp.on_hover_text(if on { "When Ableton Link is enabled, right-click to show/hide the Ableton Link subscreen." } else { "Enable/disable Ableton Link." });
        if resp.clicked() {
            self.link_toggle();
        }
        let shown = on && self.perf.link.panel;
        let mut to = None;
        egui::Popup::context_menu(&resp).show(|ui| {
            theme::rb_menu_style(ui);
            for (label, show) in [("Show Ableton Link subscreen", true), ("Hide Ableton Link subscreen", false)] {
                if ui.add_enabled(on && shown != show, egui::Button::new(label)).clicked() {
                    to = Some(show);
                    ui.close();
                }
            }
        });
        if let Some(show) = to {
            self.perf.link.panel = show;
        }
        if self.link_on() && self.perf.link.panel {
            self.link_panel(ui.ctx(), r.left_bottom() + Vec2::new(0.0, 8.0));
        }
    }

    /// The small window: the others, the tempo, the beat, TAP, + and −. It can be dragged.
    fn link_panel(&mut self, ctx: &egui::Context, at: Pos2) {
        egui::Area::new(egui::Id::unique("ableton-link-panel")).default_pos(at).order(egui::Order::Foreground).movable(true).constrain(true).show(ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::new(200.0, 180.0), Sense::hover());
            let part = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(r.min + Vec2::new(x, y), Vec2::new(w, h));
            let p = ui.painter();
            p.rect_filled(r, 4.0, Color32::from_gray(0x1c));
            p.rect_stroke(r, 4.0, egui::Stroke::new(1.0, Color32::from_gray(0x58)), egui::StrokeKind::Inside);
            let peers = e().link.peers();
            p.text(part(20.0, 0.0, 160.0, 42.0).center(), egui::Align2::CENTER_CENTER, format!("{peers} Link{}", if peers == 1 { "" } else { "s" }), egui::FontId::proportional(16.0), theme::TEXT);
            self.link_bpm(ui, part(20.0, 42.0, 160.0, 60.0));
            meter(ui, part(50.0, 102.0, 100.0, 3.0), true);
            let button = |ui: &mut egui::Ui, r: Rect, label: &str| {
                let resp = ui.interact(r, ui.scope_id().with(label), Sense::click_and_drag());
                let fill = if resp.is_pointer_button_down_on() { 0x60 } else if resp.hovered() { 0x48 } else { 0x33 };
                ui.painter().rect_filled(r, 2.0, Color32::from_gray(fill));
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, label, theme::bold(13.0), Color32::WHITE);
                resp
            };
            // On the press: a tap is when the finger comes down.
            let tap = button(ui, part(20.0, 141.0, 105.0, 20.0), "TAP");
            if tap.contains_pointer() && ui.input(|i| i.pointer.primary_pressed()) {
                self.link_tap();
            }
            for (x, label, step) in [(135.0, "+", 1), (160.0, "−", -1)] {
                let resp = button(ui, part(x, 141.0, 20.0, 20.0), label);
                let id = resp.id.with("again");
                let now = ui.input(|i| i.time);
                let again = ui.data(|d| d.get_temp::<f64>(id));
                if resp.is_pointer_button_down_on() || (resp.clicked() && again.is_none()) {
                    if again.is_none_or(|t| now >= t) {
                        self.link_step(step);
                        let wait = if again.is_none() { REPEAT.0 } else { REPEAT.1 };
                        ui.data_mut(|d| d.insert_temp(id, now + wait));
                    }
                } else {
                    ui.data_mut(|d| d.remove::<f64>(id));
                }
            }
        });
    }

    /// The tempo: dragged up or down, turned with the wheel, or typed after a double-click.
    fn link_bpm(&mut self, ui: &mut egui::Ui, r: Rect) {
        let font = egui::FontId::proportional(44.0);
        if let Some(text) = &mut self.perf.link.edit {
            let resp = ui.put(r, egui::TextEdit::singleline(text).font(font).align(egui::Align2::CENTER_CENTER));
            if resp.lost_focus() {
                let text = self.perf.link.edit.take().unwrap_or_default();
                let bpm = text.trim().replace(',', ".").parse::<f64>().ok().filter(|b| b.is_finite());
                if let Some(bpm) = bpm.filter(|_| !ui.input(|i| i.key_pressed(egui::Key::Escape))) {
                    e().link.set_bpm((bpm * 100.0).round() / 100.0);
                }
            } else {
                resp.request_focus();
            }
            return;
        }
        let bpm = e().link.bpm();
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, format!("{bpm:.2}"), font, Color32::WHITE);
        let resp = ui.interact(r, ui.scope_id().with("bpm"), Sense::click_and_drag());
        let id = resp.id.with("moved");
        let mut moved = 0.0;
        if resp.dragged() {
            moved = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0) - resp.drag_delta().y;
        } else if resp.hovered() {
            moved = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0) + ui.input(|i| i.smooth_scroll_delta().y);
        }
        // Three points are a tenth.
        let steps = (moved / 3.0).trunc();
        ui.data_mut(|d| d.insert_temp(id, moved - steps * 3.0));
        if steps != 0.0 {
            self.link_step(steps as i32);
        }
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
        if resp.double_clicked() {
            self.perf.link.edit = Some(format!("{bpm:.2}"));
        }
    }

    /// The questions about Link.
    pub(crate) fn link_windows(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.perf.link.ask else { return };
        let text = match ask {
            Ask::On => "You cannot enable Ableton Link during Automix.\nStop Automix?",
            Ask::Automix => "You cannot start Automix while Ableton Link is enabled.\nDisable Ableton Link?",
            Ask::Leave(_) => "You cannot switch out of PERFORMANCE mode while Ableton Link is enabled.\nDisable Ableton Link?",
        };
        let mut answer = None;
        egui::Window::new("Ableton Link").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label(text);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (label, yes) in [("OK", true), ("Cancel", false)] {
                    if ui.button(label).clicked() {
                        answer = Some(yes);
                    }
                }
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            answer = Some(false);
        }
        if let Some(yes) = answer {
            self.link_answer(yes);
        }
    }

    fn link_answer(&mut self, yes: bool) {
        let Some(ask) = self.perf.link.ask.take().filter(|_| yes) else { return };
        match ask {
            Ask::On => {
                self.automix_stop();
                self.link_toggle();
            }
            Ask::Automix => {
                self.link_off();
                self.automix_start();
            }
            Ask::Leave(m) => {
                self.link_off();
                self.set_mode(m);
            }
        }
    }
}

/// Where the session is in the bar, filled from the left; grey alone while Link is off.
fn meter(ui: &egui::Ui, r: Rect, on: bool) {
    ui.painter().rect_filled(r, 0.0, Color32::from_gray(0x50));
    if on {
        let w = r.width() * e().link.phase(BAR) as f32;
        ui.painter().rect_filled(Rect::from_min_size(r.min, Vec2::new(w, r.height())), 0.0, theme::ACCENT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_core::library::Library;

    /// Without the network: the tests must not join a session where they run.
    struct On;
    impl On {
        fn at(bpm: f64) -> On {
            e().link.pretend(bpm);
            On
        }
    }
    impl Drop for On {
        fn drop(&mut self) {
            e().link.set_on(false);
            for n in 1..=4 {
                e().set(&e().deck(rekordcraft_engine::Channel::Deck(n)).p.sync_enabled, 0.0);
            }
        }
    }

    fn app(dir: &std::path::Path) -> App {
        let mut app = App::test_app();
        app.lib = Library::open(dir).unwrap();
        app
    }

    #[test]
    fn tenths_and_the_buttons_text() {
        for (from, steps, to) in [(120.0, 1, 120.1), (120.0, -1, 119.9), (120.04, 1, 120.1), (120.04, -1, 120.0), (99.95, 3, 100.2)] {
            assert!((step_bpm(from, steps) - to).abs() < 1e-9, "{from} {steps}: {}", step_bpm(from, steps));
        }
        assert_eq!([0, 1, 2, 99, 100].map(button_text), ["LINK", "1 LINK", "2 LINKS", "99 LINKS", "99+ LINKS"]);
    }

    #[test]
    fn what_does_not_go_with_link_is_asked_about() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let _on = On::at(120.0);
        // Leaving PERFORMANCE: not without asking, and Link goes off with a yes.
        app.ask_mode(Mode::Export);
        assert!(app.performance() && app.perf.link.ask == Some(Ask::Leave(Mode::Export)));
        app.link_answer(false);
        assert!(app.performance() && app.link_on() && app.perf.link.ask.is_none());
        app.ask_mode(Mode::Export);
        app.link_answer(true);
        assert!(!app.performance() && !app.link_on());
        app.set_mode(Mode::Performance);
        // MIX POINT LINK's panel stays away.
        e().link.pretend(120.0);
        app.prefs.perf_show_mpl = false;
        app.prefs.settings.mpl.enable = true;
        app.mpl_show();
        assert!(!app.prefs.perf_show_mpl && app.status.contains("while Ableton Link is operating"), "{}", app.status);
        // The keys: a tenth, and off.
        app.link_step(1);
        assert!((e().link.bpm() - 120.1).abs() < 1e-9);
        app.link_toggle();
        assert!(!app.link_on());
    }

    #[test]
    fn the_tempo_of_a_deck_on_link_is_links() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let _on = On::at(120.0);
        let c = app.perf.decks[0].c();
        c.bpm.publish(120.0);
        c.p.sync_enabled.publish(1.0);
        app.set_deck_bpm(0, 125.0);
        assert!((e().link.bpm() - 125.0).abs() < 1e-9 && (app.deck_bpm(0) - 125.0).abs() < 1e-9);
        // At half the tempo with SYNC RATE.
        app.perf.decks[0].c().bpm.publish(62.0);
        app.set_deck_bpm(0, 65.0);
        assert!((e().link.bpm() - 130.0).abs() < 1e-9);
        app.reset_tempo(0);
        assert!(app.status.contains("TEMPO RESET"));
        // One that is not on LINK keeps its own.
        app.perf.decks[0].c().p.sync_enabled.publish(0.0);
        app.perf.decks[0].c().bpm.publish(100.0);
        assert!((app.deck_bpm(0) - 100.0).abs() < 1e-9);
    }

    /// The button and the window on screen: + in the window.
    #[test]
    fn the_window_changes_the_tempo() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let _on = On::at(120.0);
        app.perf.link.panel = true;
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 500.0));
        let mut frame = |t: f64, events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
            ctx.run_ui(input, |ui| app.link_button(ui)).textures_delta.clear();
            ctx.memory(|m| m.area_rect(egui::Id::unique("ableton-link-panel")))
        };
        frame(0.0, vec![]);
        let r = frame(0.1, vec![]).expect("shown");
        assert_eq!(r.size(), Vec2::new(200.0, 180.0));
        let plus = r.min + Vec2::new(145.0, 151.0);
        let button = |pressed| egui::Event::PointerButton { pos: plus, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(0.2, vec![egui::Event::PointerMoved(plus)]);
        frame(0.3, vec![button(true)]);
        assert!((e().link.bpm() - 120.1).abs() < 1e-9, "{}", e().link.bpm());
        frame(0.5, vec![]);
        frame(0.85, vec![]);
        frame(0.95, vec![]);
        frame(1.0, vec![button(false)]);
        frame(1.1, vec![]);
        assert!((e().link.bpm() - 120.3).abs() < 1e-9, "{}", e().link.bpm());
    }
}
