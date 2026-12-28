//! Related Tracks' condition lists: the one shown, taking rekordbox's over, and the window that
//! edits a list's conditions, laid out as rekordbox's. Also Track Suggestion's modes.

use eframe::egui::{self, Color32, RichText, Sense};
use rekordcraft_core::related::{self, Criteria, KeyMatch, Near, RelatedList, BITRATES, FORMATS};

use rekordcraft_core::suggestion::Mode;

use crate::browser::{stars, Side};
use crate::sidebar::{tree_row_ex, Action};
use crate::{theme, App, Confirm, View};

/// rekordbox's modes that compare analysis data kept on its server.
const RADARS: [&str; 2] = ["Collection Radar", "Streaming Radar"];
const RADAR_NOTE: &str = "Not available: rekordbox compares the tracks on its own server for this.";

const ROW_H: f32 = 32.0;
/// Where the controls and the second column start.
const COL_1: f32 = 230.0;
const COL_2: f32 = 460.0;
const BOX: Color32 = Color32::from_gray(0x1e);

/// A condition list or folder dragged in the tree.
#[derive(Clone)]
pub(crate) struct DragRelated(pub String);

/// What the tree of condition lists asks for. Folders and lists go by their IDs; an empty one
/// is the top.
pub(crate) enum RelatedTree {
    /// Set the conditions of a new list in a folder.
    New(String),
    NewFolder(String),
    /// Show what a list finds in the browser.
    Open(String),
    /// Show a list in the panel.
    Show(String),
    Edit(String),
    /// A new list with the conditions of this one.
    Copy(String),
    ToPlaylist(String),
    StartRename(String),
    CommitRename,
    CancelRename,
    Move(String, String),
    Delete(String),
}

const UNTITLED_FOLDER: &str = "Untitled Folder";

pub(crate) fn folder_open_id(id: &str) -> egui::Id {
    egui::Id::unique(("related-folder-open", id))
}

/// The ⊕ at the right of the title or of a folder.
fn plus(ui: &mut egui::Ui, row: egui::Rect, parent: &str, actions: &mut Vec<Action>) {
    let r = egui::Rect::from_min_size(egui::pos2(row.right() - 22.0, row.top()), egui::vec2(18.0, row.height()));
    let b = egui::Button::new(RichText::new("⊕").size(13.0).color(theme::TEXT)).frame(false);
    if ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt(("related-plus", parent))).add(b).on_hover_text("Create New \"Related Tracks\"").clicked() {
        actions.push(Action::Related(RelatedTree::New(parent.into())));
    }
}

fn menu_item(ui: &mut egui::Ui, name: &str, actions: &mut Vec<Action>, a: RelatedTree) {
    if ui.button(name).clicked() {
        actions.push(Action::Related(a));
        ui.close();
    }
}

fn new_items(ui: &mut egui::Ui, parent: &str, actions: &mut Vec<Action>) {
    menu_item(ui, "Create New \"Related Tracks\"", actions, RelatedTree::New(parent.into()));
    menu_item(ui, "Create New Folder", actions, RelatedTree::NewFolder(parent.into()));
}

/// A list or folder dropped on a folder, or on the title for the top.
fn folder_drop(ui: &egui::Ui, r: &egui::Response, id: &str, actions: &mut Vec<Action>) {
    if r.dnd_hover_payload::<DragRelated>().is_some_and(|d| d.0 != id) {
        ui.painter().rect_stroke(r.rect, 0.0, egui::Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
    }
    if let Some(d) = crate::dropped_on::<DragRelated>(r) {
        actions.push(Action::Related(RelatedTree::Move(d.0.clone(), id.into())));
    }
}

impl App {
    /// The place of the list shown in the panel; a folder is never shown.
    pub(crate) fn related_index(&self) -> usize {
        let lists = &self.prefs.related_lists;
        let i = self.prefs.related_current.min(lists.len().saturating_sub(1));
        if lists.get(i).is_some_and(|l| !l.folder) { i } else { lists.iter().position(|l| !l.folder).unwrap_or(0) }
    }

    pub(crate) fn related_list(&self) -> Option<&RelatedList> {
        self.prefs.related_lists.get(self.related_index()).filter(|l| !l.folder)
    }

    pub(crate) fn related(&self, id: &str) -> Option<&RelatedList> {
        self.prefs.related_lists.iter().find(|l| l.id == id)
    }

    pub(crate) fn show_related_list(&mut self, id: &str) {
        if let Some(i) = self.prefs.related_lists.iter().position(|l| l.id == id) {
            self.prefs.related_current = i;
            self.save_prefs();
        }
    }

    pub(crate) fn edit_related_list(&mut self) {
        if let Some(id) = self.related_list().map(|l| l.id.clone()) {
            self.related_action(RelatedTree::Edit(id));
        }
    }

    /// Change the lists and save them; the one shown stays shown.
    fn change_related<T>(&mut self, change: impl FnOnce(&mut Vec<RelatedList>) -> T) -> T {
        let shown = self.related_list().map(|l| l.id.clone());
        let out = change(&mut self.prefs.related_lists);
        self.prefs.related_current = self.prefs.related_lists.iter().position(|l| Some(&l.id) == shown.as_ref()).unwrap_or(self.related_index());
        self.save_prefs();
        out
    }

    /// rekordbox's lists were read.
    pub(crate) fn related_read(&mut self, theirs: Vec<RelatedList>) {
        if theirs.is_empty() || theirs == self.prefs.related_rekordbox {
            return;
        }
        let seen = std::mem::replace(&mut self.prefs.related_rekordbox, theirs.clone());
        self.change_related(|lists| *lists = related::take_over(lists, &seen, &theirs));
        self.leave_lost_list();
    }

    /// OK in the conditions window.
    fn set_related_list(&mut self, list: RelatedList) {
        if let Some(i) = self.prefs.related_lists.iter().position(|l| l.id == list.id) {
            self.prefs.related_lists[i] = list;
            self.save_prefs();
        } else if list.is_own() {
            // A new one.
            let id = list.id.clone();
            let name = related::free_name(&self.prefs.related_lists, &list.name);
            self.open_related_folder(&list.parent);
            self.change_related(|lists| related::insert(lists, RelatedList { name, ..list }));
            self.related_action(RelatedTree::Open(id));
        }
        // Otherwise rekordbox deleted it while the window was open.
    }

    /// Go back to the collection when the list shown in the browser is no longer there.
    fn leave_lost_list(&mut self) {
        if matches!(&self.view, View::Related(id) if self.related(id).is_none()) {
            self.set_view(View::Collection);
        }
    }

    fn open_related_folder(&self, id: &str) {
        self.ctx.data_mut(|d| d.insert_persisted(folder_open_id(id), true));
    }

    /// Open the conditions window, unless it is open: what was changed in it stays.
    fn open_related_edit(&mut self, list: Option<RelatedList>) {
        if self.related_edit.is_none() {
            self.related_edit = list;
        }
    }

    pub(crate) fn related_action(&mut self, a: RelatedTree) {
        match a {
            RelatedTree::New(parent) => {
                let criteria = Criteria::default();
                self.open_related_edit(Some(RelatedList { id: related::new_id(&self.prefs.related_lists), name: criteria.auto_name(), criteria, parent, folder: false }));
            }
            RelatedTree::Copy(id) => {
                let id_new = related::new_id(&self.prefs.related_lists);
                let copy = self.related(&id).map(|l| RelatedList { id: id_new, ..l.clone() });
                self.open_related_edit(copy);
            }
            RelatedTree::Edit(id) => self.open_related_edit(self.related(&id).cloned()),
            RelatedTree::Open(id) => self.set_view(View::Related(id)),
            RelatedTree::Show(id) => {
                self.show_related_list(&id);
                let side = Some(Side::Related);
                if self.prefs.side != side {
                    self.toggle_side(side);
                }
            }
            RelatedTree::NewFolder(parent) => {
                let id = related::new_id(&self.prefs.related_lists);
                self.open_related_folder(&parent);
                let folder = RelatedList { id: id.clone(), name: UNTITLED_FOLDER.into(), parent, folder: true, ..Default::default() };
                self.change_related(|lists| related::insert(lists, folder));
                self.related_action(RelatedTree::StartRename(id));
            }
            RelatedTree::ToPlaylist(id) => {
                if let Some(l) = self.related(&id).cloned() {
                    self.related_to_playlist(&l);
                }
            }
            RelatedTree::StartRename(id) => {
                self.related_renaming = self.related(&id).map(|l| (id, l.name.clone()));
                self.rename_needs_focus = true;
            }
            RelatedTree::CancelRename => self.related_renaming = None,
            RelatedTree::CommitRename => {
                let Some((id, name)) = self.related_renaming.take().filter(|r| !r.1.trim().is_empty()) else { return };
                self.change_related(|lists| {
                    if let Some(l) = lists.iter_mut().find(|l| l.id == id) {
                        l.name = name.trim().into();
                    }
                });
            }
            RelatedTree::Move(id, parent) => {
                self.change_related(|lists| related::move_to(lists, &id, &parent));
            }
            RelatedTree::Delete(id) => self.confirm = Some(Confirm::DeleteRelated(id)),
        }
    }

    pub(crate) fn delete_related(&mut self, id: &str) {
        let gone = related::under(&self.prefs.related_lists, id);
        self.change_related(|lists| lists.retain(|l| !gone.contains(&l.id)));
        self.related_key = None;
        self.related_edit.take_if(|l| gone.contains(&l.id));
        self.leave_lost_list();
    }

    /// The lists and folders in a folder, for the panel title's menu.
    pub(crate) fn related_menu(&self, ui: &mut egui::Ui, parent: &str, chosen: &mut Option<String>) {
        let shown = self.related_list().map(|l| &l.id);
        for l in related::children(&self.prefs.related_lists, parent) {
            if l.folder {
                ui.menu_button(&l.name, |ui| self.related_menu(ui, &l.id, chosen));
            } else if ui.selectable_label(Some(&l.id) == shown, &l.name).clicked() {
                *chosen = Some(l.id.clone());
                ui.close();
            }
        }
    }

    /// ⊕, the menu and the drop place on the tree's title row.
    pub(crate) fn related_title(&mut self, ui: &mut egui::Ui, rect: egui::Rect, actions: &mut Vec<Action>) {
        let title = ui.interact(rect, ui.scope_id().with("related-title"), Sense::click());
        plus(ui, rect, "", actions);
        title.context_menu(|ui| {
            theme::rb_menu_style(ui);
            new_items(ui, "", actions);
        });
        folder_drop(ui, &title, "", actions);
    }

    /// The tree's Related Tracks section.
    pub(crate) fn related_section(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if self.prefs.related_lists.iter().any(|l| l.id.is_empty()) {
            related::fill_ids(&mut self.prefs.related_lists);
        }
        if ui.input(|i| i.pointer.any_pressed()) {
            self.related_key = None;
        }
        if let Some(id) = self.related_key.clone().filter(|_| self.confirm.is_none() && !ui.ctx().text_edit_focused()) {
            // Taken here, so that the track list does not see the key.
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete) || i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace)) {
                actions.push(Action::Related(RelatedTree::Delete(id)));
            }
        }
        self.related_rows(ui, "", 0, actions);
    }

    fn related_rows(&mut self, ui: &mut egui::Ui, parent: &str, depth: usize, actions: &mut Vec<Action>) {
        let rows: Vec<(String, String, bool)> = related::children(&self.prefs.related_lists, parent).map(|l| (l.id.clone(), l.name.clone(), l.folder)).collect();
        for (id, name, folder) in rows {
            let mut act = |a| actions.push(Action::Related(a));
            if let Some((_, text)) = self.related_renaming.as_mut().filter(|(r, _)| *r == id) {
                ui.horizontal(|ui| {
                    ui.add_space(12.0 + depth as f32 * 14.0);
                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(ui.available_width() - 8.0));
                    if std::mem::take(&mut self.rename_needs_focus) {
                        r.request_focus();
                        r.scroll_to_me(None);
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        act(RelatedTree::CancelRename);
                    } else if r.lost_focus() {
                        act(RelatedTree::CommitRename);
                    }
                });
                continue;
            }
            let open = folder && ui.ctx().data_mut(|d| *d.get_persisted_mut_or(folder_open_id(&id), true));
            let label = if folder { format!("📁 {name}") } else { name };
            let r = tree_row_ex(ui, depth, folder.then_some(open), &label, None, matches!(&self.view, View::Related(v) if *v == id), Sense::click_and_drag());
            if r.clicked() {
                self.related_key = Some(id.clone());
                if folder {
                    ui.ctx().data_mut(|d| d.insert_persisted(folder_open_id(&id), !open));
                } else {
                    act(RelatedTree::Open(id.clone()));
                }
            }
            if r.drag_started() {
                r.dnd_set_drag_payload(DragRelated(id.clone()));
            }
            r.context_menu(|ui| {
                theme::rb_menu_style(ui);
                if folder {
                    new_items(ui, &id, actions);
                    ui.separator();
                    self.shortcut_item(ui, crate::shortcuts::Target::Related(id.clone()), actions);
                    menu_item(ui, "Rename", actions, RelatedTree::StartRename(id.clone()));
                    menu_item(ui, "Delete Folder", actions, RelatedTree::Delete(id.clone()));
                    return;
                }
                menu_item(ui, "Display on Subpanel", actions, RelatedTree::Show(id.clone()));
                self.shortcut_item(ui, crate::shortcuts::Target::Related(id.clone()), actions);
                ui.separator();
                menu_item(ui, "Change the criteria for \"Related tracks\"", actions, RelatedTree::Edit(id.clone()));
                menu_item(ui, "Copy the criteria to create new \"Related Tracks\"", actions, RelatedTree::Copy(id.clone()));
                menu_item(ui, "Turn the \"Related Tracks\" into a playlist", actions, RelatedTree::ToPlaylist(id.clone()));
                ui.separator();
                menu_item(ui, "Delete \"Related Tracks\"", actions, RelatedTree::Delete(id.clone()));
            });
            if folder {
                plus(ui, r.rect, &id, actions);
                folder_drop(ui, &r, &id, actions);
            }
            if open {
                self.related_rows(ui, &id, depth + 1, actions);
            }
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

    /// The tree's Track Suggestion section: a click shows the list in the browser.
    pub(crate) fn suggestion_section(&mut self, ui: &mut egui::Ui) {
        ui.add_enabled_ui(false, |ui| {
            for name in RADARS {
                tree_row_ex(ui, 0, None, name, None, false, Sense::click()).on_disabled_hover_text(RADAR_NOTE);
            }
        });
        for mode in Mode::ALL {
            let r = tree_row_ex(ui, 0, None, mode.name(), None, self.view == View::Suggestion(mode), Sense::click());
            if r.clicked() {
                self.set_view(View::Suggestion(mode));
            }
            r.context_menu(|ui| {
                theme::rb_menu_style(ui);
                if ui.button("Display on Subpanel").clicked() {
                    self.show_suggestion(mode);
                    if self.prefs.side != Some(Side::Sampler) {
                        self.toggle_side(Some(Side::Sampler));
                    }
                    ui.close();
                }
            });
        }
    }

    /// Draw the conditions window while it is open.
    pub(crate) fn related_window(&mut self, ctx: &egui::Context) {
        let Some(mut list) = self.related_edit.take() else { return };
        let mut done = None;
        let builder = egui::ViewportBuilder::default().with_title("Criteria").with_inner_size([762.0, 712.0]).with_resizable(false);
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
            Some(true) => self.set_related_list(list),
            Some(false) => {}
            None => self.related_edit = Some(list),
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
    // A name made from the conditions follows them until another is typed.
    let auto = list.name == list.criteria.auto_name();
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
        egui::CollapsingHeader::new(RichText::new(format!("File format: {}", c.formats_name().replace('_', ", "))).size(13.0)).id_salt("formats").show(ui, |ui| {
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
            ui.add_enabled_ui(c.has_bitrate(), |ui| {
                ui.horizontal(|ui| {
                    ui.label("Bitrate ≥");
                    let names = BITRATES.map(|n| (n, format!("{n} kbps")));
                    let options: Vec<(u32, &str)> = names.iter().map(|(n, s)| (*n, s.as_str())).chain([(0, "Any")]).collect();
                    combo(ui, "bitrate", 100.0, &mut c.bitrate_min, &options);
                    ui.label(RichText::new("MP3 and AAC").color(theme::DIM));
                });
            });
        });
    });
    if auto {
        list.name = list.criteria.auto_name();
    }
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
    let mut edited = app.related_edit.take().unwrap();
    edited.name = "Edited".into();
    app.set_related_list(edited);
    app.related_read(vec![list("4", "New"), list("3", "Other"), list("2", "Mine")]);
    let names: Vec<&str> = app.prefs.related_lists.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["New", "Edited", "Mine"]);
    assert_eq!(app.related_index(), 1);
    app.related_read(Vec::new());
    assert_eq!(app.prefs.related_lists.len(), 3, "nothing read changes nothing");
}

#[test]
fn lists_and_folders_are_made_moved_and_deleted_in_the_tree() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::test_app();
    app.lib = rekordcraft_core::library::Library::open(dir.path()).unwrap();
    app.prefs.side = None;
    let ctx = app.ctx.clone();
    theme::apply(&ctx);
    let frame = |app: &mut App, events| {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 400.0))), events, ..Default::default() };
        let mut actions = Vec::new();
        let mut out = ctx.run_ui(input, |ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), Sense::hover());
            app.related_title(ui, r, &mut actions);
            app.related_section(ui, &mut actions);
        });
        out.textures_delta.clear();
        for a in actions {
            app.sidebar_action(&ctx, a);
        }
        out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.visual_bounding_rect().center())),
            _ => None,
        }).collect::<Vec<_>>()
    };
    let at = |app: &mut App, name: &str| {
        let texts = frame(app, vec![]);
        texts.iter().find(|t| t.0 == name).unwrap_or_else(|| panic!("no {name} in {texts:?}")).1
    };
    let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
    let press = |app: &mut App, pos, button| {
        let button = |pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() };
        for events in [vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)], vec![], vec![]] {
            frame(app, events);
        }
    };
    let click = |app: &mut App, name: &str, button| {
        let pos = at(app, name);
        press(app, pos, button);
    };
    let (left, right) = (egui::PointerButton::Primary, egui::PointerButton::Secondary);
    // ⊕ on the title opens the window; nothing is added before OK.
    press(&mut app, egui::pos2(286.0, 10.0), left);
    let mut new = app.related_edit.take().expect("the conditions window opens");
    assert_eq!((app.prefs.related_lists.len(), new.name.as_str()), (3, "All File Formats"));
    new.name = "Mine".into();
    app.set_related_list(new);
    let shown = |app: &App| match &app.view {
        View::Related(id) => app.related(id).unwrap().clone(),
        _ => panic!("no list in the browser"),
    };
    assert_eq!((shown(&app).name.as_str(), app.prefs.side), ("Mine", None));
    // A folder, named at once.
    let title = at(&mut app, "Mine") - egui::vec2(0.0, 20.0);
    press(&mut app, title, right);
    click(&mut app, "Create New Folder", left);
    assert_eq!(app.related_renaming.as_ref().unwrap().1, UNTITLED_FOLDER);
    app.related_renaming.as_mut().unwrap().1 = "Night".into();
    frame(&mut app, vec![key(egui::Key::Enter)]);
    let (from, to) = (at(&mut app, "Mine"), at(&mut app, "📁 Night"));
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: left, pressed, modifiers: Default::default() };
    for events in [vec![egui::Event::PointerMoved(from)], vec![button(from, true)], vec![egui::Event::PointerMoved(from + egui::vec2(12.0, 0.0))], vec![egui::Event::PointerMoved(to)], vec![button(to, false)], vec![]] {
        frame(&mut app, events);
    }
    let folder = app.prefs.related_lists.iter().find(|l| l.folder).unwrap().id.clone();
    let mine = shown(&app);
    assert_eq!((mine.name.as_str(), &mine.parent), ("Mine", &folder), "dropped on the folder, still the one shown");
    // The copy gets a name of its own, in the same folder.
    click(&mut app, "Mine", right);
    click(&mut app, "Copy the criteria to create new \"Related Tracks\"", left);
    let copy = app.related_edit.take().unwrap();
    app.set_related_list(copy);
    assert_eq!((shown(&app).name, shown(&app).parent), ("Mine (1)".to_string(), folder.clone()));
    click(&mut app, "Mine (1)", right);
    click(&mut app, "Display on Subpanel", left);
    assert_eq!((app.related_list().unwrap().name.as_str(), app.prefs.side), ("Mine (1)", Some(Side::Related)));
    // Delete asks first and takes the folder with what is in it.
    click(&mut app, "📁 Night", left);
    frame(&mut app, vec![key(egui::Key::Delete)]);
    assert!(matches!(&app.confirm, Some(Confirm::DeleteRelated(id)) if *id == folder));
    app.confirm = None;
    app.delete_related(&folder);
    assert_eq!(app.prefs.related_lists.len(), 3);
    assert!(app.view == View::Collection);
    assert!(app.related_list().is_some(), "another list takes its place in the panel");
    // Clicked elsewhere, the key is the track list's again.
    click(&mut app, "Same artist", left);
    press(&mut app, egui::pos2(100.0, 390.0), left);
    frame(&mut app, vec![key(egui::Key::Delete)]);
    assert!(app.confirm.is_none());
    for id in app.prefs.related_lists.iter().map(|l| l.id.clone()).collect::<Vec<_>>() {
        app.delete_related(&id);
    }
    assert!(app.related_list().is_none());
    frame(&mut app, vec![]);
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
    assert!(app.view == View::Collection);
    click(&mut app, true, "Association");
    assert!(app.view == View::Suggestion(Mode::Association) && app.prefs.side.is_none(), "the list, not the panel");
}
