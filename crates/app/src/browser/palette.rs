use super::*;

/// Where a track list in the opened palette bar drops and removes tracks.
#[derive(Clone, Copy)]
enum MiniTarget {
    TagList,
    RequestCatalog,
    Playlist(u32),
}

impl App {
    /// rekordbox's playlist palette: four tabs above the list that hold playlists. Click a tab
    /// to open its playlist; drop tracks on it to add them; pick its playlist with ⊟ or drop a
    /// playlist from the tree onto it.
    /// The bar over the list, as the sidebar toolbar sets it: the Tag List or a bank of four
    /// palette playlists; ☰ opens it to show their tracks.
    pub(crate) fn palette_area(&mut self, ui: &mut egui::Ui) {
        let src = self.prefs.palette_src;
        if src >= 2 {
            self.palette_tabs(ui);
        } else {
            let (bar, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), Sense::hover());
            let start = (bar.right() - 405.0).max(bar.left() + bar.width() * 0.48).min(bar.right() - 56.0);
            let title = bar.with_max_x(start - 4.0);
            let p = ui.painter();
            p.rect_filled(bar, 0.0, theme::BG);
            let ic = egui::pos2(bar.left() + 10.0, bar.center().y);
            // A list page: the Tag List.
            p.rect_stroke(egui::Rect::from_center_size(ic, egui::vec2(9.0, 11.0)), 1.0, egui::Stroke::new(1.1, theme::DIM), egui::StrokeKind::Inside);
            for k in 0..3 {
                let y = ic.y - 2.5 + k as f32 * 2.5;
                p.line_segment([egui::pos2(ic.x - 2.5, y), egui::pos2(ic.x + 2.5, y)], egui::Stroke::new(1.0, theme::DIM));
            }
            let text = if src == 1 {
                format!("Request Catalog  ({}/200 Tracks added)", self.prefs.request_catalog.len())
            } else {
                "Tag List".to_owned()
            };
            p.with_clip_rect(title).text(egui::pos2(bar.left() + 26.0, bar.center().y), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(14.0), egui::Color32::from_gray(0xa8));
            if src == 1 && title.width() > 385.0 {
                p.text(egui::pos2(bar.left() + 325.0, bar.center().y), egui::Align2::LEFT_CENTER, "CoBeat", egui::FontId::proportional(14.0), theme::TEXT);
            }
            let mut buttons = ui.new_child(egui::UiBuilder::new().max_rect(bar.with_min_x(start)).layout(egui::Layout::left_to_right(egui::Align::Center)));
            buttons.spacing_mut().item_spacing.x = 18.0;
            for (icon, art) in [(ViewIcon::List, false), (ViewIcon::ArtList, true)] {
                if view_icon(&mut buttons, icon, self.prefs.palette_artwork == art).clicked() {
                    self.prefs.palette_artwork = art;
                    self.save_prefs();
                }
            }
            let resp = ui.interact(title, ui.scope_id().with("palette-title"), Sense::click());
            if src == 1 {
                if resp.clicked() {
                    self.prefs.palette_open = !self.prefs.palette_open;
                    self.save_prefs();
                }
            } else {
                // One click leaves the list alone, as in rekordbox.
                if resp.double_clicked() {
                    self.set_view(View::TagList);
                }
                resp.on_hover_text("Double-click: show the Tag List in the track list");
            }
            let hover = egui::DragAndDrop::has_payload_of_type::<DragTracks>(ui.ctx()) && ui.rect_contains_pointer(bar);
            if hover {
                ui.painter().rect_stroke(bar, 0.0, egui::Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
                if ui.input(|i| i.pointer.any_released()) {
                    if let Some(d) = egui::DragAndDrop::take_payload::<DragTracks>(ui.ctx()) {
                        if src == 0 { self.add_to_tag_list(&d.0); } else { self.add_to_request_catalog(&d.0); }
                    }
                }
            }
        }
        if !self.prefs.palette_open {
            return;
        }
        ui.add_space(1.0);
        let h = 128.0;
        match src {
            0 | 1 => {
                let (list, target, salt) = if src == 1 {
                    (&self.prefs.request_catalog, MiniTarget::RequestCatalog, "request-catalog")
                } else {
                    (&self.prefs.tag_list, MiniTarget::TagList, "tag-list")
                };
                let ids: Vec<u32> = list.iter().copied().filter(|id| self.lib.track(*id).is_some()).collect();
                let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), Sense::hover());
                self.mini_list(ui, rect, salt, &ids, target, false);
            }
            _ => {
                let bank = src.clamp(2, 4) as usize * 4 - 8;
                let w = ((ui.available_width() - 3.0 * 4.0) / 4.0).max(60.0);
                let (all, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), Sense::hover());
                for k in 0..4 {
                    let rect = egui::Rect::from_min_size(egui::pos2(all.left() + k as f32 * (w + 4.0), all.top()), egui::vec2(w, h));
                    let pid = self.prefs.palette.get(bank + k).copied().flatten().filter(|id| self.lib.playlists.iter().any(|p| p.id == *id && !p.is_folder));
                    let ids: Vec<u32> = pid.and_then(|id| self.lib.playlists.iter().find(|p| p.id == id)).map(|p| p.track_ids.clone()).unwrap_or_default();
                    match pid {
                        Some(id) => self.mini_list(ui, rect, &format!("palette-{k}"), &ids, MiniTarget::Playlist(id), true),
                        None => {
                            ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
                            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "blank list", egui::FontId::proportional(12.0), theme::DIM);
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn add_to_tag_list(&mut self, ids: &[u32]) {
        add_distinct(&mut self.prefs.tag_list, ids, 100);
        self.save_prefs();
    }

    pub(crate) fn add_to_request_catalog(&mut self, ids: &[u32]) {
        add_distinct(&mut self.prefs.request_catalog, ids, 200);
        self.save_prefs();
    }

    /// A small track list in the opened bar: artwork and title (palette columns) or a few
    /// columns (Tag List). Double-click loads, drag takes the tracks, a drop adds tracks.
    fn mini_list(&mut self, ui: &mut egui::Ui, rect: egui::Rect, salt: &str, ids: &[u32], target: MiniTarget, compact: bool) {
        ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
        let mut load: Option<u32> = None;
        let mut remove: Option<u32> = None;
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(salt).max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        let tall = !compact && self.prefs.palette_artwork;
        let row_h = if tall { TALL_ROW_H } else { ROW_H + self.prefs.settings.line_spacing.round() };
        let cols: &[(Col, f32)] = if tall {
            &[(Col::Color, 30.0), (Col::Index, 60.0), (Col::Preview, 200.0), (Col::Artwork, 40.0), (Col::Info, 128.0),
              (Col::Album, 128.0), (Col::Genre, 128.0), (Col::Rating, 90.0), (Col::Time, 80.0), (Col::DateAdded, 128.0)]
        } else {
            &[(Col::Color, 30.0), (Col::Index, 60.0), (Col::Preview, 200.0), (Col::Artwork, 80.0), (Col::Title, 128.0),
              (Col::Artist, 128.0), (Col::Album, 128.0), (Col::Genre, 128.0), (Col::Bpm, 80.0), (Col::Rating, 90.0),
              (Col::Time, 80.0), (Col::Key, 128.0), (Col::DateAdded, 128.0)]
        };
        let mut missing_thumb = Vec::new();
        let table_width = if compact { rect.width() } else { cols.iter().map(|(_, w)| w).sum::<f32>() + 8.0 };
        egui::ScrollArea::horizontal().id_salt("palette-columns").auto_shrink([false, false]).show(&mut child, |child| {
            child.set_min_width(table_width);
            if !compact {
                let (hr, _) = child.allocate_exact_size(egui::vec2(table_width, ROW_H), Sense::hover());
                child.painter().rect_filled(hr, 0.0, theme::BG);
                let mut x = hr.left() + 4.0;
                for (n, w) in cols {
                    let cell = hr.with_min_x(x).with_max_x(x + w);
                    child.painter().vline(cell.right(), cell.y_range(), egui::Stroke::new(1.0, egui::Color32::BLACK));
                    if !(*n == Col::Artwork && tall) {
                        child.painter().with_clip_rect(cell).text(cell.left_center() + egui::vec2(4.0, 0.0), egui::Align2::LEFT_CENTER, n.name(), egui::FontId::proportional(14.0), theme::TEXT);
                    }
                    x += w;
                }
            }
            egui::ScrollArea::vertical().id_salt(salt).max_width(table_width).max_height((rect.height() - if compact { 0.0 } else { ROW_H }).max(0.0)).auto_shrink([false, false]).show_rows(child, row_h, ids.len(), |ui, range| {
                for i in range {
                    let id = ids[i];
                    let Some(t) = self.lib.track(id).cloned() else { continue };
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), Sense::click_and_drag());
                    let selected = self.selection.contains(&id);
                    ui.painter().rect_filled(r, 0.0, if i % 2 == 0 { theme::ROW_EVEN } else { theme::ROW_ODD });
                    if selected {
                        ui.painter().rect_filled(r, 0.0, theme::ROW_SELECTED);
                    } else if resp.hovered() {
                        ui.painter().rect_filled(r, 0.0, egui::Color32::from_gray(0x2a));
                    }
                    let font = egui::FontId::proportional(14.0);
                    if compact {
                        let art = egui::Rect::from_min_size(r.min, egui::vec2(row_h * 2.0, row_h));
                        if let Some(tex) = self.artwork_texture(ui.ctx(), id) {
                            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.25), egui::pos2(1.0, 0.75));
                            ui.painter().image(tex.id(), art, uv, egui::Color32::WHITE);
                        }
                        ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).text(egui::pos2(art.right() + 6.0, r.center().y), egui::Align2::LEFT_CENTER, t.display_title(), font, theme::TEXT);
                    } else {
                        let mut x = r.left() + 4.0;
                        for (name, w) in cols {
                            let inset = if *name == Col::Artwork { 0.0 } else { 4.0 };
                            let cell = egui::Rect::from_min_max(egui::pos2(x + inset, r.top()), egui::pos2(x + w - inset, r.bottom()));
                            x += w;
                            if !cell.intersects(ui.clip_rect()) { continue; }
                            ui.painter().vline(x, r.y_range(), egui::Stroke::new(1.0, egui::Color32::from_gray(0x30)));
                            let p = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
                            match *name {
                                Col::Color => {
                                    let mut status_ui = ui.new_child(egui::UiBuilder::new().max_rect(cell));
                                    status_marks(&mut status_ui, &t, self.deck.track_id == Some(id), None, false, self.missing.contains(&id));
                                }
                                Col::Preview => {
                                    p.rect_filled(cell, 0.0, egui::Color32::BLACK);
                                    if let Some(th) = self.thumbs.get(id) {
                                        crate::waveform::list_thumb(&p, preview_wave_rect(cell), &th, self.prefs.wave_color());
                                    } else if t.analyzed {
                                        missing_thumb.push(id);
                                    }
                                }
                                Col::Artwork => {
                                    if let Some(tex) = self.artwork_texture(ui.ctx(), id) {
                                        let h = (cell.height() / cell.width()).min(1.0);
                                        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.5 - h / 2.0), egui::pos2(1.0, 0.5 + h / 2.0));
                                        p.image(tex.id(), cell, uv, egui::Color32::WHITE);
                                    }
                                }
                                Col::Info => {
                                    p.text(egui::pos2(cell.left(), cell.center().y - 1.0), egui::Align2::LEFT_BOTTOM, t.display_title(), font.clone(), theme::TEXT);
                                    let detail = format!("{}  {}", Col::Bpm.text(&t, self), self.key_display(&t.key));
                                    let at = cell.right_center() + egui::vec2(0.0, 1.0);
                                    let bounds = p.text(at, egui::Align2::RIGHT_TOP, detail, egui::FontId::proportional(12.5), theme::TEXT);
                                    p.with_clip_rect(cell.with_max_x(bounds.left() - 5.0)).text(cell.left_center() + egui::vec2(0.0, 1.0), egui::Align2::LEFT_TOP, &t.artist, egui::FontId::proportional(12.5), theme::TEXT);
                                }
                                col => {
                                    let value = match col {
                                        Col::Index => (i + 1).to_string(),
                                        Col::Rating => (0..5).map(|k| if k < t.rating { '★' } else { '☆' }).collect(),
                                        _ => col.text(&t, self),
                                    };
                                    p.text(cell.left_center(), egui::Align2::LEFT_CENTER, value, font.clone(), theme::TEXT);
                                }
                            }
                        }
                    }
                    if resp.clicked() {
                        self.selection.clear();
                        self.selection.insert(id);
                    }
                    if resp.double_clicked() {
                        load = Some(id);
                    }
                    let held = crate::hold_menu::held(&resp);
                    if resp.drag_started() && !held {
                        resp.dnd_set_drag_payload(DragTracks(vec![id]));
                    }
                    crate::hold_menu::track_menu(&resp, held, |ui| {
                        if ui.button("Load to Deck").clicked() {
                            load = Some(id);
                            ui.close();
                        }
                        let label = match target {
                            MiniTarget::TagList => "Remove from Tag List",
                            MiniTarget::RequestCatalog => "Remove from Request Catalog",
                            MiniTarget::Playlist(_) => "Remove from Playlist",
                        };
                        if ui.button(label).clicked() {
                            remove = Some(id);
                            ui.close();
                        }
                    });
                }
            });
        });
        self.thumbs.request(missing_thumb);
        // Drop tracks on the list to add them.
        let hovering = egui::DragAndDrop::has_payload_of_type::<DragTracks>(ui.ctx()) && ui.rect_contains_pointer(rect);
        if hovering {
            ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
            if ui.input(|i| i.pointer.any_released()) {
                if let Some(d) = egui::DragAndDrop::take_payload::<DragTracks>(ui.ctx()) {
                    match target {
                        MiniTarget::TagList => self.add_to_tag_list(&d.0),
                        MiniTarget::RequestCatalog => self.add_to_request_catalog(&d.0),
                        MiniTarget::Playlist(_) if self.protected() => {}
                        MiniTarget::Playlist(pid) => {
                            if let Some(p) = self.lib.playlist_mut(pid) {
                                for id in d.0.iter() {
                                    if !p.track_ids.contains(id) {
                                        p.track_ids.push(*id);
                                    }
                                }
                            }
                            self.save();
                        }
                    }
                }
            }
        }
        if let Some(id) = load {
            self.load_into_deck(id);
        }
        if let Some(id) = remove.filter(|_| !self.protected()) {
            match target {
                MiniTarget::TagList => {
                    self.prefs.tag_list.retain(|x| *x != id);
                    self.save_prefs();
                }
                MiniTarget::RequestCatalog => {
                    self.prefs.request_catalog.retain(|x| *x != id);
                    self.save_prefs();
                }
                MiniTarget::Playlist(pid) => {
                    if let Some(p) = self.lib.playlist_mut(pid) {
                        p.track_ids.retain(|x| *x != id);
                    }
                    self.save();
                }
            }
        }
    }

    fn palette_tabs(&mut self, ui: &mut egui::Ui) {
        self.prefs.palette.resize(12, None);
        let bank = self.prefs.palette_src.clamp(2, 4) as usize * 4 - 8;
        let mut set: Option<(usize, Option<u32>)> = None;
        let mut open: Option<u32> = None;
        let mut add: Option<(u32, Vec<u32>)> = None;
        let w = ((ui.available_width() - 3.0 * 4.0) / 4.0).max(60.0);
        let mut lists: Vec<(u32, String)> = self
            .lib
            .playlists
            .iter()
            .filter(|p| !p.is_folder)
            .map(|p| {
                let mut path = self.lib.folder_path(p.id);
                path.push(p.name.clone());
                (p.id, path.join(" / "))
            })
            .collect();
        lists.sort_by_key(|a| a.1.to_lowercase());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for k in 0..4 {
                let pid = self.prefs.palette[bank + k].filter(|id| self.lib.playlists.iter().any(|p| p.id == *id));
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 26.0), Sense::click());
                let selected = pid.is_some_and(|id| self.view == View::Playlist(id));
                let fill = if selected {
                    theme::ROW_SELECTED
                } else if resp.hovered() {
                    egui::Color32::from_gray(0x2a)
                } else {
                    theme::BG
                };
                ui.painter().rect_filled(rect, 0.0, fill);
                // Black seams between the tabs, as in rekordbox.
                ui.painter().line_segment([rect.right_top() + egui::vec2(2.0, 0.0), rect.right_bottom() + egui::vec2(2.0, 0.0)], egui::Stroke::new(2.0, egui::Color32::BLACK));
                let name = pid.and_then(|id| self.lib.playlists.iter().find(|p| p.id == id)).map(|p| p.name.clone());
                ui.painter().rect_filled(egui::Rect::from_center_size(egui::pos2(rect.left() + 9.0, rect.center().y), egui::vec2(7.0, 8.0)), 1.0, theme::DIM);
                ui.painter().with_clip_rect(rect.with_max_x(rect.right() - 23.0)).text(
                    egui::pos2(rect.left() + 18.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    name.unwrap_or_else(|| "blank list".to_owned()),
                    egui::FontId::proportional(14.0),
                    theme::TEXT,
                );
                // ⊟: choose the tab's playlist.
                let pick = egui::Rect::from_center_size(egui::pos2(rect.right() - 11.0, rect.center().y), egui::vec2(16.0, 16.0));
                let mut pick_ui = ui.new_child(egui::UiBuilder::new().max_rect(pick));
                let button = egui::Button::new(RichText::new("⊟").size(11.0).color(theme::DIM)).frame(false);
                egui::containers::menu::MenuButton::from_button(button).ui(&mut pick_ui, |ui| {
                    ui.set_min_width(200.0);
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        for (id, label) in &lists {
                            if ui.selectable_label(pid == Some(*id), label).clicked() {
                                set = Some((k, Some(*id)));
                                ui.close();
                            }
                        }
                    });
                    ui.separator();
                    if ui.add_enabled(pid.is_some(), egui::Button::new("Clear tab")).clicked() {
                        set = Some((k, None));
                        ui.close();
                    }
                });
                if resp.clicked() {
                    if let Some(id) = pid {
                        open = Some(id);
                    }
                }
                // egui takes the payload before downcasting. Only release the matching type.
                if resp.dnd_hover_payload::<crate::DragNode>().is_some() {
                    if let Some(d) = resp.dnd_release_payload::<crate::DragNode>() {
                        if self.lib.playlists.iter().any(|p| p.id == d.0 && !p.is_folder) {
                            set = Some((k, Some(d.0)));
                        }
                    }
                } else if let Some(id) = pid {
                    if let Some(d) = resp.dnd_release_payload::<DragTracks>() {
                        add = Some((id, d.0.clone()));
                    }
                }
                if resp.dnd_hover_payload::<DragTracks>().is_some() || resp.dnd_hover_payload::<crate::DragNode>().is_some() {
                    ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
                }
            }
        });
        if let Some((k, v)) = set {
            self.prefs.palette[bank + k] = v;
            self.save_prefs();
        }
        if let Some(id) = open {
            self.set_view(View::Playlist(id));
        }
        if let Some((pid, ids)) = add.filter(|_| !self.protected()) {
            if let Some(p) = self.lib.playlist_mut(pid) {
                let n = ids.len();
                p.track_ids.extend(ids);
                self.status = format!("Added {n} track(s) to {}", p.name);
            }
            self.save();
        }
    }
}

fn add_distinct(list: &mut Vec<u32>, ids: &[u32], cap: usize) {
    for id in ids {
        if !list.contains(id) && list.len() < cap {
            list.push(*id);
        }
    }
}

#[test]
fn palette_lists_keep_independent_caps() {
    let ids: Vec<u32> = (0..250).collect();
    let mut tag = vec![];
    let mut req = vec![];
    add_distinct(&mut tag, &ids, 100);
    add_distinct(&mut req, &ids, 200);
    add_distinct(&mut req, &ids, 200);
    assert_eq!(tag, ids[..100]);
    assert_eq!(req, ids[..200]);
}

#[test]
fn export_toolbar_clicks_change_the_correct_list() {
    use egui::{pos2, Event, PointerButton, Rect};
    let mut app = App::test_app();
    app.prefs.mode = crate::perform::Mode::Export;
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let frame = |app: &mut App, events| {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(1800.0, 700.0))), events, ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| {
            app.browser_strip(ui);
            egui::Panel::left("sidebar").exact_size(305.0).frame(theme::side_frame()).show(ui, |ui| app.sidebar(ui));
            egui::Panel::top("palette").frame(theme::side_frame()).show(ui, |ui| app.palette_area(ui));
            app.right_panels(ui);
            egui::CentralPanel::default().frame(theme::central_frame()).show(ui, |ui| app.browser(ui));
        });
        output.textures_delta.clear();
    };
    let click = |app: &mut App, x, y| {
        let pos = pos2(x, y);
        for pressed in [true, false] {
            frame(app, vec![Event::PointerMoved(pos), Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }
        frame(app, vec![]);
    };
    frame(&mut app, vec![]);
    click(&mut app, 115.0, 11.0);
    assert_eq!(app.prefs.palette_src, 1);
    click(&mut app, 88.0, 11.0);
    assert_eq!(app.prefs.palette_src, 0);
    click(&mut app, 1415.0, 13.0);
    assert!(app.prefs.palette_artwork && !app.prefs.artwork_view);
    for expected in [true, false] {
        click(&mut app, 1476.0, 43.0);
        assert_eq!(app.prefs.category_filter, expected);
    }
    click(&mut app, 1787.0, 285.0);
    assert_eq!(app.prefs.side, Some(Side::Related));
    click(&mut app, 1787.0, 319.0);
    assert_eq!(app.prefs.side, Some(Side::Sampler));
}

#[test]
fn palette_drop_assigns_playlist_to_blank_slot() {
    let mut app = App::test_app();
    app.prefs.palette_src = 3;
    let id = app.lib.create_playlist("Test");
    let ctx = egui::Context::default();
    let pos = egui::pos2(40.0, 12.0);
    for pressed in [true, false] {
        let input = egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ],
            ..Default::default()
        };
        ctx.run_ui(input, |ui| app.palette_tabs(ui)).textures_delta.clear();
        if pressed {
            egui::DragAndDrop::set_payload(&ctx, crate::DragNode(id));
        }
    }
    assert_eq!(app.prefs.palette[4], Some(id));
    assert_eq!(app.prefs.palette[0], None);
    assert_eq!(app.prefs.palette[8], None);
}

#[test]
fn audit_tag_title_keeps_collection() {
    let mut app = App::test_app();
    app.prefs.palette_src = 0;
    let ctx = egui::Context::default();
    let pos = egui::pos2(45.0, 12.0);
    for pressed in [false, true, false] {
        let input = egui::RawInput {
            events: vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default(),
            }],
            ..Default::default()
        };
        ctx.run_ui(input, |ui| app.palette_area(ui)).textures_delta.clear();
    }
    assert!(matches!(app.view, View::Collection));
    // A second click right after opens the Tag List.
    for pressed in [true, false] {
        let button = egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        ctx.run_ui(egui::RawInput { events: vec![button], ..Default::default() }, |ui| app.palette_area(ui)).textures_delta.clear();
    }
    assert!(matches!(app.view, View::TagList));
}
