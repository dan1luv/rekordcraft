//! Hot Cue Bank Lists: up to eight hot cues, from any tracks, that players load onto their
//! pads A–H. The tree under the playlists, and the list shown in the browser area.
//!
//! In EXPORT with one player a pad works as a hot cue does: an empty one takes the place (or the
//! playing loop) of the loaded track, a set one plays from there, loading its track first.

use eframe::egui::{self, Color32, RichText, Sense};
use rekordcraft_core::anlz::Cue;
use rekordcraft_core::library::{BankEntry, HotCueBank, Library, BANK_SLOTS};

use crate::deck::PlayerLayout;
use crate::sidebar::{tree_row_ex, Action, ListId};
use crate::{theme, App, Confirm, DragTracks, View};

const UNTITLED: &str = "Untitled Hot Cue Bank List";
const UNTITLED_FOLDER: &str = "Untitled Folder";
const TITLE_H: f32 = 28.0;
const HEAD_H: f32 = 28.0;
const ROW_H: f32 = 34.0;
const PAD: f32 = 25.0;
const FIELD_H: f32 = 20.0;

/// A bank list or folder dragged in the tree.
#[derive(Clone)]
pub struct DragBank(pub u32);

enum BankAction {
    Press(u32),
    Clear(u32),
    Swap(u32, u32),
    Load(u32),
}

fn letter(slot: u32) -> char {
    crate::waveform::hot_cue_letter(slot)
}

/// 01:23:456, as rekordbox's bank lists write it.
fn cue_time(ms: u32) -> String {
    format!("{:02}:{:02}:{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

pub(crate) fn bank_open_id(id: u32) -> egui::Id {
    egui::Id::unique(("bank-folder-open", id))
}

impl App {
    pub(crate) fn bank(&self, id: u32) -> Option<&HotCueBank> {
        self.lib.hot_cue_banks.iter().find(|b| b.id == id)
    }

    /// The hot cues of tracks into a bank list, with a status line saying how many fitted.
    pub(crate) fn add_hot_cues_to_bank(&mut self, bank: u32, ids: &[u32]) {
        let entries: Vec<_> = ids.iter().flat_map(|id| self.lib.hot_cue_entries(*id)).collect();
        let total = entries.len();
        let added = self.lib.add_to_bank(bank, entries);
        let name = self.bank(bank).map(|b| b.name.clone()).unwrap_or_default();
        self.status = if total == 0 {
            "These tracks have no hot cues to add".into()
        } else if added < total {
            format!("Added {added} of {total} hot cues to {name}: a bank list holds {BANK_SLOTS}")
        } else {
            format!("Added {added} hot cue(s) to {name}")
        };
        self.save();
    }

    /// A new bank list, selected, filled with the hot cues of `ids`; its name is typed next.
    pub(crate) fn new_bank(&mut self, parent: u32, ids: &[u32]) -> u32 {
        let id = self.new_bank_node(parent, false);
        if !ids.is_empty() {
            self.add_hot_cues_to_bank(id, ids);
        }
        self.set_view(View::Bank(id));
        id
    }

    fn new_bank_node(&mut self, parent: u32, folder: bool) -> u32 {
        let name = if folder { UNTITLED_FOLDER } else { UNTITLED };
        let id = self.lib.create_bank_node(name, parent, folder);
        for key in [crate::sidebar::section_open_id("banks"), bank_open_id(parent)] {
            self.ctx.data_mut(|d| d.insert_persisted(key, true));
        }
        self.bank_renaming = Some((id, name.into()));
        self.rename_needs_focus = true;
        self.save();
        id
    }

    /// What the tree's rows and menus ask for.
    pub(crate) fn bank_action(&mut self, a: BankTree) {
        match a {
            BankTree::New(parent, ids) => {
                self.new_bank(parent, &ids);
            }
            BankTree::NewFolder(parent) => {
                self.new_bank_node(parent, true);
            }
            BankTree::StartRename(id) => {
                self.bank_renaming = self.bank(id).map(|b| (id, b.name.clone()));
                self.rename_needs_focus = true;
            }
            BankTree::CancelRename => self.bank_renaming = None,
            BankTree::CommitRename => {
                let Some((id, name)) = self.bank_renaming.take() else { return };
                if let Some(b) = self.lib.bank_mut(id).filter(|_| !name.trim().is_empty()) {
                    b.name = name.trim().to_owned();
                    self.save();
                }
            }
            BankTree::Move(id, parent) => {
                if self.lib.move_bank(id, parent) {
                    self.save();
                }
            }
            BankTree::Delete(id) => self.confirm = Some(Confirm::DeleteBank(id)),
            BankTree::Add(id, ids) => self.add_hot_cues_to_bank(id, &ids),
        }
    }

    pub(crate) fn delete_bank(&mut self, id: u32) {
        self.lib.delete_bank(id);
        if matches!(self.view, View::Bank(b) if self.bank(b).is_none()) {
            self.set_view(View::Collection);
        }
        self.save();
    }

    /// Whether the pads and × of a bank list show: with a single player, as in rekordbox.
    fn bank_pads(&self) -> bool {
        !self.performance() && matches!(self.prefs.player_layout, PlayerLayout::One | PlayerLayout::Simple)
    }

    /// A pad of a bank list: keep the player's place in an empty one, play a set one.
    fn bank_pressed(&mut self, id: u32, slot: u32) {
        if let Some(e) = self.bank(id).and_then(|b| b.slot(slot)).cloned() {
            self.play_bank_entry(&e);
            return;
        }
        if self.protected() {
            return;
        }
        let Some(track_id) = self.deck.track_id.filter(|_| self.player.is_ready()) else {
            self.status = "Load a track to save its cue here".into();
            return;
        };
        if Library::is_drive_track(track_id) {
            self.status = "Only tracks of the collection can be saved in a Hot Cue Bank List".into();
            return;
        }
        let ms = |s: f64| (s * 1000.0).round() as u32;
        let (time_ms, loop_end_ms) = match self.player.looping() {
            Some((a, b)) => (ms(a), Some(ms(b))),
            None => (ms(self.quantized(self.player.position_s())), None),
        };
        if let Some(b) = self.lib.bank_mut(id) {
            b.put(BankEntry { slot, track_id, time_ms, loop_end_ms, comment: String::new() });
        }
        self.save();
    }

    fn play_bank_entry(&mut self, e: &BankEntry) {
        if self.deck.track_id != Some(e.track_id) || !(self.player.is_ready() || self.player.is_loading()) {
            self.load_into_deck(e.track_id);
            if self.deck.track_id != Some(e.track_id) {
                self.status = "The track of this cue is not in the collection".into();
                return;
            }
        }
        let mut cue = Cue::point(0, e.time_ms);
        cue.loop_end_ms = e.loop_end_ms;
        self.deck.call = Some(cue);
    }

    pub(crate) fn bank_view(&mut self, ui: &mut egui::Ui, id: u32) {
        let Some(bank) = self.bank(id).cloned() else {
            ui.label("This bank list no longer exists");
            return;
        };
        let mut actions: Vec<BankAction> = Vec::new();
        let (title, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), TITLE_H), Sense::hover());
        ui.painter().rect_filled(title, 0.0, Color32::from_gray(0x1e));
        ui.painter().with_clip_rect(title).text(title.left_center() + egui::vec2(10.0, 0.0), egui::Align2::LEFT_CENTER, &bank.name, egui::FontId::proportional(14.3), theme::TEXT);

        // The whole area takes dropped tracks.
        let area = ui.available_rect_before_wrap();
        ui.painter().rect_filled(area, 0.0, Color32::BLACK);
        let drop = ui.interact(area, ui.scope_id().with(("bank-drop", id)), Sense::hover());
        let pads = self.bank_pads();
        egui::ScrollArea::vertical().id_salt(("bank", id)).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let (all, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), HEAD_H + ROW_H * BANK_SLOTS as f32 + 8.0), Sense::hover());
            let left = all.left() + 10.0 + PAD + 14.0;
            let time_w = 92.0;
            let right = all.right() - if pads { 42.0 } else { 12.0 };
            let names = (right - time_w - left - 28.0).max(80.0);
            let split = left + names * 0.53;
            let columns = [(left, split), (split + 14.0, split + 14.0 + names * 0.47), (right - time_w, right)];
            for ((x, _), label) in columns.iter().zip(["Track Title", "Artist", "Time"]) {
                ui.painter().text(egui::pos2(*x, all.top() + HEAD_H * 0.55), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(12.5), theme::DIM);
            }
            for slot in 1..=BANK_SLOTS as u32 {
                let y = all.top() + HEAD_H + ROW_H * (slot as f32 - 0.5);
                let row = egui::Rect::from_x_y_ranges(all.x_range(), y - ROW_H / 2.0..=y + ROW_H / 2.0);
                let entry = bank.slot(slot);
                let track = entry.and_then(|e| self.lib.track(e.track_id));
                let texts = match entry {
                    None => Default::default(),
                    Some(e) => {
                        let (title, artist) = track.map_or(("(missing track)".into(), String::new()), |t| (t.display_title(), t.artist.clone()));
                        [title, artist, cue_time(e.time_ms)]
                    }
                };
                let resp = ui.interact(row, ui.scope_id().with(("bank-row", id, slot)), Sense::click());
                for ((a, b), text) in columns.iter().zip(&texts) {
                    let r = egui::Rect::from_x_y_ranges(*a..=*b, y - FIELD_H / 2.0..=y + FIELD_H / 2.0);
                    let p = ui.painter();
                    p.rect_stroke(r, 0.0, egui::Stroke::new(1.0, Color32::from_gray(0x40)), egui::StrokeKind::Inside);
                    p.with_clip_rect(r.shrink(2.0).intersect(ui.clip_rect())).text(r.left_center() + egui::vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(13.5), theme::TEXT);
                }
                if let Some(e) = entry {
                    if resp.double_clicked() {
                        actions.push(BankAction::Load(e.track_id));
                    }
                    resp.context_menu(|ui| {
                        theme::rb_menu_style(ui);
                        for (label, on, act) in [
                            ("Load Track", true, BankAction::Load(e.track_id)),
                            ("Move Up", slot > 1, BankAction::Swap(slot, slot - 1)),
                            ("Move Down", slot < BANK_SLOTS as u32, BankAction::Swap(slot, slot + 1)),
                            (&format!("Clear Hot Cue Bank {}", letter(slot)), true, BankAction::Clear(slot)),
                        ] {
                            if ui.add_enabled(on, egui::Button::new(label)).clicked() {
                                actions.push(act);
                                ui.close();
                            }
                        }
                    });
                }
                if !pads {
                    continue;
                }
                let pad = egui::Rect::from_center_size(egui::pos2(all.left() + 10.0 + PAD / 2.0, y), egui::Vec2::splat(PAD));
                let r = ui.interact(pad, ui.scope_id().with(("bank-pad", id, slot)), Sense::click());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Hot Cue Bank {}", letter(slot))));
                let p = ui.painter();
                p.rect_filled(pad, 1.0, Color32::from_gray(if r.hovered() { 0x48 } else { 0x38 }));
                let inner = pad.shrink(6.0);
                let ink = match entry {
                    Some(e) => {
                        p.rect_filled(inner, 0.0, if e.loop_end_ms.is_some() { crate::waveform::HOT_LOOP } else { crate::waveform::hot_cue_color(slot) });
                        Color32::BLACK
                    }
                    None => Color32::from_gray(if r.hovered() { 0x90 } else { 0x14 }),
                };
                p.text(inner.center(), egui::Align2::CENTER_CENTER, letter(slot), theme::bold(12.5), ink);
                let hint = match entry {
                    Some(e) if e.loop_end_ms.is_some() => "Play this loop",
                    Some(_) => "Play from this cue",
                    None => "Save the player's position or loop here",
                };
                if crate::deck::pressed(ui, &r.on_hover_text(hint)) {
                    actions.push(BankAction::Press(slot));
                }
                let x = egui::pos2(all.right() - 21.0, y);
                let r = ui.interact(egui::Rect::from_center_size(x, egui::Vec2::splat(16.0)), ui.scope_id().with(("bank-x", id, slot)), Sense::click());
                let p = ui.painter();
                p.circle_filled(x, 5.5, Color32::from_gray(if r.hovered() && entry.is_some() { 0xff } else { 0xa0 }));
                for s in [-1.0, 1.0] {
                    p.line_segment([x + egui::vec2(-2.2, -2.2 * s), x + egui::vec2(2.2, 2.2 * s)], egui::Stroke::new(1.3, Color32::BLACK));
                }
                if r.clicked() {
                    actions.push(BankAction::Clear(slot));
                }
            }
        });
        if drop.dnd_hover_payload::<DragTracks>().is_some() {
            ui.painter().rect_stroke(area.shrink(1.0), 0.0, egui::Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Inside);
        }
        if let Some(t) = drop.dnd_release_payload::<DragTracks>() {
            if !self.protected() {
                self.add_hot_cues_to_bank(id, &t.0);
            }
        }
        // Delete on the keyboard: the list itself, as in rekordbox.
        if self.has_keys() && self.confirm.is_none() && !ui.ctx().text_edit_focused() && ui.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)) && !self.protected() {
            self.confirm = Some(Confirm::DeleteBank(id));
        }

        for a in actions {
            match a {
                BankAction::Load(t) => self.load_into_deck(t),
                BankAction::Press(slot) => self.bank_pressed(id, slot),
                BankAction::Clear(_) | BankAction::Swap(..) => {
                    if self.protected() {
                        continue;
                    }
                    if let Some(b) = self.lib.bank_mut(id) {
                        match a {
                            BankAction::Clear(slot) => b.clear(slot),
                            BankAction::Swap(x, y) => b.swap(x, y),
                            _ => {}
                        }
                    }
                    self.save();
                }
            }
        }
    }

    /// Hot Cue Bank Lists, under the playlists: ⊕ makes one; dropping tracks on one adds
    /// their hot cues.
    pub(crate) fn banks_section(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.add_space(6.0);
        let (open, header) = crate::sidebar::section_row(ui, "banks", "Hot Cue Bank Lists");
        let plus = egui::Rect::from_min_size(egui::pos2(header.rect.right() - 22.0, header.rect.top()), egui::vec2(18.0, header.rect.height()));
        let mut plus_ui = ui.new_child(egui::UiBuilder::new().max_rect(plus));
        let b = egui::Button::new(RichText::new("⊕").size(13.0).color(theme::TEXT)).frame(false);
        if plus_ui.add(b).on_hover_text("Create New Hot Cue Bank List").clicked() {
            actions.push(Action::Bank(BankTree::New(0, vec![])));
        }
        header.context_menu(|ui| {
            theme::rb_menu_style(ui);
            new_menu(ui, 0, actions);
        });
        bank_drops(ui, &header, 0, true, actions);
        if !open {
            return;
        }
        if self.lib.hot_cue_banks.is_empty() {
            crate::sidebar::empty_note(ui, "Drop tracks on the title to collect their hot cues");
        }
        self.bank_rows(ui, 0, 1, actions);
    }

    fn bank_rows(&mut self, ui: &mut egui::Ui, parent: u32, depth: usize, actions: &mut Vec<Action>) {
        let rows: Vec<HotCueBank> = self.lib.hot_cue_banks.iter().filter(|b| b.parent == parent).cloned().collect();
        for b in rows {
            let id = b.id;
            if let Some((_, text)) = self.bank_renaming.as_mut().filter(|(r, _)| *r == id) {
                ui.horizontal(|ui| {
                    ui.add_space(12.0 + depth as f32 * 14.0);
                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(ui.available_width() - 8.0));
                    if self.rename_needs_focus {
                        r.request_focus();
                        r.scroll_to_me(None);
                        self.rename_needs_focus = false;
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        actions.push(Action::Bank(BankTree::CancelRename));
                    } else if r.lost_focus() {
                        actions.push(Action::Bank(BankTree::CommitRename));
                    }
                });
                continue;
            }
            let open = b.is_folder && ui.ctx().data_mut(|d| *d.get_persisted_mut_or(bank_open_id(id), true));
            let icon = if b.is_folder { "📁" } else { "▦" };
            let r = tree_row_ex(ui, depth, b.is_folder.then_some(open), &format!("{icon} {}", b.name), (!b.is_folder).then_some(b.entries.len()), self.view == View::Bank(id), Sense::click_and_drag());
            if r.double_clicked() {
                actions.push(Action::Bank(BankTree::StartRename(id)));
            } else if r.clicked() && b.is_folder {
                ui.ctx().data_mut(|d| d.insert_persisted(bank_open_id(id), !open));
            } else if r.clicked() {
                actions.push(Action::Select(View::Bank(id)));
            }
            if r.drag_started() {
                r.dnd_set_drag_payload(DragBank(id));
            }
            bank_drops(ui, &r, id, b.is_folder, actions);
            r.context_menu(|ui| {
                theme::rb_menu_style(ui);
                if b.is_folder {
                    new_menu(ui, id, actions);
                    ui.separator();
                } else {
                    self.artwork_menu(ui, ListId::Bank(id), actions);
                }
                self.shortcut_item(ui, crate::shortcuts::Target::Bank(id), actions);
                if ui.button("Rename").clicked() {
                    actions.push(Action::Bank(BankTree::StartRename(id)));
                    ui.close();
                }
                for d in &self.devices {
                    let label = format!("Export to {}", self.device_label(d));
                    let can = self.can_export(d) && self.lib.banks_under(id).iter().any(|l| self.bank(*l).is_some_and(|l| !l.entries.is_empty()));
                    if ui.add_enabled(can, egui::Button::new(label)).clicked() {
                        actions.push(Action::ExportBankTo(d.clone(), id));
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button(if b.is_folder { "Delete Folder…" } else { "Delete Hot Cue Bank List…" }).clicked() {
                    actions.push(Action::Bank(BankTree::Delete(id)));
                    ui.close();
                }
            });
            if open {
                self.bank_rows(ui, id, depth + 1, actions);
            }
        }
    }
}

/// What a row of the bank lists' tree asks for.
pub(crate) enum BankTree {
    /// A new list in a folder (0 = root), with the hot cues of these tracks.
    New(u32, Vec<u32>),
    NewFolder(u32),
    StartRename(u32),
    CommitRename,
    CancelRename,
    /// A list or folder into a folder.
    Move(u32, u32),
    Delete(u32),
    /// Hot cues of tracks into a list.
    Add(u32, Vec<u32>),
}

fn new_menu(ui: &mut egui::Ui, parent: u32, actions: &mut Vec<Action>) {
    if ui.button("Create New Hot Cue Bank List").clicked() {
        actions.push(Action::Bank(BankTree::New(parent, vec![])));
        ui.close();
    }
    if ui.button("Create New Folder").clicked() {
        actions.push(Action::Bank(BankTree::NewFolder(parent)));
        ui.close();
    }
}

/// Tracks dropped on a list add their hot cues, on a folder (0 = the title) make a new list;
/// lists and folders dropped on a folder move there.
fn bank_drops(ui: &egui::Ui, r: &egui::Response, id: u32, folder: bool, actions: &mut Vec<Action>) {
    if r.dnd_hover_payload::<DragTracks>().is_some() || (folder && r.dnd_hover_payload::<DragBank>().is_some_and(|b| b.0 != id)) {
        ui.painter().rect_stroke(r.rect, 0.0, egui::Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
    }
    if let Some(t) = crate::dropped_on::<DragTracks>(r) {
        actions.push(Action::Bank(if folder { BankTree::New(id, t.0.clone()) } else { BankTree::Add(id, t.0.clone()) }));
    }
    if folder {
        if let Some(b) = crate::dropped_on::<DragBank>(r) {
            actions.push(Action::Bank(BankTree::Move(b.0, id)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_core::library::Track;

    fn app(dir: &std::path::Path) -> App {
        let mut app = App::test_app();
        app.lib = Library::open(&dir.join("lib")).unwrap();
        app.prefs.mode = crate::perform::Mode::Export;
        app.prefs.settings.auto_cue = Some([false; 4]);
        app.deck.quantize = false;
        app
    }

    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0))), events, ..Default::default() };
        let View::Bank(id) = app.view else { panic!("no bank list open") };
        ctx.run_ui(input, |ui| app.bank_view(ui, id)).textures_delta.clear();
    }

    fn click(app: &mut App, ctx: &egui::Context, x: f32, slot: u32) {
        let pos = egui::pos2(x, TITLE_H + 3.0 + HEAD_H + ROW_H * (slot as f32 - 0.5));
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(app, ctx, vec![egui::Event::PointerMoved(pos)]);
        frame(app, ctx, vec![button(true)]);
        frame(app, ctx, vec![button(false)]);
    }

    /// Draw the player until its track is decoded.
    fn decoded(app: &mut App, ctx: &egui::Context) {
        for _ in 0..500 {
            ctx.run_ui(Default::default(), |ui| app.deck_ui(ui)).textures_delta.clear();
            if app.player.is_ready() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the track was not decoded");
    }

    #[test]
    fn a_pad_keeps_the_players_place_and_plays_from_it() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let ids = ["One", "Two"].map(|name| {
            let path = crate::audio::write_wav(dir.path(), &format!("{name}.wav"), 44_100, &vec![0.1; 2 * 44_100 * 8]).unwrap();
            app.lib.add_track(Track { path, title: name.into(), analyzed: true, ..Default::default() })
        });
        let ctx = egui::Context::default();
        let bank = app.new_bank(0, &[]);
        let (pad, cross) = (22.0, 879.0);
        let slots = |app: &App| app.bank(bank).unwrap().entries.iter().map(|e| (e.slot, e.track_id, e.time_ms, e.loop_end_ms)).collect::<Vec<_>>();
        click(&mut app, &ctx, pad, 1);
        assert!(slots(&app).is_empty() && app.status.starts_with("Load a track"));

        app.load_into_deck(ids[0]);
        decoded(&mut app, &ctx);
        app.player.seek(2.5);
        click(&mut app, &ctx, pad, 3);
        app.player.set_loop(Some((4.0, 6.0)));
        click(&mut app, &ctx, pad, 5);
        assert_eq!(slots(&app), [(3, ids[0], 2500, None), (5, ids[0], 4000, Some(6000))]);

        // From another track: the cue's own is loaded and plays from the cue.
        app.load_into_deck(ids[1]);
        decoded(&mut app, &ctx);
        assert!(!app.player.is_playing());
        click(&mut app, &ctx, pad, 3);
        assert_eq!(app.deck.track_id, Some(ids[0]));
        decoded(&mut app, &ctx);
        assert!(app.player.is_playing() && (app.player.position_s() - 2.5).abs() < 0.3, "{}", app.player.position_s());
        assert_eq!(app.player.looping(), None);
        // On the same track, at once.
        click(&mut app, &ctx, pad, 5);
        decoded(&mut app, &ctx);
        assert_eq!(app.player.looping(), Some((4.0, 6.0)));
        app.player.set_playing(false);

        click(&mut app, &ctx, cross, 3);
        assert_eq!(slots(&app).len(), 1);
        // With two players the pads and × are not there.
        app.prefs.player_layout = PlayerLayout::Two;
        click(&mut app, &ctx, pad, 1);
        click(&mut app, &ctx, cross, 5);
        assert_eq!(slots(&app).len(), 1);
        app.eject_deck();
    }

    #[test]
    fn lists_are_made_named_moved_and_deleted_in_the_tree() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.bank_action(BankTree::NewFolder(0));
        let (folder, name) = app.bank_renaming.clone().unwrap();
        assert_eq!(name, "Untitled Folder");
        app.bank_renaming = Some((folder, " Night ".into()));
        app.bank_action(BankTree::CommitRename);
        assert_eq!(app.bank(folder).unwrap().name, "Night");
        app.bank_action(BankTree::New(0, vec![]));
        let list = app.bank_renaming.clone().unwrap().0;
        assert!(app.view == View::Bank(list) && app.bank(list).unwrap().name == "Untitled Hot Cue Bank List");
        app.bank_renaming = Some((list, "  ".into()));
        app.bank_action(BankTree::CommitRename);
        assert_eq!(app.bank(list).unwrap().name, "Untitled Hot Cue Bank List", "an empty name is not taken");

        let mut actions = vec![];
        crate::drop_at(DragBank(list), egui::pos2(60.0, 10.0), |ui| {
            let r = tree_row_ex(ui, 0, None, "Night", None, false, Sense::click());
            bank_drops(ui, &r, folder, true, &mut actions);
        });
        assert!(matches!(&actions[..], [Action::Bank(BankTree::Move(b, f))] if (*b, *f) == (list, folder)));
        app.bank_action(BankTree::Move(list, folder));
        assert_eq!(app.lib.bank_folder_path(list), ["Night"]);

        app.bank_action(BankTree::Delete(folder));
        assert!(matches!(app.confirm, Some(Confirm::DeleteBank(f)) if f == folder), "asked first");
        app.delete_bank(folder);
        assert!(app.lib.hot_cue_banks.is_empty() && app.view == View::Collection);
    }
}
