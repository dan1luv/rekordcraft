//! Related Tracks' condition lists: the one shown, taking rekordbox's over, and the window that
//! edits a list's conditions, laid out as rekordbox's. Also Track Suggestion's modes.

use eframe::egui::{self, Color32, RichText, Sense};
use rekordcraft_core::related::{take_over, Criteria, KeyMatch, Near, RelatedList, FORMATS};

use rekordcraft_core::suggestion::Mode;

use crate::browser::{stars, Side};
use crate::sidebar::tree_row_ex;
use crate::{theme, App};

/// rekordbox's modes that compare analysis data kept on its server.
const RADARS: [&str; 2] = ["Collection Radar", "Streaming Radar"];
const RADAR_NOTE: &str = "Not available: rekordbox compares the tracks on its own server for this.";

const ROW_H: f32 = 32.0;
/// Where the controls and the second column start.
const COL_1: f32 = 230.0;
const COL_2: f32 = 460.0;
const BOX: Color32 = Color32::from_gray(0x1e);

impl App {
    /// The list shown in the panel.
    pub(crate) fn related_index(&self) -> usize {
        self.prefs.related_current.min(self.prefs.related_lists.len().saturating_sub(1))
    }

    pub(crate) fn show_related_list(&mut self, i: usize) {
        self.prefs.related_current = i;
        self.save_prefs();
    }

    pub(crate) fn edit_related_list(&mut self) {
        if self.related_edit.is_some() {
            return; // Already open: keep what was changed in it.
        }
        let i = self.related_index();
        self.related_edit = self.prefs.related_lists.get(i).map(|l| (i, l.clone()));
    }

    /// rekordbox's lists were read.
    pub(crate) fn related_read(&mut self, theirs: Vec<RelatedList>) {
        if theirs.is_empty() || theirs == self.prefs.related_rekordbox {
            return;
        }
        let shown = self.prefs.related_lists.get(self.related_index()).map(|l| l.id.clone());
        let lists = take_over(&self.prefs.related_lists, &self.prefs.related_rekordbox, &theirs);
        self.prefs.related_current = lists.iter().position(|l| Some(&l.id) == shown.as_ref()).unwrap_or(self.related_index());
        self.prefs.related_lists = lists;
        self.prefs.related_rekordbox = theirs;
        self.save_prefs();
    }

    fn set_related_list(&mut self, i: usize, list: RelatedList) {
        // rekordbox's lists may have come in while the window was open.
        let place = self.prefs.related_lists.get(i).is_some_and(|l| l.id == list.id).then_some(i);
        if let Some(i) = place.or_else(|| self.prefs.related_lists.iter().position(|l| l.id == list.id)) {
            self.prefs.related_lists[i] = list;
            self.save_prefs();
        }
    }

    fn show_suggestion(&mut self, mode: Mode) {
        self.prefs.suggestion = mode;
        self.save_prefs();
    }

    /// The modes in the panel's title menu.
    pub(crate) fn suggestion_menu(&mut self, ui: &mut egui::Ui) {
        for name in RADARS {
            ui.add_enabled(false, egui::Button::selectable(false, name)).on_disabled_hover_text(RADAR_NOTE);
        }
        for mode in Mode::ALL {
            if ui.selectable_label(self.prefs.suggestion == mode, mode.name()).clicked() {
                self.show_suggestion(mode);
            }
        }
    }

    /// The tree's Track Suggestion section: a click shows the mode in the panel.
    pub(crate) fn suggestion_section(&mut self, ui: &mut egui::Ui) {
        ui.add_enabled_ui(false, |ui| {
            for name in RADARS {
                tree_row_ex(ui, 0, None, name, None, false, Sense::click()).on_disabled_hover_text(RADAR_NOTE);
            }
        });
        let side = Some(Side::Sampler);
        for mode in Mode::ALL {
            let on = self.prefs.side == side && self.prefs.suggestion == mode;
            if tree_row_ex(ui, 0, None, mode.name(), None, on, Sense::click()).clicked() {
                self.show_suggestion(mode);
                if self.prefs.side != side {
                    self.toggle_side(side);
                }
            }
        }
    }

    /// Draw the conditions window while it is open.
    pub(crate) fn related_window(&mut self, ctx: &egui::Context) {
        let Some((i, mut list)) = self.related_edit.take() else { return };
        let mut done = None;
        let builder = egui::ViewportBuilder::default().with_title("Criteria").with_inner_size([762.0, 680.0]).with_resizable(false);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("rekordcraft-related"), builder, |ctx, _class| {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::BLACK)).show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| done = conditions(ui, &mut list));
            });
            let closed = ctx.input_mut(|i| {
                i.viewport().close_requested() || i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) || i.consume_key(egui::Modifiers::COMMAND, egui::Key::W)
            });
            if closed {
                done = Some(false);
            }
        });
        match done {
            Some(true) => self.set_related_list(i, list),
            Some(false) => {}
            None => self.related_edit = Some((i, list)),
        }
    }
}

/// One line: its tick box and name, grey while off, then the controls.
fn row(ui: &mut egui::Ui, on: &mut bool, name: &str, controls: impl FnOnce(&mut egui::Ui)) -> egui::Response {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_H), Sense::hover());
    let mut left = ui.new_child(egui::UiBuilder::new().max_rect(r.with_min_x(r.left() + 20.0).with_max_x(r.left() + COL_1 - 4.0)).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let color = if *on { theme::TEXT } else { theme::DIM };
    let tick = left.checkbox(on, RichText::new(name).size(13.0).color(color));
    let mut right = ui.new_child(egui::UiBuilder::new().max_rect(r.with_min_x(r.left() + COL_1).with_max_x(r.right() - 20.0)).layout(egui::Layout::left_to_right(egui::Align::Center)));
    controls(&mut right);
    tick
}

fn combo<T: PartialEq + Copy>(ui: &mut egui::Ui, id: &str, width: f32, value: &mut T, options: &[(T, &str)]) {
    let text = options.iter().find(|o| o.0 == *value).map_or("", |o| o.1);
    egui::ComboBox::from_id_salt(id).width(width).selected_text(text).show_ui(ui, |ui| {
        for (v, name) in options {
            ui.selectable_value(value, *v, *name);
        }
    });
}

/// Go on at the second column.
fn second_column(ui: &mut egui::Ui) {
    let x = ui.max_rect().left() + COL_2 - COL_1;
    ui.add_space((x - ui.cursor().left()).max(0.0));
}

const NEAR: [(Near, &str); 3] = [(Near::Current, "Current Track"), (Near::Within, "Within the following range"), (Near::Outside, "Outside of the following range")];

/// The window's content. `Some(true)` on OK, `Some(false)` on Cancel.
fn conditions(ui: &mut egui::Ui, list: &mut RelatedList) -> Option<bool> {
    let mut done = None;
    ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);
    ui.add_space(12.0);
    ui.vertical_centered(|ui| {
        let name = egui::TextEdit::singleline(&mut list.name).font(egui::FontId::proportional(14.0)).align(egui::Align2::CENTER_CENTER);
        ui.add(name.desired_width(660.0).background_color(Color32::BLACK)).on_hover_text("The list's name");
    });
    ui.add_space(12.0);
    let c: &mut Criteria = &mut list.criteria;
    row(ui, &mut c.bpm, "BPM", |ui| {
        combo(ui, "bpm", 200.0, &mut c.bpm_near, &NEAR);
        second_column(ui);
        if c.bpm_near == Near::Current {
            ui.label("±");
            ui.add(egui::DragValue::new(&mut c.bpm_percent).range(0.0..=100.0).speed(0.1).max_decimals(1));
            ui.label("%");
            ui.checkbox(&mut c.bpm_double, "Including double/half");
        } else {
            ui.add(egui::DragValue::new(&mut c.bpm_min).range(0.0..=999.0).speed(0.2).max_decimals(2));
            ui.label("–");
            ui.add(egui::DragValue::new(&mut c.bpm_max).range(0.0..=999.0).speed(0.2).max_decimals(2));
        }
    });
    row(ui, &mut c.key, "Key", |ui| {
        combo(ui, "key", 200.0, &mut c.key_current, &[(true, "Current key"), (false, "Track's key")]);
        second_column(ui);
        let matches = [(KeyMatch::Same, "Same key"), (KeyMatch::Related1, "Related key 1"), (KeyMatch::Related2, "Related key 2"), (KeyMatch::Related3, "Related key 3")];
        combo(ui, "key-match", 200.0, &mut c.key_match, &matches);
    });
    row(ui, &mut c.year, "Year", |ui| {
        combo(ui, "year", 200.0, &mut c.year_near, &NEAR);
        second_column(ui);
        if c.year_near == Near::Current {
            ui.label("±");
            ui.add(egui::DragValue::new(&mut c.year_diff).range(0..=999).speed(0.1));
            ui.label("year");
        } else {
            ui.add(egui::DragValue::new(&mut c.year_min).range(0..=9999).speed(0.1));
            ui.label("–");
            ui.add(egui::DragValue::new(&mut c.year_max).range(0..=9999).speed(0.1));
        }
    });
    row(ui, &mut c.added, "Date Added", |ui| {
        ui.label("≤");
        ui.add(egui::DragValue::new(&mut c.added_days).range(0..=9999).speed(0.2));
        ui.label("days");
    });
    row(ui, &mut c.matching, "Matching", |_| {}).on_hover_text("Tracks marked as a good match with the chain button by the enlarged waveforms (2 PLAYER, DUAL PLAYER, PERFORMANCE with two decks)");
    row(ui, &mut c.history, "History", |ui| {
        let names: Vec<String> = (1..=5).map(|n| format!("{n} track{} before & after the track", if n == 1 { "" } else { "s" })).collect();
        let options: Vec<(usize, &str)> = names.iter().enumerate().map(|(i, n)| (i + 1, n.as_str())).collect();
        combo(ui, "history", 490.0, &mut c.history_n, &options);
    });
    row(ui, &mut c.artist, "Same artist", |ui| {
        ui.checkbox(&mut c.artist_in_title, "Including when the title contains artist name (e.g. feat..)");
    });
    for (on, name) in [
        (&mut c.genre, "Tracks in the same genre"),
        (&mut c.composer, "Tracks by the same composer"),
        (&mut c.remixer, "Tracks by the same remixer"),
        (&mut c.label, "Tracks on the same label"),
        (&mut c.color, "Tracks in the same color"),
    ] {
        row(ui, on, name, |_| {});
    }
    row(ui, &mut c.rating, "Rating", |ui| {
        ui.label("≥");
        let picked = ui.allocate_ui(egui::vec2(90.0, 20.0), |ui| stars(ui, c.rating_min, None)).inner;
        if let Some(n) = picked {
            // A click on the last star again takes the rating off.
            c.rating_min = if n == c.rating_min { 0 } else { n };
        }
    });
    row(ui, &mut c.comment, "Comments", |ui| {
        combo(ui, "comment", 200.0, &mut c.comment_without, &[(false, "Contains the following letters"), (true, "Not contain the following letters")]);
        second_column(ui);
        ui.add(egui::TextEdit::singleline(&mut c.comment_text).desired_width(f32::INFINITY));
    });
    row(ui, &mut c.tags, "My Tag", |ui| combo(ui, "tags", 200.0, &mut c.tags_all, &[(false, "Match any of the items"), (true, "Match all of the items")]));
    ui.add_space(10.0);
    egui::Frame::new().fill(BOX).inner_margin(10.0).outer_margin(egui::Margin::symmetric(20, 0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let summary = if c.formats_off.is_empty() {
            "All File Formats".to_string()
        } else {
            let on: Vec<&str> = FORMATS.iter().enumerate().filter(|(i, _)| !c.formats_off.contains(i)).map(|(_, f)| f.0).collect();
            on.join(", ")
        };
        egui::CollapsingHeader::new(RichText::new(format!("File format: {summary}")).size(13.0)).id_salt("formats").show(ui, |ui| {
            let mut all = c.formats_off.is_empty();
            if ui.checkbox(&mut all, "All File Formats").clicked() {
                c.formats_off = if all { Vec::new() } else { (0..FORMATS.len()).collect() };
            }
            ui.horizontal_wrapped(|ui| {
                for (i, (name, _)) in FORMATS.iter().enumerate() {
                    let mut on = !c.formats_off.contains(&i);
                    if ui.checkbox(&mut on, *name).clicked() {
                        c.formats_off.retain(|x| *x != i);
                        if !on {
                            c.formats_off.push(i);
                        }
                    }
                }
            });
        });
    });
    ui.add_space(18.0);
    ui.horizontal(|ui| {
        ui.add_space((ui.available_width() - 208.0).max(0.0) / 2.0);
        for (ok, name, fill) in [(true, "OK", theme::ACCENT_DARK), (false, "Cancel", BOX)] {
            if ui.add_sized([100.0, 28.0], egui::Button::new(name).fill(fill)).clicked() {
                done = Some(ok);
            }
        }
    });
    ui.add_space(14.0);
    done
}

#[test]
fn rekordboxs_lists_replace_the_starting_ones_and_keep_edits() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::test_app();
    app.lib = rekordcraft_core::library::Library::open(dir.path()).unwrap();
    let list = |id: &str, name: &str| RelatedList { id: id.into(), name: name.into(), ..Default::default() };
    app.related_read(vec![list("2", "Mine"), list("3", "Other")]);
    assert_eq!(app.prefs.related_lists.len(), 2);
    app.prefs.related_current = 1;
    app.edit_related_list();
    let (i, mut edited) = app.related_edit.take().unwrap();
    edited.name = "Edited".into();
    app.set_related_list(i, edited);
    app.related_read(vec![list("4", "New"), list("3", "Other"), list("2", "Mine")]);
    let names: Vec<&str> = app.prefs.related_lists.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["New", "Edited", "Mine"]);
    assert_eq!(app.related_index(), 1);
    app.related_read(Vec::new());
    assert_eq!(app.prefs.related_lists.len(), 3, "nothing read changes nothing");
}

#[test]
fn the_conditions_window_changes_the_list_only_on_ok() {
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let mut list = rekordcraft_core::related::default_lists().remove(0);
    let frame = |list: &mut RelatedList, events| {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(762.0, 680.0))), events, ..Default::default() };
        let mut done = None;
        let mut out = ctx.run_ui(input, |ui| done = conditions(ui, list));
        out.textures_delta.clear();
        let find = move |name: &str| {
            out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == name => Some(t.visual_bounding_rect().center()),
                _ => None,
            })
        };
        (done, find)
    };
    let click = |pos| {
        [true, false].map(|pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }).into_iter().chain([egui::Event::PointerMoved(pos)]).collect::<Vec<_>>()
    };
    let _ = frame(&mut list, vec![]);
    let (_, find) = frame(&mut list, vec![]);
    for name in ["BPM", "Key", "Year", "Date Added", "Matching", "History", "Same artist", "Rating", "Comments", "My Tag"] {
        assert!(find(name).is_some(), "{name}");
    }
    let (genre, ok) = (find("Tracks in the same genre").unwrap(), find("OK").unwrap());
    assert!(ok.y < 680.0, "the buttons fit without scrolling");
    let _ = frame(&mut list, vec![egui::Event::PointerMoved(genre)]);
    let (done, _) = frame(&mut list, click(genre));
    assert!(list.criteria.genre && done.is_none());
    let _ = frame(&mut list, vec![egui::Event::PointerMoved(ok)]);
    assert_eq!(frame(&mut list, click(ok)).0, Some(true));
}

#[test]
fn the_panels_title_opens_the_menu_and_a_click_picks_a_list() {
    let mut app = App::test_app();
    let dir = tempfile::tempdir().unwrap();
    app.lib = rekordcraft_core::library::Library::open(dir.path()).unwrap();
    app.related_read(rekordcraft_core::related::default_lists().into_iter().zip(["2", "3", "4"]).map(|(l, id)| RelatedList { id: id.into(), ..l }).collect());
    assert_eq!(app.related_index(), 0, "the first list is shown at first");
    app.prefs.side = Some(crate::browser::Side::Related);
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let mut frame = |events| {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(438.0, 400.0))), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| app.related_panel(ui));
        out.textures_delta.clear();
        let texts: Vec<_> = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.visual_bounding_rect().center())),
            _ => None,
        }).collect();
        (texts, app.related_index())
    };
    let at = |texts: &[(String, egui::Pos2)], name: &str| texts.iter().find(|t| t.0 == name).unwrap_or_else(|| panic!("no {name}")).1;
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    let mut click = |name: &str| {
        let pos = at(&frame(vec![]).0, name);
        frame(vec![egui::Event::PointerMoved(pos)]);
        frame(vec![button(pos, true)]);
        frame(vec![button(pos, false)]);
        frame(vec![])
    };
    click("BPM + KEY");
    let (texts, current) = click("Same artist");
    assert_eq!(current, 2);
    assert!(texts.iter().any(|t| t.0 == "Same artist"));
}

#[test]
fn track_suggestions_menu_and_tree_pick_a_mode_but_not_a_radar() {
    let mut app = App::test_app();
    let dir = tempfile::tempdir().unwrap();
    app.lib = rekordcraft_core::library::Library::open(dir.path()).unwrap();
    app.prefs.side = Some(Side::Sampler);
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let frame = |app: &mut App, tree: bool, events| {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(438.0, 400.0))), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| if tree { app.suggestion_section(ui) } else { app.related_panel(ui) });
        out.textures_delta.clear();
        out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.visual_bounding_rect().center())),
            _ => None,
        }).collect::<Vec<_>>()
    };
    let click = |app: &mut App, tree: bool, name: &str| {
        let texts = frame(app, tree, vec![]);
        let pos = texts.iter().rfind(|t| t.0 == name).unwrap_or_else(|| panic!("no {name} in {texts:?}")).1;
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        for events in [vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)], vec![]] {
            frame(app, tree, events);
        }
    };
    click(&mut app, false, "Mood");
    click(&mut app, false, "Collection Radar");
    assert_eq!(app.prefs.suggestion, Mode::Mood);
    // Any click closes a menu, on a greyed-out item too.
    click(&mut app, false, "Mood");
    click(&mut app, false, "Era");
    assert_eq!(app.prefs.suggestion, Mode::Era);
    app.prefs.side = None;
    click(&mut app, true, "Streaming Radar");
    assert_eq!((app.prefs.side, app.prefs.suggestion), (None, Mode::Era));
    click(&mut app, true, "Association");
    assert_eq!((app.prefs.side, app.prefs.suggestion), (Some(Side::Sampler), Mode::Association));
}
