use super::*;
use anyhow::{ensure, Result};
use rekordcraft_core::library::Library;
use std::path::{Path, PathBuf};

/// The first picture among dragged or dropped files.
fn picture<'a>(files: impl IntoIterator<Item = &'a Path>) -> Option<&'a Path> {
    files.into_iter().find(|p| p.extension().is_some_and(|e| ["jpg", "jpeg", "png"].iter().any(|x| e.eq_ignore_ascii_case(x))))
}

impl App {
    /// Files dropped on a window. A picture becomes the selected tracks' cover while the info
    /// panel's Artwork tab is open (where in the window it was dropped is not known); the rest
    /// is imported.
    pub(crate) fn files_dropped(&mut self, mut files: Vec<PathBuf>) {
        let ids = self.cover_ids();
        if !ids.is_empty() {
            if let Some(p) = picture(files.iter().map(PathBuf::as_path)).map(Path::to_path_buf) {
                files.retain(|f| picture([f.as_path()]).is_none());
                self.set_covers(&ids, Some(&p));
            }
        }
        self.import(files);
    }

    /// The tracks the open Artwork tab is about; none when it is not open.
    fn cover_ids(&self) -> Vec<u32> {
        if self.prefs.side != Some(Side::Info) || self.info_tab != 2 {
            return Vec::new();
        }
        self.selection.iter().copied().filter(|id| self.lib.track(*id).is_some()).collect()
    }

    /// Give the tracks a cover, or take it off, in the collection and, when edits are written
    /// to the files' tags, in the files.
    fn set_covers(&mut self, ids: &[u32], file: Option<&Path>) {
        if self.protected() {
            return;
        }
        let ids: Vec<u32> = ids.iter().copied().filter(|id| !Library::is_drive_track(*id)).collect();
        let bytes = match file.map(std::fs::read).transpose() {
            Ok(b) => b,
            Err(e) => {
                self.status = format!("Could not change the artwork: {e}");
                return;
            }
        };
        let (mut written, mut failed) = (0, Vec::new());
        for id in &ids {
            if let Err(e) = update_cover(&mut self.lib, *id, bytes.as_deref()) {
                // The picture itself is no good: no track gets it.
                self.status = format!("Could not change the artwork: {e:#}");
                return;
            }
            self.artwork.remove(id);
            let Some(t) = self.lib.track_mut(*id).filter(|_| self.prefs.settings.write_tags) else { continue };
            match rekordcraft_core::tags::write_artwork(&t.path, bytes.as_deref()) {
                Ok(()) => {
                    written += 1;
                    t.file_size = std::fs::metadata(&t.path).map_or(t.file_size, |m| m.len());
                }
                Err(e) => failed.push(format!("{}: {e:#}", t.path.display())),
            }
        }
        self.status = match (written, failed.first()) {
            (_, Some(e)) => format!("Artwork changed on {} track(s); could not write it to {} file(s), e.g. {e}", ids.len(), failed.len()),
            (0, None) => format!("Artwork changed on {} track(s)", ids.len()),
            (n, None) => format!("Artwork changed on {} track(s), written to {n} file(s)", ids.len()),
        };
        self.save();
    }

    pub(super) fn info_artwork(&mut self, ui: &mut egui::Ui, ids: &[u32]) {
        let texture = self.artwork_texture(ui.ctx(), ids[0]);
        let editable = !ids.iter().any(|id| Library::is_drive_track(*id)) && !self.prefs.settings.library_protection;
        ui.vertical_centered(|ui| {
            let area = ui.available_rect_before_wrap();
            ui.painter().rect_filled(area, 0.0, egui::Color32::BLACK);
            if editable && ui.input(|i| picture(i.raw.hovered_files.iter().filter_map(|f| f.path.as_deref())).is_some()) {
                ui.painter().rect_stroke(area, 0.0, egui::Stroke::new(2.0, theme::ACCENT), egui::StrokeKind::Inside);
            }
            let side = (area.height() - 68.0).min(area.width()).clamp(0.0, 220.0);
            ui.add_space(((area.height() - side - 60.0) * 0.5).max(0.0));
            if let Some(texture) = &texture {
                ui.add(egui::Image::new(texture).fit_to_exact_size(egui::vec2(side, side)));
            } else {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), Sense::hover());
                ui.painter().rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "No Artwork", egui::FontId::default(), theme::DIM);
            }
            if ids.len() > 1 {
                ui.label(RichText::new(format!("{} tracks", ids.len())).color(theme::DIM));
            }
            ui.add_space(18.0);
            ui.allocate_ui_with_layout(egui::vec2(140.0, 38.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let import = ui.add_enabled_ui(editable, |ui| cover_button(ui, true)).inner.on_hover_text("Add Artwork (or drop a JPEG or PNG file on the window)");
                ui.add_space(48.0);
                let any = ids.iter().any(|id| self.lib.track(*id).is_some_and(|t| t.has_artwork));
                let delete = ui.add_enabled_ui(editable && any, |ui| cover_button(ui, false)).inner.on_hover_text("Delete Artwork");
                if import.clicked() {
                    if let Some(path) = rfd::FileDialog::new().add_filter("Images", &["jpg", "jpeg", "png"]).pick_file() {
                        self.set_covers(ids, Some(&path));
                    }
                } else if delete.clicked() {
                    self.set_covers(ids, None);
                }
            });
        });
    }
}

fn cover_button(ui: &mut egui::Ui, import: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(38.0, 38.0), Sense::click());
    let visuals = ui.style().interact(&response);
    let painter = ui.painter();
    painter.rect_filled(rect, 2.0, if response.hovered() { theme::TEXT } else { theme::DIM });
    painter.rect_stroke(rect, 2.0, visuals.bg_stroke, egui::StrokeKind::Inside);
    let stroke = egui::Stroke::new(1.5, egui::Color32::BLACK);
    let center = rect.center();
    let point = |x, y| center + egui::vec2(x, y);
    let line = |a, b| painter.line_segment([a, b], stroke);
    if import {
        line(point(0.0, 4.0), point(0.0, -9.0));
        line(point(-5.0, -4.0), point(0.0, -9.0));
        line(point(0.0, -9.0), point(5.0, -4.0));
        line(point(-9.0, 2.0), point(-9.0, 9.0));
        line(point(-9.0, 9.0), point(9.0, 9.0));
        line(point(9.0, 9.0), point(9.0, 2.0));
    } else {
        line(point(-8.0, -6.0), point(8.0, -6.0));
        line(point(-3.0, -9.0), point(3.0, -9.0));
        line(point(-6.0, -6.0), point(-5.0, 9.0));
        line(point(-5.0, 9.0), point(5.0, 9.0));
        line(point(5.0, 9.0), point(6.0, -6.0));
        line(point(-2.0, -2.0), point(-2.0, 5.0));
        line(point(2.0, -2.0), point(2.0, 5.0));
    }
    response
}

fn update_cover(lib: &mut Library, id: u32, source: Option<&[u8]>) -> Result<()> {
    ensure!(!Library::is_drive_track(id) && lib.track(id).is_some(), "Track is not in the collection");
    let dest = lib.artwork_path(id);
    if let Some(bytes) = source {
        let jpeg = rekordcraft_core::artwork::thumbnail_jpeg(bytes, 240)?;
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        rekordcraft_core::durable::write(&dest, &jpeg)?;
    } else {
        match std::fs::remove_file(&dest) {
            Ok(()) => (),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => (),
            Err(err) => return Err(err.into()),
        }
    }
    if let Some(track) = lib.track_mut(id) {
        track.has_artwork = source.is_some();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_and_deletes_cover() {
        let dir = tempfile::tempdir().unwrap();
        let mut lib = Library::open(dir.path()).unwrap();
        lib.tracks.push(Track { id: 1, ..Track::default() });
        let source = dir.path().join("source.png");
        image::RgbImage::new(4, 8).save(&source).unwrap();

        update_cover(&mut lib, 1, Some(&std::fs::read(&source).unwrap())).unwrap();
        assert!(lib.track(1).unwrap().has_artwork);
        let dest = lib.artwork_path(1);
        let cover = image::open(&dest).unwrap();
        assert_eq!((cover.width(), cover.height()), (240, 240));

        let previous = std::fs::read(&dest).unwrap();
        assert!(update_cover(&mut lib, 1, Some(b"bad image")).is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), previous);
        assert!(lib.track(1).unwrap().has_artwork);

        update_cover(&mut lib, 1, None).unwrap();
        assert!(!dest.exists());
        assert!(!lib.track(1).unwrap().has_artwork);
        lib.save().unwrap();
        assert!(!Library::open(dir.path()).unwrap().track(1).unwrap().has_artwork);
    }

    #[test]
    fn a_picture_dropped_on_the_artwork_tab_is_the_cover_of_the_selected_tracks() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::test_app();
        app.lib = Library::open(&dir.path().join("lib")).unwrap();
        let ids: Vec<u32> = (0..3)
            .map(|n| {
                let path = crate::audio::write_wav(dir.path(), &format!("{n}.wav"), 44_100, &[0.0; 64]).unwrap();
                app.lib.add_track(Track { path, title: format!("{n}"), ..Default::default() })
            })
            .collect();
        let drop = dir.path().join("Cover.JPG");
        image::RgbImage::new(4, 8).save(&drop).unwrap();
        let has = |app: &App| ids.iter().map(|id| app.lib.track(*id).unwrap().has_artwork).collect::<Vec<_>>();
        let in_file = |n: usize| rekordcraft_core::library::extract_artwork(&dir.path().join(format!("{n}.wav")));
        app.selection = [ids[0], ids[1]].into();
        // Only with the tab open.
        app.prefs.side = Some(Side::Info);
        app.info_tab = 1;
        app.files_dropped(vec![drop.clone()]);
        assert_eq!(has(&app), [false; 3]);
        app.info_tab = 2;
        app.prefs.settings.library_protection = true;
        app.files_dropped(vec![drop.clone()]);
        assert_eq!(has(&app), [false; 3], "Library Protection");
        app.prefs.settings.library_protection = false;
        app.files_dropped(vec![drop.clone()]);
        assert_eq!(has(&app), [true, true, false]);
        assert_eq!((in_file(0), in_file(2)), (std::fs::read(&drop).ok(), None), "written to the files too");
        // Not to the files when edits stay in the collection.
        app.prefs.settings.write_tags = false;
        app.set_covers(&ids, None);
        assert_eq!(has(&app), [false; 3]);
        assert!(in_file(0).is_some());
        app.prefs.settings.write_tags = true;
        app.set_covers(&ids, None);
        assert!(in_file(0).is_none());
        std::fs::write(&drop, b"no picture").unwrap();
        app.files_dropped(vec![drop]);
        assert!(app.status.starts_with("Could not change the artwork"), "{}", app.status);
        assert_eq!(has(&app), [false; 3]);
    }
}
