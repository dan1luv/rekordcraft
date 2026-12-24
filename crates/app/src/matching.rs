//! Matching: the chain by the enlarged waveforms marks the tracks on players 1 and 2 as a good
//! match. Related Tracks' "Matching" condition then finds the one by the other.

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};

use crate::{theme, App};

/// Two links of a chain, at 45°.
fn chain(p: &egui::Painter, c: Pos2, u: f32, col: Color32) {
    for k in [-1.0f32, 1.0] {
        let o = c + Vec2::new(2.4, -2.4) * k * u;
        let link = (0..=16).map(|i| {
            let (y, x) = (std::f32::consts::TAU * i as f32 / 16.0).sin_cos();
            // An ellipse along the 45° axis.
            let (x, y) = (3.6 * x, 1.9 * y);
            o + Vec2::new(x + y, y - x) * std::f32::consts::FRAC_1_SQRT_2 * u
        });
        p.add(egui::Shape::line(link.collect(), Stroke::new(1.4 * u, col)));
    }
}

impl App {
    /// The tracks on players 1 and 2.
    fn matching_pair(&self) -> Option<(u32, u32)> {
        let (a, b) = if self.performance() { (self.perf.decks[0].track, self.perf.decks[1].track) } else { (self.deck.track_id, self.other_deck.track_id) };
        a.zip(b)
    }

    /// The chain: blue while the two loaded tracks are marked as a good match, a click marks
    /// them or takes the mark off.
    pub(crate) fn matching_button(&mut self, ui: &mut egui::Ui, c: Pos2, u: f32) {
        let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(18.0 * u)), ui.scope_id().with("matching"), Sense::click());
        let on = self.matching_pair().is_some_and(|(a, b)| self.lib.matched(a, b));
        chain(ui.painter(), c, u, if on { theme::ACCENT } else if resp.hovered() { Color32::WHITE } else { Color32::from_gray(0xb0) });
        let hint = if on { "Matching: the two tracks are a good match (click to take it off)" } else { "Matching: mark the two loaded tracks as a good match" };
        if resp.on_hover_text(hint).clicked() {
            self.toggle_matching();
        }
    }

    fn toggle_matching(&mut self) {
        let Some((a, b)) = self.matching_pair() else {
            self.status = "Matching: load tracks on both player 1 and player 2 first".into();
            return;
        };
        let on = !self.lib.matched(a, b);
        if self.lib.set_matched(a, b, on) {
            self.status = if on { "Marked as a good match (Related Tracks › Matching)" } else { "No longer marked as a good match" }.into();
            self.save();
        } else {
            self.status = if a == b { "Matching: both players have the same track" } else { "Matching: a track played from a drive is not in the collection" }.into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_core::library::{Library, Track};

    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) -> bool {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0))), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| app.matching_button(ui, Pos2::new(50.0, 50.0), 1.0));
        out.textures_delta.clear();
        out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Path(p) if p.stroke.color == egui::epaint::ColorMode::Solid(theme::ACCENT)))
    }

    /// Whether the chain is blue after a click on it.
    fn click(app: &mut App, ctx: &egui::Context) -> bool {
        let pos = Pos2::new(50.0, 50.0);
        frame(app, ctx, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(app, ctx, vec![egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }
        frame(app, ctx, vec![])
    }

    #[test]
    fn the_chain_marks_the_two_loaded_tracks_in_both_modes() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::test_app();
        app.lib = Library::open(dir.path()).unwrap();
        let [a, b, c] = ["a", "b", "c"].map(|t| app.lib.add_track(Track { title: t.into(), ..Default::default() }));
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        assert!(!click(&mut app, &ctx) && app.status.contains("player 1 and player 2"), "{}", app.status);
        app.perf.decks[0].track = Some(a);
        app.perf.decks[1].track = Some(a);
        assert!(!click(&mut app, &ctx) && app.status.contains("same track"), "{}", app.status);
        app.perf.decks[1].track = Some(b);
        assert!(click(&mut app, &ctx) && app.lib.matched(a, b));
        assert!(Library::open(dir.path()).unwrap().matched(b, a), "it is saved");
        app.perf.decks[1].track = Some(c);
        assert!(!frame(&mut app, &ctx, vec![]), "another pair is not marked");
        // EXPORT shows the same pair, the players the other way round, and takes the mark off.
        app.prefs.mode = crate::perform::Mode::Export;
        (app.deck.track_id, app.other_deck.track_id) = (Some(b), Some(a));
        assert!(frame(&mut app, &ctx, vec![]));
        assert!(!click(&mut app, &ctx) && !app.lib.matched(a, b));
    }
}
