//! Duplicates, after rekordbox's Duplicated File Manager: Delete and Merge Duplicate Files
//! under the list, and the "Select Representative File" window. Merging puts the chosen track
//! into the playlists of the others and takes those out of the collection. The buttons of the
//! Missing File Manager are here too.

use crate::{browser::RowAction, theme, App};
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};

/// The groups being merged: their tracks, and the one that stays.
pub struct Merge {
    groups: Vec<(Vec<u32>, Option<u32>)>,
}

impl App {
    /// The groups with two or more selected tracks: only those tracks.
    fn selected_duplicates(&self) -> Vec<Vec<u32>> {
        let chosen = |g: &Vec<u32>| g.iter().copied().filter(|id| self.selection.contains(id) && self.lib.track(*id).is_some()).collect();
        self.dupes.iter().map(chosen).filter(|g: &Vec<u32>| g.len() > 1).collect()
    }

    /// The row under the Duplicates list.
    pub(crate) fn duplicates_bar(&mut self, ui: &mut egui::Ui) {
        let groups = self.selected_duplicates();
        let editable = !self.prefs.settings.library_protection;
        egui::Panel::bottom("duplicates-bar").frame(theme::side_frame().inner_margin(6)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if ui.add_enabled(editable && !self.selection.is_empty(), egui::Button::new("Delete")).clicked() {
                    self.confirm = Some(crate::Confirm::RemoveFromCollection(self.selection.iter().copied().collect()));
                }
                let merge = ui
                    .add_enabled(editable && !groups.is_empty(), egui::Button::new("Merge Duplicate Files"))
                    .on_disabled_hover_text("Select two or more tracks of the same group");
                if merge.clicked() {
                    self.open_merge(groups);
                }
            });
        });
    }

    /// The row under the Missing files list, after rekordbox's Missing File Manager. Auto
    /// Relocate looks for the selected tracks, or for all in the list when none is selected.
    pub(crate) fn missing_bar(&mut self, ui: &mut egui::Ui, rows: &[u32], actions: &mut Vec<RowAction>) {
        let editable = !self.prefs.settings.library_protection;
        let first = rows.iter().copied().find(|id| self.selection.contains(id));
        egui::Panel::bottom("missing-bar").frame(theme::side_frame().inner_margin(6)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let auto = ui
                    .add_enabled(editable && !rows.is_empty(), egui::Button::new("Auto Relocate"))
                    .on_hover_text("Search the folders of Preferences › Advanced › Auto Relocate Search Folders for the selected files, or for all when none is selected");
                if auto.clicked() {
                    let shown: Vec<u32> = rows.iter().copied().filter(|id| first.is_none() || self.selection.contains(id)).collect();
                    self.relocate(&shown);
                }
                if ui.add_enabled(editable && first.is_some(), egui::Button::new("Relocate…")).clicked() {
                    actions.extend(first.map(RowAction::Relocate));
                }
                if ui.add_enabled(editable && first.is_some(), egui::Button::new("Delete")).clicked() {
                    actions.push(RowAction::RemoveFromCollection);
                }
            });
        });
    }

    fn open_merge(&mut self, groups: Vec<Vec<u32>>) {
        self.missing = self.lib.missing().into_iter().collect();
        let groups = groups
            .into_iter()
            .map(|g| {
                // A track rekordbox knows first: only such a one can stand in its playlists.
                let there = || g.iter().copied().filter(|id| !self.missing.contains(id));
                let keep = there().find(|id| self.lib.track(*id).is_some_and(|t| t.rekordbox_id.is_some())).or_else(|| there().next());
                (g, keep)
            })
            .collect();
        self.merge = Some(Merge { groups });
    }

    /// "Select Representative File".
    pub(crate) fn representative_window(&mut self, ctx: &egui::Context) {
        let Some(mut m) = self.merge.take() else { return };
        // Tracks can go while the window is open, as when rekordbox's library is read again.
        for (g, keep) in &mut m.groups {
            g.retain(|id| self.lib.track(*id).is_some());
            *keep = keep.filter(|k| g.contains(k));
        }
        m.groups.retain(|(g, _)| g.len() > 1);
        let going: Vec<u32> = m.groups.iter().filter_map(|(g, k)| k.map(|k| (g, k))).flat_map(|(g, k)| g.iter().copied().filter(move |id| *id != k)).collect();
        let in_rekordbox = going.iter().filter(|id| self.lib.track(**id).is_some_and(|t| t.rekordbox_id.is_some())).count();
        let mut answer = m.groups.is_empty().then_some(false);
        egui::Window::new("Select Representative File")
            .collapsible(false)
            .default_size([830.0, 560.0])
            .min_size([480.0, 260.0])
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                ui.label("Selected files will be merged.\nPlease select a representative file as the merge destination.");
                ui.add_space(6.0);
                egui::Panel::bottom("merge-buttons").frame(egui::Frame::new().inner_margin(egui::Margin { top: 8, ..Default::default() })).show(ui, |ui| {
                    let mut note = String::from("The representative file takes the others' places in playlists. The others leave the collection with their cues; their files stay on disk.");
                    if in_rekordbox > 0 {
                        note.push_str(&format!(" {in_rekordbox} of them are in rekordbox's collection too: delete them there as well, or they come back."));
                    }
                    ui.label(RichText::new(note).color(theme::DIM).size(11.5));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!going.is_empty(), egui::Button::new("Merge").fill(theme::ACCENT_DARK)).clicked() {
                            answer = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            answer = Some(false);
                        }
                    });
                });
                self.merge_table(ui, &mut m);
            });
        match answer {
            Some(true) => self.merge_duplicates(&m),
            Some(false) => {}
            None => self.merge = Some(m),
        }
    }

    fn merge_table(&mut self, ui: &mut egui::Ui, m: &mut Merge) {
        let rows: Vec<(usize, u32)> = m.groups.iter().enumerate().flat_map(|(n, (g, _))| g.iter().map(move |id| (n, *id))).collect();
        let text = |s: String| egui::Label::new(s).truncate().selectable(false);
        TableBuilder::new(ui)
            .id_salt("merge")
            .resizable(true)
            .auto_shrink(false)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(26.0))
            .column(Column::exact(30.0))
            .column(Column::initial(180.0).at_least(60.0).clip(true))
            .column(Column::initial(120.0).at_least(50.0).clip(true))
            .column(Column::initial(46.0).at_least(40.0).clip(true))
            .column(Column::initial(76.0).at_least(40.0).clip(true))
            .column(Column::initial(200.0).at_least(60.0).clip(true))
            .column(Column::remainder().at_least(64.0).clip(true))
            .header(22.0, |mut h| {
                for name in ["", "", "Track Title", "Artist", "Time", "File Type", "Location", "Playlists"] {
                    h.col(|ui| {
                        ui.label(RichText::new(name).color(theme::DIM));
                    });
                }
            })
            .body(|body| {
                body.rows(30.0, rows.len(), |mut row| {
                    let (n, id) = rows[row.index()];
                    let Some(t) = self.lib.track(id).cloned() else { return };
                    let missing = self.missing.contains(&id);
                    // Groups are told apart by their shade.
                    let shade = |ui: &egui::Ui| {
                        if n % 2 == 1 {
                            ui.painter().rect_filled(ui.max_rect().expand2(ui.spacing().item_spacing * 0.5), 0.0, egui::Color32::from_white_alpha(10));
                        }
                    };
                    row.col(|ui| {
                        shade(ui);
                        ui.visuals_mut().widgets.inactive.bg_fill = egui::Color32::from_gray(0x60);
                        ui.add_enabled_ui(!missing, |ui| ui.radio_value(&mut m.groups[n].1, Some(id), "")).response.on_hover_text(if missing { "The file is missing" } else { "Representative file" });
                    });
                    row.col(|ui| {
                        shade(ui);
                        if let Some(a) = self.artwork_texture(ui.ctx(), id) {
                            ui.add(egui::Image::new(&a).fit_to_exact_size(egui::vec2(26.0, 26.0)));
                        }
                    });
                    let ext = rekordcraft_core::library::extension(&t.path).to_uppercase();
                    let location = t.path.display().to_string();
                    for (k, s) in [t.display_title(), t.artist.clone(), crate::format_time(t.duration_s.floor()), format!("{ext} {}", t.bitrate), location].into_iter().enumerate() {
                        row.col(|ui| {
                            shade(ui);
                            ui.add_enabled_ui(!missing, |ui| {
                                let r = ui.add(text(s.clone()));
                                if k == 4 {
                                    r.on_hover_text(s);
                                }
                            });
                        });
                    }
                    row.col(|ui| {
                        shade(ui);
                        let names: Vec<&str> = self.lib.playlists.iter().filter(|p| p.editable() && p.track_ids.contains(&id)).map(|p| p.name.as_str()).collect();
                        if !names.is_empty() {
                            ui.menu_button(format!("{} ▾", names.len()), |ui| {
                                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                                    for name in names {
                                        ui.label(name);
                                    }
                                });
                            });
                        }
                    });
                });
            });
    }

    fn merge_duplicates(&mut self, m: &Merge) {
        if self.protected() {
            return;
        }
        let mut gone = Vec::new();
        for (g, keep) in &m.groups {
            let Some(keep) = *keep else { continue };
            let others: Vec<u32> = g.iter().copied().filter(|id| *id != keep).collect();
            self.lib.stand_in(keep, &others);
            gone.extend(others);
        }
        // Unloads them from the players and saves.
        self.apply_confirmed(crate::Confirm::RemoveFromCollection(gone.clone()));
        self.status = format!("Selected files have been merged: {} track(s) removed from the collection", gone.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_core::library::{Library, Track};

    #[test]
    fn relocating_one_track_leads_to_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut app = App::test_app();
        app.lib = Library::open(&root.join("lib")).unwrap();
        std::fs::create_dir_all(root.join("new")).unwrap();
        let ids: Vec<u32> = (0..4)
            .map(|n| {
                if n < 3 {
                    std::fs::write(root.join(format!("new/{n}.mp3")), b"x").unwrap();
                }
                app.lib.add_track(Track { path: root.join(format!("old/{n}.mp3")), ..Default::default() })
            })
            .collect();
        app.refresh_missing();
        assert_eq!(app.missing.len(), 4);
        app.relocate_to(ids[0], &root.join("new/0.mp3"), &[ids[0], ids[1]]);
        assert_eq!(app.lib.track(ids[1]).unwrap().path, root.join("new/1.mp3"), "a selected one goes along");
        assert_eq!(app.lib.track(ids[2]).unwrap().path, root.join("old/2.mp3"), "the others are asked about");
        let Some(crate::Confirm::RelocateMore(files)) = app.confirm.take() else { panic!("no question") };
        assert_eq!(files, [(ids[2], root.join("new/2.mp3"))]);
        app.apply_confirmed(crate::Confirm::RelocateMore(files));
        assert_eq!(app.missing, [ids[3]].into());
        // A file another track has is refused.
        app.relocate_to(ids[3], &root.join("new/0.mp3"), &[]);
        assert!(app.status.starts_with("Could not relocate"), "{}", app.status);
    }

    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) -> Vec<(String, egui::Rect)> {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0))), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            app.duplicates_bar(ui);
            app.representative_window(&ui.ctx().clone());
        });
        out.textures_delta.clear();
        fn texts(s: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
            match s {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        out.shapes.iter().for_each(|s| texts(&s.shape, &mut found));
        found
    }

    fn click(app: &mut App, ctx: &egui::Context, name: &str) {
        for _ in 0..3 {
            frame(app, ctx, vec![]);
        }
        let shown = frame(app, ctx, vec![]);
        let pos = shown.iter().rev().find(|(t, _)| t == name).unwrap_or_else(|| panic!("no {name} in {shown:?}")).1.center();
        frame(app, ctx, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(app, ctx, vec![egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }
    }

    #[test]
    fn merging_keeps_the_representative_in_the_playlists() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::test_app();
        app.lib = Library::open(&dir.path().join("lib")).unwrap();
        let mut add = |name: &str, title: &str, file: bool| {
            let path = dir.path().join(name);
            if file {
                std::fs::write(&path, b"x").unwrap();
            }
            app.lib.add_track(Track { path, title: title.into(), artist: "A".into(), ..Default::default() })
        };
        let (gone, a, b, other) = (add("0.mp3", "Same", false), add("1.mp3", "Same", true), add("2.mp3", "Same", true), add("3.mp3", "Other", true));
        let p = app.lib.create_playlist("P");
        app.lib.playlist_mut(p).unwrap().track_ids = vec![other, b, gone];
        app.dupes = app.lib.duplicates();
        assert_eq!(app.dupes, vec![vec![gone, a, b]]);
        let ctx = egui::Context::default();
        // One track is not enough.
        app.selection = [a, other].into();
        click(&mut app, &ctx, "Merge Duplicate Files");
        assert!(app.merge.is_none());
        app.selection = [gone, a, b].into();
        click(&mut app, &ctx, "Merge Duplicate Files");
        assert_eq!(app.merge.as_ref().unwrap().groups, vec![(vec![gone, a, b], Some(a))], "the first whose file is there");
        click(&mut app, &ctx, "Cancel");
        assert!(app.merge.is_none() && app.lib.tracks.len() == 4);
        click(&mut app, &ctx, "Merge Duplicate Files");
        click(&mut app, &ctx, "Merge");
        assert!(app.merge.is_none());
        assert_eq!(app.lib.tracks.iter().map(|t| t.id).collect::<Vec<_>>(), [a, other]);
        assert_eq!(app.lib.playlist_mut(p).unwrap().track_ids, [other, a]);
        assert!(app.dupes.is_empty() || app.view != crate::View::Duplicates);
        assert!(dir.path().join("2.mp3").exists(), "files stay on disk");
    }
}
