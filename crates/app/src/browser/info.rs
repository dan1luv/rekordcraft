use super::*;
use chrono::{Datelike, NaiveDate};
use egui::{Color32, Ui};

fn label(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(theme::DIM)).truncate());
}

fn row<const N: usize>(ui: &mut Ui, weights: [f32; N], draw: impl FnOnce(&mut [Ui; N])) {
    let origin = ui.next_widget_position();
    let width = (ui.available_width() - 10.0 * (N - 1) as f32) / weights.iter().sum::<f32>();
    let mut left = origin.x;
    let mut cols = weights.map(|weight| {
        let rect = egui::Rect::from_min_size(egui::pos2(left, origin.y), egui::vec2(width * weight, 42.0));
        left = rect.right() + 10.0;
        ui.new_child(egui::UiBuilder::new().max_rect(rect))
    });
    draw(&mut cols);
    let height = cols.iter().map(|c| c.min_rect().height()).fold(42.0, f32::max);
    ui.allocate_space(egui::vec2(ui.available_width(), height + 8.0));
}

fn field(ui: &mut Ui, name: &str, value: &mut String) -> egui::Response {
    label(ui, name);
    ui.add_sized([ui.available_width(), 24.0], egui::TextEdit::singleline(value))
}

fn read_only(ui: &mut Ui, name: &str, mut value: &str) {
    label(ui, name);
    let frame = egui::Frame::new().fill(Color32::from_gray(15)).inner_margin(3);
    ui.add_sized([ui.available_width(), 24.0], egui::TextEdit::singleline(&mut value).frame(frame).interactive(false))
        .on_hover_text("Read-only. What rekordbox uses this field for is not confirmed.");
}

fn dropdown(ui: &Ui, r: egui::Rect, _: &egui::style::WidgetVisuals, _: bool) {
    for s in [-1.0, 1.0] {
        let c = r.center() + egui::vec2(0.0, 5.0 * s);
        let points = vec![c + egui::vec2(-4.0, -2.0 * s), c + egui::vec2(0.0, 2.0 * s), c + egui::vec2(4.0, -2.0 * s)];
        ui.painter().add(egui::Shape::line(points, egui::Stroke::new(1.5, theme::DIM)));
    }
}

fn release_date(ui: &mut Ui, value: &mut String) -> bool {
    label(ui, "Release Date");
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d").ok();
    let mut parts = date.map(|d| [d.year(), d.month() as i32, d.day() as i32]).unwrap_or([0; 3]);
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let width = (ui.available_width() - 28.0) / 3.0;
        for (i, part) in parts.iter_mut().enumerate() {
            ui.spacing_mut().interact_size.x = (width - 16.0).max(22.0);
            let max = [9999, 12, 31][i];
            let response = ui.add(egui::DragValue::new(part).range(0..=max).update_while_editing(false).custom_formatter(|n, _| {
                if n == 0.0 {
                    String::new()
                } else {
                    format!("{n:02.0}")
                }
            }));
            changed |= response.changed();
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (arrow, delta) in [("▲", 1), ("▼", -1)] {
                    if ui.add_sized([12.0, 12.0], egui::Button::new(RichText::new(arrow).size(8.0)).small()).clicked() {
                        *part = (*part + delta).clamp(1, max);
                        changed = true;
                    }
                }
            });
        }
        let (r, clear) = ui.allocate_exact_size(egui::vec2(16.0, 18.0), Sense::click());
        ui.painter().circle_filled(r.center(), 6.0, theme::DIM);
        for d in [egui::vec2(2.5, 2.5), egui::vec2(-2.5, 2.5)] {
            ui.painter().line_segment([r.center() - d, r.center() + d], egui::Stroke::new(1.4, Color32::BLACK));
        }
        if clear.on_hover_text("Clear the date").clicked() {
            parts = [0; 3];
            changed = true;
        }
    });
    if changed {
        if parts == [0; 3] {
            value.clear();
        } else {
            let [mut y, m, d] = parts;
            if y == 0 {
                y = chrono::Local::now().year();
            }
            let m = m.max(1);
            let mut d = d.max(1);
            while d > 1 && NaiveDate::from_ymd_opt(y, m as u32, d as u32).is_none() {
                d -= 1;
            }
            *value = format!("{y:04}-{m:02}-{d:02}");
        }
    }
    changed
}

impl App {
    pub fn info_side(&mut self, ui: &mut Ui) {
        let id = self.selection.iter().next().copied().filter(|id| self.selection.len() == 1 && self.lib.track(*id).is_some());
        let mut refresh = false;
        egui::Frame::new().inner_margin(10).show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 36.0) / 3.0;
                for (i, name) in ["Summary", "Information", "Artwork"].iter().enumerate() {
                    let on = self.info_tab == i as u8;
                    let button = egui::Button::new(RichText::new(*name).size(14.0).color(if on { Color32::BLACK } else { theme::DIM }))
                        .fill(if on { theme::ACCENT } else { Color32::from_gray(50) })
                        .corner_radius(0)
                        .truncate();
                    if ui.add_sized([w, 22.0], button).on_hover_text(*name).clicked() {
                        self.info_tab = i as u8;
                    }
                }
                let (r, response) = ui.allocate_exact_size(egui::vec2(24.0, 22.0), Sense::click());
                let c = r.center();
                let color = if response.hovered() { theme::ACCENT } else { theme::TEXT };
                for sign in [-1.0, 1.0] {
                    let arc = (0..=12).map(|i| c + egui::Vec2::angled(i as f32 * 0.2 - 1.2) * sign * 6.0).collect();
                    ui.painter().add(egui::Shape::line(arc, egui::Stroke::new(1.8, color)));
                    let pts = [(0.0, 6.0), (5.0, 7.0), (3.0, 2.0)].map(|(x, y)| c + egui::vec2(x, y) * sign);
                    ui.painter().add(egui::Shape::convex_polygon(pts.to_vec(), color, egui::Stroke::NONE));
                }
                refresh = response.on_hover_text("Refresh the information").clicked();
            });
        });
        if self.info_edit.as_ref().is_some_and(|e| e.ids.first().copied() != id || self.info_tab != 1 || refresh) {
            self.finish_info_edit();
        }
        if self.info_tab == 2 && !self.selection.is_empty() {
            let ids: Vec<u32> = self.selection.iter().copied().filter(|id| self.lib.track(*id).is_some()).collect();
            if refresh {
                ids.iter().for_each(|id| drop(self.artwork.remove(id)));
            }
            if !ids.is_empty() {
                self.info_artwork(ui, &ids);
                return;
            }
        }
        let Some(id) = id else {
            ui.label(RichText::new("Select one track.").color(theme::DIM));
            return;
        };
        if refresh {
            self.artwork.remove(&id);
        }
        let width = ui.available_width() - 22.0;
        egui::ScrollArea::both().id_salt(("info", self.info_tab, id)).auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(10).show(ui, |ui| {
                if self.info_tab == 0 {
                    self.info_brief(ui, id);
                } else {
                    ui.set_width(width.max(510.0));
                    if self.prefs.settings.library_protection {
                        ui.disable();
                    }
                    self.info_form(ui, id);
                }
            });
        });
    }

    fn info_brief(&mut self, ui: &mut Ui, id: u32) {
        let tex = self.artwork_texture(ui.ctx(), id);
        let Some(t) = self.lib.track(id) else { return };
        let split = 178.0;
        ui.horizontal_top(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(120.0, 120.0), Sense::hover());
            ui.painter().rect_filled(r, 0.0, Color32::BLACK);
            if let Some(tex) = tex {
                ui.painter().image(tex.id(), r, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
            }
            ui.add_space(split - 120.0 - ui.spacing().item_spacing.x * 2.0);
            ui.vertical(|ui| {
                for (k, v) in [("Track Title", t.display_title()), ("Artist", t.artist.clone()), ("Album", t.album.clone())]
                {
                    label(ui, k);
                    ui.label(RichText::new(v).size(15.0).color(theme::TEXT));
                    ui.add_space(3.0);
                }
            });
        });
        ui.add_space(10.0);
        let date = t.date_created.clone();
        let rows = [
            ("Time", Col::Time.text(t, self)),
            ("File Type", format!("{} File", rekordcraft_core::library::extension(&t.path).to_uppercase())),
            ("Size", format!("{:.1} MB", t.file_size as f64 / 1_048_576.0)),
            ("Date Created", date),
            ("Sample Rate", format!("{} Hz", t.sample_rate)),
            ("Bitrate", format!("{} kbps", t.bitrate)),
            ("DJ Play Count", t.dj_play_count.to_string()),
            ("Location", t.path.display().to_string()),
        ];
        ui.spacing_mut().item_spacing.y = 0.0;
        for (k, v) in rows {
            let r = ui
                .horizontal(|ui| {
                    ui.set_min_height(27.0);
                    let (cell, _) = ui.allocate_exact_size(egui::vec2(split, 24.0), Sense::hover());
                    ui.painter().text(cell.left_center(), egui::Align2::LEFT_CENTER, k, egui::FontId::proportional(13.0), theme::DIM);
                    ui.add(egui::Label::new(RichText::new(v).size(15.0).color(theme::TEXT)).extend());
                })
                .response
                .rect;
            ui.painter().hline(r.left()..=r.right().max(ui.max_rect().right()), r.top(), egui::Stroke::new(1.0, Color32::from_gray(50)));
        }
    }

    pub(crate) fn finish_info_edit(&mut self) {
        let Some(mut ed) = self.info_edit.take() else { return };
        let id = ed.ids[0];
        if ed.touched.contains(&"BPM") {
            let bpm = std::mem::take(&mut self.info_bpm);
            self.set_track_bpm(id, &bpm);
            ed.touched.retain(|name| *name != "BPM");
        }
        if !ed.touched.is_empty() {
            self.apply_track_edit(ed);
        }
    }

    fn info_form(&mut self, ui: &mut Ui, id: u32) {
        let Some(t) = self.lib.track(id) else { return };
        if self.info_edit.is_none() {
            self.info_edit = self.editor_for(vec![id]);
            self.info_bpm = format!("{:.2}", t.bpm);
        }
        let Some(mut ed) = self.info_edit.take() else { return };
        let mut commit = false;
        let mut change = |name, response: egui::Response| {
            if response.changed() && !ed.touched.contains(&name) {
                ed.touched.push(name);
            }
            commit |= response.lost_focus();
        };
        let mut instant = Vec::new();
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.spacing_mut().interact_size.y = 24.0;
        ui.visuals_mut().extreme_bg_color = Color32::from_gray(15);
        row(ui, [1.0], |[a]| change("Title", field(a, "Track Title", &mut ed.title)));
        row(ui, [84.0, 16.0], |[a, b]| {
            change("Artist", field(a, "Artist", &mut ed.artist));
            change("Year", field(b, "Year", &mut ed.year));
        });
        row(ui, [56.0, 44.0], |[a, b]| {
            change("Album", field(a, "Album", &mut ed.album));
            if release_date(b, &mut ed.release_date) {
                instant.push("release_date");
            }
        });
        row(ui, [56.0, 21.0, 21.0], |[a, b, c]| {
            change("album_artist", field(a, "Album Artist", &mut ed.album_artist));
            change("track_number", field(b, "Track Number", &mut ed.track_number));
            change("BPM", field(c, "BPM", &mut self.info_bpm));
        });
        row(ui, [56.0, 21.0, 21.0], |[a, b, c]| {
            change("original_artist", field(a, "Original Artist", &mut ed.original_artist));
            change("disc_number", field(b, "Disc Number", &mut ed.disc_number));
            label(c, "Key");
            egui::ComboBox::from_id_salt("key").width(c.available_width()).icon(dropdown).selected_text(self.key_display(&ed.key)).show_ui(c, |ui| {
                for key in std::iter::once(String::new()).chain((1..=12).flat_map(|i| [format!("{i}A"), format!("{i}B")])) {
                    let key = rekordcraft_core::key::classic(&key);
                    if ui.selectable_value(&mut ed.key, key.clone(), self.key_notation(&key)).changed() {
                        instant.push("Key");
                    }
                }
            });
        });
        row(ui, [56.0, 44.0], |[a, b]| {
            change("Composer", field(a, "Composer", &mut ed.composer));
            change("lyricist", field(b, "Lyricist", &mut ed.lyricist));
        });
        row(ui, [56.0, 44.0], |[a, b]| {
            label(a, "Comments");
            change("Comments", a.add_sized([a.available_width(), 166.0], egui::TextEdit::multiline(&mut ed.comment)));
            change("dj_play_count", field(b, "DJ Play Count", &mut ed.dj_play_count));
            b.add_space(8.0);
            label(b, "Rating");
            b.allocate_ui(egui::vec2(92.0, 24.0), |ui| {
                if let Some(star) = stars(ui, ed.rating, None) {
                    ed.rating = if ed.rating == star { 0 } else { star };
                    instant.push("Rating");
                }
            });
            b.add_space(12.0);
            let mut publish = t.publish_track_info;
            for (name, state, editable) in [
                ("Allow to auto load HotCue on CDJ/XDJ", &mut ed.hot_cue_auto_load, true),
                ("Publish track information", &mut publish, false),
            ] {
                b.horizontal(|ui| {
                    ui.add_sized(
                        [ui.available_width() - 30.0, 34.0],
                        egui::Label::new(RichText::new(name).color(theme::DIM).size(12.0)).wrap().halign(egui::Align::Min),
                    );
                    let response = ui.add_enabled(editable, egui::Checkbox::without_text(state));
                    if !editable {
                        response.on_hover_text("Read-only");
                    } else if response.changed() {
                        instant.push("hot_cue_auto_load");
                    }
                });
            }
        });
        row(ui, [1.0], |[a]| read_only(a, "Message", &t.message));
        row(ui, [44.0, 56.0], |[a, b]| {
            change("Remixer", field(a, "Remixer", &mut ed.remixer));
            read_only(b, "Mix Name", &t.mix_name);
        });
        row(ui, [1.0; 3], |[a, b, c]| {
            change("Label", field(a, "Label", &mut ed.label));
            label(b, "Genre");
            egui::ComboBox::from_id_salt("genre").width(b.available_width()).icon(dropdown).selected_text(&ed.genre).truncate().show_ui(b, |ui| {
                change("Genre", ui.text_edit_singleline(&mut ed.genre));
                let genres: std::collections::BTreeSet<_> = self.lib.tracks.iter().map(|t| t.genre.as_str()).collect();
                for genre in genres {
                    if ui.selectable_value(&mut ed.genre, genre.to_owned(), genre).changed() {
                        instant.push("Genre");
                    }
                }
            });
            label(c, "Color");
            let colors = ["", "Pink", "Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Purple"];
            egui::ComboBox::from_id_salt("color").width(c.available_width()).icon(dropdown).selected_text(colors[ed.color.min(8) as usize]).show_ui(c, |ui| {
                for (i, name) in colors.iter().enumerate() {
                    let text = RichText::new(*name).color(theme::track_color(i as u8));
                    if ui.selectable_value(&mut ed.color, i as u8, text).changed() {
                        instant.push("Color");
                    }
                }
            });
        });
        commit |= !instant.is_empty();
        ed.touched.extend(instant);
        let dirty = !ed.touched.is_empty();
        self.info_edit = Some(ed);
        if commit && dirty {
            self.finish_info_edit();
        }
    }
}

#[test]
fn switching_panels_is_exclusive_and_repeat_click_closes() {
    let mut app = App::test_app();
    app.toggle_side(Some(Side::Info));
    app.toggle_side(None);
    assert!(app.prefs.sub_browser && app.prefs.sub_vertical);
    assert_eq!(app.prefs.side, None);
    app.toggle_side(Some(Side::MyTag));
    assert!(!app.prefs.sub_browser);
    assert_eq!(app.prefs.side, Some(Side::MyTag));
    app.toggle_side(Some(Side::MyTag));
    assert_eq!(app.prefs.side, None);
    app.toggle_side(None);
    app.toggle_side(None);
    assert!(!app.prefs.sub_browser);
}

#[test]
fn pending_info_edits_apply_only_to_their_track_and_fields() {
    let mut app = App::test_app();
    let dir = tempfile::tempdir().unwrap();
    app.lib = rekordcraft_core::library::Library::open(dir.path()).unwrap();
    app.prefs.settings.write_tags = false;
    let id = app.lib.add_track(Track::default());
    let other = app.lib.add_track(Track::default());
    let mut ed = app.editor_for(vec![id]).unwrap();
    ed.track_number = "17".into();
    ed.disc_number = "2".into();
    ed.touched.extend(["track_number", "disc_number"]);
    app.lib.track_mut(id).unwrap().title = "New".into();
    app.info_edit = Some(ed);
    app.selection.insert(other);
    app.finish_info_edit();
    let t = app.lib.track(id).unwrap();
    assert_eq!((t.track_number, t.disc_number, t.title.as_str()), (17, 2, "New"));
    assert_eq!(app.lib.track(other).unwrap().track_number, 0);
}

#[test]
fn audit_brief_duration_matches_track_list() {
    let mut app = App::test_app();
    let id = app.lib.add_track(Track { duration_s: 197.9, ..Default::default() });
    let expected = Col::Time.text(app.lib.track(id).unwrap(), &app);
    let ctx = egui::Context::default();
    let mut frame = ctx.run_ui(Default::default(), |ui| app.info_brief(ui, id));
    frame.textures_delta.clear();
    assert!(frame.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == expected)));
}
