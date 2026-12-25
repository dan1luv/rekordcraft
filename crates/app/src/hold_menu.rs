//! Preferences › Advanced › Browse › Drop-down menu: a track held for a second in a track list
//! opens its menu, as a right-click does.

use crate::App;
use eframe::egui;

/// How long a track is held, in seconds.
const HOLD_S: f64 = 1.0;
/// A pointer that went further than this from the press is dragging, not holding.
const STILL: f32 = 6.0;

fn on_id() -> egui::Id {
    egui::Id::unique("hold-menu")
}

fn fired_id() -> egui::Id {
    egui::Id::unique("hold-menu-fired")
}

/// Turn holding on or off. While it is on, a press held still counts as a drag only once the
/// menu is due (egui's own limit is shorter), so the track is not picked up just before it.
fn set(ctx: &egui::Context, on: bool) {
    if ctx.data(|d| d.get_temp(on_id())) != Some(on) {
        ctx.data_mut(|d| d.insert_temp(on_id(), on));
        let limit = if on { HOLD_S } else { egui::InputOptions::default().max_click_duration };
        ctx.options_mut(|o| o.input_options.max_click_duration = limit);
    }
}

/// True in the one frame in which a row has been held long enough. Call once a frame per row.
pub(crate) fn held(resp: &egui::Response) -> bool {
    let ctx = &resp.ctx;
    if !resp.is_pointer_button_down_on() || !ctx.data(|d| d.get_temp(on_id())).unwrap_or(false) {
        return false;
    }
    let press = ctx.input(|i| {
        let p = &i.pointer;
        let still = p.press_origin().zip(p.interact_pos()).is_some_and(|(a, b)| a.distance(b) < STILL);
        p.press_start_time().filter(|_| p.primary_down() && still).map(|t| (t, i.time - t))
    });
    let Some((start, time)) = press else { return false };
    if ctx.data(|d| d.get_temp::<f64>(fired_id())) == Some(start) {
        return false;
    }
    if time < HOLD_S {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(HOLD_S - time));
        return false;
    }
    ctx.data_mut(|d| d.insert_temp(fired_id(), start));
    true
}

/// A row's menu, opened by a right-click or by holding the row (`held`).
pub(crate) fn track_menu(resp: &egui::Response, held: bool, add: impl FnOnce(&mut egui::Ui)) {
    let mut menu = egui::Popup::context_menu(resp);
    if held {
        // Letting go of the button is not a drop.
        resp.ctx.stop_dragging();
        egui::DragAndDrop::clear_payload(&resp.ctx);
        menu = menu.open_memory(Some(egui::SetOpenCommand::Bool(true)));
    }
    menu.show(add);
}

impl App {
    pub(crate) fn sync_hold_menu(&self, ctx: &egui::Context) {
        set(ctx, self.prefs.settings.hold_menu);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row pressed at 1 s and let go after `hold` seconds, the pointer going `moved` points
    /// away halfway: whether its menu is open then, and whether a drag was left behind.
    fn press(on: bool, hold: f64, moved: f32) -> (bool, bool) {
        let ctx = egui::Context::default();
        set(&ctx, on);
        let pos = egui::pos2(50.0, 10.0);
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let mut open = false;
        let mut frame = |time: f64, events| {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
            let input = egui::RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let row = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 20.0));
                let r = ui.interact(row, egui::Id::unique("row"), egui::Sense::click_and_drag());
                let held = held(&r);
                if r.drag_started() && !held {
                    r.dnd_set_drag_payload(7_u32);
                }
                track_menu(&r, held, |ui| {
                    let _ = ui.button("Load to Deck");
                });
                open = r.context_menu_opened();
            });
            out.textures_delta.clear();
            open
        };
        frame(0.9, vec![egui::Event::PointerMoved(pos)]);
        frame(1.0, vec![button(pos, true)]);
        let end = pos + egui::vec2(moved, 0.0);
        frame(1.0 + hold / 2.0, vec![egui::Event::PointerMoved(end)]);
        let n = (hold / 0.02) as usize;
        for k in n / 2 + 1..n {
            frame(1.0 + k as f64 * 0.02, vec![]);
        }
        frame(1.0 + hold, vec![]);
        let dragged = egui::DragAndDrop::has_any_payload(&ctx);
        frame(1.02 + hold, vec![button(end, false)]);
        (frame(1.04 + hold, vec![]), dragged)
    }

    #[test]
    fn a_track_held_for_a_second_opens_its_menu() {
        assert_eq!(press(true, 1.3, 0.0), (true, false), "held: the menu stays when the button is let go");
        assert_eq!(press(true, 0.9, 0.0), (false, false), "let go too soon");
        assert_eq!(press(true, 1.3, 60.0), (false, true), "dragged away");
        assert_eq!(press(false, 1.3, 0.0), (false, true), "switched off");
    }
}
