//! The single mode of FX1 and FX2, as rekordbox's: one effect with its LEVEL/DEPTH and beat, two
//! parameter knobs and two buttons, and S, which keeps the parameter knobs for the effect
//! (SNAPSHOT). The engine's half is `rekordcraft_engine::single`.

use super::{chevron, chevron_down, e, knob_from, Grid, BTN_HOVER, FIELD};
use crate::{theme, App};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use rekordcraft_engine::fx::UnitControls;
use rekordcraft_engine::single::{SingleControls, Steps, EFFECTS, UNITS};
use std::collections::BTreeMap;

/// A unit's single mode as it is kept between runs, by the effects' names.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SinglePrefs {
    pub on: bool,
    pub effect: String,
    /// The steps that are not the effect's first.
    pub steps: BTreeMap<String, usize>,
    /// What S kept.
    pub snapshots: BTreeMap<String, [f32; 2]>,
}

/// The parameter knobs of an effect nothing was kept for.
const MIDDLE: [f32; 2] = [0.5, 0.5];

impl SinglePrefs {
    fn of(c: &SingleControls) -> Self {
        let all = || EFFECTS.iter().zip(&c.saved);
        SinglePrefs {
            on: c.mode.get_bool(),
            effect: EFFECTS[c.index()].name.into(),
            steps: all().filter(|(m, s)| s.step() != m.step).map(|(m, s)| (m.name.into(), s.step())).collect(),
            snapshots: all().filter(|(_, s)| s.knobs() != MIDDLE).map(|(m, s)| (m.name.into(), s.knobs())).collect(),
        }
    }

    fn apply(&self, c: &SingleControls) {
        for (m, s) in EFFECTS.iter().zip(&c.saved) {
            let last = m.steps.list().len().saturating_sub(1);
            s.set_step(self.steps.get(m.name).copied().unwrap_or(m.step).min(last));
            s.set_knobs(self.snapshots.get(m.name).copied().unwrap_or(MIDDLE));
        }
        let n = EFFECTS.iter().position(|m| m.name == self.effect).unwrap_or(0);
        e().set(&c.effect, n as f64);
        e().set(&c.mode, self.on as u8 as f64);
    }
}

/// The panel's state between frames.
#[derive(Default)]
pub struct SingleFx {
    /// The engine has the choices kept.
    live: bool,
    unsaved: bool,
}

impl App {
    /// Every frame of PERFORMANCE: the choices to the engine once, and from it to the settings,
    /// since a controller may change them as well.
    pub(super) fn single_tick(&mut self, ctx: &egui::Context) {
        let units = || e().fx.units.iter().take(UNITS).filter_map(|u| u.single.as_ref());
        if !std::mem::replace(&mut self.perf.single.live, true) {
            for (c, p) in units().zip(&self.prefs.perf_single_fx) {
                p.apply(c);
            }
        }
        for (c, p) in units().zip(self.prefs.perf_single_fx.iter_mut()) {
            let now = SinglePrefs::of(c);
            if *p != now {
                *p = now;
                self.perf.single.unsaved = true;
            }
        }
        if self.perf.single.unsaved && !ctx.input(|i| i.pointer.any_down()) {
            self.perf.single.unsaved = false;
            self.save_prefs();
        }
    }
}

/// The effect's part of unit `n`'s panel, from `x0` and `width` wide (in the panel's units).
pub(super) fn panel(ui: &mut egui::Ui, g: &Grid, u: f32, n: usize, x0: f32, width: f32, unit: &UnitControls) {
    let Some(c) = &unit.single else { return };
    let p = ui.painter().clone();
    let small = theme::bold(7.0 * u);
    let label = Color32::from_gray(0x90);
    // rekordbox's places in a panel 283 wide; the fields keep their size.
    let x = |v: f32| x0 + v * width / 283.0;
    let cell = |l: f32, w: f32, y: f32| g.r(x(l), y - 7.0, x(l) + w, y + 7.0);
    let (y1, y2) = (10.0, 29.0);
    let man = &EFFECTS[c.index()];
    let field = |ui: &egui::Ui, r: Rect, t: &str, lit: bool, hovered: bool| {
        ui.painter().rect_filled(r, 1.0, if lit { theme::ACCENT } else if hovered { BTN_HOVER } else { FIELD });
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, t, small.clone(), Color32::WHITE);
    };

    // The effect: a click turns it on, its ⌄ chooses another.
    let on = &unit.slots[0].enabled;
    let r = cell(6.0, 78.0, y1);
    let resp = ui.interact(r, ui.scope_id().with(("fx1-on", n)), Sense::click()).on_hover_text("FX On/Off button: On/Off FX.");
    if resp.clicked() {
        e().set(on, !on.get_bool() as u8 as f64);
    }
    field(ui, r, man.name, on.get_bool(), resp.hovered());
    let arrow = Rect::from_min_size(r.right_top() + Vec2::new(1.5 * u, 0.0), Vec2::new(14.0 * u, r.height()));
    p.rect_filled(arrow, 1.0, FIELD);
    let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(arrow));
    let btn = egui::Button::new("").fill(Color32::TRANSPARENT).stroke(Stroke::NONE).min_size(arrow.size());
    let tall = ui.ctx().content_rect().height() - arrow.bottom() - 30.0;
    egui::containers::menu::MenuButton::from_button(btn)
        .ui(&mut cu, |ui| {
            ui.set_min_width(150.0);
            theme::rb_menu_style(ui);
            egui::ScrollArea::vertical().max_height(tall.max(200.0)).show(ui, |ui| {
                for (i, m) in EFFECTS.iter().enumerate() {
                    if theme::menu_tick(ui, i == c.index(), true, m.name) {
                        e().set(&c.effect, i as f64);
                        ui.close();
                    }
                }
            });
        })
        .0
        .on_hover_text("FX drop-down menu: Select FX to apply.");
    chevron_down(&p, arrow.center(), 3.0 * u, Color32::WHITE);

    // S: the snapshot, lit while the knobs stand where it kept them.
    let r = cell(258.0, 19.0, y1);
    let knobs = [1, 2].map(|k| unit.slots[k].meta.get() as f32);
    let kept = &c.saved[c.index()];
    let same = kept.knobs() != MIDDLE && kept.knobs().iter().zip(knobs).all(|(a, b)| (a - b).abs() < 0.002);
    let resp = ui.interact(r, ui.scope_id().with(("fx1-snapshot", n)), Sense::click()).on_hover_text("Snapshot Button: Save the positions of the knobs for the effect currently selected.");
    if resp.clicked() {
        kept.set_knobs(knobs);
    }
    field(ui, r, "S", same || resp.is_pointer_button_down_on(), resp.hovered());

    // LEVEL/DEPTH, and the beat (or percentage).
    let knob = |ui: &mut egui::Ui, at: Pos2, r: f32, k: usize, tip: &str, base: f32| {
        ui.push_id(("fx1-knob", n, k), |ui| knob_from(ui, at, r, &unit.slots[k].meta, tip, Some(base), None));
    };
    knob(ui, g.p(x(20.0), y2), 6.5 * u, 0, "FX Level/Depth knob: Adjusts the balance of the original sound and effect sound.", 0.0);
    let last = man.steps.list().len().saturating_sub(1);
    let steps = man.steps != Steps::None;
    let grey = Color32::from_gray(0x60);
    for (at, right, by, end) in [(41.0, false, &unit.slots[0].beats_down, 0), (86.0, true, &unit.slots[0].beats_up, last)] {
        let at = g.p(x(at), y2);
        let resp = ui.interact(Rect::from_center_size(at, Vec2::splat(13.0 * u)), ui.scope_id().with(("fx1-beat", n, right)), Sense::click());
        let live = steps && c.step() != end;
        if resp.clicked() && live {
            e().set(by, 1.0);
        }
        chevron(&p, at, 3.0 * u, right, if !live { grey } else if resp.hovered() { theme::ACCENT } else { Color32::WHITE });
        resp.on_hover_text("FX Beat Up/Down button: Change the beat or percentage value to sync the effect sound with.");
    }
    if steps {
        p.text(g.p(x(63.5), y2), egui::Align2::CENTER_CENTER, man.steps.label(c.step()), small.clone(), Color32::WHITE);
    }

    // The two parameters: the name over its knob, and a button each.
    for (k, left) in [92.0, 180.0].into_iter().enumerate() {
        let (kx, bx) = (x(left + 14.0), left + 37.0);
        if let Some(m) = man.knobs[k] {
            p.text(g.p(x(left + 4.0), y1 + 4.0), egui::Align2::LEFT_CENTER, m.name, theme::bold(6.5 * u), label);
            let base = if m.centre { 0.5 } else { 0.0 };
            knob(ui, g.p(kx, y2), 5.5 * u, k + 1, "Parameter Knob: You can adjust the FX parameter.", base);
        }
        let b = &unit.slots[k + 1].enabled;
        let r = cell(bx, 47.0, y2);
        let resp = ui.interact(r, ui.scope_id().with(("fx1-button", n, k)), Sense::click()).on_hover_text("Parameter button: Turn the parameter on/off.");
        if resp.clicked() {
            e().set(b, !b.get_bool() as u8 as f64);
        }
        field(ui, r, man.buttons[k], b.get_bool(), resp.hovered());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_core::library::Library;

    fn index(name: &str) -> usize {
        EFFECTS.iter().position(|m| m.name == name).unwrap()
    }

    const ROW: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1383.0, 40.0) };

    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1383.0, 800.0))), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            app.single_tick(ui.ctx());
            super::super::fx_rows(ui, ROW, 1.0, false, Default::default(), false);
        });
        out.textures_delta.clear();
    }

    fn click(app: &mut App, ctx: &egui::Context, x: f32, y: f32) {
        let pos = Pos2::new(x, y);
        frame(app, ctx, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(app, ctx, vec![egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }
    }

    #[test]
    fn the_panel_works_the_effect_and_what_was_chosen_is_kept() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        let dir = tempfile::tempdir().unwrap();
        app.lib = Library::open(dir.path()).unwrap();
        let before = SinglePrefs {
            on: true,
            effect: "PITCH ECHO".into(),
            steps: [("PITCH ECHO".to_string(), 2), ("ROLL".into(), 999)].into(),
            snapshots: [("ROLL".to_string(), [0.25, 0.75])].into(),
        };
        app.prefs.perf_single_fx[1] = before.clone();
        let ctx = egui::Context::default();
        let unit = &e().fx.units[1];
        let c = unit.single.as_ref().unwrap();
        frame(&mut app, &ctx, vec![]);
        assert_eq!((c.index(), c.mode.get()), (index("PITCH ECHO"), 1.0), "as it was left");
        assert_eq!((c.saved[index("PITCH ECHO")].step(), c.saved[index("ROLL")].step()), (2, 8), "no further than its list");
        assert_eq!(c.saved[index("ROLL")].knobs(), [0.25, 0.75]);
        assert_eq!(app.prefs.perf_single_fx[1].snapshots, before.snapshots);
        // The effect's field, a parameter's button and ‹ › in FX2's half.
        let x = |v: f32| 692.0 + 176.0 + v * 309.0 / 283.0;
        let at = |v: f32| x(v) + 10.0;
        click(&mut app, &ctx, at(6.0), 10.0);
        assert!(unit.slots[0].enabled.get_bool() && !e().fx.units[0].slots[0].enabled.get_bool());
        click(&mut app, &ctx, at(180.0 + 37.0), 29.0);
        assert!(unit.slots[2].enabled.get_bool() && !unit.slots[1].enabled.get_bool());
        let seq = [&unit.slots[0].beats_down, &unit.slots[0].beats_up].map(|c| c.seq());
        click(&mut app, &ctx, x(41.0), 29.0);
        click(&mut app, &ctx, x(86.0), 29.0);
        assert!(unit.slots[0].beats_down.seq() > seq[0] && unit.slots[0].beats_up.seq() > seq[1]);
        // S keeps the parameter knobs for this effect, and the settings have them.
        unit.slots[0].meta.publish(0.9);
        unit.slots[1].meta.publish(0.125);
        click(&mut app, &ctx, at(258.0), 10.0);
        frame(&mut app, &ctx, vec![]);
        let p = &app.prefs.perf_single_fx[1];
        assert_eq!(p.snapshots.get("PITCH ECHO"), Some(&[0.125, unit.slots[2].meta.get() as f32]));
        assert_eq!(serde_json::from_str::<SinglePrefs>(&serde_json::to_string(p).unwrap()).unwrap(), *p);
        // The mode buttons.
        click(&mut app, &ctx, 692.0 + 155.0, 10.0);
        assert_eq!(c.mode.get(), 0.0);
        frame(&mut app, &ctx, vec![]);
        assert!(!app.prefs.perf_single_fx[1].on);
        click(&mut app, &ctx, 155.0, 29.0);
        frame(&mut app, &ctx, vec![]);
        assert!(app.prefs.perf_single_fx[0].on && !app.prefs.perf_single_fx[1].on);
        // The engine is shared with the other tests: as it was.
        SinglePrefs::default().apply(e().fx.units[0].single.as_ref().unwrap());
        SinglePrefs::default().apply(c);
        for s in &unit.slots {
            s.enabled.publish(0.0);
            s.meta.publish(0.5);
        }
    }
}
