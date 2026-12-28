//! Split screen (rekordbox's PERFORMANCE mode, manual p. 143): the browser moves out of the main
//! window into one of its own, so it can stand on another display or be as tall as wanted. The
//! main window keeps the decks. Closing the window, or the button again, puts the browser back.
//!
//! The browser's window is an egui viewport drawn within the main window's frame. A mouse button
//! held down in one window sends its events only there, so a track dragged onto the main window
//! is followed here and handed to it as pointer input ([`App::split_input`]).

use crate::{theme, App, View};
use eframe::egui;
use egui::{pos2, vec2, Rect, Sense, ViewportCommand, ViewportId};
use serde::{Deserialize, Serialize};

/// The browser window's place: its outer corner and inner size, in points.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Default)]
pub struct Split {
    /// Where the open window was put; `None` while the browser is in the main window.
    open: Option<Place>,
    /// Where it is now.
    now: Option<Place>,
    /// Frames drawn since it opened.
    frames: u32,
    /// The browser's window was used last, so dialogs open there.
    active: bool,
    drag: Drag,
}

/// Sets egui's drag payload again.
type PutBack = Box<dyn FnOnce(&egui::Context)>;

/// A track dragged out of the browser's window, for the main window's next frame. Places are
/// the main window's own.
#[derive(Default)]
enum Drag {
    #[default]
    None,
    Over(egui::Pos2),
    /// Let go; the function puts the payload back, which egui forgets on release.
    Dropped(egui::Pos2, PutBack),
    /// The pointer left the main window.
    Gone,
}

fn window() -> ViewportId {
    ViewportId::from_hash_of("rekordcraft-split")
}

/// Under the main window's middle, as rekordbox opens it the first time.
fn first_place(main: Rect) -> Place {
    Place { x: main.left(), y: main.center().y, w: main.width(), h: main.height() / 2.0 }
}

/// Where a point of one window is in the other, both given by their places on the screen, when
/// it is off the first and on the second.
fn across(pos: egui::Pos2, from: Rect, to: Rect) -> Option<egui::Pos2> {
    let screen = from.min + pos.to_vec2();
    (!from.contains(screen) && to.contains(screen)).then(|| pos2(0.0, 0.0) + (screen - to.min))
}

/// Puts the dragged payload back into egui, if it is one the main window takes.
fn payload(ctx: &egui::Context) -> Option<PutBack> {
    fn of<T: Clone + Send + Sync + 'static>(ctx: &egui::Context) -> Option<PutBack> {
        let p = (*egui::DragAndDrop::payload::<T>(ctx)?).clone();
        Some(Box::new(move |ctx| egui::DragAndDrop::set_payload(ctx, p)))
    }
    of::<crate::DragTracks>(ctx).or_else(|| of::<crate::applemusic::DragAmTracks>(ctx)).or_else(|| of::<crate::DragDriveTrack>(ctx))
}

impl App {
    pub(crate) fn is_split(&self) -> bool {
        self.split.open.is_some()
    }

    /// Dialogs belong in the browser's window: it is open and was used last.
    pub(crate) fn split_active(&self) -> bool {
        self.is_split() && self.split.active
    }

    pub(crate) fn toggle_split(&mut self) {
        if self.is_split() {
            self.close_split();
        } else if self.performance() {
            let main = self.ctx.input_for(ViewportId::ROOT, |i| i.viewport().outer_rect.unwrap_or(i.content_rect()));
            let place = self.prefs.split_place.unwrap_or_else(|| first_place(main));
            self.split = Split { open: Some(place), active: true, ..Default::default() };
        }
    }

    /// Put the browser back into the main window and remember where its own was.
    pub(crate) fn close_split(&mut self) {
        if let Some(now) = std::mem::take(&mut self.split).now {
            self.prefs.split_place = Some(now);
            self.save_prefs();
        }
    }

    /// Bring the other of the two windows to the front.
    pub(crate) fn switch_window(&mut self) {
        let to = if self.split.active { ViewportId::ROOT } else { window() };
        self.ctx.send_viewport_cmd_to(to, ViewportCommand::Focus);
    }

    /// The buttons at the right end of the status bar.
    pub(crate) fn split_buttons(&mut self, ui: &mut egui::Ui) {
        if !self.performance() {
            return;
        }
        if button(ui, false, self.is_split()).on_hover_text("Split Screen: open the browser in a window of its own").clicked() {
            self.toggle_split();
        }
        if self.is_split() && button(ui, true, false).on_hover_text("Switch the active window").clicked() {
            self.switch_window();
        }
    }

    /// Draw the browser's window while it is open.
    pub(crate) fn split_window(&mut self, ctx: &egui::Context) {
        let Some(place) = self.split.open else { return };
        let builder = egui::ViewportBuilder::default()
            .with_title("rekordcraft – Browser")
            .with_position([place.x, place.y])
            .with_inner_size([place.w, place.h])
            .with_min_inner_size([640.0, 240.0])
            .with_drag_and_drop(true);
        let main = ctx.input(|i| (i.viewport().inner_rect, i.focused));
        let mut close = false;
        ctx.show_viewport_immediate(window(), builder, |ui, _class| {
            let ctx = ui.ctx().clone();
            let (info, focused, dropped) = ctx.input(|i| (i.viewport().clone(), i.focused, i.raw.dropped_files.clone()));
            close = info.close_requested();
            if focused != main.1 {
                self.split.active = focused;
            }
            self.split_place(&ctx, &info);
            let files: Vec<_> = dropped.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect();
            if !files.is_empty() {
                self.files_dropped(files);
            }
            self.handle_shortcuts(&ctx);
            egui::Panel::bottom("status").frame(theme::status_frame()).show(ui, |ui| self.status_bar(ui));
            self.browser_area(ui);
            if self.split_active() {
                self.dialogs(&ctx);
            }
            if let (Some(from), Some(to)) = (info.inner_rect, main.0) {
                self.split_drag(&ctx, from, to);
            }
        });
        if close {
            self.close_split();
        }
    }

    /// Follow the window's place; one opened where there is no display any more comes back to
    /// the main window.
    fn split_place(&mut self, ctx: &egui::Context, info: &egui::ViewportInfo) {
        self.split.frames += 1;
        let lost = info.monitor_size.is_none() && info.outer_rect.is_some();
        if lost && self.split.frames == 5 {
            if let Some(main) = ctx.input_for(ViewportId::ROOT, |i| i.viewport().outer_rect) {
                let p = first_place(main);
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos2(p.x, p.y)));
            }
        }
        let whole = info.minimized != Some(true) && info.fullscreen != Some(true) && !lost;
        if let (Some(o), Some(i), true) = (info.outer_rect, info.inner_rect, whole) {
            self.split.now = Some(Place { x: o.left(), y: o.top(), w: i.width(), h: i.height() });
        }
    }

    fn split_drag(&mut self, ctx: &egui::Context, from: Rect, to: Rect) {
        let (pos, released) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.any_released()));
        let at = pos.filter(|_| crate::dragging_loadable(ctx)).and_then(|p| across(p, from, to));
        self.split.drag = match (at, std::mem::take(&mut self.split.drag)) {
            (Some(p), _) if released => payload(ctx).map_or(Drag::Gone, |put| Drag::Dropped(p, put)),
            (Some(p), _) => Drag::Over(p),
            (None, Drag::Over(_)) => Drag::Gone,
            (None, d) => d,
        };
        if !matches!(self.split.drag, Drag::None) {
            ctx.request_repaint_of(ViewportId::ROOT);
        }
    }

    /// The pointer of a track dragged from the browser's window, before the main window's frame.
    pub(crate) fn split_input(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        match std::mem::take(&mut self.split.drag) {
            Drag::None => {}
            Drag::Over(p) => {
                raw.events.push(egui::Event::PointerMoved(p));
                self.split.drag = Drag::Over(p);
            }
            Drag::Dropped(p, put) => {
                put(ctx);
                raw.events.push(egui::Event::PointerMoved(p));
                raw.events.push(egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE });
                self.split.drag = Drag::Gone;
                ctx.request_repaint_of(ViewportId::ROOT);
            }
            Drag::Gone => raw.events.push(egui::Event::PointerGone),
        }
    }

    /// The browser: tree, palette, list and side panels, in whichever window has it.
    pub(crate) fn browser_area(&mut self, ui: &mut egui::Ui) {
        self.browser_strip(ui);
        // The horizontal browser spans both trees. Side panels start below the palette.
        let horizontal = self.prefs.sub_browser && !self.prefs.sub_vertical && self.prefs.side.is_none();
        if horizontal {
            self.right_panels(ui);
        }
        if self.prefs.shortcuts_open {
            egui::Panel::left("tree-shortcuts").resizable(true).default_size(crate::shortcuts::WIDTH).size_range(50.0..=240.0).frame(theme::side_frame()).show(ui, |ui| self.shortcuts_ui(ui));
        }
        if self.prefs.tree_collapsed {
            egui::Panel::left("sidebar_strip")
                .exact_size(34.0)
                .resizable(false)
                .frame(theme::side_frame())
                .show(ui, |ui| self.sidebar_strip_only(ui));
        } else {
            egui::Panel::left(format!("sidebar-{}", self.prefs.layout_gen))
                .resizable(true)
                .default_size(self.prefs.sidebar_width.unwrap_or(305.0))
                .frame(theme::side_frame())
                .show(ui, |ui| {
                    self.sidebar_w = ui.available_width();
                    self.sidebar(ui)
                });
        }
        if self.prefs.show_palette && !matches!(self.view, View::Bank(_) | View::AppleMusic(_) | View::Itunes(_)) {
            egui::Panel::top("playlist-palette").frame(theme::side_frame()).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                self.palette_area(ui);
            });
        }
        if !horizontal {
            self.right_panels(ui);
        }
        egui::CentralPanel::default().frame(theme::central_frame()).show(ui, |ui| match self.view.clone() {
            View::Device(d) => self.device_view(ui, d),
            View::Bank(b) => self.bank_view(ui, b),
            View::AppleMusic(p) => self.apple_music_view(ui, p),
            View::Itunes(p) => self.itunes_view(ui, p),
            _ => self.browser(ui),
        });
    }
}

/// Two windows, one over the other; or two arrows for switching between them.
fn button(ui: &mut egui::Ui, switch: bool, on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(24.0, 18.0), Sense::click());
    let color = if on { theme::ACCENT } else if resp.hovered() { theme::TEXT } else { theme::DIM };
    let (p, c, line) = (ui.painter(), r.center(), egui::Stroke::new(1.3, color));
    if switch {
        for (y, d) in [(-3.0, 1.0), (3.0, -1.0)] {
            let tip = c + vec2(7.0 * d, y);
            p.line_segment([c + vec2(-7.0 * d, y), tip], line);
            p.line_segment([tip, tip + vec2(-3.0 * d, -3.0 * d)], line);
        }
    } else {
        let back = Rect::from_min_max(c + vec2(-3.0, -6.5), c + vec2(8.0, 1.5));
        let front = Rect::from_min_max(c + vec2(-8.0, -1.5), c + vec2(3.0, 6.5));
        p.rect_stroke(back, 1.0, line, egui::StrokeKind::Middle);
        p.rect_filled(front, 1.0, color);
    }
    resp
}

#[test]
fn a_track_dragged_out_of_the_window_is_dropped_on_the_main_one() {
    let main = Rect::from_min_size(pos2(100.0, 50.0), vec2(1000.0, 600.0));
    let browser = Rect::from_min_size(pos2(100.0, 700.0), vec2(1000.0, 400.0));
    assert_eq!(across(pos2(30.0, 20.0), browser, main), None, "still in the browser");
    assert_eq!(across(pos2(30.0, -20.0), browser, main), None, "between the windows");
    assert_eq!(across(pos2(30.0, -100.0), browser, main), Some(pos2(30.0, 550.0)));
    let over = Rect::from_min_size(pos2(100.0, 500.0), vec2(1000.0, 400.0));
    assert_eq!(across(pos2(30.0, 20.0), over, main), None, "the browser covers that part of the main window");

    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::test_app();
    let ctx = egui::Context::default();
    // The browser's window: a drag begins, leaves it and ends.
    let child = |app: &mut App, events: Vec<egui::Event>, start: bool| {
        let viewports = [(ViewportId::ROOT, Default::default()), (window(), Default::default())].into_iter().collect();
        ctx.run_ui(egui::RawInput { viewport_id: window(), viewports, events, ..Default::default() }, |ui| {
            if start {
                egui::DragAndDrop::set_payload(ui.ctx(), crate::DragTracks(vec![7]));
            }
            app.split_drag(ui.ctx(), browser, main);
        })
        .textures_delta
        .clear();
    };
    // The main window: where it sees the pointer, and what is dropped there.
    let root = |app: &mut App| {
        let mut raw = egui::RawInput::default();
        app.split_input(&ctx, &mut raw);
        let mut seen = (None, None);
        ctx.run_ui(raw, |ui| {
            seen.0 = ui.input(|i| i.pointer.hover_pos());
            assert!(!ui.input(|i| i.pointer.any_click()), "no click");
            if ui.input(|i| i.pointer.any_released()) {
                seen.1 = egui::DragAndDrop::take_payload::<crate::DragTracks>(ui.ctx()).map(|t| t.0.clone());
            }
        })
        .textures_delta
        .clear();
        seen
    };
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    let (inside, deck) = (pos2(30.0, 20.0), pos2(30.0, -100.0));
    child(&mut app, vec![egui::Event::PointerMoved(inside), button(inside, true)], true);
    assert_eq!(root(&mut app), (None, None));
    child(&mut app, vec![egui::Event::PointerMoved(deck)], false);
    assert_eq!(root(&mut app), (Some(pos2(30.0, 550.0)), None), "the deck under it lights up");
    child(&mut app, vec![button(deck, false)], false);
    assert_eq!(root(&mut app), (Some(pos2(30.0, 550.0)), Some(vec![7])));
    child(&mut app, vec![], false);
    assert_eq!(root(&mut app), (None, None), "only once");
}

#[test]
fn the_browser_moves_to_its_window_and_back() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::test_app();
    app.toggle_split();
    assert!(app.is_split() && app.split_active());
    // Without window support egui draws the window inside the main one.
    let ctx = app.ctx.clone();
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0));
    let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.split_window(ui.ctx()));
    out.textures_delta.clear();
    assert!(app.is_split());
    app.split.now = Some(Place { x: 5.0, y: 6.0, w: 900.0, h: 400.0 });
    app.set_mode(crate::perform::Mode::Export);
    assert!(!app.is_split(), "EXPORT has the browser in the main window");
    assert_eq!(app.prefs.split_place, Some(Place { x: 5.0, y: 6.0, w: 900.0, h: 400.0 }));
    app.toggle_split();
    assert!(!app.is_split(), "PERFORMANCE only");
    app.set_mode(crate::perform::Mode::Performance);
    app.toggle_split();
    assert_eq!(app.split.open, app.prefs.split_place, "opens where it was");
}
