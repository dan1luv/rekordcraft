use super::*;
use rekordcraft_core::related::{Around, RelatedList};

#[derive(Clone, Copy)]
enum PanelIcon {
    Tag,
    Related,
    Mood,
    Info,
    Sub,
    Automix,
}

fn panel_icon(ui: &mut egui::Ui, icon: PanelIcon, active: bool) -> egui::Response {
    let (r, response) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), Sense::click());
    let p = ui.painter();
    let c = r.center();
    if active {
        p.rect_filled(r.shrink(3.0), 1.0, theme::ACCENT);
    }
    let frame = if active || response.hovered() { theme::TEXT } else { egui::Color32::from_gray(88) };
    p.rect_stroke(r.shrink(3.0), 1.0, egui::Stroke::new(1.0, frame), egui::StrokeKind::Inside);
    let color = theme::TEXT;
    let stroke = egui::Stroke::new(1.4, color);
    let at = |x, y| c + egui::vec2(x, y);
    let box_at = |x, y, x1, y1| egui::Rect::from_min_max(at(x, y), at(x1, y1));
    let line = |x, y, x1, y1| p.line_segment([at(x, y), at(x1, y1)], stroke);
    match icon {
        PanelIcon::Tag => {
            p.add(egui::Shape::closed_line(vec![at(-7.0, -6.0), at(-1.0, -6.0), at(7.0, 2.0), at(2.0, 7.0), at(-7.0, -1.0)], stroke));
            p.circle_filled(at(-4.0, -3.0), 1.1, color);
        }
        PanelIcon::Related => {
            line(-4.0, 4.0, 4.0, -4.0);
            p.circle_filled(at(-4.0, 4.0), 2.4, color);
            p.circle_filled(at(4.0, -4.0), 2.4, color);
        }
        PanelIcon::Mood => {
            for angle in [0.0, std::f32::consts::FRAC_PI_3, -std::f32::consts::FRAC_PI_3] {
                let points = (0..=32).map(|i| {
                    let t = i as f32 * std::f32::consts::TAU / 32.0;
                    c + egui::emath::Rot2::from_angle(angle) * egui::vec2(t.cos() * 7.0, t.sin() * 2.5)
                }).collect();
                p.add(egui::Shape::line(points, egui::Stroke::new(0.9, color)));
            }
            p.circle_filled(c, 1.0, color);
        }
        PanelIcon::Info => {
            p.circle_stroke(c, 7.0, stroke);
            p.circle_filled(at(0.0, -3.3), 0.9, color);
            line(0.0, -1.0, 0.0, 4.0);
        }
        PanelIcon::Automix => crate::perform::rings(p, c, 4.0, color),
        PanelIcon::Sub => {
            p.rect_stroke(box_at(-7.0, -7.0, 7.0, 7.0), 0.0, stroke, egui::StrokeKind::Inside);
            p.rect_filled(box_at(0.0, -6.0, 6.0, 6.0), 0.0, color);
        }
    }
    response
}

#[derive(Clone, Copy, PartialEq, Default)]
enum RelatedBase {
    List,
    #[default]
    Master,
    /// A deck, from 0.
    Deck(usize),
}

/// Where Related Tracks and Track Suggestion look for tracks.
#[derive(Clone, Copy, PartialEq, Default)]
enum RelatedSource {
    #[default]
    Collection,
    CurrentList,
    /// A playlist or a folder of them.
    Playlist(u32),
}

#[derive(Clone, Default)]
pub(crate) struct RelatedOptions {
    base: RelatedBase,
    source: RelatedSource,
    manual: bool,
    cached_base: Option<u32>,
}

/// LIST, MASTER and the decks: whose track the related ones are looked for.
fn base_buttons(ui: &mut egui::Ui, base: &mut RelatedBase, list: bool, decks: &[&str]) {
    ui.spacing_mut().interact_size.y = 16.0;
    let decks = decks.iter().enumerate().map(|(n, name)| (RelatedBase::Deck(n), *name, 16.0));
    for (b, text, width) in [(RelatedBase::List, "LIST", 60.0), (RelatedBase::Master, "MASTER", 60.0)].into_iter().filter(|b| list || b.0 != RelatedBase::List).chain(decks) {
        let frame = if *base == b { theme::ACCENT } else { theme::DIM };
        let button = egui::Button::new(RichText::new(text).size(10.0).strong()).stroke(egui::Stroke::new(1.0, frame));
        if ui.add_sized([width, 16.0], button).clicked() {
            *base = b;
        }
    }
}

fn gear_button(ui: &mut egui::Ui, width: f32) -> egui::Response {
    let (r, gear) = ui.allocate_exact_size(egui::vec2(width, 24.0), Sense::click());
    let c = r.center();
    let color = if gear.hovered() { theme::ACCENT } else { theme::TEXT };
    ui.painter().circle_stroke(c, 5.0, egui::Stroke::new(2.4, color));
    for n in 0..8 {
        let d = egui::Vec2::angled(n as f32 * std::f32::consts::FRAC_PI_4);
        ui.painter().line_segment([c + d * 5.0, c + d * 7.5], egui::Stroke::new(2.4, color));
    }
    gear.on_hover_text("Change the criteria for \"Related tracks\"")
}

impl App {
    pub(crate) fn browser_strip(&mut self, ui: &mut egui::Ui) {
        egui::Panel::right("panels").exact_size(25.0).resizable(false).frame(theme::side_frame()).show(ui, |ui| self.panel_strip(ui));
    }

    pub(crate) fn right_panels(&mut self, ui: &mut egui::Ui) {
        if self.prefs.side != Some(Side::Info) && self.info_edit.is_some() {
            self.finish_info_edit();
        }
        if let Some(side) = self.prefs.side.filter(|s| *s != Side::Automix || self.performance()) {
            self.prefs.sub_browser = false;
            let (key, width, minimum) = match side {
                Side::MyTag => ("my-tag", 292.0, 160.0),
                Side::Related => ("related", 438.0, 285.0),
                Side::Sampler => ("related-sub", 438.0, 285.0),
                Side::Info => ("info", 652.0, 320.0),
                Side::Automix => ("automix", 438.0, 320.0),
            };
            let panel = egui::Panel::right(key)
                .resizable(true)
                .default_size(self.prefs.panel_widths.get(key).copied().unwrap_or(width))
                .size_range(minimum..=(ui.available_width() * 0.66).max(minimum))
                .frame(theme::side_frame())
                .show(ui, |ui| match side {
                    Side::MyTag => self.my_tag_side(ui),
                    Side::Related | Side::Sampler => self.related_panel(ui),
                    Side::Info => self.info_side(ui),
                    Side::Automix => self.automix_side_panel(ui),
                });
            self.remember_width(ui, key, panel.response.rect.width());
        }
        if self.prefs.sub_browser {
            if let Some(pos) = ui.input(|i| i.pointer.press_origin().filter(|_| i.pointer.any_pressed())) {
                self.sub_focus = self.sub_rect.is_some_and(|r| r.contains(pos));
            }
            if self.prefs.sub_vertical {
                let w = (ui.available_width() * 0.4).max(320.0);
                let panel = egui::Panel::right("sub_browser_v")
                    .resizable(true)
                    .default_size(self.prefs.panel_widths.get("sub").copied().unwrap_or(w))
                    .size_range(320.0..=(ui.available_width() * 0.72).max(320.0))
                    .frame(theme::central_frame())
                    .show(ui, |ui| self.sub_browser(ui));
                self.remember_width(ui, "sub", panel.response.rect.width());
            } else {
                let h = (ui.available_height() * 0.45).max(160.0);
                egui::Panel::bottom("sub_browser").resizable(true).default_size(h).frame(theme::central_frame()).show(ui, |ui| self.sub_browser(ui));
            }
        } else {
            self.sub_rect = None;
            self.sub_focus = false;
        }
    }

    pub fn panel_strip(&mut self, ui: &mut egui::Ui) {
        // In EXPORT the icons sit 31 pt above the browser midpoint.
        let center = ui.available_rect_before_wrap().center().y - if self.performance() { 0.0 } else { 31.0 };
        ui.add_space(4.0);
        ui.vertical_centered(|ui| {
            if view_icon(ui, ViewIcon::Palette, self.prefs.show_palette).on_hover_text("Show/hide the playlist palette").clicked() {
                self.prefs.show_palette = !self.prefs.show_palette;
                self.save_prefs();
            }
        });
        ui.spacing_mut().item_spacing.y = 10.0;
        let icons = if self.performance() { 6.0 } else { 5.0 };
        let height = icons * 24.0 + (icons - 1.0) * ui.spacing().item_spacing.y;
        ui.add_space((center - height / 2.0 - ui.cursor().top()).max(0.0));
        ui.vertical_centered(|ui| {
            for (side, icon, tip) in [
                (Some(Side::MyTag), PanelIcon::Tag, "My Tag"),
                (Some(Side::Related), PanelIcon::Related, "Related Tracks"),
                (Some(Side::Sampler), PanelIcon::Mood, "Track Suggestion"),
                (Some(Side::Info), PanelIcon::Info, "Display information window."),
                (None, PanelIcon::Sub, "Sub browser"),
            ] {
                let active = match side {
                    Some(side) => self.prefs.side == Some(side),
                    None => self.prefs.sub_browser && self.prefs.sub_vertical,
                };
                if panel_icon(ui, icon, active).on_hover_text(tip).clicked() {
                    self.toggle_side(side);
                }
            }
            if self.performance() && panel_icon(ui, PanelIcon::Automix, self.prefs.side == Some(Side::Automix)).on_hover_text("Show/hide Automix playlist").clicked() {
                self.toggle_side(Some(Side::Automix));
            }
        });
    }

    fn related_base(&self, source: RelatedBase) -> Option<u32> {
        match source {
            RelatedBase::List => self.anchor.filter(|id| self.selection.contains(id)).or_else(|| self.selection.iter().copied().min()),
            RelatedBase::Master if self.performance() => {
                let decks = &self.perf.decks;
                decks
                    .iter()
                    .filter(|d| d.track.is_some())
                    .find(|d| d.c().p.sync_mode.get() >= 2.0)
                    .or_else(|| decks.iter().filter(|d| d.track.is_some()).find(|d| d.player.is_playing()))
                    .or_else(|| decks.iter().find(|d| d.track.is_some()))
                    .and_then(|d| d.track)
            }
            RelatedBase::Deck(n) if self.performance() => self.perf.decks.get(n).and_then(|d| d.track),
            RelatedBase::Deck(1) => self.other_deck.track_id,
            RelatedBase::Master if self.master_no() == 2 => self.other_deck.track_id,
            _ => self.deck.track_id,
        }
    }

    /// The decks the base can be taken from, as their buttons name them.
    fn related_decks(&self) -> &'static [&'static str] {
        match (self.performance(), self.perf_four(), self.prefs.player_layout.two()) {
            (true, true, _) => &["1", "2", "3", "4"],
            (true, false, _) => &["1", "2"],
            (false, _, true) => &["A", "B"],
            _ => &["A"],
        }
    }

    /// Turn a condition list into a playlist: what it finds now for the track the panel goes by.
    pub(crate) fn related_to_playlist(&mut self, list: &RelatedList) {
        // As the list shown in the browser goes, or else as the panel does.
        let options = if self.view == View::Related(list.id.clone()) { self.related_checked(&self.related_main[0]) } else { self.related_options[0].clone() };
        let base = if options.manual { options.cached_base } else { self.related_base(options.base) };
        let Some(base) = base.and_then(|id| self.lib.track(id)) else {
            self.status = "Load or select a track first: the playlist is made of the tracks related to it".into();
            return;
        };
        let ids = self.related_found(list, base, &options);
        if ids.is_empty() {
            self.status = format!("No tracks match \"{}\"", list.name);
            return;
        }
        self.status = format!("Playlist \"{}\" created: {} track(s)", list.name, ids.len());
        let id = self.lib.new_node(&list.name, 0, false);
        if let Some(p) = self.lib.playlist_mut(id) {
            p.track_ids = ids;
        }
        self.set_view(View::Playlist(id));
        self.save();
    }

    /// The key shift of the deck that plays `id`, for the conditions' current key.
    fn related_semitones(&self, source: RelatedBase, id: u32) -> i32 {
        if source == RelatedBase::List || !self.performance() {
            return 0;
        }
        let chosen = match source {
            RelatedBase::Deck(n) => self.perf.decks.get(n).filter(|d| d.track == Some(id)),
            _ => None,
        };
        chosen.or_else(|| self.perf.decks.iter().find(|d| d.track == Some(id))).map_or(0, |d| d.c().p.pitch_adjust.get().round() as i32)
    }

    /// Tracks matching the chosen list's conditions, or all of them as Track Suggestion ranks them.
    fn related_tracks(&self, base: &Track, options: &RelatedOptions) -> Vec<u32> {
        if self.prefs.side != Some(Side::Sampler) {
            return self.related_list().map_or_else(Vec::new, |l| self.related_found(l, base, options));
        }
        self.prefs.suggestion.rank(base, self.related_among(base, options), self.related_semitones(options.base, base.id))
    }

    /// The options without a deck or playlist that is gone.
    fn related_checked(&self, options: &RelatedOptions) -> RelatedOptions {
        let mut options = options.clone();
        if matches!(options.base, RelatedBase::Deck(n) if n >= self.related_decks().len()) {
            options.base = RelatedBase::Deck(0);
        }
        if matches!(options.source, RelatedSource::Playlist(id) if self.lib.playlists.iter().all(|p| p.id != id)) {
            options.source = RelatedSource::Collection;
        }
        options
    }

    /// Which of `related_main` the browser's list goes by.
    fn ranked_kind(&self) -> usize {
        usize::from(matches!(self.view, View::Suggestion(_)))
    }

    /// The tracks of the ranked list in the browser, best first.
    pub(crate) fn ranked_ids(&self) -> Vec<u32> {
        let options = self.related_checked(&self.related_main[self.ranked_kind()]);
        let Some(base) = self.related_base(options.base).and_then(|id| self.lib.track(id)) else { return Vec::new() };
        match &self.view {
            View::Related(id) => self.related(id).map_or_else(Vec::new, |l| self.related_found(l, base, &options)),
            View::Suggestion(mode) => mode.rank(base, self.related_among(base, &options), self.related_semitones(options.base, base.id)),
            _ => Vec::new(),
        }
    }

    /// In the browser's header, where the other lists have PLAYER A: the deck the ranked list
    /// goes by, its track, and the gear.
    pub(crate) fn ranked_controls(&mut self, ui: &mut egui::Ui) {
        let kind = self.ranked_kind();
        let mut options = self.related_checked(&self.related_main[kind]);
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 26.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.add_space(8.0);
            base_buttons(ui, &mut options.base, false, self.related_decks());
            ui.add_space(8.0);
            let title = self.related_base(options.base).and_then(|id| self.lib.track(id)).map(|t| t.display_title()).unwrap_or_default();
            let gear = if kind == 0 { 30.0 } else { 0.0 };
            ui.scope(|ui| {
                ui.set_max_width((ui.available_width() - gear - 20.0).max(20.0));
                ui.add(egui::Label::new(format!("♪ : {title}")).truncate());
            });
            if kind == 0 && gear_button(ui, 24.0).clicked() {
                if let View::Related(id) = self.view.clone() {
                    self.related_action(crate::related::RelatedTree::Edit(id));
                }
            }
        });
        self.related_main[kind] = options;
    }

    /// The row under the header of a ranked list: where it looks for tracks. A narrow browser
    /// has the deck buttons here too.
    pub(crate) fn ranked_bar(&mut self, ui: &mut egui::Ui) {
        let kind = self.ranked_kind();
        let mut options = self.related_checked(&self.related_main[kind]);
        ui.horizontal(|ui| {
            ui.set_height(24.0);
            ui.add_space(10.0);
            view_icon(ui, ViewIcon::List, false);
            let narrow = self.in_sub || ui.max_rect().width() < 530.0;
            // Room for the buttons: MASTER and up to four decks.
            let room = if narrow { ui.available_width() - 190.0 } else { 200.0 };
            self.source_combo(ui, "ranked_source", room.clamp(50.0, 200.0), &mut options.source, kind == 1, false);
            if narrow {
                ui.spacing_mut().item_spacing.x = 4.0;
                base_buttons(ui, &mut options.base, false, self.related_decks());
            }
            if self.related_base(options.base).is_none() {
                ui.label(RichText::new("Load a track on the deck to see the tracks that go with it").color(theme::DIM));
            }
        });
        self.related_main[kind] = options;
    }

    fn source_combo(&self, ui: &mut egui::Ui, id: &str, width: f32, source: &mut RelatedSource, mood: bool, current: bool) {
        let chosen = match *source {
            RelatedSource::Collection => "Collection",
            RelatedSource::CurrentList => "Current list",
            RelatedSource::Playlist(id) => self.lib.playlists.iter().find(|p| p.id == id).map_or("", |p| &p.name),
        };
        let combo = egui::ComboBox::from_id_salt(id).width(width).truncate().selected_text(chosen).show_ui(ui, |ui| {
            ui.selectable_value(source, RelatedSource::Collection, "Collection");
            if current {
                ui.selectable_value(source, RelatedSource::CurrentList, "Current list");
            }
            self.related_sources(ui, source, 0, 0);
        });
        combo.response.on_hover_text(if mood { "Select a search target list for \"Track Suggestion\"" } else { "Select a search target list for \"Related tracks\"" });
    }

    /// The tracks to look among.
    fn related_among(&self, base: &Track, options: &RelatedOptions) -> impl Iterator<Item = &Track> {
        let ids = match options.source {
            RelatedSource::Collection => None,
            RelatedSource::CurrentList => Some(self.view_ids()),
            RelatedSource::Playlist(id) => Some(self.playlist_ids(id)),
        };
        let ids = ids.map(|v| v.into_iter().collect::<std::collections::HashSet<_>>());
        let base = base.id;
        self.lib.collection().filter(move |t| t.id != base && ids.as_ref().is_none_or(|ids| ids.contains(&t.id)))
    }

    /// What a condition list finds for a track.
    fn related_found(&self, list: &RelatedList, base: &Track, options: &RelatedOptions) -> Vec<u32> {
        let around = Around {
            history: &self.lib.history,
            today: chrono::Local::now().date_naive(),
            semitones: self.related_semitones(options.base, base.id),
            matching: self.lib.matches_of(base.id),
        };
        list.criteria.find(base, self.related_among(base, options), &around)
    }

    /// The playlists and folders to look in, indented as in the tree.
    fn related_sources(&self, ui: &mut egui::Ui, source: &mut RelatedSource, parent: u32, depth: usize) {
        for p in self.lib.children(parent) {
            let name = format!("{}{} {}", "    ".repeat(depth), if p.is_folder { "📁" } else { "☰" }, p.name);
            ui.selectable_value(source, RelatedSource::Playlist(p.id), name);
            if p.is_folder {
                self.related_sources(ui, source, p.id, depth + 1);
            }
        }
    }

    /// The Related Tracks and Track Suggestion panels at the right.
    pub fn related_panel(&mut self, ui: &mut egui::Ui) {
        let mood = self.prefs.side == Some(Side::Sampler);
        let mut options = self.related_checked(&self.related_options[usize::from(mood)]);
        let previous_spacing = ui.spacing().item_spacing.y;
        let start = ui.cursor().top();
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.horizontal(|ui| {
            ui.set_height(27.0);
            ui.add_space(6.0);
            let icon = panel_icon(ui, if mood { PanelIcon::Mood } else { PanelIcon::Related }, false);
            // The title opens the menu of saved lists or of modes.
            let name = if mood { self.prefs.suggestion.name().to_string() } else { self.related_list().map(|l| l.name.clone()).unwrap_or_default() };
            let width = (ui.available_width() - 62.0).max(20.0);
            let title = ui.add(egui::Label::new(RichText::new(name).size(14.0).color(theme::TEXT)).truncate().selectable(false).sense(Sense::click()));
            ui.add_space((width - title.rect.width()).max(0.0));
            let mut chosen = None;
            egui::Popup::menu(&title.union(icon)).show(|ui| {
                ui.set_min_width(220.0);
                if mood {
                    self.suggestion_menu(ui);
                    return;
                }
                self.related_menu(ui, "", &mut chosen);
            });
            if let Some(id) = chosen {
                self.show_related_list(&id);
            }
            // rekordbox has the gear only on the two radars.
            if mood {
                return;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if gear_button(ui, 50.0).clicked() {
                    self.edit_related_list();
                }
            });
        });
        let previous = options.base;
        ui.horizontal(|ui| {
            ui.set_height(27.0);
            ui.add_space(10.0);
            base_buttons(ui, &mut options.base, true, self.related_decks());
            if !options.manual || previous != options.base {
                options.cached_base = self.related_base(options.base);
            }
            let title = options.cached_base.and_then(|id| self.lib.track(id)).map(|t| t.display_title()).unwrap_or_default();
            ui.add_space((ui.available_width() - 180.0).max(0.0));
            ui.add(egui::Label::new(format!("♪ : {title}")).truncate());
        });
        ui.horizontal(|ui| {
            ui.set_height(27.0);
            ui.add_space(10.0);
            view_icon(ui, ViewIcon::List, false);
            self.source_combo(ui, "related_source", 200.0, &mut options.source, mood, true);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space((ui.available_width() - 115.0).clamp(0.0, 115.0));
                if ui.button(if options.manual { "Manual" } else { "Auto" }).clicked() {
                    options.manual = !options.manual;
                    options.cached_base = self.related_base(options.base);
                }
            });
        });
        for y in [27.0, 54.0, 81.0] {
            ui.painter().hline(ui.max_rect().x_range(), start + y, egui::Stroke::new(1.0, egui::Color32::BLACK));
        }
        ui.spacing_mut().item_spacing.y = previous_spacing;
        self.related_options[usize::from(mood)] = options.clone();
        let ids = options.cached_base.and_then(|id| self.lib.track(id)).map_or_else(Vec::new, |base| self.related_tracks(base, &options));
        let mut action = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        ui.painter().rect_filled(ui.available_rect_before_wrap(), 0.0, egui::Color32::BLACK);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, TALL_ROW_H, ids.len(), |ui, range| {
            for i in range {
                let id = ids[i];
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), TALL_ROW_H), Sense::click_and_drag());
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let cover = self.artwork_texture(ui.ctx(), id);
                let Some(t) = self.lib.track(id) else { continue };
                let p = ui.painter().with_clip_rect(rect);
                let bg = if self.selection.contains(&id) {
                    theme::ROW_SELECTED
                } else if resp.hovered() {
                    egui::Color32::from_gray(0x2a)
                } else if i % 2 == 0 {
                    theme::ROW_EVEN
                } else {
                    theme::ROW_ODD
                };
                p.rect_filled(rect, 0.0, bg);
                let art = egui::Rect::from_min_size(rect.min, egui::Vec2::splat(TALL_ROW_H));
                if let Some(texture) = cover {
                    let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
                    p.image(texture.id(), art, uv, egui::Color32::WHITE);
                } else {
                    p.rect_filled(art, 0.0, theme::ROW_EVEN);
                    p.circle_filled(art.center(), 17.0, theme::ROW_ODD);
                    p.circle_filled(art.center(), 5.0, theme::ROW_EVEN);
                }

                // Only the second line shares space with the tempo and key.
                let x = art.right() + 5.0;
                let top = rect.top() + 11.0;
                let bottom = rect.top() + 29.0;
                let font = egui::FontId::proportional(12.5);
                let bpm = format_bpm(t.bpm);
                let tempo = p.text(egui::pos2(rect.right() - 57.0, bottom), egui::Align2::RIGHT_CENTER, bpm, font.clone(), theme::TEXT);
                p.text(egui::pos2(tempo.right() + 10.0, bottom), egui::Align2::LEFT_CENTER, self.key_display(&t.key), font.clone(), theme::TEXT);
                let artist = rect.with_max_x(tempo.left() - 8.0);
                p.with_clip_rect(artist).text(egui::pos2(x, bottom), egui::Align2::LEFT_CENTER, &t.artist, font, theme::TEXT);
                p.text(egui::pos2(x, top), egui::Align2::LEFT_CENTER, t.display_title(), egui::FontId::proportional(14.0), theme::TEXT);
                if resp.double_clicked() {
                    action = Some(RowAction::Load(id));
                } else if resp.clicked() {
                    action = Some(RowAction::Click { id, cmd: false, shift: false });
                }
                if resp.drag_started() {
                    resp.dnd_set_drag_payload(DragTracks(vec![id]));
                }
            }
        });
        if let Some(a) = action {
            match a {
                RowAction::Load(id) => self.load_into_deck(id),
                RowAction::Click { id, .. } => {
                    self.selection.clear();
                    self.selection.insert(id);
                    self.anchor = Some(id);
                }
                _ => {}
            }
        }
    }

    /// The My Tag panel beside the list, as rekordbox's: each category's tags with a box, ticked
    /// when every selected track has the tag; a click puts it on the selected tracks or takes it
    /// off. ⊕ makes a tag in that category.
    pub fn my_tag_side(&mut self, ui: &mut egui::Ui) {
        let sel: Vec<u32> = self.selection.iter().copied().collect();
        let mut counts = HashMap::<u32, usize>::new();
        for track in self.lib.tracks.iter().filter(|t| self.selection.contains(&t.id)) {
            for tag in &track.tags {
                *counts.entry(*tag).or_default() += 1;
            }
        }
        let mut toggle: Option<(u32, bool)> = None;
        let mut add_in: Option<u32> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.painter().rect_filled(ui.clip_rect(), 0.0, egui::Color32::BLACK);
            for c in &self.lib.my_tags {
                let (header, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 27.0), Sense::hover());
                ui.painter().rect_filled(header, 0.0, egui::Color32::from_gray(0x19));
                ui.painter().text(
                    header.left_center() + egui::vec2(8.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    &c.name,
                    egui::FontId::proportional(14.0),
                    theme::DIM,
                );
                let mut add_rect = c.tags.is_empty().then_some(header);
                for (i, t) in c.tags.iter().enumerate() {
                    let count = counts.get(&t.id).copied().unwrap_or(0);
                    let on = count > 0 && count == sel.len();
                    let partial = count > 0 && !on;
                    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 27.0), Sense::hover());
                    let last = i + 1 == c.tags.len();
                    let mut row = r;
                    if last {
                        row.max.x = (row.max.x - 27.0).max(row.min.x);
                        add_rect = Some(r);
                    }
                    let resp = ui.interact(row, ui.scope_id().with(("tag", t.id)), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(row, 0.0, egui::Color32::from_gray(0x2a));
                    }
                    let b = egui::Rect::from_center_size(r.left_center() + egui::vec2(16.0, 0.0), egui::vec2(12.0, 12.0));
                    ui.painter().rect_filled(b, 1.0, if on || partial { theme::ACCENT } else { egui::Color32::from_gray(0x30) });
                    let stroke = egui::Stroke::new(1.4, egui::Color32::WHITE);
                    if on {
                        ui.painter().add(egui::Shape::line(
                            vec![b.center() + egui::vec2(-3.0, 0.0), b.center() + egui::vec2(-1.0, 2.0), b.center() + egui::vec2(3.0, -3.0)],
                            stroke,
                        ));
                    } else if partial {
                        ui.painter().line_segment([b.center() - egui::vec2(3.0, 0.0), b.center() + egui::vec2(3.0, 0.0)], stroke);
                    }
                    ui.painter().with_clip_rect(row).text(
                        r.left_center() + egui::vec2(30.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        &t.name,
                        egui::FontId::proportional(14.5),
                        theme::TEXT,
                    );
                    if resp.clicked() && !sel.is_empty() {
                        toggle = Some((t.id, !on));
                    }
                }
                if let Some(r) = add_rect {
                    let button = egui::Rect::from_center_size(r.right_center() - egui::vec2(13.5, 0.0), egui::vec2(27.0, 27.0));
                    let response = ui.interact(button, ui.scope_id().with(("new_tag", c.id)), Sense::click()).on_hover_text("New tag");
                    let stroke = egui::Stroke::new(1.2, if response.hovered() { theme::TEXT } else { theme::DIM });
                    let center = button.center();
                    ui.painter().circle_stroke(center, 6.0, stroke);
                    for delta in [egui::vec2(3.0, 0.0), egui::vec2(0.0, 3.0)] {
                        ui.painter().line_segment([center - delta, center + delta], stroke);
                    }
                    if response.clicked() {
                        add_in = Some(c.id);
                    }
                }
            }
        });
        if let Some((tag, on)) = toggle.filter(|_| !self.protected()) {
            self.lib.set_tag(&sel, tag, on);
            self.save();
        }
        if let Some(cat) = add_in.filter(|_| !self.protected()) {
            // rekordbox's name for a new tag: My Comment, then My Comment (n).
            let names: Vec<String> = self.lib.my_tags.iter().find(|c| c.id == cat).map(|c| c.tags.iter().map(|t| t.name.clone()).collect()).unwrap_or_default();
            let mut name = "My Comment".to_string();
            let mut n = 1;
            while names.contains(&name) {
                name = format!("My Comment ({n})");
                n += 1;
            }
            self.lib.add_tag(cat, &name);
            self.save();
        }
    }
}

#[test]
fn dragging_the_info_edge_keeps_other_panel_widths_independent() {
    use egui::{pos2, Event};
    let mut app = App::test_app();
    let dir = tempfile::tempdir().unwrap();
    app.lib.my_tags = rekordcraft_core::library::Library::open(dir.path()).unwrap().my_tags;
    app.lib.tracks.push(Track { id: 1, title: "Test".into(), ..Default::default() });
    app.selection.insert(1);
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let frame = |app: &mut App, events| {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1500.0, 800.0))), events, ..Default::default() };
        let mut edge = 0.0;
        let mut output = ctx.run_ui(input, |ui| {
            app.browser_strip(ui);
            app.right_panels(ui);
            edge = ui.available_rect_before_wrap().right();
        });
        output.textures_delta.clear();
        edge
    };
    let button = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    app.toggle_side(Some(Side::Info));
    let before = frame(&mut app, vec![]);
    let from = pos2(before, 400.0);
    let to = pos2(before + 96.0, 400.0);
    frame(&mut app, vec![Event::PointerMoved(from), button(from, true)]);
    frame(&mut app, vec![Event::PointerMoved(to)]);
    let after = frame(&mut app, vec![button(to, false)]);
    assert!((after - to.x).abs() < 2.0, "{before} -> {after}");
    assert!((app.prefs.panel_widths["info"] - (1475.0 - after)).abs() < 2.0);
    for tab in [1, 2] {
        app.info_tab = tab;
        assert!((frame(&mut app, vec![]) - after).abs() < 1.0);
    }
    for panel in [Some(Side::MyTag), Some(Side::Related), Some(Side::Sampler), None] {
        app.toggle_side(panel);
        assert!((frame(&mut app, vec![]) - after).abs() > 5.0);
    }
    app.toggle_side(Some(Side::Info));
    assert!((frame(&mut app, vec![]) - after).abs() < 1.0);
}

#[test]
fn related_rows_keep_artwork_and_two_lines_when_resized() {
    let mut app = App::test_app();
    app.prefs.mode = crate::perform::Mode::Export;
    app.prefs.camelot = true;
    app.deck.track_id = Some(1);
    for (id, title) in [(1, "Base"), (2, "First"), (3, "Second")] {
        app.lib.tracks.push(Track { id, title: title.into(), artist: "Artist".into(), key: "Am".into(), bpm: 122.7, ..Default::default() });
    }
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let cover = ctx.load_texture("cover", egui::ColorImage::filled([2, 2], egui::Color32::WHITE), Default::default());
    app.artwork.insert(2, Some(cover.clone()));
    for width in [438.0, 285.0] {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 300.0))), ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| app.related_panel(ui));
        output.textures_delta.clear();
        let text = |name: &str| output.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == name => Some((t.pos, s.clip_rect)),
            _ => None,
        }).unwrap_or_else(|| panic!("missing {name}"));
        let (first, title_clip) = text("First");
        assert_eq!(text("Second").0.y - first.y, 40.0);
        let (artist, artist_clip) = text("Artist");
        let (bpm, _) = text("122.70");
        assert!(first.x >= 40.0 && first.x == artist.x && first.y < artist.y);
        assert_eq!(artist.y, bpm.y);
        assert!(artist_clip.right() <= bpm.x && title_clip.right() > bpm.x && text("8A").0.x > bpm.x);
        assert!(output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Mesh(m) if m.texture_id == cover.id())));
        assert!(output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Circle(c) if c.radius >= 16.0)));
    }
}

#[test]
fn related_lists_filter_tracks() {
    let mut app = App::test_app();
    let today = chrono::Local::now().date_naive();
    let base = Track { id: 1, artist: "Artist".into(), genre: "House".into(), key: "Am".into(), bpm: 120.0, ..Default::default() };
    app.lib.tracks = vec![
        base.clone(),
        Track { id: 2, key: "Am".into(), bpm: 121.0, ..Default::default() },
        Track { id: 3, genre: "House".into(), date_added: today.to_string(), ..Default::default() },
        Track { id: 4, genre: "House".into(), date_added: (today - chrono::Duration::days(31)).to_string(), ..Default::default() },
        Track { id: 5, artist: "Artist".into(), ..Default::default() },
        Track { id: 6, genre: "House".into(), date_added: "invalid".into(), ..Default::default() },
        Track { id: 7, genre: "House".into(), date_added: (today + chrono::Duration::days(1)).to_string(), ..Default::default() },
    ];
    app.prefs.side = Some(Side::Related);
    for (list, expected) in [(0, vec![2]), (1, vec![3]), (2, vec![5]), (99, vec![5])] {
        app.prefs.related_current = list;
        let list = app.related_index();
        assert!(list < 3);
        assert_eq!(app.related_tracks(&base, &RelatedOptions::default()), expected);
    }
}

#[test]
fn track_suggestion_ranks_the_chosen_source() {
    let mut app = App::test_app();
    let base = Track { id: 1, artist: "Artist".into(), key: "Am".into(), bpm: 120.0, year: 1999, ..Default::default() };
    app.lib.tracks = vec![
        base.clone(),
        Track { id: 2, key: "F#".into(), bpm: 90.0, ..Default::default() },
        Track { id: 3, artist: "Artist".into(), key: "Am".into(), bpm: 126.0, year: 1950, ..Default::default() },
        Track { id: 4, key: "Am".into(), bpm: 118.0, year: 1960, ..Default::default() },
        Track { id: 5, key: "Am".into(), bpm: 126.0, year: 1999, ..Default::default() },
    ];
    app.prefs.side = Some(Side::Sampler);
    use rekordcraft_core::suggestion::Mode;
    for (mode, expected) in [(Mode::Era, [5, 4, 3, 2]), (Mode::Mood, [4, 5, 3, 2]), (Mode::Association, [3, 4, 5, 2])] {
        app.prefs.suggestion = mode;
        assert_eq!(app.related_tracks(&base, &RelatedOptions::default()), expected, "{mode:?}");
    }
    let list = app.lib.create_playlist("Set");
    app.lib.playlists.iter_mut().find(|p| p.id == list).unwrap().track_ids = vec![2, 5];
    app.view = View::Playlist(list);
    assert_eq!(app.related_tracks(&base, &RelatedOptions { source: RelatedSource::CurrentList, ..Default::default() }), [5, 2]);
    app.view = View::Collection;
    let folder = app.lib.new_node("Folder", 0, true);
    app.lib.move_node(list, folder);
    for source in [list, folder] {
        assert_eq!(app.related_tracks(&base, &RelatedOptions { source: RelatedSource::Playlist(source), ..Default::default() }), [5, 2]);
    }
}

#[test]
fn related_tracks_go_by_any_deck_shown() {
    let mut app = App::test_app();
    app.lib.tracks = (1..=4).map(|id| Track { id, title: format!("T{id}"), ..Default::default() }).collect();
    assert!(app.performance());
    app.prefs.perf_four = true;
    assert_eq!(app.related_decks(), ["1", "2", "3", "4"]);
    for (n, d) in app.perf.decks.iter_mut().enumerate() {
        d.track = Some(n as u32 + 1);
    }
    assert_eq!((0..4).map(|n| app.related_base(RelatedBase::Deck(n))).collect::<Vec<_>>(), [Some(1), Some(2), Some(3), Some(4)]);
    app.prefs.perf_four = false;
    assert_eq!(app.related_decks(), ["1", "2"]);
    app.prefs.mode = crate::perform::Mode::Export;
    app.deck.track_id = Some(3);
    app.other_deck.track_id = Some(4);
    assert_eq!(app.related_decks(), ["A"]);
    app.prefs.player_layout = crate::deck::PlayerLayout::Two;
    assert_eq!(app.related_decks(), ["A", "B"]);
    assert_eq!([0, 1].map(|n| app.related_base(RelatedBase::Deck(n))), [Some(3), Some(4)]);
}

#[test]
fn ranked_lists_show_in_the_browser_with_their_ranks() {
    let mut app = App::test_app();
    let t = |id, bpm| Track { id, title: format!("Track {id}"), bpm, key: "8A".into(), ..Default::default() };
    app.lib.tracks = vec![t(1, 120.0), t(2, 123.0), t(3, 120.5), t(4, 90.0), t(5, 121.0)];
    app.sort = (Col::Title, false);
    let id = app.prefs.related_lists[0].id.clone();
    app.set_view(View::Related(id));
    assert_eq!(app.sort, (Col::Index, true), "by rank, whatever the other lists are sorted by");
    assert!(app.visible_tracks().is_empty(), "no deck has a track");
    app.perf.decks[1].track = Some(1);
    assert_eq!(app.visible_tracks(), [3, 5, 2]);
    app.related_main[0].base = RelatedBase::Deck(0);
    assert!(app.visible_tracks().is_empty());
    app.related_main[0].base = RelatedBase::Deck(1);
    let list = app.lib.create_playlist("Set");
    app.lib.playlist_mut(list).unwrap().track_ids = vec![1, 2, 5];
    app.related_main[0].source = RelatedSource::Playlist(list);
    assert_eq!(app.visible_tracks(), [5, 2]);
    // Sorted by title backwards the ranks stay with their tracks.
    app.sort = (Col::Title, false);
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let mut texts = Vec::new();
    for _ in 0..3 {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 300.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| app.browser(ui));
        out.textures_delta.clear();
        texts = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.visual_bounding_rect().center())),
            _ => None,
        }).collect();
    }
    let at = |s: &str| texts.iter().find(|t| t.0 == s).unwrap_or_else(|| panic!("no {s} in {texts:?}")).1;
    let x = at("Rank").x;
    let rank = |y: f32| texts.iter().find(|t| (t.1.y - y).abs() < 4.0 && (t.1.x - x).abs() < 20.0).unwrap().0.clone();
    assert_eq!((rank(at("Track 5").y), rank(at("Track 2").y)), ("1".into(), "2".into()));
    assert!(at("Track 5").y < at("Track 2").y);
    assert!(texts.iter().any(|t| t.0 == "MASTER") && texts.iter().any(|t| t.0 == "Set") && texts.iter().any(|t| t.0 == "♪ : Track 1"));
    // Track Suggestion ranks everything; back in the collection its own order is there again.
    app.related_main[1].base = RelatedBase::Deck(1);
    app.set_view(View::Suggestion(rekordcraft_core::suggestion::Mode::Mood));
    assert_eq!(app.visible_tracks().len(), 4);
    app.set_view(View::Collection);
    assert_eq!(app.sort, (Col::Title, false));
}

#[test]
fn a_condition_list_becomes_a_playlist() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::test_app();
    app.lib = rekordcraft_core::library::Library::open(dir.path()).unwrap();
    app.lib.tracks = [(1, 120.0), (2, 121.0), (3, 90.0), (4, 120.0)].map(|(id, bpm)| Track { id, bpm, key: "8A".into(), ..Default::default() }).into();
    app.related_options[0].base = RelatedBase::List;
    let list = app.prefs.related_lists[0].clone();
    app.related_to_playlist(&list);
    assert!(app.lib.playlists.is_empty(), "no track to go by");
    app.selection.insert(1);
    app.related_to_playlist(&list);
    let p = &app.lib.playlists[0];
    assert_eq!((p.name.as_str(), &p.track_ids[..], p.is_folder), ("BPM + KEY", &[4, 2][..], false));
    assert!(app.view == View::Playlist(p.id));
}

#[test]
fn export_strip_buttons_follow_reference_at_34_point_intervals() {
    let mut app = App::test_app();
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    app.prefs.mode = crate::perform::Mode::Export;
    for height in [340.0, 800.0] {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, height))), ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| app.browser_strip(ui));
        output.textures_delta.clear();
        let mut centers: Vec<f32> = output.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Rect(r) if r.rect.width() == 18.0 && r.rect.height() == 18.0 && r.stroke.width == 1.0 && r.rect.top() > 26.0 => Some(r.rect.center().y),
            _ => None,
        }).collect();
        centers.sort_by(f32::total_cmp);
        assert_eq!(centers.len(), 5);
        assert!((centers[2] - (height / 2.0 - 31.0)).abs() <= 1.0, "{centers:?}");
        assert!(centers.windows(2).all(|pair| (pair[1] - pair[0] - 34.0).abs() <= 1.0), "{centers:?}");
    }
}
