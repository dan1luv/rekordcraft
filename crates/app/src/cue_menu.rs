//! The colour and the comment of a single cue, as rekordbox edits them: a hot cue's right-click
//! menu ("Add comments", sixteen colours, Reset) and the eight colours behind the ball in front
//! of a memory cue.

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use rekordcraft_core::{anlz::Cue, cue_color::PICKER};

use crate::{browser::COLOR_NAMES, theme, waveform, App};

/// What was picked in a cue's menu.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum CueEdit {
    /// The cue's colour; 0 takes it off.
    Color(u8),
    Comment,
}

/// A comment being written: where (one panel at a time), whose, and the text so far.
pub struct CueText {
    place: egui::Id,
    track: u32,
    cue: (u32, u32),
    text: String,
    /// The field has asked for the keyboard (once: it lets go when done).
    focused: bool,
}

/// The colour squares' side and the gap between them, rekordbox's.
const SQUARE: f32 = 18.0;
const GAP: f32 = 6.0;

/// A hot cue's menu.
pub fn hot_menu(ui: &mut egui::Ui, cue: &Cue) -> Option<CueEdit> {
    theme::rb_menu_style(ui);
    let mut pick = None;
    if ui.button("Add comments").clicked() {
        pick = Some(CueEdit::Comment);
    }
    ui.separator();
    let side = 4.0 * SQUARE + 5.0 * GAP;
    let (all, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    for (k, n) in PICKER.into_iter().enumerate() {
        let at = Vec2::new((k % 4) as f32, (k / 4) as f32) * (SQUARE + GAP) + Vec2::splat(GAP);
        let r = Rect::from_min_size(all.min + at, Vec2::splat(SQUARE));
        let resp = ui.interact(r, ui.scope_id().with(("cue-color", n)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, cue.color == n, format!("Colour {}", k + 1)));
        let p = ui.painter();
        p.rect_filled(r, 0.0, waveform::table_color(n).unwrap_or(Color32::BLACK));
        if cue.color == n {
            let (c, st) = (r.center(), Stroke::new(2.0, Color32::WHITE));
            p.line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(-1.5, 4.0)], st);
            p.line_segment([c + Vec2::new(-1.5, 4.0), c + Vec2::new(5.0, -4.5)], st);
        }
        if resp.hovered() {
            p.rect_stroke(r.expand(2.0), 0.0, Stroke::new(1.0, Color32::WHITE), egui::StrokeKind::Inside);
        }
        if resp.clicked() {
            pick = Some(CueEdit::Color(n));
        }
    }
    if ui.add_enabled(cue.color > 0, egui::Button::new("Reset")).clicked() {
        pick = Some(CueEdit::Color(0));
    }
    if pick.is_some() {
        ui.close();
    }
    pick
}

/// The ball of a memory cue's colour, a grey ring without one; a click opens the colours.
pub fn memory_ball(ui: &mut egui::Ui, at: Pos2, radius: f32, salt: impl std::hash::Hash + std::fmt::Debug, color: u8) -> Option<CueEdit> {
    let r = Rect::from_center_size(at, Vec2::splat(radius * 2.0 + 6.0));
    let resp = ui.interact(r, ui.scope_id().with(salt), Sense::click()).on_hover_text("Change the color of the Cue marker");
    ball(ui.painter(), at, radius, color, resp.hovered());
    let mut pick = None;
    egui::Popup::menu(&resp).show(|ui| {
        theme::rb_menu_style(ui);
        for (n, name) in (1u8..).zip(COLOR_NAMES) {
            // Room for the ball before the name.
            let b = ui.button(format!("      {name}"));
            ball(ui.painter(), Pos2::new(b.rect.left() + 12.0, b.rect.center().y), 4.0, n, false);
            if b.clicked() {
                pick = Some(CueEdit::Color(n));
            }
        }
        if ui.button("      No Color").clicked() {
            pick = Some(CueEdit::Color(0));
        }
    });
    pick
}

fn ball(p: &egui::Painter, at: Pos2, radius: f32, color: u8, lit: bool) {
    if color > 0 {
        p.circle_filled(at, radius, theme::track_color(color));
    }
    if color == 0 || lit {
        p.circle_stroke(at, radius, Stroke::new(1.0, Color32::from_gray(if lit { 0xff } else { 0x70 })));
    }
}

impl App {
    /// Do what was picked in the menu of `cue`, a cue of `track`. A comment is then written
    /// in the panel `place`, by [`App::cue_comment`].
    pub(crate) fn edit_cue(&mut self, place: egui::Id, track: Option<u32>, cue: &Cue, edit: CueEdit) {
        let Some(track) = track else { return };
        match edit {
            CueEdit::Color(color) => self.change_cue(track, (cue.hot_cue, cue.time_ms), |c| c.color = color),
            CueEdit::Comment => self.cue_text = Some(CueText { place, track, cue: (cue.hot_cue, cue.time_ms), text: cue.comment.clone(), focused: false }),
        }
    }

    fn change_cue(&mut self, track: u32, (hot, at): (u32, u32), f: impl FnOnce(&mut Cue)) {
        if let Some(c) = self.lib.track_mut(track).and_then(|t| t.cues.iter_mut().find(|c| (c.hot_cue, c.time_ms) == (hot, at))) {
            f(c);
            self.save();
        }
    }

    /// Whether the comment of this cue is being written in this panel.
    pub(crate) fn writing_cue(&self, place: egui::Id, track: Option<u32>, cue: &Cue) -> bool {
        self.cue_text.as_ref().is_some_and(|e| e.place == place && Some(e.track) == track && e.cue == (cue.hot_cue, cue.time_ms))
    }

    /// The field for the comment [`App::writing_cue`] speaks of: Enter or a click elsewhere
    /// keeps the text, Escape drops it.
    pub(crate) fn cue_comment(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let Some(e) = self.cue_text.as_mut() else { return };
        let font = egui::FontId::proportional((rect.height() * 0.6).clamp(9.0, 15.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        child.spacing_mut().interact_size.y = 0.0;
        let field = child.add_sized(
            rect.size(),
            egui::TextEdit::singleline(&mut e.text).font(font).margin(egui::Margin::symmetric(4, 0)).align(egui::Align2::LEFT_CENTER).hint_text("Add comments").background_color(Color32::BLACK),
        );
        if !std::mem::replace(&mut e.focused, true) {
            field.request_focus();
        } else if field.lost_focus() || !field.has_focus() {
            let keep = !ui.input(|i| i.key_pressed(egui::Key::Escape));
            if let Some(e) = self.cue_text.take().filter(|_| keep) {
                self.change_cue(e.track, e.cue, |c| c.comment = e.text.trim().to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_core::library::Track;

    /// One panel in a window, driven by the mouse and keys; a step's texts and where they are.
    struct Bench {
        app: App,
        /// The library is saved here, not in the working directory.
        _dir: tempfile::TempDir,
        ctx: egui::Context,
        time: f64,
        draw: fn(&mut App, &mut egui::Ui),
    }

    impl Bench {
        fn new(draw: fn(&mut App, &mut egui::Ui)) -> Bench {
            let mut app = App::test_app();
            let dir = tempfile::tempdir().unwrap();
            app.lib = rekordcraft_core::library::Library::open(dir.path()).unwrap();
            let cues = vec![Cue::point(1, 1000), Cue { loop_end_ms: Some(4000), ..Cue::point(2, 2000) }, Cue::point(0, 3000)];
            app.lib.tracks = vec![Track { id: 1, title: "T".into(), cues, ..Default::default() }];
            let ctx = egui::Context::default();
            theme::apply(&ctx);
            let mut b = Bench { app, _dir: dir, ctx, time: 0.0, draw };
            b.step(vec![]);
            b.step(vec![]);
            b
        }

        fn step(&mut self, events: Vec<egui::Event>) -> Vec<(String, Pos2)> {
            fn texts(s: &egui::Shape, v: &mut Vec<(String, Pos2)>) {
                match s {
                    egui::Shape::Text(t) => v.push((t.galley.text().trim().to_string(), t.visual_bounding_rect().center())),
                    egui::Shape::Vec(l) => l.iter().for_each(|s| texts(s, v)),
                    _ => {}
                }
            }
            self.time += 0.05;
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1383.0, 900.0));
            let input = egui::RawInput { screen_rect: Some(screen), time: Some(self.time), events, ..Default::default() };
            let (app, draw) = (&mut self.app, self.draw);
            let mut out = self.ctx.run_ui(input, |ui| draw(app, ui));
            out.textures_delta.clear();
            let mut v = Vec::new();
            out.shapes.iter().for_each(|s| texts(&s.shape, &mut v));
            v
        }

        fn click(&mut self, pos: Pos2, button: egui::PointerButton) {
            // Apart from the click before, so that two are not a double click.
            self.time += 1.0;
            let press = |pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() };
            self.step(vec![egui::Event::PointerMoved(pos)]);
            self.step(vec![press(true)]);
            self.step(vec![press(false)]);
            self.step(vec![]);
        }

        fn at(&mut self, text: &str) -> Pos2 {
            let all = self.step(vec![]);
            all.iter().find(|t| t.0 == text).unwrap_or_else(|| panic!("no {text} in {all:?}")).1
        }

        fn cue(&self, hot: u32) -> Cue {
            self.app.lib.track(1).unwrap().cues.iter().find(|c| c.hot_cue == hot).unwrap().clone()
        }

        fn write(&mut self, text: &str) {
            self.step(vec![]);
            self.step(vec![egui::Event::Text(text.into())]);
            let key = |pressed| egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
            self.step(vec![key(true)]);
            self.step(vec![key(false)]);
        }

        /// The first colour of the open menu: under "Add comments", at the left.
        fn first_color(&mut self) -> Pos2 {
            let reset = self.at("Reset");
            let rows = 4.0 * SQUARE + 5.0 * GAP;
            let left = self.at("Add comments").x.min(reset.x);
            let all = Vec2::new(left, reset.y - rows);
            // Found by its hover: the square's place depends on the menu's margins.
            Pos2::new(all.x, all.y)
        }
    }

    use egui::PointerButton::{Primary, Secondary};

    #[test]
    fn a_hot_cues_menu_sets_and_resets_its_colour_and_comment() {
        let mut b = Bench::new(|app, ui| {
            let cue = app.lib.track(1).unwrap().cues[0].clone();
            let place = egui::Id::unique("test");
            let (r, resp) = ui.allocate_exact_size(Vec2::new(200.0, 30.0), Sense::click());
            let mut edit = None;
            resp.context_menu(|ui| edit = hot_menu(ui, &cue));
            if let Some(e) = edit {
                app.edit_cue(place, Some(1), &cue, e);
            }
            if app.writing_cue(place, Some(1), &cue) {
                app.cue_comment(ui, r);
            }
        });
        let pad = Pos2::new(100.0, 15.0);
        b.click(pad, Secondary);
        let square = b.first_color();
        b.click(square, Primary);
        let color = b.cue(1).color;
        assert!(PICKER.contains(&color), "a colour of the menu, not {color}");
        b.click(pad, Secondary);
        let at = b.at("Reset");
        b.click(at, Primary);
        assert_eq!(b.cue(1).color, 0);
        b.click(pad, Secondary);
        let at = b.at("Add comments");
        b.click(at, Primary);
        b.write("Drop");
        assert_eq!(b.cue(1).comment, "Drop");
        assert!(b.app.cue_text.is_none());
    }

    #[test]
    fn a_performance_pads_right_click_opens_the_menu_and_keeps_the_cue() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut b = Bench::new(|app, ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            app.perf_panel(ui);
        });
        b.app.perf.decks[0].track = Some(1);
        let hot = &crate::audio::engine().deck(rekordcraft_engine::Channel::Deck(1)).p.hotcues[0];
        hot.enabled.publish(1.0);
        b.step(vec![]);
        let pad = b.at("A");
        b.click(pad + Vec2::new(40.0, 0.0), Secondary);
        let at = b.at("Add comments");
        assert_eq!(b.app.lib.track(1).unwrap().cues.len(), 3, "the right click no longer clears it");
        b.click(at, Primary);
        b.write("Drop");
        hot.enabled.publish(0.0);
        assert_eq!(b.cue(1).comment, "Drop");
    }

    #[test]
    fn a_memory_cues_ball_opens_the_eight_colours() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut b = Bench::new(|app, ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            app.perf_panel(ui);
        });
        b.app.perf.decks[0].track = Some(1);
        b.app.perf.decks[0].show_memory_cues();
        let time = b.at("00:03:000");
        // The ball is left of the time.
        let found = (10..90).step_by(4).any(|d| {
            b.click(time - Vec2::new(d as f32, 0.0), Primary);
            b.step(vec![]).iter().any(|t| t.0 == "No Color")
        });
        assert!(found, "the ball's menu");
        let blue = b.at("Blue");
        b.click(blue, Primary);
        assert_eq!(b.cue(0).color, 7);
        b.click(time, Secondary);
        b.write("Break");
        assert_eq!((b.cue(0).comment.as_str(), b.cue(0).color), ("Break", 7));
    }
}
