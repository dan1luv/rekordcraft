//! The two filter panels that the buttons above the track list open, as in rekordbox:
//! Category Filter (Genre, Artist and Album columns) and Track Filter (BPM, KEY, RATING,
//! COLOR and the My Tag columns).

use eframe::egui::{self, Color32, Rect, Sense};
use rekordcraft_core::library::{TagCategory, Track};
use std::collections::BTreeSet;

use crate::{theme, App};

/// Height of either panel.
pub const PANEL_H: f32 = 250.0;
const HEAD_H: f32 = 30.0;
const ROW_H: f32 = 24.0;
const PANEL_BG: Color32 = Color32::from_gray(0x16);
const HEAD_BG: Color32 = Color32::from_gray(0x1e);
const SEP: Color32 = Color32::from_gray(0x30);
const BLUE: Color32 = Color32::from_rgb(0x14, 0x73, 0xe9);

/// Category Filter: one value per column, or all of them (`None`).
#[derive(Clone, Default, PartialEq)]
pub struct CategoryFilter {
    pub genre: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
}

impl CategoryFilter {
    pub fn keeps(&self, t: &Track) -> bool {
        self.genre.as_ref().is_none_or(|g| same_category(&t.genre, g))
            && self.artist.as_ref().is_none_or(|a| same_category(&t.artist, a))
            && self.album.as_ref().is_none_or(|a| same_category(&t.album, a))
    }
}

/// One My Tag column of the Track Filter.
#[derive(Clone, PartialEq)]
pub struct TagColumn {
    pub on: bool,
    /// AND: a track needs every selected tag; OR: any of them.
    pub and: bool,
    pub tags: BTreeSet<u32>,
}

impl Default for TagColumn {
    fn default() -> Self {
        TagColumn { on: true, and: true, tags: BTreeSet::new() }
    }
}

/// Track Filter. A column takes part while its box is ticked; nothing chosen in it ("All")
/// keeps every track.
#[derive(Clone, PartialEq)]
pub struct TrackFilter {
    pub bpm_on: bool,
    /// A BPM from the list (whole numbers).
    pub bpm: Option<u32>,
    /// Take the BPM from the master player instead of the list.
    pub master: bool,
    /// The ± range in percent, 0–6.
    pub range: u8,
    pub key_on: bool,
    /// A Camelot key, `8A`.
    pub key: Option<String>,
    pub rating_on: bool,
    pub rating: Option<u8>,
    pub color_on: bool,
    pub color: Option<u8>,
    /// The My Tag columns, in the library's order.
    pub tags: Vec<TagColumn>,
}

impl Default for TrackFilter {
    fn default() -> Self {
        TrackFilter {
            bpm_on: true,
            bpm: None,
            master: false,
            range: 0,
            key_on: true,
            key: None,
            rating_on: true,
            rating: None,
            color_on: true,
            color: None,
            tags: Vec::new(),
        }
    }
}

impl TrackFilter {
    /// `master_bpm`: the master player's BPM at its current tempo.
    pub fn keeps(&self, t: &Track, master_bpm: Option<f32>) -> bool {
        if self.bpm_on {
            let base = if self.master { master_bpm } else { self.bpm.map(|b| b as f32) };
            if let Some(b) = base {
                let ok = if self.range == 0 {
                    // ± 0 %: the same whole BPM.
                    (t.bpm.floor() - b.floor()).abs() < 0.5
                } else {
                    (t.bpm - b).abs() <= b * f32::from(self.range) / 100.0 + 0.005
                };
                if !ok {
                    return false;
                }
            }
        }
        if self.key_on {
            if let Some(k) = &self.key {
                if rekordcraft_core::key::camelot(&t.key) != *k {
                    return false;
                }
            }
        }
        if self.rating_on && self.rating.is_some_and(|r| t.rating != r) {
            return false;
        }
        if self.color_on && self.color.is_some_and(|c| t.color != c) {
            return false;
        }
        self.tags.iter().filter(|c| c.on && !c.tags.is_empty()).all(|c| {
            if c.and {
                c.tags.iter().all(|g| t.tags.contains(g))
            } else {
                c.tags.iter().any(|g| t.tags.contains(g))
            }
        })
    }
}

/// What a list row shows.
enum Item<'a> {
    Text(&'a str),
    Stars(u8),
    Color(u8),
}

/// A list of rows inside `rect`; returns the row clicked. `selected` rows are lit blue;
/// `dim` greys the whole list (its column is switched off).
fn list(ui: &mut egui::Ui, id: egui::Id, rect: Rect, items: &[(Item, bool)], dim: bool) -> Option<usize> {
    let mut clicked = None;
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
    egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(&mut child, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, (item, sel)) in items.iter().enumerate() {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_H), Sense::click());
            let p = ui.painter();
            if *sel {
                p.rect_filled(r, 0.0, theme::ROW_SELECTED);
            } else if resp.hovered() {
                p.rect_filled(r, 0.0, Color32::from_gray(0x24));
            }
            let fg = if dim { Color32::from_gray(0x60) } else { theme::TEXT };
            let x = r.left() + 7.0;
            match item {
                Item::Text(s) => {
                    let g = p.layout_no_wrap(s.to_string(), egui::FontId::proportional(14.0), fg);
                    p.with_clip_rect(r.shrink2(egui::vec2(2.0, 0.0))).galley(egui::pos2(x, r.center().y - g.size().y / 2.0), g, fg);
                }
                Item::Stars(n) => {
                    for k in 0..5u8 {
                        let c = egui::pos2(x + 8.0 + f32::from(k) * 18.0, r.center().y);
                        let on = k < *n;
                        p.text(c, egui::Align2::CENTER_CENTER, if on { "★" } else { "☆" }, egui::FontId::proportional(16.0), fg);
                    }
                }
                Item::Color(c) => {
                    p.circle_filled(egui::pos2(x + 4.0, r.center().y), 3.5, theme::track_color(*c));
                    p.text(egui::pos2(x + 14.0, r.center().y), egui::Align2::LEFT_CENTER, COLOR_NAMES[(*c - 1) as usize], egui::FontId::proportional(14.0), fg);
                }
            }
            if resp.clicked() {
                clicked = Some(i);
            }
        }
    });
    clicked
}

pub const COLOR_NAMES: [&str; 8] = ["Pink", "Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Purple"];

/// rekordbox's tick box: a blue square with a white tick, or a grey outline.
fn tick(ui: &mut egui::Ui, id: egui::Id, center: egui::Pos2, on: bool) -> bool {
    let r = Rect::from_center_size(center, egui::vec2(13.0, 13.0));
    let resp = ui.interact(r.expand(3.0), id, Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(r, 2.0, BLUE);
        let st = egui::Stroke::new(1.8, Color32::WHITE);
        p.line_segment([r.center() + egui::vec2(-3.5, 0.0), r.center() + egui::vec2(-1.0, 3.0)], st);
        p.line_segment([r.center() + egui::vec2(-1.0, 3.0), r.center() + egui::vec2(4.0, -3.5)], st);
    } else {
        p.rect_stroke(r, 2.0, egui::Stroke::new(1.0, Color32::from_gray(0x80)), egui::StrokeKind::Inside);
    }
    resp.clicked()
}

/// A column header: grey bar with a title (and a tick box when `on` is given).
fn head(ui: &mut egui::Ui, id: egui::Id, r: Rect, title: &str, on: Option<&mut bool>) {
    ui.painter().rect_filled(r, 0.0, HEAD_BG);
    let mut x = r.left() + 8.0;
    let mut lit = true;
    if let Some(on) = on {
        if tick(ui, id, egui::pos2(x + 6.0, r.center().y), *on) {
            *on = !*on;
        }
        lit = *on;
        x += 20.0;
    }
    let c = if lit { Color32::from_gray(0xc8) } else { Color32::from_gray(0x70) };
    ui.painter().text(egui::pos2(x, r.center().y), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(14.0), c);
}

fn vsep(ui: &egui::Ui, x: f32, top: f32, bottom: f32) {
    ui.painter().line_segment([egui::pos2(x, top), egui::pos2(x, bottom)], egui::Stroke::new(1.0, SEP));
}

/// Distinct non-empty values, sorted case-insensitively.
fn values<'a>(it: impl Iterator<Item = &'a str>) -> Vec<String> {
    // A missing value is a selectable category. Preserve the first spelling for display.
    let mut names = std::collections::BTreeMap::new();
    for name in it {
        names.entry(name.to_lowercase()).or_insert(name);
    }
    names.into_values().map(str::to_owned).collect()
}

fn same_category(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || (!a.is_ascii() && a.to_lowercase() == b.to_lowercase())
}

#[test]
fn category_filter_counts_blank_artist_in_selected_genre() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    let mut app = App::test_app();
    app.lib.tracks.push(Track { id: 1, genre: "House".into(), ..Default::default() });
    app.lib.tracks.push(Track { id: 2, genre: "Techno".into(), artist: "Artist".into(), ..Default::default() });
    app.category.genre = Some("House".into());
    let ctx = egui::Context::default();
    let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 300.0));
    let mut frame = |events| {
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| app.category_panel(ui, &[1, 2]));
        output.textures_delta.clear();
        output
    };
    let output = frame(vec![]);
    let all = output.shapes.iter().find_map(|s| match &s.shape {
        egui::Shape::Text(t) if t.galley.text() == "All(1 artist)" => Some(t.pos),
        _ => None,
    }).expect("the blank artist should count as a category value");
    let pos = all + egui::vec2(5.0, ROW_H + 6.0);
    let click = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    frame(vec![egui::Event::PointerMoved(pos), click(true)]);
    frame(vec![click(false)]);
    assert_eq!(app.category.artist.as_deref(), Some(""));
    assert!(app.category.keeps(app.lib.track(1).unwrap()));
    assert!(!app.category.keeps(app.lib.track(2).unwrap()));
}

#[test]
fn track_filter_lists_zero_bpm_and_selects_it() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    let mut app = App::test_app();
    app.lib.tracks.push(Track { id: 1, bpm: 0.0, ..Default::default() });
    app.lib.tracks.push(Track { id: 2, bpm: 120.0, ..Default::default() });
    app.lib.tracks.push(Track { id: 3, bpm: 0.0, ..Default::default() });
    let ctx = egui::Context::default();
    let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 300.0));
    let mut frame = |events| {
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| app.track_filter_panel(ui, &[1, 2, 3]));
        output.textures_delta.clear();
        output
    };
    let output = frame(vec![]);
    let zero_rows: Vec<_> = output.shapes.iter().filter_map(|s| match &s.shape {
        egui::Shape::Text(t) if t.galley.text() == "0" => Some(t.pos),
        _ => None,
    }).collect();
    assert_eq!(zero_rows.len(), 1, "zero BPM should appear once in the list");
    let pos = zero_rows[0] + egui::vec2(5.0, 6.0);
    let click = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    frame(vec![egui::Event::PointerMoved(pos), click(true)]);
    frame(vec![click(false)]);
    assert_eq!(app.filter.bpm, Some(0));
    assert!(app.filter.keeps(app.lib.track(1).unwrap(), None));
    assert!(!app.filter.keeps(app.lib.track(2).unwrap(), None));
    assert!(app.filter.keeps(app.lib.track(3).unwrap(), None));
}

impl App {
    /// Category Filter: Genre, Artist and Album of the tracks in the current view. Picking a
    /// genre narrows the artists, picking an artist narrows the albums.
    pub fn category_panel(&mut self, ui: &mut egui::Ui, view_ids: &[u32]) {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), PANEL_H), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, PANEL_BG);
        let tracks: Vec<&Track> = view_ids.iter().filter_map(|id| self.lib.track(*id)).collect();
        let f = &self.category;
        let genres = values(tracks.iter().map(|t| t.genre.as_str()));
        let in_genre: Vec<&&Track> = tracks.iter().filter(|t| f.genre.as_ref().is_none_or(|g| same_category(&t.genre, g))).collect();
        let artists = values(in_genre.iter().map(|t| t.artist.as_str()));
        let albums = values(in_genre.iter().filter(|t| f.artist.as_ref().is_none_or(|a| same_category(&t.artist, a))).map(|t| t.album.as_str()));
        let cols: [(&str, &str, &Vec<String>, &Option<String>); 3] =
            [("Жанр", "genres", &genres, &f.genre), ("Исполнитель", "artists", &artists, &f.artist), ("Альбом", "albums", &albums, &f.album)];
        let w = rect.width() / 3.0;
        let mut pick: Option<(usize, Option<String>)> = None;
        for (k, (title, plural, vals, sel)) in cols.iter().enumerate() {
            let x0 = rect.left() + k as f32 * w;
            let hr = Rect::from_min_size(egui::pos2(x0, rect.top()), egui::vec2(w, HEAD_H));
            head(ui, ui.scope_id().with(("cat-head", k)), hr, title, None);
            let noun = if vals.len() == 1 { plural.trim_end_matches('s') } else { plural };
            let all = format!("All({} {noun})", vals.len());
            let mut items: Vec<(Item, bool)> = vec![(Item::Text(&all), sel.is_none())];
            items.extend(vals.iter().map(|v| (Item::Text(v), sel.as_deref().is_some_and(|s| same_category(s, v)))));
            let body = Rect::from_min_max(egui::pos2(x0, hr.bottom() + 3.0), egui::pos2(x0 + w - 1.0, rect.bottom()));
            if let Some(i) = list(ui, ui.scope_id().with(("cat-list", k)), body, &items, false) {
                pick = Some((k, if i == 0 { None } else { Some(vals[i - 1].clone()) }));
            }
            if k > 0 {
                vsep(ui, x0, rect.top(), rect.bottom());
            }
        }
        if let Some((k, v)) = pick {
            let f = &mut self.category;
            match k {
                0 => {
                    f.genre = v;
                    f.artist = None;
                    f.album = None;
                }
                1 => {
                    f.artist = v;
                    f.album = None;
                }
                _ => f.album = v,
            }
        }
    }

    /// Track Filter: BPM (a value from the list or the master player's, ± a range), KEY,
    /// RATING, COLOR and the four My Tag columns with AND / OR. RST clears it.
    pub fn track_filter_panel(&mut self, ui: &mut egui::Ui, view_ids: &[u32]) {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), PANEL_H), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, PANEL_BG);
        let cats: Vec<TagCategory> = self.lib.my_tags.clone();
        self.filter.tags.resize(cats.len(), TagColumn::default());
        let bpms: Vec<u32> = view_ids
            .iter()
            .filter_map(|id| self.lib.track(*id))
            .filter(|t| t.bpm >= 0.0)
            .map(|t| t.bpm.floor() as u32)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let master_bpm = self.master_bpm();
        // Column widths (pt), then the My Tag columns share what is left (at least 150 each).
        const BPM_W: f32 = 210.0;
        const RANGE_W: f32 = 215.0;
        const KEY_W: f32 = 80.0;
        const RATING_W: f32 = 112.0;
        const COLOR_W: f32 = 105.0;
        let fixed = BPM_W + RANGE_W + KEY_W + RATING_W + COLOR_W;
        let tag_w = ((rect.width() - fixed) / cats.len().max(1) as f32).max(150.0);
        let total = fixed + tag_w * cats.len() as f32;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        egui::ScrollArea::horizontal().id_salt("track-filter").auto_shrink([false, false]).show(&mut child, |ui| {
            let (area, _) = ui.allocate_exact_size(egui::vec2(total.max(rect.width()), PANEL_H), Sense::hover());
            let top = area.top();
            let body_top = top + HEAD_H + 3.0;
            let f = &mut self.filter;
            let mut x = area.left();

            // BPM ← MASTER PLAYER →, over the BPM list and the ± range list.
            let hr = Rect::from_min_size(egui::pos2(x, top), egui::vec2(BPM_W + RANGE_W, HEAD_H));
            head(ui, ui.scope_id().with("tf-bpm"), Rect::from_min_size(hr.min, egui::vec2(70.0, HEAD_H)), "BPM", Some(&mut f.bpm_on));
            ui.painter().rect_filled(Rect::from_min_max(egui::pos2(hr.left() + 70.0, hr.top()), hr.max), 0.0, HEAD_BG);
            let mp = Rect::from_center_size(egui::pos2(hr.left() + BPM_W + 2.0, hr.center().y), egui::vec2(62.0, HEAD_H - 2.0));
            let mresp = ui.interact(mp, ui.scope_id().with("tf-master"), Sense::click()).on_hover_text("Use the master player's BPM");
            let mc = if f.master { BLUE } else if mresp.hovered() { Color32::WHITE } else { Color32::from_gray(0xa0) };
            ui.painter().text(egui::pos2(mp.center().x, mp.center().y - 5.0), egui::Align2::CENTER_CENTER, "MASTER", egui::FontId::proportional(9.5), mc);
            ui.painter().text(egui::pos2(mp.center().x, mp.center().y + 5.0), egui::Align2::CENTER_CENTER, "PLAYER", egui::FontId::proportional(9.5), mc);
            let ay = hr.center().y;
            let arrow = egui::Stroke::new(1.0, Color32::from_gray(0xc8));
            let (l0, l1) = (hr.left() + 70.0, mp.left() - 6.0);
            let (r0, r1) = (mp.right() + 6.0, hr.right() - 8.0);
            ui.painter().line_segment([egui::pos2(l0, ay), egui::pos2(l1, ay)], arrow);
            ui.painter().line_segment([egui::pos2(l0, ay), egui::pos2(l0 + 5.0, ay - 3.0)], arrow);
            ui.painter().line_segment([egui::pos2(l0, ay), egui::pos2(l0 + 5.0, ay + 3.0)], arrow);
            ui.painter().line_segment([egui::pos2(r0, ay), egui::pos2(r1, ay)], arrow);
            ui.painter().line_segment([egui::pos2(r1, ay), egui::pos2(r1 - 5.0, ay - 3.0)], arrow);
            ui.painter().line_segment([egui::pos2(r1, ay), egui::pos2(r1 - 5.0, ay + 3.0)], arrow);
            if mresp.clicked() {
                f.master = !f.master;
            }
            let names: Vec<String> = bpms.iter().map(u32::to_string).collect();
            let mut items: Vec<(Item, bool)> = vec![(Item::Text("All"), f.bpm.is_none() && !f.master)];
            items.extend(names.iter().zip(&bpms).map(|(n, b)| (Item::Text(n), !f.master && f.bpm == Some(*b))));
            let body = Rect::from_min_max(egui::pos2(x, body_top), egui::pos2(x + BPM_W - 4.0, area.bottom()));
            if let Some(i) = list(ui, ui.scope_id().with("tf-bpm-list"), body, &items, !f.bpm_on || f.master) {
                f.bpm = if i == 0 { None } else { Some(bpms[i - 1]) };
                f.master = false;
            }
            let ranges: Vec<String> = (0..=6).map(|r| format!("± {r}%")).collect();
            let items: Vec<(Item, bool)> = ranges.iter().enumerate().map(|(r, s)| (Item::Text(s), f.range as usize == r)).collect();
            let body = Rect::from_min_max(egui::pos2(x + BPM_W + 4.0, body_top), egui::pos2(x + BPM_W + RANGE_W - 4.0, area.bottom()));
            if let Some(i) = list(ui, ui.scope_id().with("tf-range"), body, &items, !f.bpm_on) {
                f.range = i as u8;
            }
            if f.master && master_bpm.is_none() {
                ui.painter().text(egui::pos2(x + BPM_W / 2.0, body_top + 40.0), egui::Align2::CENTER_CENTER, "No track in the master player", egui::FontId::proportional(12.0), theme::DIM);
            }
            x += BPM_W + RANGE_W;

            // KEY.
            vsep(ui, x, top, area.bottom());
            head(ui, ui.scope_id().with("tf-key"), Rect::from_min_size(egui::pos2(x, top), egui::vec2(KEY_W, HEAD_H)), "KEY", Some(&mut f.key_on));
            let keys: Vec<String> = (1..=12).flat_map(|n| [format!("{n}A"), format!("{n}B")]).collect();
            let mut items: Vec<(Item, bool)> = vec![(Item::Text("All"), f.key.is_none())];
            items.extend(keys.iter().map(|k| (Item::Text(k), f.key.as_deref() == Some(k.as_str()))));
            let body = Rect::from_min_max(egui::pos2(x + 1.0, body_top), egui::pos2(x + KEY_W - 2.0, area.bottom()));
            if let Some(i) = list(ui, ui.scope_id().with("tf-key-list"), body, &items, !f.key_on) {
                f.key = if i == 0 { None } else { Some(keys[i - 1].clone()) };
            }
            x += KEY_W;

            // RATING: no stars to five; click the chosen row again for all.
            vsep(ui, x, top, area.bottom());
            head(ui, ui.scope_id().with("tf-rating"), Rect::from_min_size(egui::pos2(x, top), egui::vec2(RATING_W, HEAD_H)), "RATING", Some(&mut f.rating_on));
            let items: Vec<(Item, bool)> = (0..=5u8).map(|n| (Item::Stars(n), f.rating == Some(n))).collect();
            let body = Rect::from_min_max(egui::pos2(x + 1.0, body_top), egui::pos2(x + RATING_W - 2.0, area.bottom()));
            if let Some(i) = list(ui, ui.scope_id().with("tf-rating-list"), body, &items, !f.rating_on) {
                let n = i as u8;
                f.rating = if f.rating == Some(n) { None } else { Some(n) };
            }
            x += RATING_W;

            // COLOR.
            vsep(ui, x, top, area.bottom());
            head(ui, ui.scope_id().with("tf-color"), Rect::from_min_size(egui::pos2(x, top), egui::vec2(COLOR_W, HEAD_H)), "COLOR", Some(&mut f.color_on));
            let items: Vec<(Item, bool)> = (1..=8u8).map(|c| (Item::Color(c), f.color == Some(c))).collect();
            let body = Rect::from_min_max(egui::pos2(x + 1.0, body_top), egui::pos2(x + COLOR_W - 2.0, area.bottom()));
            if let Some(i) = list(ui, ui.scope_id().with("tf-color-list"), body, &items, !f.color_on) {
                let c = i as u8 + 1;
                f.color = if f.color == Some(c) { None } else { Some(c) };
            }
            x += COLOR_W;

            // My Tag columns: AND / OR, then the tags; click tags to pick several.
            for (k, cat) in cats.iter().enumerate() {
                let col = &mut f.tags[k];
                vsep(ui, x, top, area.bottom());
                head(ui, ui.scope_id().with(("tf-tag", k)), Rect::from_min_size(egui::pos2(x, top), egui::vec2(tag_w, HEAD_H)), &cat.name, Some(&mut col.on));
                let mode_y = body_top + ROW_H / 2.0;
                for (j, (label, and)) in [("AND", true), ("OR", false)].into_iter().enumerate() {
                    let r = Rect::from_center_size(egui::pos2(x + tag_w * (0.25 + 0.5 * j as f32), mode_y), egui::vec2(tag_w / 2.0 - 8.0, ROW_H - 4.0));
                    let resp = ui.interact(r, ui.scope_id().with(("tf-mode", k, j)), Sense::click());
                    let lit = col.and == and;
                    let c = if !col.on {
                        Color32::from_gray(0x60)
                    } else if lit {
                        BLUE
                    } else if resp.hovered() {
                        Color32::WHITE
                    } else {
                        Color32::from_gray(0xa0)
                    };
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(14.5), c);
                    if resp.clicked() {
                        col.and = and;
                    }
                }
                let items: Vec<(Item, bool)> = cat.tags.iter().map(|t| (Item::Text(&t.name), col.tags.contains(&t.id))).collect();
                let body = Rect::from_min_max(egui::pos2(x + 1.0, body_top + ROW_H + 2.0), egui::pos2(x + tag_w - 2.0, area.bottom()));
                // Unpicked tags are grey, as in rekordbox.
                if let Some(i) = list(ui, ui.scope_id().with(("tf-tags", k)), body, &items, !col.on || col.tags.is_empty()) {
                    let id = cat.tags[i].id;
                    if !col.tags.remove(&id) {
                        col.tags.insert(id);
                    }
                }
                x += tag_w;
            }

            // RST at the top right clears the whole filter.
            let rst = Rect::from_min_size(egui::pos2(area.right() - 34.0, top + 4.0), egui::vec2(28.0, HEAD_H - 8.0));
            let resp = ui.interact(rst, ui.scope_id().with("tf-rst"), Sense::click()).on_hover_text("Reset the track filter");
            ui.painter().rect_filled(rst, 2.0, Color32::from_gray(if resp.hovered() { 0x40 } else { 0x2a }));
            ui.painter().text(rst.center(), egui::Align2::CENTER_CENTER, "RST", egui::FontId::proportional(9.5), Color32::from_gray(0xc0));
            if resp.clicked() {
                *f = TrackFilter::default();
            }
        });
    }
}

#[test]
fn parity_category_values_group_case_and_keep_empty() {
    use crate::filters::CategoryFilter;
    let names = values(["Dance", "dance", "", "", "Звук", "ЗВУК"].into_iter());
    assert_eq!(names.len(), 3);
    assert_eq!(names[0], "");
    let f = CategoryFilter { genre: Some("dance".into()), artist: Some("Звук".into()), album: Some(String::new()) };
    let mut t = Track { genre: "DANCE".into(), artist: "ЗВУК".into(), ..Default::default() };
    assert!(f.keeps(&t));
    t.album = "other".into();
    assert!(!f.keeps(&t));
}
