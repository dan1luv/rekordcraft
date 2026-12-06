//! Hot Cue Bank Lists: up to eight hot cues, from any tracks, that players load onto their
//! pads A–H. Shown in the browser area when one is selected in the sidebar.

use eframe::egui::{self, RichText, Sense};
use rekordcraft_core::export::ExportRequest;
use rekordcraft_core::library::BANK_SLOTS;

use crate::{theme, App, DragTracks, View};

const ROW_H: f32 = 40.0;
const PADS: [char; 8] = ['A', 'B', 'C', 'D', 'E', 'F', 'G', 'H'];

enum BankAction {
    Remove(usize),
    Up(usize),
    Down(usize),
    Load(u32),
    Clear,
    Export,
}

/// 1:23.456
fn cue_time(ms: u32) -> String {
    format!("{}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

impl App {
    /// The hot cues of tracks into a bank list, with a status line saying how many fitted.
    pub(crate) fn add_hot_cues_to_bank(&mut self, bank: u32, ids: &[u32]) {
        let entries: Vec<_> = ids.iter().flat_map(|id| self.lib.hot_cue_entries(*id)).collect();
        let total = entries.len();
        let added = self.lib.add_to_bank(bank, entries);
        let name = self.lib.hot_cue_banks.iter().find(|b| b.id == bank).map(|b| b.name.clone()).unwrap_or_default();
        self.status = if total == 0 {
            "These tracks have no hot cues to add".into()
        } else if added < total {
            format!("Added {added} of {total} hot cues to {name}: a bank list holds {BANK_SLOTS}")
        } else {
            format!("Added {added} hot cue(s) to {name}")
        };
        self.save();
    }

    /// A new bank list, selected, filled with the hot cues of `ids`.
    pub(crate) fn new_bank(&mut self, ids: &[u32]) -> u32 {
        let n = self.lib.hot_cue_banks.len() + 1;
        let id = self.lib.create_bank(&format!("Bank List {n}"));
        if ids.is_empty() {
            self.save();
        } else {
            self.add_hot_cues_to_bank(id, ids);
        }
        self.set_view(View::Bank(id));
        id
    }

    pub(crate) fn delete_bank(&mut self, id: u32) {
        self.lib.hot_cue_banks.retain(|b| b.id != id);
        if self.view == View::Bank(id) {
            self.set_view(View::Collection);
        }
        self.save();
    }

    pub(crate) fn bank_view(&mut self, ui: &mut egui::Ui, id: u32) {
        let Some(bank) = self.lib.hot_cue_banks.iter().find(|b| b.id == id).cloned() else {
            ui.label("This bank list no longer exists");
            return;
        };
        let mut actions: Vec<BankAction> = Vec::new();

        // Header: name (editable), slots used, export.
        let mut name = bank.name.clone();
        egui::Frame::new().fill(egui::Color32::from_gray(0x1e)).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("▦ Hot Cue Bank List").color(theme::DIM));
                let edit = egui::TextEdit::singleline(&mut name).desired_width(220.0).background_color(egui::Color32::from_gray(0x0c));
                ui.add(edit);
                ui.label(RichText::new(format!("{} / {BANK_SLOTS}", bank.entries.len())).color(theme::DIM));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let can = self.target_device.is_some() && !self.jobs.busy() && !bank.entries.is_empty();
                    let tip = match &self.target_device {
                        Some(d) => format!("Write this bank list to {}", crate::device::device_name(d)),
                        None => "Connect a drive first".into(),
                    };
                    if ui.add_enabled(can, egui::Button::new("Export to Device").fill(theme::ACCENT_DARK)).on_hover_text(tip).clicked() {
                        actions.push(BankAction::Export);
                    }
                    if ui.add_enabled(!bank.entries.is_empty(), egui::Button::new("Clear")).clicked() {
                        actions.push(BankAction::Clear);
                    }
                });
            });
        });
        let name = name.trim();
        if !name.is_empty() && name != bank.name {
            if let Some(b) = self.lib.bank_mut(id) {
                b.name = name.to_string();
            }
            self.save();
        }

        // The eight pads. The whole area takes dropped tracks.
        let area = ui.available_rect_before_wrap();
        let drop = ui.interact(area, ui.scope_id().with(("bank-drop", id)), Sense::hover());
        let mut y = area.top() + 4.0;
        let pointer = ui.ctx().pointer_hover_pos();
        for (slot, pad) in PADS.iter().enumerate() {
            let row = egui::Rect::from_min_size(egui::pos2(area.left(), y), egui::vec2(area.width(), ROW_H));
            y += ROW_H + 2.0;
            let p = ui.painter();
            let bg = if slot % 2 == 0 { egui::Color32::from_gray(0x16) } else { egui::Color32::from_gray(0x1a) };
            p.rect_filled(row, 0.0, bg);
            let pad_r = egui::Rect::from_min_size(row.min + egui::vec2(8.0, 6.0), egui::vec2(28.0, ROW_H - 12.0));
            let entry = bank.entries.get(slot);
            let pad_c = if entry.is_some() { theme::ACCENT } else { egui::Color32::from_gray(0x30) };
            p.rect_filled(pad_r, 3.0, pad_c);
            p.text(pad_r.center(), egui::Align2::CENTER_CENTER, pad, egui::FontId::proportional(14.0), egui::Color32::WHITE);

            let x = pad_r.right() + 12.0;
            let Some(e) = entry else {
                p.text(egui::pos2(x, row.center().y), egui::Align2::LEFT_CENTER, "Empty", egui::FontId::proportional(12.0), theme::DIM);
                continue;
            };
            let (title, artist) = self.lib.track(e.track_id).map(|t| (t.display_title(), t.artist.clone())).unwrap_or_else(|| ("(missing track)".into(), String::new()));
            p.text(egui::pos2(x, row.top() + 12.0), egui::Align2::LEFT_CENTER, &title, egui::FontId::proportional(13.0), theme::TEXT);
            p.text(egui::pos2(x, row.top() + 28.0), egui::Align2::LEFT_CENTER, &artist, egui::FontId::proportional(11.0), theme::DIM);

            let mid = row.left() + (row.width() * 0.55).max(260.0);
            let mut what = cue_time(e.time_ms);
            if let Some(end) = e.loop_end_ms {
                what.push_str(&format!("   loop {:.2} s", end.saturating_sub(e.time_ms) as f32 / 1000.0));
            }
            p.text(egui::pos2(mid, row.top() + 12.0), egui::Align2::LEFT_CENTER, &what, egui::FontId::monospace(12.0), theme::TEXT);
            if !e.comment.is_empty() {
                p.text(egui::pos2(mid, row.top() + 28.0), egui::Align2::LEFT_CENTER, &e.comment, egui::FontId::proportional(11.0), theme::DIM);
            }

            // Buttons on the right: ▲ ▼ ✕. Double-click the row loads the track.
            let resp = ui.interact(row, ui.scope_id().with(("bank-slot", id, slot)), Sense::click());
            if resp.double_clicked() {
                actions.push(BankAction::Load(e.track_id));
            }
            if pointer.is_some_and(|q| row.contains(q)) {
                let n = bank.entries.len();
                let buttons = [("▲", slot > 0, BankAction::Up(slot)), ("▼", slot + 1 < n, BankAction::Down(slot)), ("✕", true, BankAction::Remove(slot))];
                let mut bx = row.right() - 8.0 - 24.0 * 3.0;
                for (label, enabled, act) in buttons {
                    let r = egui::Rect::from_min_size(egui::pos2(bx, row.center().y - 10.0), egui::vec2(22.0, 20.0));
                    bx += 24.0;
                    let mut b = ui.new_child(egui::UiBuilder::new().max_rect(r));
                    if b.add_enabled(enabled, egui::Button::new(label).min_size(r.size())).clicked() {
                        actions.push(act);
                    }
                }
            }
            resp.on_hover_text("Double-click to load the track");
        }
        let hint = egui::pos2(area.left() + 8.0, y + 10.0);
        ui.painter().text(hint, egui::Align2::LEFT_TOP, "Drop tracks here to add their hot cues. Players load the list onto pads A–H.", egui::FontId::proportional(11.0), theme::DIM);
        if drop.dnd_hover_payload::<DragTracks>().is_some() {
            ui.painter().rect_stroke(area.shrink(1.0), 0.0, egui::Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Inside);
        }
        if let Some(t) = drop.dnd_release_payload::<DragTracks>() {
            self.add_hot_cues_to_bank(id, &t.0);
        }

        for a in actions {
            match a {
                BankAction::Load(t) => self.load_into_deck(t),
                BankAction::Export => self.export(ExportRequest { bank_ids: vec![id], ..Default::default() }),
                other => {
                    if let Some(b) = self.lib.bank_mut(id) {
                        match other {
                            BankAction::Remove(i) if i < b.entries.len() => {
                                b.entries.remove(i);
                            }
                            BankAction::Up(i) if i > 0 && i < b.entries.len() => b.entries.swap(i, i - 1),
                            BankAction::Down(i) if i + 1 < b.entries.len() => b.entries.swap(i, i + 1),
                            BankAction::Clear => b.entries.clear(),
                            _ => {}
                        }
                    }
                    self.save();
                }
            }
        }
    }
}
