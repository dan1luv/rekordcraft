//! The conditions panel of an intelligent playlist, shown above the track list.

use eframe::egui::{self, RichText};
use rekordcraft_core::smart::{Field, Kind, LimitOrder, Op, Rule, Rules};

use crate::{theme, App, View};

/// An intelligent playlist whose conditions are open: the draft is applied on Save.
pub struct SmartEdit {
    pub pid: u32,
    pub name: String,
    pub rules: Rules,
    /// Just created: Cancel removes it again.
    pub is_new: bool,
}

const PANEL_BG: egui::Color32 = egui::Color32::from_gray(0x1a);
const FIELD_BG: egui::Color32 = egui::Color32::from_gray(0x0c);

impl App {
    /// The intelligent playlist shown in the browser, if it is one.
    pub(crate) fn smart_view(&self) -> Option<u32> {
        match self.view {
            View::Playlist(pid) => self.lib.playlists.iter().find(|p| p.id == pid && p.smart.is_some()).map(|p| p.id),
            _ => None,
        }
    }

    pub(crate) fn open_smart_editor(&mut self, pid: u32, is_new: bool) {
        let Some(p) = self.lib.playlists.iter().find(|p| p.id == pid) else { return };
        let Some(rules) = p.smart.clone() else { return };
        self.smart_edit = Some(SmartEdit { pid, name: p.name.clone(), rules, is_new });
    }

    pub(crate) fn smart_panel(&mut self, ui: &mut egui::Ui) {
        let Some(mut ed) = self.smart_edit.take() else { return };
        let mut done: Option<bool> = None; // Some(true) = save, Some(false) = cancel
        let matching = ed.rules.evaluate(&self.lib).len();
        let keys = self.library_keys();
        let tags: Vec<(u32, String)> =
            self.lib.my_tags.iter().flat_map(|c| c.tags.iter().map(move |t| (t.id, format!("{} / {}", c.name, t.name)))).collect();
        let colors: Vec<String> = (0..8).map(|i| self.prefs.settings.color_name(i)).collect();

        egui::Frame::new().fill(PANEL_BG).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            style_fields(ui);
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 5.0);

            ui.horizontal(|ui| {
                ui.label(RichText::new("⚙ Intelligent Playlist").color(theme::TEXT).strong());
                ui.add_space(8.0);
                ui.add(egui::TextEdit::singleline(&mut ed.name).desired_width(220.0).hint_text("Name"));
            });
            ui.horizontal(|ui| {
                ui.label("Match");
                egui::ComboBox::from_id_salt("smart-match")
                    .width(60.0)
                    .selected_text(if ed.rules.match_all { "all" } else { "any" })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut ed.rules.match_all, true, "all");
                        ui.selectable_value(&mut ed.rules.match_all, false, "any");
                    });
                ui.label("of the following conditions:");
            });

            let mut remove: Option<usize> = None;
            let mut insert: Option<usize> = None;
            let n = ed.rules.rules.len();
            for (k, rule) in ed.rules.rules.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    rule_row(ui, k, rule, &keys, &tags, &colors);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new("+").min_size(egui::vec2(22.0, 20.0))).on_hover_text("Add a condition below").clicked() {
                            insert = Some(k + 1);
                        }
                        if ui.add_enabled(n > 1, egui::Button::new("−").min_size(egui::vec2(22.0, 20.0))).on_hover_text("Remove this condition").clicked() {
                            remove = Some(k);
                        }
                    });
                });
            }
            if let Some(k) = remove {
                ed.rules.rules.remove(k);
            }
            if let Some(k) = insert {
                // A new row starts as a copy of the field above, which is usually what comes next.
                let field = ed.rules.rules.get(k - 1).map_or(Field::Genre, |r| r.field);
                ed.rules.rules.insert(k, Rule::new(field));
            }

            ui.horizontal(|ui| {
                let mut on = ed.rules.limit.is_some();
                if ui.checkbox(&mut on, "Limit to").changed() {
                    ed.rules.limit = on.then_some(25);
                }
                let mut n = ed.rules.limit.unwrap_or(25);
                ui.add_enabled(on, egui::DragValue::new(&mut n).range(1..=10_000).speed(1.0));
                if on {
                    ed.rules.limit = Some(n);
                }
                ui.add_enabled_ui(on, |ui| {
                    ui.label("tracks selected by");
                    egui::ComboBox::from_id_salt("smart-limit-order")
                        .width(150.0)
                        .selected_text(ed.rules.limit_order.name())
                        .show_ui(ui, |ui| {
                            for o in LimitOrder::ALL {
                                ui.selectable_value(&mut ed.rules.limit_order, o, o.name());
                            }
                        });
                });
            });

            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{matching} track{} match", if matching == 1 { "" } else { "s" })).color(theme::DIM));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save = egui::Button::new(RichText::new("Save").color(egui::Color32::WHITE)).fill(theme::ACCENT).min_size(egui::vec2(70.0, 22.0));
                    if ui.add(save).clicked() {
                        done = Some(true);
                    }
                    if ui.add(egui::Button::new("Cancel").min_size(egui::vec2(70.0, 22.0))).clicked() {
                        done = Some(false);
                    }
                });
            });
        });

        match done {
            // Protected since it was opened: it stays, to be saved later or cancelled.
            Some(true) if self.protected() => self.smart_edit = Some(ed),
            Some(true) => {
                let name = ed.name.trim();
                if let Some(p) = self.lib.playlist_mut(ed.pid) {
                    if !name.is_empty() {
                        p.name = name.to_string();
                    }
                    p.smart = Some(ed.rules);
                }
                self.save();
            }
            Some(false) => {
                if ed.is_new {
                    self.lib.delete_node(ed.pid);
                    self.set_view(View::Collection);
                    self.save();
                }
            }
            None => self.smart_edit = Some(ed),
        }
    }

    /// The keys present in the collection, as stored, sorted by how they are shown.
    fn library_keys(&self) -> Vec<(String, String)> {
        let mut keys: Vec<String> = self.lib.tracks.iter().map(|t| t.key.trim().to_string()).filter(|k| !k.is_empty()).collect();
        keys.sort();
        keys.dedup();
        let mut out: Vec<(String, String)> = keys.into_iter().map(|k| (self.key_display(&k), k)).collect();
        out.sort_by_key(|a| natural(&a.0));
        out.into_iter().map(|(shown, k)| (k, shown)).collect()
    }
}

/// "10A" after "9A": the number first, then the rest.
fn natural(s: &str) -> (u32, String) {
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    (digits.parse().unwrap_or(u32::MAX), s[digits.len()..].to_string())
}

fn style_fields(ui: &mut egui::Ui) {
    let v = &mut ui.style_mut().visuals;
    v.extreme_bg_color = FIELD_BG;
    v.widgets.inactive.weak_bg_fill = FIELD_BG;
    v.widgets.inactive.bg_fill = FIELD_BG;
    v.widgets.hovered.weak_bg_fill = egui::Color32::from_gray(0x22);
}

/// One condition: field, operator and value(s).
fn rule_row(ui: &mut egui::Ui, k: usize, rule: &mut Rule, keys: &[(String, String)], tags: &[(u32, String)], colors: &[String]) {
    let before = rule.field;
    egui::ComboBox::from_id_salt(("smart-field", k)).width(110.0).selected_text(rule.field.name()).show_ui(ui, |ui| {
        for f in Field::ALL {
            ui.selectable_value(&mut rule.field, f, f.name());
        }
    });
    if rule.field != before {
        *rule = Rule::new(rule.field);
    }
    let field = rule.field;
    egui::ComboBox::from_id_salt(("smart-op", k)).width(130.0).selected_text(rule.op.name(field)).show_ui(ui, |ui| {
        for op in field.ops() {
            ui.selectable_value(&mut rule.op, *op, op.name(field));
        }
    });
    if !field.ops().contains(&rule.op) {
        rule.op = field.ops()[0];
    }

    let text = |ui: &mut egui::Ui, v: &mut String, w: f32, hint: &str| {
        ui.add(egui::TextEdit::singleline(v).desired_width(w).hint_text(hint));
    };
    match field.kind() {
        Kind::Text => text(ui, &mut rule.value, 220.0, ""),
        Kind::Number => {
            let hint = match field {
                Field::Bpm => "128",
                Field::Time => "m:ss",
                Field::Year => "2024",
                Field::Bitrate => "320",
                _ => "",
            };
            text(ui, &mut rule.value, 70.0, hint);
            if rule.op == Op::Range {
                ui.label("to");
                text(ui, &mut rule.value2, 70.0, hint);
            }
            if field == Field::Bitrate {
                ui.label(RichText::new("kbps").color(theme::DIM));
            }
        }
        Kind::Date => match rule.op {
            Op::InLast | Op::NotInLast => {
                text(ui, &mut rule.value, 50.0, "30");
                ui.label("days");
            }
            Op::Range => {
                text(ui, &mut rule.value, 96.0, "YYYY-MM-DD");
                ui.label("to");
                text(ui, &mut rule.value2, 96.0, "YYYY-MM-DD");
            }
            _ => text(ui, &mut rule.value, 96.0, "YYYY-MM-DD"),
        },
        Kind::Choice => {
            let options: Vec<(String, String)> = match field {
                Field::Rating => (0..=5).map(|n| (n.to_string(), stars_text(n))).collect(),
                Field::Color => {
                    let mut v = vec![("0".to_string(), "No color".to_string())];
                    v.extend(colors.iter().enumerate().map(|(i, c)| ((i + 1).to_string(), c.clone())));
                    v
                }
                _ => keys.to_vec(),
            };
            let shown = options.iter().find(|(v, _)| *v == rule.value).map(|(_, s)| s.clone()).unwrap_or_else(|| "Choose…".into());
            egui::ComboBox::from_id_salt(("smart-choice", k)).width(110.0).selected_text(shown).height(320.0).show_ui(ui, |ui| {
                for (i, (v, s)) in options.iter().enumerate() {
                    let label = if field == Field::Color && i > 0 {
                        RichText::new(format!("■ {s}")).color(theme::track_color(i as u8))
                    } else {
                        RichText::new(s.as_str())
                    };
                    ui.selectable_value(&mut rule.value, v.clone(), label);
                }
            });
        }
        Kind::MyTag => {
            let shown = rule.value.parse::<u32>().ok().and_then(|id| tags.iter().find(|(t, _)| *t == id)).map(|(_, s)| s.clone()).unwrap_or_else(|| "Choose…".into());
            egui::ComboBox::from_id_salt(("smart-tag", k)).width(200.0).selected_text(shown).height(320.0).show_ui(ui, |ui| {
                for (id, s) in tags {
                    ui.selectable_value(&mut rule.value, id.to_string(), s.as_str());
                }
            });
        }
    }
}

fn stars_text(n: usize) -> String {
    if n == 0 {
        return "No rating".into();
    }
    format!("{}{}", "★".repeat(n), "☆".repeat(5 - n))
}
