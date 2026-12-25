use super::*;
use anyhow::{ensure, Result};
use rekordcraft_core::library::Library;
use std::path::Path;

impl App {
    pub(super) fn info_artwork(&mut self, ui: &mut egui::Ui, id: u32) {
        let texture = self.artwork_texture(ui.ctx(), id);
        let editable = !Library::is_drive_track(id) && !self.prefs.settings.library_protection;
        ui.vertical_centered(|ui| {
            let area = ui.available_rect_before_wrap();
            ui.painter().rect_filled(area, 0.0, egui::Color32::BLACK);
            let side = (area.height() - 68.0).min(area.width()).clamp(0.0, 220.0);
            ui.add_space(((area.height() - side - 60.0) * 0.5).max(0.0));
            if let Some(texture) = &texture {
                ui.add(egui::Image::new(texture).fit_to_exact_size(egui::vec2(side, side)));
            } else {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), Sense::hover());
                ui.painter().rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "No Artwork", egui::FontId::default(), theme::DIM);
            }
            ui.add_space(18.0);
            ui.allocate_ui_with_layout(egui::vec2(140.0, 38.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let import = ui.add_enabled_ui(editable, |ui| cover_button(ui, true)).inner.on_hover_text("Add Artwork");
                ui.add_space(48.0);
                let delete = ui
                    .add_enabled_ui(editable && self.lib.track(id).is_some_and(|t| t.has_artwork), |ui| cover_button(ui, false))
                    .inner
                    .on_hover_text("Delete Artwork");
                let result = if import.clicked() {
                    rfd::FileDialog::new()
                        .add_filter("Images", &["jpg", "jpeg", "png"])
                        .pick_file()
                        .map(|path| update_cover(&mut self.lib, id, Some(&path)))
                } else if delete.clicked() {
                    Some(update_cover(&mut self.lib, id, None))
                } else {
                    None
                };
                if let Some(result) = result {
                    match result {
                        Ok(()) => {
                            self.artwork.remove(&id);
                            self.save();
                            ui.ctx().request_repaint();
                        }
                        Err(err) => self.status = format!("Could not change the artwork: {err:#}"),
                    }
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

fn update_cover(lib: &mut Library, id: u32, source: Option<&Path>) -> Result<()> {
    ensure!(!Library::is_drive_track(id) && lib.track(id).is_some(), "Track is not in the collection");
    let dest = lib.artwork_path(id);
    if let Some(source) = source {
        let bytes = std::fs::read(source)?;
        let jpeg = rekordcraft_core::artwork::thumbnail_jpeg(&bytes, 240)?;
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

        update_cover(&mut lib, 1, Some(&source)).unwrap();
        assert!(lib.track(1).unwrap().has_artwork);
        let dest = lib.artwork_path(1);
        let cover = image::open(&dest).unwrap();
        assert_eq!((cover.width(), cover.height()), (240, 240));

        let invalid = dir.path().join("invalid.png");
        std::fs::write(&invalid, b"bad image").unwrap();
        let previous = std::fs::read(&dest).unwrap();
        assert!(update_cover(&mut lib, 1, Some(&invalid)).is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), previous);
        assert!(lib.track(1).unwrap().has_artwork);

        update_cover(&mut lib, 1, None).unwrap();
        assert!(!dest.exists());
        assert!(!lib.track(1).unwrap().has_artwork);
        lib.save().unwrap();
        assert!(!Library::open(dir.path()).unwrap().track(1).unwrap().has_artwork);
    }
}
